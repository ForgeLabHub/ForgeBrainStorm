//! WebSocket handler for real-time gameplay.
//!
//! # Protocol
//!
//! Client → server: `{ "type": "...", "data": { ... } }`
//!   * `join_room`     `{ code }`
//!   * `start_game`    `{}`                 (host only)
//!   * `submit_answer` `{ answer_index }`
//!   * `use_power_up`  `{ power_up }`       (one of `double_points`,
//!     `freeze_time`, `remove_two_options`)
//!   * `play_again`    `{}`                 (host only)
//!   * `close_room`    `{}`                 (host only: ends the room for everyone)
//!   * `leave_room`    `{}`                 (leaves the room, keeping the socket up)
//!   * `chat_send`     `{ text }`
//!   * `emoji`         `{ emoji, target? }`  (palette is server-side)
//!   * `cheat_power`   `{ power, target?, payload? }` — `target` is a player
//!     id or display name for `hijack`/`mute`/`jinx`/`blind`, `payload` is
//!     `{ question, options, correct_index }` for `rewrite`
//!
//! Cheat powers: the full palette in [`CheatPower::ALL`] — the original twelve
//! (`peek`, `freeze`, `steal`, `double`, `hijack`, `rewrite`, `mute`, `jinx`,
//! `leech`, `blind`, `swap`, `hint`) plus `chaos`, `shield`, `rewind`,
//! `magnet`, `portal`, `overclock`, `phantom`, `curse`, `crown`, `reroll`,
//! `decoy` and `nova`. Effects live in [`crate::domain::cheat_rules`]; this
//! module only routes them. A power that changes nothing (already cursed,
//! nobody to steal from, cooldown running) is refunded and answered with
//! `cheat_no_effect` or `cheat_cooldown`.
//!
//! Server → client uses the same envelope. Per-socket writer and per-room
//! broadcast forwarder run as separate tasks so the read loop never blocks on
//! slow clients.
//!
//! # Typed Protocol
//!
//! This module is gradually migrating to use typed messages from the
//! `forgebrain-protocol` crate. See [`protocol_integration`] for helpers.
//!
//! ## Migration Status
//!
//! - ✅ Protocol crate created with message types
//! - ✅ ID newtypes (RoomCode, UserId, QuestionId, SessionId)
//! - ✅ Validation functions
//! - ⏳ Gradual migration in progress
//! - ⏳ Replace string literals with typed messages

pub mod protocol_integration;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use futures::{SinkExt, StreamExt};
use parking_lot::RwLock;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::domain::chat::{self, ChatError, MAX_CHAT_CHARS};
use crate::domain::cheat::{
    CheatPower, BLIND_SECS, CHEAT_FREEZE_SECS, CURSE_SECS, MAGNET_SECS, NOVA_BLIND_SECS,
    OVERCLOCK_SECS, PHANTOM_SECS, SHIELD_SECS, STEAL_POINTS,
};
use crate::domain::cheat_rules::{RewindOutcome, TargetOutcome};
use crate::domain::mode::{GameMode, TEAM_NAMES};
use crate::domain::player::Player;
use crate::domain::power_up::{self, PowerUp, FREEZE_SECS};
use crate::domain::proposal::{Proposal, ProposalInfo, ProposalType};
use crate::domain::room::{Room, RoomState};
use crate::metrics::Metrics;
use crate::middleware::auth::AuthContext;
use sqlx::PgPool;

// Protocol types (from forgebrain-protocol crate)
// TODO: Gradually migrate to use these types instead of string literals
// use forgebrain_protocol::{ClientMessage, ServerMessage, RoomCode, UserId, QuestionId};
// use forgebrain_protocol::{validate_room_code, validate_option_index};

use crate::services::round::RoundRequest;
use crate::services::{accounts, history, leaderboard};
use crate::AppState;

/// How long the answer is shown before the next question appears.
const RESULT_PAUSE: Duration = Duration::from_secs(5);

/// How often to send ping messages to detect dead connections.
const PING_INTERVAL: Duration = Duration::from_secs(30);

/// Upgrade HTTP to WebSocket. Auth is enforced by `ws_auth_middleware`, which
/// injects [`AuthContext`] before the upgrade happens.
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    axum::Extension(auth): axum::Extension<AuthContext>,
) -> impl IntoResponse {
    info!(user_id = auth.user_id, "WebSocket upgrade requested");
    ws.on_upgrade(move |socket| handle_socket(socket, state, auth))
}

async fn handle_socket(socket: WebSocket, state: AppState, auth: AuthContext) {
    let pool = Some(state.db.pool().clone());
    let (mut sender, mut receiver) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();

    let writer: JoinHandle<()> = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sender.send(Message::Text(text)).await.is_err() {
                break;
            }
        }
    });

    let sid = uuid::Uuid::new_v4().to_string();
    let mut room_arc: Option<Arc<RwLock<Room>>> = None;
    let mut forwarder: Option<JoinHandle<()>> = None;
    let ping_task: Option<JoinHandle<()>>;
    // Owner console: the plan the model proposed, waiting for a confirmation.
    // It lives on the socket, so a reload simply drops it.
    let mut pending_plan: Option<(u64, crate::owner::ai::Plan)> = None;
    let mut plan_seq: u64 = 0;

    let metrics = Metrics::global();
    metrics.ws_connections_active.inc();
    info!(user_id = auth.user_id, "WebSocket connected");

    // Spawn ping task to detect dead connections
    let ping_out_tx = out_tx.clone();
    ping_task = Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval(PING_INTERVAL);
        loop {
            interval.tick().await;
            // Send ping message
            let ping = json!({"type": "ping", "data": {"timestamp": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()}});
            if ping_out_tx.send(ping.to_string()).is_err() {
                break;
            }
        }
    }));

    while let Some(incoming) = receiver.next().await {
        let text = match incoming {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => break,
            Ok(_) => continue,
            Err(_) => break,
        };

        let Ok(message) = serde_json::from_str::<Value>(&text) else {
            continue;
        };

        // An admin can close a room while its sockets are still attached. The
        // `Arc` survives the registry entry, so the room itself has to refuse
        // further messages instead of pretending the game goes on.
        if room_arc.as_ref().is_some_and(|room| room.read().closed) {
            send_json(
                &out_tx,
                json!({"type": "error", "data": {
                    "message": "Комната закрыта администратором",
                    "code": "room_closed"
                }}),
            );
            break;
        }

        match message["type"].as_str().unwrap_or_default() {
            "pong" => {
                // Client responded to ping, connection is alive
                debug!(user_id = auth.user_id, "Received pong");
                continue;
            }
            // ── Owner console ───────────────────────────────────
            "owner_config" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                if !auth.role.is_owner() {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только владелец может это менять", "code": "owner_only"}}),
                    );
                    continue;
                }
                let data = message["data"].clone();
                let (state_event, ghosts) = {
                    let mut room = room.write();
                    let Some(player) = room.players.get_mut(&sid) else {
                        continue;
                    };
                    if let Some(value) = data["ghost"].as_bool() {
                        player.ghost = value;
                    }
                    if let Some(value) = data["infinite_cheats"].as_bool() {
                        player.cheat_infinite = value;
                    }
                    if let Some(value) = data["cheat"].as_bool() {
                        player.is_cheat = value;
                    }
                    let event = json!({
                        "type": "owner_state",
                        "data": {
                            "ghost": player.ghost,
                            "infinite_cheats": player.cheat_infinite,
                            "cheat": player.is_cheat,
                        }
                    });
                    room.touch();
                    crate::ws::broadcast_players(&room);
                    (event, ghosts_list(&room))
                };
                send_json(&out_tx, state_event);
                // The ghost roster follows the toggle, including the empty case
                // so a console that just left ghost mode drops the stale list.
                send_json(
                    &out_tx,
                    json!({"type": "ghosts_updated", "data": {"players": ghosts}}),
                );
            }

            "owner_action" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                if !auth.role.is_owner() {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только владелец может это делать", "code": "owner_only"}}),
                    );
                    continue;
                }
                let code = room.read().code.clone();
                let step = crate::owner::Step {
                    tool: message["data"]["tool"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    args: message["data"]["args"].clone(),
                    note: "direct".to_string(),
                };
                let summary = step.summary();
                let outcome = crate::owner::execute(&state, &code, &step).await;
                let audit_result = match &outcome {
                    Ok(value) => format!("ok {value}"),
                    Err(error) => format!("error {error}"),
                };
                let _ = crate::services::audit::log(
                    state.db.pool(),
                    auth.user_id,
                    &auth.username,
                    "owner_action",
                    &format!("{code}/{}", step.tool),
                    &audit_result,
                )
                .await;
                match outcome {
                    Ok(value) => send_json(
                        &out_tx,
                        json!({"type": "owner_action_result", "data": {
                            "tool": step.tool,
                            "summary": summary,
                            "ok": true,
                            "result": value,
                        }}),
                    ),
                    Err(error) => send_json(
                        &out_tx,
                        json!({"type": "owner_action_result", "data": {
                            "tool": step.tool,
                            "summary": summary,
                            "ok": false,
                            "error": error,
                        }}),
                    ),
                }
            }

            "owner_ai_prompt" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                if !auth.role.is_owner() {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только владелец может говорить с ИИ", "code": "owner_only"}}),
                    );
                    continue;
                }
                let text = message["data"]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let code = room.read().code.clone();
                send_json(
                    &out_tx,
                    json!({"type": "owner_ai_thinking", "data": {"prompt": text}}),
                );
                match crate::owner::ai::plan(&state, &code, &text).await {
                    Ok(plan) => {
                        if plan.steps.is_empty() {
                            send_json(
                                &out_tx,
                                json!({"type": "owner_ai_answer", "data": {"reply": plan.reply}}),
                            );
                            continue;
                        }
                        plan_seq += 1;
                        let payload = plan.to_json(plan_seq);
                        pending_plan = Some((plan_seq, plan));
                        send_json(&out_tx, json!({"type": "owner_ai_plan", "data": payload}));
                    }
                    Err(error) => send_json(
                        &out_tx,
                        json!({"type": "owner_ai_error", "data": {"message": error}}),
                    ),
                }
            }

            "owner_ai_confirm" => {
                if !auth.role.is_owner() {
                    continue;
                }
                let Some(room) = room_arc.clone() else {
                    continue;
                };
                let Some((plan_id, plan)) = pending_plan.take() else {
                    send_json(
                        &out_tx,
                        json!({"type": "owner_ai_error", "data": {"message": "Нет плана для подтверждения"}}),
                    );
                    continue;
                };
                if let Some(wanted) = message["data"]["id"].as_u64() {
                    if wanted != plan_id {
                        send_json(
                            &out_tx,
                            json!({"type": "owner_ai_error", "data": {"message": "Этот план уже неактуален"}}),
                        );
                        continue;
                    }
                }
                let code = room.read().code.clone();
                let mut results = Vec::with_capacity(plan.steps.len());
                for step in &plan.steps {
                    let summary = step.summary();
                    let outcome = crate::owner::execute(&state, &code, step).await;
                    let audit_result = match &outcome {
                        Ok(value) => format!("ok {value}"),
                        Err(error) => format!("error {error}"),
                    };
                    let _ = crate::services::audit::log(
                        state.db.pool(),
                        auth.user_id,
                        &auth.username,
                        "owner_ai_step",
                        &format!("{code}/{}", step.tool),
                        &audit_result,
                    )
                    .await;
                    results.push(match outcome {
                        Ok(value) => json!({
                            "tool": step.tool, "summary": summary, "ok": true, "result": value,
                        }),
                        Err(error) => json!({
                            "tool": step.tool, "summary": summary, "ok": false, "error": error,
                        }),
                    });
                }
                send_json(
                    &out_tx,
                    json!({"type": "owner_ai_result", "data": {
                        "id": plan_id,
                        "reply": plan.reply,
                        "results": results,
                    }}),
                );
            }

            "owner_ai_cancel" => {
                if !auth.role.is_owner() {
                    continue;
                }
                pending_plan = None;
                send_json(&out_tx, json!({"type": "owner_ai_cancelled", "data": {}}));
            }

            "join_room" => {
                let code = message["data"]["code"]
                    .as_str()
                    .unwrap_or_default()
                    .to_uppercase();

                let Some(room) = state.rooms.get_arc(&code) else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Комната не найдена", "code": "room_not_found"}}),
                    );
                    continue;
                };

                if room.read().closed {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Комната закрыта администратором", "code": "room_closed"}}),
                    );
                    continue;
                }

                let joined = {
                    let mut room = room.write();
                    // A reload opens a new socket for the same account: carry the game
                    // state over instead of leaving a ghost player behind.
                    let carried = room
                        .players
                        .values()
                        .find(|player| player.user_id == Some(auth.user_id))
                        .map(Player::reconnect_state);
                    room.players
                        .retain(|_, player| player.user_id != Some(auth.user_id));
                    let connected = room
                        .players
                        .values()
                        .filter(|player| !player.is_disconnected())
                        .count();
                    // `max_players` used to be advertised and never enforced. A
                    // full lobby now turns people away, but a game in progress
                    // still lets them watch instead of bouncing them.
                    // The owner is never turned away: the point of the console is
                    // to be able to step into a full room mid-game.
                    let spectator = connected >= room.settings.max_players && !auth.role.is_owner();
                    if spectator && room.state == RoomState::Waiting {
                        None
                    } else {
                        let mut player = Player::new(
                            sid.clone(),
                            auth.username.clone(),
                            Some(auth.user_id),
                            Some(auth.username.clone()),
                        );
                        let is_reconnect = carried.is_some();
                        if let Some(state) = carried {
                            player.apply_reconnect(state);
                        }
                        player.is_spectator |= spectator;
                        player.is_cheat = auth.role.can_cheat();
                        player.is_owner = auth.role.is_owner();
                        player.outbox = Some(out_tx.clone());
                        player.client = auth.client.clone();
                        room.players.insert(sid.clone(), player);
                        room.touch();

                        // Notify other players about reconnection
                        if is_reconnect {
                            let _ = room.tx.send(
                                json!({"type": "player_reconnected", "data": {"name": auth.username.clone()}}).to_string()
                            );
                        }

                        Some((
                            room.settings.topic.clone(),
                            room.settings.mode.as_str().to_string(),
                            room.host_user_id == auth.user_id,
                            spectator,
                            players_event(&room),
                            room.tx.subscribe(),
                        ))
                    }
                };
                let Some((topic, mode, is_host, spectator, players, subscription)) = joined else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Комната заполнена",
                            "code": "room_full"
                        }}),
                    );
                    continue;
                };

                room_arc = Some(room.clone());
                if let Some(handle) = forwarder.take() {
                    handle.abort();
                }
                forwarder = Some(spawn_forwarder(subscription, out_tx.clone()));

                send_json(
                    &out_tx,
                    json!({
                        "type": "room_joined",
                        "data": {
                            "code": code,
                            // The client needs its own sid: cheater targets and
                            // proposal ownership are both keyed by it.
                            "sid": sid.as_str(),
                            "is_host": is_host,
                            "is_spectator": spectator,
                            "topic": topic,
                            "mode": mode,
                            "mode_title": GameMode::parse(&mode)
                                .map(|parsed| parsed.title())
                                .unwrap_or("Классика"),
                        }
                    }),
                );
                let (replay, hand) = {
                    let room = room.read();
                    let replay = match room.state {
                        RoomState::Playing => question_event(&room),
                        RoomState::Finished => Some(game_over_event(&room)),
                        _ => None,
                    };
                    let hand = room
                        .players
                        .get(&sid)
                        .map(|player| player.power_ups.clone())
                        .unwrap_or_default();
                    (replay, hand)
                };
                if let Some(event) = replay {
                    let _ = out_tx.send(event);
                }
                // The shuffled view belongs to this player only, so it cannot
                // ride on the broadcast question and must be replayed here.
                let shuffled = room.read().players.get(&sid).and_then(|player| {
                    player.option_order.clone().map(|order| {
                        json!({
                            "type": "options_shuffled",
                            "data": {"index": room.read().current_q, "order": order}
                        })
                        .to_string()
                    })
                });
                if let Some(event) = shuffled {
                    let _ = out_tx.send(event);
                }
                send_json(
                    &out_tx,
                    json!({"type": "power_ups", "data": {"items": hand.iter().map(|kind| kind.as_str()).collect::<Vec<_>>()}}),
                );
                let history = room.read().chat.history();
                send_json(
                    &out_tx,
                    json!({"type": "chat_history", "data": {"messages": history}}),
                );
                if let Some(state) = cheat_state_event(&room.read(), &sid) {
                    let _ = out_tx.send(state);
                }
                // Owners get their console state back after a reload, and the
                // ghost roster nobody else is allowed to receive.
                if auth.role.is_owner() {
                    let (toggles, ghosts) = {
                        let room = room.read();
                        let toggles = room
                            .players
                            .get(&sid)
                            .map(|player| {
                                json!({
                                    "ghost": player.ghost,
                                    "infinite_cheats": player.cheat_infinite,
                                    "cheat": player.is_cheat,
                                })
                            })
                            .unwrap_or_else(|| json!({}));
                        (toggles, ghosts_list(&room))
                    };
                    send_json(&out_tx, json!({"type": "owner_state", "data": toggles}));
                    if !ghosts.is_empty() {
                        send_json(
                            &out_tx,
                            json!({"type": "ghosts_updated", "data": {"players": ghosts}}),
                        );
                    }
                }
                // A reload keeps the curses and the timed effects: the client
                // needs them to explain why a correct answer scored nothing,
                // why the buttons are dead, or why its shield is still up, and
                // `players_updated` only carries the public ones.
                if let Some(event) = status_event(&room.read(), &sid) {
                    let _ = out_tx.send(event);
                }
                let proposals = {
                    let room = room.read();
                    proposals_event(&room)
                };
                send_json(
                    &out_tx,
                    json!({"type": "proposals_list", "data": proposals}),
                );
                let _ = room.read().tx.send(players);
            }

            "start_game" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };

                let (is_host, topic, count, difficulty, num_options) = {
                    let room = room.read();
                    (
                        room.host_user_id == auth.user_id,
                        room.settings.topic.clone(),
                        room.settings.question_count,
                        room.settings.difficulty.clone(),
                        room.settings.num_options,
                    )
                };

                if !is_host {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только хост может начать игру"}}),
                    );
                    continue;
                }
                if !room.write().begin() {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Игра уже началась"}}),
                    );
                    continue;
                }

                let requested_provider = room.read().settings.ai_provider.clone();
                let prepared = {
                    let tx = room.read().tx.clone();
                    crate::services::round::prepare(
                        state.db.pool(),
                        &state.ai_router,
                        RoundRequest {
                            topic: &topic,
                            difficulty: &difficulty,
                            num_options,
                            count,
                            provider: requested_provider.as_deref(),
                            progress: Some(&tx),
                        },
                    )
                    .await
                };
                metrics.record_ai_generation(
                    &prepared.provider,
                    prepared.status,
                    prepared.elapsed_secs,
                );
                let questions = prepared.questions;
                let source = prepared.source;

                let (first_question, players, token, hands) = {
                    let mut room = room.write();
                    room.set_questions(questions, &source);
                    metrics.record_game_start(room.settings.mode.as_str());
                    room.assign_teams();
                    let mode = room.settings.mode;
                    let mut hands = Vec::new();
                    for player in room.players.values_mut() {
                        player.power_ups = PowerUp::STARTING_HAND.to_vec();
                        player.double_points = false;
                        player.is_spectator = false;
                        player.lives = mode.lives().unwrap_or(1);
                        player.infinite_lives = mode.lives().is_none();
                        player.cheat.reset();
                        // A rematch starts clean: no curses, shields or shuffled
                        // views may leak across games.
                        player.effects.clear();
                        player.option_order = None;
                        player.bonus_this_question = 0;
                        player.last_answer = None;
                        if let Some(outbox) = player.outbox.as_ref() {
                            hands.push((outbox.clone(), power_ups_event(&player.power_ups)));
                        }
                    }
                    // The refilled budgets are read after the loop: the cheat
                    // snapshot needs the room immutably, the reset needs it mutably.
                    for sid in room.players.keys().cloned().collect::<Vec<_>>() {
                        let outbox = room.players.get(&sid).and_then(|p| p.outbox.clone());
                        if let (Some(outbox), Some(state)) =
                            (outbox, cheat_state_event(&room, &sid))
                        {
                            hands.push((outbox, state));
                        }
                    }
                    (
                        question_event(&room),
                        players_event(&room),
                        room.question_token,
                        hands,
                    )
                };

                let tx = room.read().tx.clone();
                for (outbox, event) in hands {
                    let _ = outbox.send(event);
                }
                if let Some(event) = first_question {
                    let _ = tx.send(event);
                }
                let _ = tx.send(players);
                spawn_timer(room, token, pool.clone());
            }

            "use_power_up" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                let Some(kind) = message["data"]["power_up"]
                    .as_str()
                    .and_then(PowerUp::parse)
                else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Неизвестное усиление"}}),
                    );
                    continue;
                };

                let mut room = room.write();
                if room.state != RoomState::Playing {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Усиления работают только в игре"}}),
                    );
                    continue;
                }

                // Needs the question, not the hand: compute before borrowing the player.
                let mut hidden: Vec<usize> = Vec::new();
                if kind == PowerUp::RemoveTwoOptions {
                    if let Some(question) = room.questions.get(room.current_q) {
                        hidden = power_up::wrong_options(question);
                    }
                }

                let (name, hand) = {
                    let Some(player) = room.players.get_mut(&sid) else {
                        continue;
                    };
                    if !player.spend(kind) {
                        send_json(
                            &out_tx,
                            json!({"type": "error", "data": {"message": "Этого усиления нет в запасе"}}),
                        );
                        continue;
                    }
                    if kind == PowerUp::DoublePoints {
                        player.double_points = true;
                    }
                    (
                        player.display_name.clone(),
                        power_ups_event(&player.power_ups),
                    )
                };

                if kind == PowerUp::FreezeTime {
                    if let Some(deadline) = room.deadline {
                        room.deadline = Some(deadline + Duration::from_secs(FREEZE_SECS));
                    }
                }
                room.touch();

                let seconds = if kind == PowerUp::FreezeTime {
                    FREEZE_SECS
                } else {
                    0
                };
                let _ = room.tx.send(
                    json!({
                        "type": "power_up_used",
                        "data": { "player": name, "power_up": kind.as_str(), "seconds": seconds }
                    })
                    .to_string(),
                );
                if let Some(outbox) = room.players.get(&sid).and_then(|p| p.outbox.clone()) {
                    let _ = outbox.send(hand);
                    if kind == PowerUp::RemoveTwoOptions {
                        let _ = outbox.send(
                            json!({"type": "options_hidden", "data": {"indexes": hidden}})
                                .to_string(),
                        );
                    }
                }
            }

            "chat_send" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };

                let raw = message["data"]["text"].as_str().unwrap_or_default();
                let Some((from, muted, locked)) = chat_sender(&room, &sid) else {
                    continue;
                };
                if chat_sender_is_ghost(&room, &sid) {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "В режиме призрака вас не видно — и писать в чат тоже",
                            "code": "ghost_silent"
                        }}),
                    );
                    continue;
                }
                if locked {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Чат комнаты заморожен администратором",
                            "code": "chat_locked"
                        }}),
                    );
                    continue;
                }
                if muted {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Читер запретил вам писать в чат", "code": "chat_muted"}}),
                    );
                    continue;
                }

                let result = {
                    let mut room = room.write();
                    room.chat.push(&sid, &from, raw)
                };
                match result {
                    Ok(message) => {
                        room.write().touch();
                        let event = json!({"type": "chat_message", "data": message});
                        let _ = room.read().tx.send(event.to_string());
                    }
                    Err(error) => send_chat_error(&out_tx, error),
                }
            }

            "emoji" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };

                let emoji = message["data"]["emoji"].as_str().unwrap_or_default();
                if chat_sender_is_ghost(&room, &sid) {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "В режиме призрака вас не видно — и эмодзи тоже",
                            "code": "ghost_silent"
                        }}),
                    );
                    continue;
                }

                let target = message["data"]["target"].as_str().map(str::to_owned);
                let Some((from, muted, locked)) = chat_sender(&room, &sid) else {
                    continue;
                };
                if muted {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Читер запретил вам писать в чат", "code": "chat_muted"}}),
                    );
                    continue;
                }
                if locked {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Чат комнаты заморожен администратором",
                            "code": "chat_locked"
                        }}),
                    );
                    continue;
                }

                let result = {
                    let mut room = room.write();
                    room.chat.push_emoji(&sid, &from, emoji)
                };
                match result {
                    Ok(message) => {
                        room.write().touch();
                        let event = json!({
                            "type": "emoji",
                            "data": { "from": from, "emoji": message.text, "target": target }
                        });
                        let _ = room.read().tx.send(event.to_string());
                    }
                    Err(error) => send_chat_error(&out_tx, error),
                }
            }

            "cheat_power" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                let Some(power) = message["data"]["power"]
                    .as_str()
                    .and_then(CheatPower::parse)
                else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Неизвестная способность"}}),
                    );
                    continue;
                };
                let target_raw = message["data"]["target"].as_str().map(str::to_owned);

                let mut public_events: Vec<String> = Vec::new();
                let mut private_events: Vec<String> = Vec::new();
                let mut victim_events: Vec<(String, String)> = Vec::new();
                // Announcements are `cheat_used`-style notices about the caster.
                // They are kept apart from state events so `phantom` can drop
                // exactly the notices and keep the real broadcasts.
                let mut announcements: Vec<String> = Vec::new();
                let mut players_changed = false;
                // Audit trail for powers that leave no public trace.
                let mut hidden_use: Option<&'static str> = None;
                // Set inside the write guard, read when delivering events.
                let phantom;

                {
                    let mut room = room.write();
                    if room.state != RoomState::Playing {
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            "Способности работают только в игре",
                            "cheat_not_playing",
                            json!({}),
                        );
                        continue;
                    }

                    let allowed = room
                        .players
                        .get(&sid)
                        .map(|player| {
                            player.is_cheat
                                && (player.cheat_infinite || player.cheat.remaining(power) > 0)
                        })
                        .unwrap_or(false);
                    if !allowed {
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            "Способность недоступна",
                            "cheat_unavailable",
                            json!({}),
                        );
                        continue;
                    }

                    // Validate the victim before spending: a mistyped name must
                    // not burn a use.
                    let target_sid = if power.needs_target() {
                        let resolved = target_raw
                            .as_deref()
                            .and_then(|needle| room.resolve_victim(needle, &sid));
                        match resolved {
                            Some(victim) => Some(victim),
                            None => {
                                cheat_reject(
                                    &out_tx,
                                    &room,
                                    &sid,
                                    "Такого игрока нет в игре",
                                    "cheat_no_target",
                                    json!({}),
                                );
                                continue;
                            }
                        }
                    } else {
                        None
                    };

                    // A guaranteed no-op is reported as such, before the cooldown
                    // gate: a second `mute` on a muted player changed nothing, so
                    // claiming "recharging" would be a lie about what happened.
                    if room.cheat_preflight(power, &sid, target_sid.as_deref()) {
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            cheat_no_effect_message(power),
                            "cheat_no_effect",
                            json!({}),
                        );
                        continue;
                    }

                    // Cooldowns are part of the power's contract: without this
                    // check a budget is the only limit and a power with a long
                    // effect could be re-applied the instant it was spent.
                    let cooldown_left = room
                        .players
                        .get(&sid)
                        .map(|player| player.cheat.cooldown_left(power, Instant::now()))
                        .unwrap_or(0);
                    if cooldown_left > 0 {
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            &format!("Способность перезаряжается: {cooldown_left} с"),
                            "cheat_cooldown",
                            json!({ "seconds": cooldown_left, "power": power.as_str() }),
                        );
                        continue;
                    }

                    // A power that needs a live question is rejected between
                    // questions instead of silently doing nothing.
                    if power.needs_question() && room.questions.get(room.current_q).is_none() {
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            "Сейчас нет активного вопроса",
                            "cheat_no_question",
                            json!({}),
                        );
                        continue;
                    }

                    let rewrite = if power == CheatPower::Rewrite {
                        match parse_rewrite(&message["data"]["payload"]) {
                            Some(input) => Some(input),
                            None => {
                                cheat_reject(
                                    &out_tx,
                                    &room,
                                    &sid,
                                    "Вопрос: 3-200 символов, 2-6 вариантов, верный отмечен",
                                    "cheat_bad_question",
                                    json!({}),
                                );
                                continue;
                            }
                        }
                    } else {
                        None
                    };

                    let name = room
                        .players
                        .get(&sid)
                        .map(|player| player.display_name.clone())
                        .unwrap_or_default();
                    if let Some(player) = room.players.get_mut(&sid) {
                        // The owner's palette is unlimited: nothing is spent.
                        if !player.cheat_infinite {
                            player.cheat.spend(power);
                        }
                    }

                    // Every arm reports whether it actually changed something.
                    // A no-op (nothing to steal, already cursed, clock already
                    // stopped) refunds the use: the budget pays for effects,
                    // not for clicks.
                    let now = Instant::now();
                    phantom = room
                        .players
                        .get(&sid)
                        .is_some_and(|player| player.effects.has_phantom(now));

                    let applied = match power {
                        CheatPower::Peek => {
                            let correct = room
                                .questions
                                .get(room.current_q)
                                .and_then(|question| question["correct_index"].as_u64())
                                .map(|value| value as usize);
                            match correct {
                                Some(index) => {
                                    private_events.push(
                                        json!({"type": "cheat_reveal", "data": {"correct_index": index}})
                                            .to_string(),
                                    );
                                    true
                                }
                                None => false,
                            }
                        }
                        CheatPower::Double => {
                            let armed = room
                                .players
                                .get(&sid)
                                .map(|player| player.double_points)
                                .unwrap_or(true);
                            if armed {
                                false
                            } else {
                                if let Some(player) = room.players.get_mut(&sid) {
                                    player.double_points = true;
                                }
                                private_events.push(
                                    json!({"type": "cheat_armed", "data": {"power": "double"}})
                                        .to_string(),
                                );
                                true
                            }
                        }
                        CheatPower::Freeze => match room.deadline {
                            Some(deadline) => {
                                room.deadline =
                                    Some(deadline + Duration::from_secs(CHEAT_FREEZE_SECS));
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "freeze", "seconds": CHEAT_FREEZE_SECS}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                            None => false,
                        },
                        CheatPower::Steal => {
                            let leader = room
                                .players
                                .iter()
                                .filter(|(other, player)| {
                                    **other != sid && !player.is_spectator && player.score > 0
                                })
                                .map(|(other, player)| (other.clone(), player.score))
                                .max_by_key(|(_, score)| *score);
                            match leader {
                                Some((leader_sid, leader_score)) => {
                                    let leader_name = room
                                        .players
                                        .get(&leader_sid)
                                        .map(|player| player.display_name.clone())
                                        .unwrap_or_default();
                                    if room.absorb_with_shield(&leader_sid, now) {
                                        blocked_shield(
                                            &mut victim_events,
                                            &leader_sid,
                                            &name,
                                            "steal",
                                        );
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {"player": name, "power": "steal", "blocked": leader_name}
                                            })
                                            .to_string(),
                                        );
                                        true
                                    } else {
                                        let amount = leader_score.clamp(0, STEAL_POINTS);
                                        if let Some(player) = room.players.get_mut(&leader_sid) {
                                            player.score -= amount;
                                        }
                                        if let Some(player) = room.players.get_mut(&sid) {
                                            player.score += amount;
                                        }
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {"player": name, "power": "steal", "points": amount}
                                            })
                                            .to_string(),
                                        );
                                        true
                                    }
                                }
                                None => false,
                            }
                        }
                        CheatPower::Hijack => {
                            let victim = target_sid.clone().unwrap_or_default();
                            if room.absorb_with_shield(&victim, now) {
                                blocked_shield(&mut victim_events, &victim, &name, "hijack");
                                true
                            } else {
                                match room.hijack(&sid, &victim) {
                                    Some((victim_name, points)) => {
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {
                                                    "player": name,
                                                    "power": "hijack",
                                                    "target": victim_name,
                                                    "points": points
                                                }
                                            })
                                            .to_string(),
                                        );
                                        victim_events.push((
                                            victim,
                                            json!({
                                                "type": "hijacked",
                                                "data": {"by": name, "points": points}
                                            })
                                            .to_string(),
                                        ));
                                        true
                                    }
                                    None => false,
                                }
                            }
                        }
                        CheatPower::Rewrite => match rewrite {
                            Some(input) => {
                                if room.rewrite_question(input.text, input.options, input.correct) {
                                    // New text means new options: every shuffled
                                    // view describes a question that is gone.
                                    room.clear_option_orders();
                                    announcements.push(
                                        json!({
                                            "type": "cheat_used",
                                            "data": {"player": name, "power": "rewrite"}
                                        })
                                        .to_string(),
                                    );
                                    if let Some(event) = question_event(&room) {
                                        public_events.push(event);
                                    }
                                    players_changed = true;
                                    true
                                } else {
                                    false
                                }
                            }
                            None => false,
                        },
                        CheatPower::Mute => {
                            let victim = target_sid.clone().unwrap_or_default();
                            if room.absorb_with_shield(&victim, now) {
                                blocked_shield(&mut victim_events, &victim, &name, "mute");
                                true
                            } else {
                                match room.mute(&victim) {
                                    Some(victim_name) => {
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {"player": name, "power": "mute", "target": victim_name}
                                            })
                                            .to_string(),
                                        );
                                        victim_events.push((
                                            victim,
                                            json!({"type": "muted", "data": {"by": name}})
                                                .to_string(),
                                        ));
                                        true
                                    }
                                    None => false,
                                }
                            }
                        }
                        CheatPower::Jinx => {
                            let victim = target_sid.clone().unwrap_or_default();
                            if room.absorb_with_shield(&victim, now) {
                                blocked_shield(&mut victim_events, &victim, &name, "jinx");
                                true
                            } else {
                                match room.jinx(&victim) {
                                    Some(victim_name) => {
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {"player": name, "power": "jinx", "target": victim_name}
                                            })
                                            .to_string(),
                                        );
                                        victim_events.push((
                                            victim,
                                            json!({"type": "jinxed", "data": {"by": name}})
                                                .to_string(),
                                        ));
                                        true
                                    }
                                    None => false,
                                }
                            }
                        }
                        CheatPower::Blind => {
                            let victim = target_sid.clone().unwrap_or_default();
                            if room.absorb_with_shield(&victim, now) {
                                blocked_shield(&mut victim_events, &victim, &name, "blind");
                                true
                            } else {
                                match room.blind(&victim) {
                                    Some(victim_name) => {
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {
                                                    "player": name,
                                                    "power": "blind",
                                                    "target": victim_name,
                                                    "seconds": BLIND_SECS
                                                }
                                            })
                                            .to_string(),
                                        );
                                        victim_events.push((
                                            victim,
                                            json!({
                                                "type": "blinded",
                                                "data": {"by": name, "seconds": BLIND_SECS}
                                            })
                                            .to_string(),
                                        ));
                                        true
                                    }
                                    None => false,
                                }
                            }
                        }
                        CheatPower::Leech => {
                            let (victims, taken, shielded) = room.leech_around_shields(&sid, now);
                            for victim in &shielded {
                                blocked_shield(&mut victim_events, victim, &name, "leech");
                            }
                            if taken > 0 {
                                players_changed = true;
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {
                                            "player": name,
                                            "power": "leech",
                                            "victims": victims,
                                            "points": taken
                                        }
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                // Everyone was shielded: the use is refunded, the
                                // shields stay spent. That is the trade.
                                false
                            }
                        }
                        CheatPower::Swap => {
                            let leader = room
                                .players
                                .iter()
                                .filter(|(other, player)| **other != sid && !player.is_spectator)
                                .map(|(other, player)| (other.clone(), player.score))
                                .max_by_key(|(_, score)| *score)
                                .map(|(leader_sid, _)| leader_sid);
                            let absorbed = leader
                                .as_deref()
                                .is_some_and(|leader_sid| room.absorb_with_shield(leader_sid, now));
                            if let (true, Some(leader_sid)) = (absorbed, leader.as_deref()) {
                                blocked_shield(&mut victim_events, leader_sid, &name, "swap");
                                true
                            } else {
                                match room.swap_with_leader(&sid) {
                                    Some((leader_name, old_score, new_score)) => {
                                        players_changed = true;
                                        announcements.push(
                                            json!({
                                                "type": "cheat_used",
                                                "data": {
                                                    "player": name,
                                                    "power": "swap",
                                                    "target": leader_name,
                                                    "from": old_score,
                                                    "to": new_score
                                                }
                                            })
                                            .to_string(),
                                        );
                                        true
                                    }
                                    None => false,
                                }
                            }
                        }
                        CheatPower::Hint => {
                            let hidden = room
                                .questions
                                .get(room.current_q)
                                .map(power_up::wrong_options)
                                .unwrap_or_default();
                            if hidden.is_empty() {
                                false
                            } else {
                                private_events.push(
                                    json!({"type": "options_hidden", "data": {"indexes": hidden}})
                                        .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "hint"}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                        }
                        CheatPower::Chaos => {
                            let index = room.current_q;
                            let outcome = room.apply_chaos(&sid, now);
                            let shuffled = outcome.applied.len();
                            let shielded = outcome.shielded.len();
                            for (victim, order) in outcome.applied {
                                victim_events.push((
                                    victim,
                                    json!({
                                        "type": "options_shuffled",
                                        "data": {"index": index, "order": order}
                                    })
                                    .to_string(),
                                ));
                            }
                            for victim in &outcome.shielded {
                                blocked_shield(&mut victim_events, victim, &name, "chaos");
                            }
                            if shuffled == 0 && shielded == 0 {
                                false
                            } else {
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "chaos", "targets": shuffled}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                        }
                        CheatPower::Shield => {
                            if room.apply_shield(&sid, now) {
                                private_events.push(
                                    json!({
                                        "type": "effect_applied",
                                        "data": {"kind": "shield", "seconds": SHIELD_SECS}
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "shield", "seconds": SHIELD_SECS}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Rewind => match room.rewind_last_answer(&sid) {
                            RewindOutcome::Reversed { lives } => {
                                players_changed = true;
                                private_events.push(
                                    json!({
                                        "type": "rewound",
                                        "data": {"lives": lives, "answer_open": true}
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "rewind"}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                            // Nothing to undo, or the answer already scored:
                            // both refund, the second with its own message.
                            RewindOutcome::Nothing | RewindOutcome::AlreadyScored => false,
                        },
                        CheatPower::Magnet => {
                            if room.apply_magnet(&sid, now) {
                                private_events.push(
                                    json!({
                                        "type": "effect_applied",
                                        "data": {"kind": "magnet", "seconds": MAGNET_SECS}
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "magnet"}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Portal => match room.switch_team(&sid) {
                            Some(team) => {
                                players_changed = true;
                                let team_name =
                                    TEAM_NAMES.get(team as usize).copied().unwrap_or_default();
                                public_events.push(
                                    json!({
                                        "type": "team_changed",
                                        "data": {"player": name, "team": team, "team_name": team_name}
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "portal", "team": team_name}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                            None => false,
                        },
                        CheatPower::Overclock => {
                            if room.apply_overclock(&sid, now) {
                                private_events.push(
                                    json!({
                                        "type": "effect_applied",
                                        "data": {"kind": "overclock", "seconds": OVERCLOCK_SECS}
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "overclock"}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Phantom => {
                            // Announcing "phantom is on" would defeat it, so this
                            // is the one power that is never announced. The
                            // server still records it in the audit log.
                            if room.apply_phantom(&sid, now) {
                                private_events.push(
                                    json!({
                                        "type": "effect_applied",
                                        "data": {"kind": "phantom", "seconds": PHANTOM_SECS}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Curse => {
                            let victim = target_sid.clone().unwrap_or_default();
                            match room.apply_curse(&victim, now) {
                                TargetOutcome::Applied => {
                                    players_changed = true;
                                    announcements.push(
                                        json!({
                                            "type": "cheat_used",
                                            "data": {"player": name, "power": "curse", "target": target_name(&room, &victim)}
                                        })
                                        .to_string(),
                                    );
                                    victim_events.push((
                                        victim,
                                        json!({
                                            "type": "cursed",
                                            "data": {"by": name, "seconds": CURSE_SECS}
                                        })
                                        .to_string(),
                                    ));
                                    true
                                }
                                TargetOutcome::Shielded => {
                                    blocked_shield(&mut victim_events, &victim, &name, "curse");
                                    true
                                }
                                TargetOutcome::NoEffect => false,
                            }
                        }
                        CheatPower::Crown => {
                            if room.arm_crown(&sid) {
                                private_events.push(
                                    json!({"type": "cheat_armed", "data": {"power": "crown"}})
                                        .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "crown"}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Reroll => {
                            if room.reroll_options() {
                                if let Some(event) = question_event(&room) {
                                    public_events.push(event);
                                }
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "reroll"}
                                    })
                                    .to_string(),
                                );
                                true
                            } else {
                                false
                            }
                        }
                        CheatPower::Decoy => {
                            // Nothing happens to the game: the point is a fake
                            // announcement. With no audience (phantom is on)
                            // there is nothing to fake, so the use is refunded.
                            match room.decoy_subject(&sid) {
                                Some(subject) if !phantom => {
                                    let pick = (room.current_q + room.question_token as usize)
                                        % DECOY_POWERS.len();
                                    let fake = DECOY_POWERS[pick];
                                    // The announcement must be indistinguishable from a
                                    // real one: a `decoy` flag would tell every client
                                    // (and the DOM) that nothing happened. Only the
                                    // caster learns the truth, through `decoy_sent`.
                                    announcements.push(
                                        json!({
                                            "type": "cheat_used",
                                            "data": {"player": subject, "power": fake}
                                        })
                                        .to_string(),
                                    );
                                    private_events.push(
                                        json!({
                                            "type": "decoy_sent",
                                            "data": {"subject": subject, "power": fake}
                                        })
                                        .to_string(),
                                    );
                                    true
                                }
                                _ => false,
                            }
                        }
                        CheatPower::Nova => {
                            let outcome = room.grant_nova(&sid, now);
                            let blinded = outcome.blinded.len();
                            if outcome.points == 0 && blinded == 0 && outcome.shielded.is_empty() {
                                false
                            } else {
                                players_changed = true;
                                for victim in &outcome.blinded {
                                    victim_events.push((
                                        victim.clone(),
                                        json!({
                                            "type": "blinded",
                                            "data": {"by": name, "seconds": NOVA_BLIND_SECS}
                                        })
                                        .to_string(),
                                    ));
                                }
                                for victim in &outcome.shielded {
                                    blocked_shield(&mut victim_events, victim, &name, "nova");
                                }
                                private_events.push(
                                    json!({
                                        "type": "nova_fired",
                                        "data": {
                                            "points": outcome.points,
                                            "blinded": blinded,
                                            "shielded": outcome.shielded.len()
                                        }
                                    })
                                    .to_string(),
                                );
                                announcements.push(
                                    json!({
                                        "type": "cheat_used",
                                        "data": {"player": name, "power": "nova", "points": outcome.points}
                                    })
                                    .to_string(),
                                );
                                true
                            }
                        }
                    };

                    if applied {
                        if let Some(player) = room.players.get_mut(&sid) {
                            player.cheat.mark_used(power, now);
                        }
                        // `phantom` hides the announcement, never the record.
                        if power == CheatPower::Phantom || phantom {
                            hidden_use = Some(power.as_str());
                        }
                    }
                    if !applied {
                        if let Some(player) = room.players.get_mut(&sid) {
                            player.cheat.refund(power);
                        }
                        public_events.clear();
                        private_events.clear();
                        victim_events.clear();
                        announcements.clear();
                        players_changed = false;
                        cheat_reject(
                            &out_tx,
                            &room,
                            &sid,
                            cheat_no_effect_message(power),
                            "cheat_no_effect",
                            json!({}),
                        );
                    }

                    room.touch();
                }

                for event in public_events {
                    let _ = room.read().tx.send(event);
                }
                // `phantom` suppresses the notices for this caster only; the
                // state events above already went out.
                if !phantom {
                    for event in announcements {
                        let _ = room.read().tx.send(event);
                    }
                }
                for event in private_events {
                    let _ = out_tx.send(event);
                }
                if let Some(power) = hidden_use {
                    let pool = state.db.pool().clone();
                    let username = auth.username.clone();
                    tokio::spawn(async move {
                        let _ = crate::services::audit::log(
                            &pool,
                            auth.user_id,
                            &username,
                            "cheat_hidden",
                            power,
                            "power used without a public announcement",
                        )
                        .await;
                    });
                }
                for (victim_sid, event) in victim_events {
                    if let Some(outbox) = room
                        .read()
                        .players
                        .get(&victim_sid)
                        .and_then(|player| player.outbox.clone())
                    {
                        let _ = outbox.send(event);
                    }
                }
                if let Some(state) = cheat_state_event(&room.read(), &sid) {
                    let _ = out_tx.send(state);
                }
                // Effects change the player's own status line (a shield is not
                // public until it fires), so refresh it with the budget.
                if let Some(event) = status_event(&room.read(), &sid) {
                    let _ = out_tx.send(event);
                }
                if players_changed {
                    let event = players_event(&room.read());
                    let _ = room.read().tx.send(event);
                }
            }

            "submit_answer" => {
                let Some(room) = room_arc.clone() else {
                    continue;
                };
                let display_index = message["data"]["answer_index"].as_u64().unwrap_or(0) as usize;

                let (advance, token, players, notice, eliminated, blind_left, bonus_events) = {
                    let mut room = room.write();
                    if room.state != RoomState::Playing {
                        continue;
                    }
                    let now = Instant::now();
                    // The client sends the position it sees. `chaos` may have
                    // shuffled that view, so translate back to the canonical
                    // index before scoring; without a shuffle this is identity.
                    let Some(index) = room.canonical_answer(&sid, display_index) else {
                        continue;
                    };
                    let Some(correct) = room
                        .questions
                        .get(room.current_q)
                        .and_then(|question| question["correct_index"].as_u64())
                        .map(|value| value as usize)
                    else {
                        continue;
                    };
                    let mode = room.settings.mode;
                    let speed = room.speed_ratio();

                    let mut knocked_out = false;
                    let mut eliminated = false;
                    let mut blind_left: Option<u64> = None;
                    let mut awarded = 0;
                    if let Some(player) = room.players.get_mut(&sid) {
                        eliminated = player.is_spectator;
                        if !eliminated && player.is_blind() {
                            blind_left = player.blind_until.map(|until| {
                                until
                                    .saturating_duration_since(Instant::now())
                                    .as_secs()
                                    .max(1)
                            });
                        } else if !eliminated && !player.answered {
                            player.answered = true;
                            // Snapshot first: `rewind` restores what the answer
                            // is about to change, and never re-pays a scored one.
                            player.capture_answer_snapshot();
                            player.answer_index = Some(index);
                            player.answer_time = Some(now);
                            awarded = player.award_at(index == correct, mode, speed, now);
                            if let Some(snapshot) = player.last_answer.as_mut() {
                                snapshot.points = awarded;
                                snapshot.index = Some(index);
                            }
                            metrics.record_answer(index == correct);
                            if mode.lives().is_some() && player.lives == 0 {
                                player.is_spectator = true;
                                knocked_out = true;
                            }
                        }
                    }

                    // Bonus powers settle on a correct answer: `crown` judges
                    // the race against the leader, `magnet` pays the players
                    // watching someone else get it right.
                    let mut bonus_events: Vec<(String, String)> = Vec::new();
                    if awarded > 0 {
                        if let Some(bonus) = room.settle_crown(&sid, awarded) {
                            bonus_events.push((
                                sid.clone(),
                                json!({"type": "crown_paid", "data": {"points": bonus}})
                                    .to_string(),
                            ));
                        }
                        for (beneficiary, points) in room.pay_magnets(&sid, now) {
                            bonus_events.push((
                                beneficiary,
                                json!({
                                    "type": "magnet_paid",
                                    "data": {"from": auth.username.clone(), "points": points}
                                })
                                .to_string(),
                            ));
                        }
                    }

                    let advance = room.all_answered();
                    let token = room.question_token;
                    room.touch();
                    let notice = if knocked_out {
                        room.players.get(&sid).and_then(|p| p.outbox.clone())
                    } else {
                        None
                    };
                    (
                        advance,
                        token,
                        Some(players_event(&room)),
                        notice,
                        eliminated,
                        blind_left,
                        bonus_events,
                    )
                };

                if let Some(seconds) = blind_left {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": format!("Вас ослепили: ответ через {seconds} с"),
                            "code": "blinded"
                        }}),
                    );
                    continue;
                }

                if eliminated {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Вы выбыли из игры"}}),
                    );
                    continue;
                }
                if let Some(outbox) = notice {
                    let _ = outbox.send(
                        json!({"type": "eliminated", "data": {"message": "Жизни кончились"}})
                            .to_string(),
                    );
                }
                if let Some(event) = players {
                    let _ = room.read().tx.send(event);
                }
                for (beneficiary, event) in bonus_events {
                    if let Some(outbox) = room
                        .read()
                        .players
                        .get(&beneficiary)
                        .and_then(|player| player.outbox.clone())
                    {
                        let _ = outbox.send(event);
                    }
                }
                if advance {
                    reveal_and_advance(room, token, pool.clone()).await;
                }
            }

            "leave_room" => {
                // The player pressed "leave" instead of closing the tab. Dropping out
                // of the loop runs the same teardown as a disconnect, so the room
                // notices and the host can carry on.
                info!(sid = %sid, user_id = auth.user_id, "player left the room");
                break;
            }

            "close_room" => {
                let Some(room) = room_arc.clone() else {
                    continue;
                };
                let (allowed, code) = {
                    let room = room.read();
                    (room.host_user_id == auth.user_id, room.code.clone())
                };
                if !allowed {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только хост может закрыть комнату"}}),
                    );
                    continue;
                }
                {
                    let mut room = room.write();
                    room.closed = true;
                    // Everyone still attached gets the news through the normal
                    // broadcast; the registry stops listing the room at once.
                    let _ = room.tx.send(
                        json!({
                            "type": "room_closed",
                            "data": {"message": "Хост закрыл комнату"}
                        })
                        .to_string(),
                    );
                }
                state.rooms.remove(&code);
                info!(room = %code, user_id = auth.user_id, "host closed the room");
            }

            "play_again" => {
                let Some(room) = room_arc.clone() else {
                    continue;
                };
                let players = {
                    let mut room = room.write();
                    if room.host_user_id != auth.user_id {
                        continue;
                    }
                    room.reset_for_rematch();
                    for player in room.players.values() {
                        if let Some(outbox) = player.outbox.as_ref() {
                            let _ = outbox.send(power_ups_event(&player.power_ups));
                        }
                    }
                    Some(players_event(&room))
                };
                if let Some(event) = players {
                    let _ = room.read().tx.send(event);
                }
            }

            "propose" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };

                let proposal_type = match message["data"]["proposal_type"].as_str() {
                    Some("topic") => ProposalType::Topic,
                    Some("mode") => ProposalType::Mode,
                    Some("difficulty") => ProposalType::Difficulty,
                    Some("question_count") => ProposalType::QuestionCount,
                    Some("num_options") => ProposalType::NumOptions,
                    Some("timer_secs") => ProposalType::TimerSecs,
                    Some("ai_provider") => ProposalType::AiProvider,
                    _ => {
                        send_json(
                            &out_tx,
                            json!({"type": "error", "data": {
                                "message": "Неизвестный тип предложения",
                                "code": "proposal_bad_type"
                            }}),
                        );
                        continue;
                    }
                };
                let Some(value) = message["data"]["value"].as_str() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Укажите значение",
                            "code": "proposal_no_value"
                        }}),
                    );
                    continue;
                };
                // Validate here, not on accept: the host should see only
                // proposals that can actually be applied.
                if let Some(reason) = proposal_rejection(&state, proposal_type.clone(), value) {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": reason, "code": "proposal_invalid"}}),
                    );
                    continue;
                }

                let description = message["data"]["description"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(120)
                    .collect::<String>();

                let event = {
                    let mut room = room.write();
                    let proposer_name = room
                        .players
                        .get(&sid)
                        .map(|player| player.display_name.clone());
                    match (room.state, proposer_name) {
                        (RoomState::Waiting, Some(name)) => {
                            room.create_proposal(
                                sid.clone(),
                                name,
                                proposal_type,
                                value.to_string(),
                                description,
                            );
                            Some(proposals_event(&room))
                        }
                        _ => None,
                    }
                };
                match event {
                    Some(payload) => {
                        room.write().touch();
                        let _ = room
                            .read()
                            .tx
                            .send(json!({"type": "proposals_list", "data": payload}).to_string());
                    }
                    None => send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Предложения можно делать только в лобби",
                            "code": "proposal_not_in_lobby"
                        }}),
                    ),
                }
            }

            "vote_proposal" | "unvote_proposal" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                let Some(proposal_id) = message["data"]["proposal_id"].as_str() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Укажите ID предложения",
                            "code": "proposal_no_id"
                        }}),
                    );
                    continue;
                };
                let voting = message["type"] == "vote_proposal";

                let outcome = {
                    let mut room = room.write();
                    if room.state != RoomState::Waiting {
                        Err("Голосовать можно только в лобби")
                    } else {
                        match room.get_proposal_mut(proposal_id) {
                            Some(proposal) => {
                                let changed = if voting {
                                    proposal.vote(&sid)
                                } else {
                                    // The proposer's own vote stays: a proposal
                                    // without it would look like nobody wants it.
                                    proposal.proposer_sid != sid && proposal.unvote(&sid)
                                };
                                Ok(changed.then(|| proposals_event(&room)))
                            }
                            None => Err("Предложение не найдено"),
                        }
                    }
                };

                match outcome {
                    Ok(Some(payload)) => {
                        let _ = room
                            .read()
                            .tx
                            .send(json!({"type": "proposals_list", "data": payload}).to_string());
                    }
                    Ok(None) => {}
                    Err(message_text) => send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": message_text,
                            "code": "proposal_vote_failed"
                        }}),
                    ),
                }
            }

            "accept_proposal" => {
                let Some(room) = room_arc.clone() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Сначала войдите в комнату"}}),
                    );
                    continue;
                };
                let Some(proposal_id) = message["data"]["proposal_id"].as_str() else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {
                            "message": "Укажите ID предложения",
                            "code": "proposal_no_id"
                        }}),
                    );
                    continue;
                };

                let outcome = {
                    let mut room = room.write();
                    if room.host_user_id != auth.user_id {
                        Err(("Только хост может принимать предложения", "not_host"))
                    } else if room.state != RoomState::Waiting {
                        Err((
                            "Принимать предложения можно только в лобби",
                            "proposal_not_in_lobby",
                        ))
                    } else {
                        match room.get_proposal(proposal_id).cloned() {
                            Some(proposal) => {
                                let change = apply_proposal(&mut room, &proposal);
                                if let Some(stored) = room.get_proposal_mut(proposal_id) {
                                    stored.active = false;
                                }
                                Ok((change, proposals_event(&room)))
                            }
                            None => Err(("Предложение не найдено", "proposal_not_found")),
                        }
                    }
                };

                match outcome {
                    Ok((change, payload)) => {
                        let event = json!({
                            "type": "proposal_accepted",
                            "data": {
                                "proposal_id": proposal_id,
                                "change": change,
                            }
                        });
                        let _ = room.read().tx.send(event.to_string());
                        let _ = room
                            .read()
                            .tx
                            .send(json!({"type": "proposals_list", "data": payload}).to_string());
                    }
                    Err((message_text, code)) => send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": message_text, "code": code}}),
                    ),
                }
            }

            "get_proposals" => {
                let Some(room) = room_arc.clone() else {
                    continue;
                };
                let payload = {
                    let room = room.read();
                    proposals_event(&room)
                };
                send_json(&out_tx, json!({"type": "proposals_list", "data": payload}));
            }

            "admin_spectate_join" => {
                // Admin spectator joins a room to observe without participating.
                // Only admins can use this message type.
                if !auth.role.can_administer() {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Только администраторы могут наблюдать за комнатами"}}),
                    );
                    continue;
                }

                let code = message["data"]["code"]
                    .as_str()
                    .unwrap_or_default()
                    .to_uppercase();

                let Some(room) = state.rooms.get_arc(&code) else {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Комната не найдена", "code": "room_not_found"}}),
                    );
                    continue;
                };

                if room.read().closed {
                    send_json(
                        &out_tx,
                        json!({"type": "error", "data": {"message": "Комната закрыта", "code": "room_closed"}}),
                    );
                    continue;
                }

                // If admin is already spectating a different room, leave it first
                if let Some(old_room) = room_arc.as_ref() {
                    let mut old = old_room.write();
                    old.remove_admin_spectator(&sid);
                }
                // Abort any existing forwarder from previous spectate
                if let Some(handle) = forwarder.take() {
                    handle.abort();
                }

                let (subscription, state_snapshot) = {
                    let mut room = room.write();
                    room.add_admin_spectator(sid.clone());
                    room.touch();

                    // Build complete room state snapshot for the admin spectator
                    let players: Vec<Value> = room
                        .players
                        .values()
                        .map(|p| {
                            json!({
                                "name": p.display_name,
                                "score": p.score,
                                "team": p.team,
                                "answered": p.answered,
                                "eliminated": p.is_spectator,
                                "connected": !p.is_disconnected(),
                            })
                        })
                        .collect();

                    let question = if room.state == RoomState::Playing {
                        room.questions.get(room.current_q).cloned()
                    } else {
                        None
                    };

                    let snapshot = json!({
                        "type": "admin_spectate_state",
                        "data": {
                            "code": room.code,
                            "topic": room.settings.topic,
                            "mode": room.settings.mode.as_str(),
                            "state": format!("{:?}", room.state).to_lowercase(),
                            "host": room.host_name,
                            "players": players,
                            "current_q": room.current_q,
                            "total_q": room.settings.question_count,
                            "question": question,
                            "chat_locked": room.chat_locked,
                            "admin_spectator_count": room.admin_spectator_count(),
                        }
                    });

                    (room.tx.subscribe(), snapshot)
                };

                room_arc = Some(room.clone());

                // Subscribe to room broadcasts
                let mut rx = subscription;
                let out_tx_fwd = out_tx.clone();
                let admin_sid = sid.clone();
                let admin_room = room.clone();

                forwarder = Some(tokio::spawn(async move {
                    while let Ok(msg) = rx.recv().await {
                        // Forward all room events to admin spectator
                        // (except player-specific messages that don't apply)
                        if let Ok(parsed) = serde_json::from_str::<Value>(&msg) {
                            let msg_type = parsed["type"].as_str().unwrap_or_default();
                            // Skip messages that are only relevant to players
                            if !matches!(msg_type, "power_ups" | "cheat_result" | "cheat_no_effect")
                                && out_tx_fwd.send(msg).is_err()
                            {
                                break;
                            }
                        }
                    }
                    // Clean up when forwarder exits
                    admin_room.write().remove_admin_spectator(&admin_sid);
                }));

                send_json(&out_tx, state_snapshot);
                info!(room = %code, user_id = auth.user_id, "admin started spectating");
            }

            "admin_spectate_leave" => {
                // Admin spectator leaves the room they're observing.
                if let Some(room) = room_arc.as_ref() {
                    let mut room = room.write();
                    room.remove_admin_spectator(&sid);
                    info!(room = %room.code, user_id = auth.user_id, "admin stopped spectating");
                }
                room_arc = None;
                if let Some(handle) = forwarder.take() {
                    handle.abort();
                }
                send_json(&out_tx, json!({"type": "admin_spectate_left", "data": {}}));
            }

            other => debug!(
                user_id = auth.user_id,
                kind = other,
                "ignoring unknown ws message"
            ),
        }
    }

    if let Some(handle) = forwarder {
        handle.abort();
    }
    if let Some(room) = room_arc {
        let mut events = Vec::new();
        {
            let mut room = room.write();
            // Remove admin spectator if they were spectating
            room.remove_admin_spectator(&sid);

            if room.state == RoomState::Waiting {
                room.players.remove(&sid);
            } else if let Some(player) = room.players.get_mut(&sid) {
                player.disconnected_at = Some(Instant::now());
                // Notify other players about disconnection
                let player_name = player.display_name.clone();
                events.push(
                    json!({"type": "player_disconnected", "data": {"name": player_name}})
                        .to_string(),
                );
            }

            // The host's tab is gone, so nobody could start the next round or
            // accept a proposal. Hand the room to the longest-seated player
            // who is still connected; guests have no account to promote.
            let host_gone = room.host_user_id == auth.user_id
                && !room.players.values().any(|player| {
                    player.user_id == Some(auth.user_id) && !player.is_disconnected()
                });
            if host_gone {
                let successor = room
                    .players
                    .values()
                    .filter(|player| !player.is_disconnected() && player.user_id.is_some())
                    .min_by_key(|player| player.joined_at)
                    .map(|player| {
                        (
                            player.user_id.unwrap_or_default(),
                            player.display_name.clone(),
                        )
                    });
                if let Some((user_id, display_name)) = successor {
                    room.host_user_id = user_id;
                    room.host_name = display_name.clone();
                    events.push(
                        json!({"type": "host_changed", "data": {"host": display_name}}).to_string(),
                    );
                    info!(room = %room.code, user_id, "host handed over");
                }
            }

            room.touch();
            events.push(players_event(&room));
        }
        let tx = room.read().tx.clone();
        for event in events {
            let _ = tx.send(event);
        }
    }
    writer.abort();
    if let Some(task) = ping_task {
        task.abort();
    }
    metrics.ws_connections_active.dec();
    info!(user_id = auth.user_id, "WebSocket disconnected");
}

fn send_json(out: &mpsc::UnboundedSender<String>, value: Value) {
    let _ = out.send(value.to_string());
}

/// The caster's private budget snapshot: uses left, the ceilings behind them and
/// whatever is still recharging.
///
/// It rides on every cheat outcome, including refusals. A rejected use changes
/// nothing on the server, but the client's copy of the cooldowns keeps running
/// down locally, so without a resync the panel can stay disabled for a power the
/// server already allows — visible to the player as a dead button.
pub(crate) fn cheat_state_event(room: &Room, sid: &str) -> Option<String> {
    let player = room.players.get(sid)?;
    player.is_cheat.then(|| {
        json!({
            "type": "cheat_state",
            "data": {
                "powers": player.cheat.to_json(),
                "limits": player.cheat.limits_json(),
                "total": {
                    "remaining": player.cheat.remaining_total(),
                    "limit": player.cheat.total()
                },
                "cooldowns": player.cheat.cooldowns_json(Instant::now())
            }
        })
        .to_string()
    })
}

/// Refuse a cheat use and resync the panel in the same breath.
fn cheat_reject(
    out_tx: &mpsc::UnboundedSender<String>,
    room: &Room,
    sid: &str,
    message: &str,
    code: &str,
    extra: Value,
) {
    let mut data = json!({ "message": message, "code": code });
    if let (Some(data), Some(extra)) = (data.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            data.insert(key.clone(), value.clone());
        }
    }
    send_json(out_tx, json!({ "type": "error", "data": data }));
    if let Some(state) = cheat_state_event(room, sid) {
        let _ = out_tx.send(state);
    }
}

/// Why a cheat power changed nothing. The use is refunded either way; the
/// message explains what the player should have done differently.
/// Powers a `decoy` may pretend to be: only ones that would be plausible in the
/// middle of a question, and never one that would make the room act (a fake
/// "freeze" with no extra time is harmless; a fake "hijack" would not be).
const DECOY_POWERS: [&str; 4] = ["peek", "hint", "double", "magnet"];

/// Tell a player their shield just absorbed something.
fn blocked_shield(events: &mut Vec<(String, String)>, victim: &str, by: &str, power: &str) {
    events.push((
        victim.to_string(),
        json!({
            "type": "shield_blocked",
            "data": {"by": by, "power": power}
        })
        .to_string(),
    ));
}

/// Display name of a player, for announcements that mention a victim.
fn target_name(room: &Room, sid: &str) -> String {
    room.players
        .get(sid)
        .map(|player| player.display_name.clone())
        .unwrap_or_default()
}

/// The player's own conditions: curses in force, their effects and how long
/// they last. Only ever sent to that player's socket — a shield is a secret
/// until it fires.
pub(crate) fn status_event(room: &Room, sid: &str) -> Option<String> {
    let player = room.players.get(sid)?;
    let now = Instant::now();
    Some(
        json!({
            "type": "status",
            "data": {
                "muted": player.muted,
                "jinxed": player.jinxed,
                "hijacked": player.hijacked,
                "eliminated": player.is_spectator,
                "blind_seconds": player.blind_until.map(|until| {
                    until.saturating_duration_since(now).as_secs()
                }),
                "effects": player.effects.to_json(now),
            }
        })
        .to_string(),
    )
}

fn cheat_no_effect_message(power: CheatPower) -> &'static str {
    match power {
        CheatPower::Double => "Удвоение уже заряжено",
        CheatPower::Steal => "Брать нечего: у соперников нет очков",
        CheatPower::Swap => "Вы уже лидируете — меняться не с кем",
        CheatPower::Leech => "Ни у кого нет очков",
        CheatPower::Mute => "Игрок уже не может писать",
        CheatPower::Jinx => "Игрок уже проклят",
        CheatPower::Blind => "Игрок уже ослеплён",
        CheatPower::Hijack => "Взять этого игрока не удалось",
        CheatPower::Rewrite => "Вопрос не заменён",
        CheatPower::Freeze | CheatPower::Peek | CheatPower::Hint => "Сейчас это не сработает",
        CheatPower::Chaos => "Некого перемешивать: в комнате нет других игроков",
        CheatPower::Shield => "Щит уже активен",
        CheatPower::Rewind => "Нечего отменять: ответа нет или он уже принёс очки",
        CheatPower::Magnet => "Магнит уже включён",
        CheatPower::Portal => "Перейти некуда: это не командный режим",
        CheatPower::Overclock => "Разгон уже включён",
        CheatPower::Phantom => "Скрытность уже включена",
        CheatPower::Curse => "Игрок уже проклят",
        CheatPower::Crown => "Корона уже заряжена",
        CheatPower::Reroll => "Перемешать нельзя: кто-то уже ответил",
        CheatPower::Decoy => "Ложную цель выбрать не из кого",
        CheatPower::Nova => "Нова не сработала",
    }
}

fn send_chat_error(out: &mpsc::UnboundedSender<String>, error: ChatError) {
    send_json(
        out,
        json!({"type": "error", "data": {"message": error.message(), "code": error.code()}}),
    );
}

/// Name and mute flag of the socket's player; `None` when the socket has not
/// joined a room (or was removed from it).
/// A ghost is invisible, so it must not leave chat or emoji behind.
fn chat_sender_is_ghost(room: &Arc<RwLock<Room>>, sid: &str) -> bool {
    room.read()
        .players
        .get(sid)
        .map(|player| player.ghost)
        .unwrap_or(false)
}

fn chat_sender(room: &Arc<RwLock<Room>>, sid: &str) -> Option<(String, bool, bool)> {
    let room = room.read();
    room.players
        .get(sid)
        .map(|player| (player.display_name.clone(), player.muted, room.chat_locked))
}

/// A question a cheater typed in, already validated.
struct RewriteInput {
    text: String,
    options: Vec<String>,
    correct: usize,
}

/// Validate the `payload` of a `rewrite` cheat. Text goes through the chat
/// sanitiser, so the same length and control-character rules apply.
fn parse_rewrite(payload: &Value) -> Option<RewriteInput> {
    let text = payload["question"].as_str().and_then(chat::sanitize)?;
    if text.chars().count() < 3 || text.chars().count() > MAX_CHAT_CHARS {
        return None;
    }

    let raw_options = payload["options"].as_array()?;
    if !(2..=6).contains(&raw_options.len()) {
        return None;
    }
    let mut options = Vec::with_capacity(raw_options.len());
    for option in raw_options {
        let clean = option.as_str().and_then(chat::sanitize)?;
        if clean.chars().count() > 80 {
            return None;
        }
        options.push(clean);
    }

    let correct = payload["correct_index"].as_u64()? as usize;
    if correct >= options.len() {
        return None;
    }

    Some(RewriteInput {
        text,
        options,
        correct,
    })
}

fn spawn_forwarder(
    mut subscription: broadcast::Receiver<String>,
    out: mpsc::UnboundedSender<String>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match subscription.recv().await {
                Ok(text) => {
                    if out.send(text).is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    debug!(skipped, "websocket client lagged behind room broadcast");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

fn power_ups_event(hand: &[PowerUp]) -> String {
    json!({
        "type": "power_ups",
        "data": { "items": hand.iter().map(|kind| kind.as_str()).collect::<Vec<_>>() }
    })
    .to_string()
}

fn game_over_event(room: &Room) -> String {
    let scores: Vec<Value> = room
        .players
        .values()
        .map(|player| {
            json!({
                "name": player.display_name,
                "score": player.score,
                "lives": player.lives,
                "team": player.team,
                "eliminated": player.is_spectator,
            })
        })
        .collect();
    let mut data = json!({
        "scores": scores,
        "mode": room.settings.mode.as_str(),
        "persisted": room.settings.mode.persists(),
    });
    if let Some(teams) = team_standings(room) {
        data["teams"] = teams;
    }
    json!({"type": "game_over", "data": data}).to_string()
}

/// Team totals for team mode, ordered by score; `None` for other modes.
fn team_standings(room: &Room) -> Option<Value> {
    if !room.settings.mode.is_team() {
        return None;
    }
    let mut totals = [0_i64; TEAM_NAMES.len()];
    for player in room.players.values() {
        if let Some(team) = player.team {
            if let Some(total) = totals.get_mut(team as usize) {
                *total += player.score;
            }
        }
    }
    if room.settings.mode.is_coop() {
        return Some(Value::Array(vec![json!({
            "team": 0,
            "name": "Все вместе",
            "score": totals[0]
        })]));
    }
    let teams: Vec<Value> = TEAM_NAMES
        .iter()
        .enumerate()
        .map(|(index, name)| json!({"team": index, "name": name, "score": totals[index]}))
        .collect();
    Some(Value::Array(teams))
}

/// The proposal list as every client sees it: ids, votes and freshness.
fn proposals_event(room: &Room) -> Value {
    let proposals = room
        .proposals
        .iter()
        .map(ProposalInfo::from)
        .collect::<Vec<_>>();
    json!({ "proposals": proposals })
}

/// Reject a proposal at creation time when accepting it could not work, so
/// the lobby never shows a proposal the host can only refuse.
fn proposal_rejection(state: &AppState, kind: ProposalType, value: &str) -> Option<String> {
    let range = |min: u64, max: u64| -> Option<String> {
        match value.trim().parse::<u64>() {
            Ok(number) if (min..=max).contains(&number) => None,
            _ => Some(format!("Нужно число от {min} до {max}")),
        }
    };
    match kind {
        ProposalType::Topic => {
            let length = value.trim().chars().count();
            (!(1..=60).contains(&length)).then(|| "Тема: от 1 до 60 символов".to_string())
        }
        ProposalType::Mode => GameMode::parse(value).is_none().then(|| {
            format!(
                "Неизвестный режим «{value}». Доступны: {}",
                GameMode::ALL
                    .iter()
                    .map(|mode| mode.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }),
        ProposalType::Difficulty => (!matches!(value, "easy" | "medium" | "hard"))
            .then(|| "Сложность: easy, medium или hard".to_string()),
        ProposalType::QuestionCount => range(5, 30),
        ProposalType::NumOptions => range(2, 6),
        ProposalType::TimerSecs => range(10, 120),
        ProposalType::AiProvider => {
            let available = state.ai_router.available_providers();
            (!available.iter().any(|name| name == value)).then(|| {
                if available.is_empty() {
                    "ИИ-провайдеры не настроены: задайте ключ в окружении".to_string()
                } else {
                    format!("Провайдер «{value}» недоступен: {}", available.join(", "))
                }
            })
        }
    }
}

/// Apply an accepted proposal and describe the change for the broadcast.
fn apply_proposal(room: &mut Room, proposal: &Proposal) -> Value {
    let value = proposal.value.trim();
    match proposal.proposal_type {
        ProposalType::Topic => {
            room.settings.topic = value.to_string();
            json!({ "setting": "topic", "value": room.settings.topic })
        }
        ProposalType::Mode => {
            if let Some(mode) = GameMode::parse(value) {
                room.settings.mode = mode;
            }
            json!({ "setting": "mode", "value": room.settings.mode.as_str() })
        }
        ProposalType::Difficulty => {
            room.settings.difficulty = value.to_string();
            json!({ "setting": "difficulty", "value": room.settings.difficulty })
        }
        ProposalType::QuestionCount => {
            if let Ok(count) = value.parse::<usize>() {
                room.settings.question_count = count.clamp(5, 30);
            }
            json!({ "setting": "question_count", "value": room.settings.question_count })
        }
        ProposalType::NumOptions => {
            if let Ok(options) = value.parse::<usize>() {
                room.settings.num_options = options.clamp(2, 6);
            }
            json!({ "setting": "num_options", "value": room.settings.num_options })
        }
        ProposalType::TimerSecs => {
            if let Ok(secs) = value.parse::<u64>() {
                room.settings.timer_secs = secs.clamp(10, 120);
            }
            json!({ "setting": "timer_secs", "value": room.settings.timer_secs })
        }
        ProposalType::AiProvider => {
            room.settings.ai_provider = Some(value.to_string());
            json!({ "setting": "ai_provider", "value": room.settings.ai_provider })
        }
    }
}

/// One roster entry. Ghosts carry `ghost: true` so only the owner's own client
/// ever renders that marker.
fn player_entry(room: &Room, player: &Player) -> Value {
    json!({
        "id": player.sid,
        "name": player.display_name,
        "score": player.score,
        "lives": player.lives,
        "infinite_lives": player.infinite_lives,
        "team": player.team,
        "streak": player.streak,
        "eliminated": player.is_spectator,
        "disconnected": player.is_disconnected(),
        "is_host": player.user_id == Some(room.host_user_id),
        "muted": player.muted,
        "hijacked": player.hijacked,
        "is_ready": true,
        "owner": player.is_owner,
        "ghost": player.ghost,
    })
}

/// Roster every player may see: ghosts are dropped on the server, so a patched
/// client cannot learn about them either.
pub(crate) fn players_list(room: &Room) -> Vec<Value> {
    let mut players: Vec<Value> = room
        .players
        .values()
        .filter(|player| player.is_visible())
        .map(|player| player_entry(room, player))
        .collect();
    players.sort_by_key(|player| std::cmp::Reverse(player["score"].as_i64().unwrap_or(0)));
    players
}

/// Roster with ghosts included, for owner sockets only.
pub(crate) fn ghosts_list(room: &Room) -> Vec<Value> {
    room.players
        .values()
        .filter(|player| !player.is_visible())
        .map(|player| player_entry(room, player))
        .collect()
}

/// The roster everyone may see. Ghosts travel separately, so a `players_updated`
/// arriving after a `ghosts_updated` cannot erase them from the owner's screen.
///
/// Building this event also pushes the ghost channel to owner sockets, which is
/// why every call site must broadcast the returned string: the two always leave
/// together, and only owners ever receive the second one.
pub(crate) fn players_event(room: &Room) -> String {
    notify_ghost_owners(room);
    json!({"type": "players_updated", "data": {"players": players_list(room)}}).to_string()
}

fn notify_ghost_owners(room: &Room) {
    let ghosts = ghosts_list(room);
    if ghosts.is_empty() {
        return;
    }
    let event = json!({"type": "ghosts_updated", "data": {"players": ghosts}}).to_string();
    for player in room.players.values().filter(|player| player.is_owner) {
        if let Some(outbox) = player.outbox.as_ref() {
            let _ = outbox.send(event.clone());
        }
    }
}

pub(crate) fn broadcast_players(room: &Room) {
    let _ = room.tx.send(players_event(room));
}

pub(crate) fn question_event(room: &Room) -> Option<String> {
    let question = room.questions.get(room.current_q)?;
    let time_limit = room.settings.timer_secs;

    // Calculate remaining time based on server-side deadline (anti-cheat).
    let time_remaining = room
        .deadline
        .map(|deadline| {
            let now = std::time::Instant::now();
            if deadline > now {
                deadline.duration_since(now).as_secs()
            } else {
                0
            }
        })
        .unwrap_or(time_limit);

    Some(
        json!({
            "type": "question_emitted",
            "data": {
                "question": {
                    "question": question["question"],
                    "options": question["options"],
                    "time_limit": time_limit,
                    "time_remaining": time_remaining,
                },
                "time_limit": time_limit,
                "time_remaining": time_remaining,
                "index": room.current_q,
                "total": room.questions.len(),
                "source": room.question_source,
                "mode": room.settings.mode.as_str(),
            }
        })
        .to_string(),
    )
}

/// Per-player results plus the metadata row written to `games`.
type FinishedGame = (Vec<(i64, String, i64)>, history::GameInfo);

/// Reveal the current answer, then move to the next question or finish.
/// Idempotent per `token`: a stale timer (or a duplicate "all answered" call)
/// sees a mismatched token and returns without advancing.
async fn reveal_and_advance(room: Arc<RwLock<Room>>, token: u64, pool: Option<PgPool>) {
    let mut events: Vec<String> = Vec::new();
    let mut schedule_next: Option<u64> = None;
    let finished: Option<FinishedGame>;

    {
        let mut room = room.write();
        if room.question_token != token || room.state != RoomState::Playing {
            return;
        }

        if let Some(question) = room.questions.get(room.current_q) {
            let correct = question["correct_index"].as_u64().unwrap_or(0) as usize;
            let explanation = question["explanation"].as_str().unwrap_or("").to_string();
            events.push(
                json!({
                    "type": "question_result",
                    "data": { "correctIndex": correct, "explanation": explanation }
                })
                .to_string(),
            );
        }

        room.current_q += 1;
        room.question_token += 1;

        // In survival mode the last player standing ends the game early.
        let out_of_lives = room.settings.mode.lives().is_some()
            && room
                .players
                .values()
                .all(|player| player.is_spectator || player.is_disconnected());

        if room.current_q >= room.questions.len() || out_of_lives {
            room.state = RoomState::Finished;
            room.deadline = None;
            events.push(game_over_event(&room));
            events.push(players_event(&room));

            let mut results = room
                .players
                .values()
                .filter_map(|player| {
                    player
                        .user_id
                        .map(|id| (id, player.username.clone(), player.score))
                })
                .collect::<Vec<_>>();
            results.sort_by_key(|entry| std::cmp::Reverse(entry.2));
            let duration = room
                .started_at
                .map(|started| started.elapsed().as_secs() as i32)
                .unwrap_or(0);
            let info = history::GameInfo {
                room_code: room.code.clone(),
                topic: room.settings.topic.clone(),
                mode: room.settings.mode.as_str().to_string(),
                players: room.players.len() as i32,
                duration_secs: duration,
            };
            // Sandbox is a practice room: it must not move the leaderboard.
            finished = room.settings.mode.persists().then_some((results, info));
        } else {
            finished = None;
            // Hold the result screen briefly before the next question so
            // players can read the correct answer.
            room.reset_answers();
            room.deadline = None;
            schedule_next = Some(room.question_token);
        }
        room.touch();
    }

    let tx = room.read().tx.clone();
    for event in events {
        let _ = tx.send(event);
    }
    if let (Some(pool), Some((results, info))) = (pool.clone(), finished) {
        tokio::spawn(async move { persist_results(&pool, results, info).await });
    }
    if let Some(token) = schedule_next {
        let room = room.clone();
        let pool = pool.clone();
        tokio::spawn(async move {
            tokio::time::sleep(RESULT_PAUSE).await;
            let event = {
                let room = room.read();
                if room.question_token != token || room.state != RoomState::Playing {
                    return;
                }
                question_event(&room)
            };
            if let Some(event) = event {
                let _ = room.read().tx.send(event);
                let secs = { room.read().settings.timer_secs };
                room.write().deadline = Some(Instant::now() + Duration::from_secs(secs));
            }
            spawn_timer(room, token, pool);
        });
    }
}

/// Admin "next question": reveal the answer now and move on, exactly as if the
/// clock had run out. Idempotent through the same question token the timer uses,
/// so a skip landing at the deadline cannot double-advance.
pub(crate) async fn skip_question(state: &AppState, code: &str) -> Result<(), &'static str> {
    let Some(room) = state.rooms.get_arc(code) else {
        return Err("Комната не найдена");
    };
    let token = room.read().question_token;
    reveal_and_advance(room, token, Some(state.db.pool().clone())).await;
    Ok(())
}

/// Owner "end the game now": jump past the last question and let the normal
/// finish path reveal scores, persist them and broadcast `game_over`.
pub(crate) async fn finish_game(state: &AppState, code: &str) -> Result<(), &'static str> {
    let Some(room) = state.rooms.get_arc(code) else {
        return Err("Комната не найдена");
    };
    let token = {
        let mut room = room.write();
        if room.state != RoomState::Playing {
            return Err("Игра не идёт");
        }
        room.current_q = room.questions.len();
        room.question_token
    };
    reveal_and_advance(room, token, Some(state.db.pool().clone())).await;
    Ok(())
}

fn spawn_timer(room: Arc<RwLock<Room>>, token: u64, pool: Option<PgPool>) {
    tokio::spawn(async move {
        let secs = { room.read().settings.timer_secs };
        tokio::time::sleep(Duration::from_secs(secs)).await;
        reveal_and_advance(room, token, pool).await;
    });
}

/// Write finished-game stats to Postgres: per-user totals, leaderboard row, coins
/// and the game history rows that back the profile page.
async fn persist_results(pool: &PgPool, results: Vec<(i64, String, i64)>, info: history::GameInfo) {
    let best = results
        .iter()
        .map(|(_, _, score)| *score)
        .max()
        .unwrap_or(0);
    let mut outcomes = Vec::with_capacity(results.len());
    for (index, (user_id, username, score)) in results.into_iter().enumerate() {
        let won = best > 0 && score == best;
        if let Err(error) = accounts::update_stats(pool, user_id, score, won, score / 10).await {
            warn!(user_id, %error, "failed to update user stats");
            continue;
        }
        if let Err(error) = leaderboard::update_leaderboard(
            pool,
            user_id,
            &username,
            score,
            won,
            info.duration_secs,
        )
        .await
        {
            warn!(user_id, %error, "failed to update leaderboard");
        }
        if score > 0 {
            let _ = accounts::add_coins(pool, user_id, (score / 20) as i32).await;
        }
        outcomes.push(history::GameOutcome {
            user_id,
            username,
            score,
            place: index as i32 + 1,
        });
    }

    if let Err(error) = history::save_game(pool, &info, &outcomes).await {
        warn!(room = %info.room_code, %error, "failed to save game history");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::player::Player;
    use crate::domain::room::{Room, RoomSettings};
    use crate::domain::GameMode;

    fn room_with_players(mode: GameMode, sids: &[&str]) -> Room {
        let settings = RoomSettings {
            mode,
            ..RoomSettings::default()
        };
        let mut room = Room::new("TEST01".into(), 1, "host".into(), settings);
        for sid in sids {
            room.players.insert(
                (*sid).into(),
                Player::new((*sid).into(), (*sid).into(), None, None),
            );
        }
        room.set_questions(
            vec![json!({
                "question": "2+2?",
                "options": ["1", "2", "3", "4"],
                "correct_index": 3,
                "explanation": "четыре"
            })],
            "test",
        );
        room
    }

    /// A reload must not lift a shield: `status` has to carry it with the time
    /// left, and it must stay private to that socket.
    #[test]
    fn status_carries_effects_and_their_remaining_time() {
        let now = Instant::now();
        let mut room = room_with_players(GameMode::Classic, &["sid"]);
        assert!(room.apply_shield("sid", now));

        let event = status_event(&room, "sid").expect("status event");
        let parsed: Value = serde_json::from_str(&event).expect("json");
        assert_eq!(parsed["type"], "status");
        let active = parsed["data"]["effects"]["active"]
            .as_array()
            .expect("active list");
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["kind"], "shield");
        assert!(active[0]["seconds"].as_u64().is_some_and(|left| left > 0));
        assert!(status_event(&room, "nobody").is_none());
    }

    #[test]
    fn every_power_has_a_refusal_message() {
        // Exhaustive by construction: a new variant fails to compile until it
        // has a message, and no message may fall back to a placeholder.
        for power in CheatPower::ALL {
            let message = cheat_no_effect_message(power);
            assert!(
                message.len() > 5,
                "{} has no proper refusal",
                power.as_str()
            );
            assert!(
                !message.contains("не подключена"),
                "{} still reports itself as unimplemented: {message}",
                power.as_str()
            );
        }
    }

    /// A decoy must never announce the caster, and never a power that would make
    /// the room act on the fake.
    #[test]
    fn decoy_names_somebody_else_and_a_harmless_power() {
        let room = room_with_players(GameMode::Classic, &["caster", "victim"]);
        assert_eq!(room.decoy_subject("caster"), Some("victim".to_string()));
        for power in DECOY_POWERS {
            assert!(!["freeze", "rewrite", "reroll"].contains(&power), "{power}");
        }
    }
}
