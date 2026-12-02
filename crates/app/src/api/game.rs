//! Game-facing API: the power catalogue plus the staff/owner controls that act
//! on a live room (room control, question editing, state edits, powers, ghost
//! mode, world pause, rewrite, chronicle, rollback).

use forgebrain_game::bots::{Difficulty as BotsDifficulty, Temper as BotsTemper};
use forgebrain_game::{Event, Phase, Question};
use forgebrain_json::{obj, Value};
use forgebrain_powers::Power;

use super::{number, opt_text, require_auth, text, ApiError};
use crate::http::{Request, Response};
use crate::state::{App, Auth};

/// `GET /api/powers` — the catalogue, without hints about who may use it.
pub fn power_catalogue() -> Response {
    Response::json(&forgebrain_proto::power_catalogue())
}

/// Actions a staff member may perform on a room. This list is the whole
/// vocabulary: `room_control` refuses anything else, so a typo or a hostile
/// client cannot reach an unlisted branch.
const ROOM_ACTIONS: [&str; 12] = [
    "pause", "resume", "close", "restart", "kick", "host", "lock", "unlock", "start", "reveal",
    "next", "mode",
];

/// `POST /api/(admin|owner)/rooms/control`
pub fn room_control(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    owner: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let action = text(&body, "action")?;
    if !ROOM_ACTIONS.contains(&action.as_str()) {
        return Err(ApiError::bad_request("неизвестное действие"));
    }
    let reason = opt_text(&body, "reason").unwrap_or_default();
    // The room borrow must end before `audit_ok`/`deliver` touch the app, so
    // the mutation runs in its own scope and only its results escape.
    let mut events: Vec<Event> = Vec::new();
    let mut diff = obj! { "action" => action.clone() };
    {
        let Some(room) = app.rooms.get_mut(&code) else {
            return Err(ApiError::not_found("комната не найдена"));
        };
        match action.as_str() {
            "pause" => events.extend(room.session.pause()),
            "resume" => events.extend(room.session.resume()),
            "close" => {
                let mut closed = room.session.close();
                room.closed = true;
                closed.push(Event::StaffNotice {
                    message: "комната закрыта администратором".into(),
                });
                events.extend(closed);
            }
            "restart" => {
                let host = room.session.host_user_id;
                let settings = room.session.settings.clone();
                let seed = app.rng.u64();
                let fresh = forgebrain_game::Session::new(&code, host, settings, seed);
                room.session = fresh;
                room.closed = false;
                if let Ok(question) = number(&body, "question") {
                    diff.set("question", Value::from(question));
                }
                events.push(Event::StaffNotice {
                    message: "комната перезапущена".into(),
                });
            }
            "kick" => {
                let sid = opt_text(&body, "sid").unwrap_or_default();
                if room.session.kick(&sid) {
                    events.push(Event::Players);
                } else {
                    return Err(ApiError::not_found("игрок не найден"));
                }
            }
            "host" => {
                let sid = opt_text(&body, "sid").unwrap_or_default();
                if room.session.set_host(&sid) {
                    diff.set("sid", Value::from(sid));
                    events.push(Event::Players);
                } else {
                    return Err(ApiError::not_found("игрок не найден"));
                }
            }
            "lock" => room.locked = true,
            "unlock" => room.locked = false,
            "start" => {
                let want = room.session.settings.question_count;
                let bank = if room.question_bank.is_empty() {
                    crate::rooms::starter_bank(&room.session.settings.topic)
                } else {
                    room.question_bank.clone()
                };
                let bank = crate::rooms::take_questions(bank, want);
                room.reset_meters();
                match room.session.start(bank) {
                    Ok(started) => events.extend(started),
                    Err(error) => return Err(ApiError::conflict(error.code())),
                }
            }
            "reveal" => events.extend(room.session.reveal()),
            "next" => events.extend(room.session.reveal()),
            "mode" => {
                let mode = crate::rooms::mode_from(&text(&body, "mode")?);
                room.session.settings = forgebrain_game::SessionSettings::for_mode(mode);
                diff.set("mode", Value::from(mode.as_str()));
                events.push(Event::StaffNotice {
                    message: "режим изменён".into(),
                });
            }
            _ => unreachable!("action list and match are kept in sync"),
        }
    }
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    app.audit_ok(
        auth,
        if owner {
            "owner.room.control"
        } else {
            "admin.room.control"
        },
        "room",
        &code,
        {
            diff.set("reason", Value::from(reason));
            diff
        },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "room" => app.rooms.get(&code).map(|room| room.to_admin_value()).unwrap_or(Value::Null),
    }))
}

/// `POST /api/(admin|owner)/game/question`
pub fn edit_question(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    owner: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let text_value = opt_text(&body, "text");
    let options: Option<Vec<String>> = body.get("options").as_array().map(|list| {
        list.iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    });
    let correct = body
        .get("correct_index")
        .as_u64()
        .map(|value| value as usize);
    let mut before = Value::Null;
    let mut changed = Vec::new();
    let session_guard = {
        let room = app
            .rooms
            .get_mut(&code)
            .ok_or_else(|| ApiError::not_found("комната не найдена"))?;
        room
    };
    let room: &mut crate::rooms::Room = session_guard;
    if let (Some(text_value), Some(options)) = (&text_value, &options) {
        if options.len() < 2 || options.len() > 6 {
            return Err(ApiError::bad_request("вариантов должно быть 2–6"));
        }
        if correct.map(|index| index >= options.len()).unwrap_or(false) {
            return Err(ApiError::bad_request("неверный индекс ответа"));
        }
        let Some(question) =
            Question::new(text_value.clone(), options.clone(), correct.unwrap_or(0))
        else {
            return Err(ApiError::bad_request("некорректный вопрос"));
        };
        before = room
            .session
            .questions
            .get(room.session.current)
            .map(|question| Value::from(question.text.clone()))
            .unwrap_or(Value::Null);
        room.session.rewrite(question);
        changed.push("question");
    }
    if let Some(timer) = body.get("timer_secs").as_u64() {
        let clamped = timer.clamp(5, 300);
        room.session.settings.timer_secs = clamped;
        changed.push("timer_secs");
    }
    if let Some(score) = body.get("score").as_i64() {
        let sid = opt_text(&body, "sid").unwrap_or_default();
        if !room.session.set_score(&sid, score) {
            return Err(ApiError::not_found("игрок не найден"));
        }
        changed.push("score");
    }
    if let Some(remaining) = body.get("remaining").as_u64() {
        room.session.set_remaining(remaining.clamp(0, 600));
        changed.push("remaining");
    }
    if changed.is_empty() {
        return Err(ApiError::bad_request("нет полей для изменения"));
    }
    let remaining_now = room.session.remaining();
    let paused_now = room.session.phase == Phase::Paused;
    app.audit_ok(
        auth,
        if owner { "owner.game.edit" } else { "admin.game.edit" },
        "room",
        &code,
        obj! { "fields" => Value::Array(changed.into_iter().map(Value::from).collect()), "before" => before },
    );
    let events = vec![Event::Clock {
        remaining: remaining_now,
        paused: paused_now,
    }];
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `POST /api/(admin|owner)/game/state` — lives, streaks, mode, elimination.
pub fn edit_state(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    owner: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let Some(room) = app.rooms.get_mut(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let sid = opt_text(&body, "sid").unwrap_or_default();
    let mut changed = Vec::new();
    if let Some(lives) = body.get("lives").as_u64() {
        if let Some(player) = room.session.player_mut(&sid) {
            player.lives = lives.min(9) as u8;
            changed.push("lives");
        }
    }
    if let Some(streak) = body.get("streak").as_u64() {
        if let Some(player) = room.session.player_mut(&sid) {
            player.streak = streak.min(999) as u32;
            changed.push("streak");
        }
    }
    if let Some(eliminated) = body.get("eliminated").as_bool() {
        if let Some(player) = room.session.player_mut(&sid) {
            // Elimination is modelled as losing every life, which is the
            // same state the engine's own scoring path reaches.
            player.lives = if eliminated { 0 } else { 1 };
            changed.push("eliminated");
        }
    }
    if let Some(mode) = opt_text(&body, "mode") {
        let mode = crate::rooms::mode_from(&mode);
        room.session.settings.mode = mode;
        changed.push("mode");
    }
    if changed.is_empty() {
        return Err(ApiError::bad_request("нет полей для изменения"));
    }
    let events = vec![Event::Players];
    app.audit_ok(
        auth,
        if owner { "owner.game.state" } else { "admin.game.state" },
        "room",
        &code,
        obj! { "fields" => Value::Array(changed.into_iter().map(Value::from).collect()), "sid" => sid },
    );
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `POST /api/(admin|owner)/powers/apply` — staff may cast any power with no
/// budget or cooldown. The engine still validates the target and the phase.
pub fn apply_power(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    owner: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let power_id = text(&body, "power")?;
    let Some(power) = Power::parse(&power_id) else {
        return Err(ApiError::bad_request("неизвестная способность"));
    };
    let Some(room) = app.rooms.get_mut(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let target = opt_text(&body, "target");
    // Staff casting ignores the caster's meter entirely (unlimited budget is an
    // explicit requirement) but goes through the same engine entry point, so
    // the effect, the audience and the shield rules are identical.
    let now = room.session.now;
    let rewrite = opt_text(&body, "question").map(|text_value| forgebrain_powers::RewritePayload {
        text: text_value,
        options: body
            .get("options")
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        correct_index: body.get("correct_index").as_u64().unwrap_or(0) as usize,
    });
    let Some(host_sid) = room
        .session
        .players
        .iter()
        .find(|player| player.user_id == Some(room.session.host_user_id))
        .or_else(|| room.session.players.first())
        .map(|player| player.sid.clone())
    else {
        return Err(ApiError::conflict("в комнате нет игроков"));
    };
    let (events, snapshot, rejection) =
        match room
            .session
            .activate_power(&host_sid, power, target.as_deref(), rewrite, now)
        {
            Ok((events, snapshot)) => (events, snapshot, None),
            Err(rejection) => (Vec::new(), Value::Null, Some(rejection)),
        };
    if let Some(rejection) = rejection {
        app.audit_ok(
            auth,
            if owner {
                "owner.power.apply"
            } else {
                "admin.power.apply"
            },
            "room",
            &code,
            obj! { "power" => power.as_str(), "rejected" => rejection.code() },
        );
        return Err(ApiError::unprocessable(rejection.message()));
    }
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    app.audit_ok(
        auth,
        if owner {
            "owner.power.apply"
        } else {
            "admin.power.apply"
        },
        "room",
        &code,
        obj! { "power" => power.as_str(), "target" => target.unwrap_or_default() },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true, "meter" => snapshot }))
}

/// `POST /api/owner/ghost/{enter,leave}`
///
/// Ghost state is server-side and per account: the room records the invisible
/// observer, the socket layer keeps the connection, and no frame in the room
/// ever mentions the observer to a player. Staff is told (that is the audit
/// requirement); players are not.
pub fn ghost_toggle(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    enter: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = opt_text(&body, "room").unwrap_or_default().to_uppercase();
    let events;
    if !code.is_empty() {
        if let Some(room) = app.rooms.get_mut(&code) {
            events = if enter {
                room.session.ghost_enter(auth.user_id, &auth.username)
            } else {
                room.session.ghost_leave(auth.user_id, &auth.username)
            };
            crate::transport::deliver(app, &code, &events, Some(auth.user_id));
        }
    }
    app.audit_ok(
        auth,
        if enter {
            "owner.ghost.enter"
        } else {
            "owner.ghost.leave"
        },
        "room",
        &code,
        obj! { "account" => auth.user_id },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "ghost" => enter,
        "room" => code,
    }))
}

/// `POST /api/owner/world/{pause,resume}`
pub fn world_pause(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
    pause: bool,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request.json().unwrap_or(Value::Null);
    app.world_paused = pause;
    let mut affected = 0;
    let codes: Vec<String> = app.rooms.keys().cloned().collect();
    for code in codes {
        let events = {
            let Some(room) = app.rooms.get_mut(&code) else {
                continue;
            };
            if room.closed {
                continue;
            }
            let events = if pause {
                room.session.pause()
            } else {
                room.session.resume()
            };
            if !events.is_empty() {
                affected += 1;
            }
            events
        };
        crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    }
    let reason = opt_text(&body, "reason").unwrap_or_default();
    app.audit_ok(
        auth,
        if pause {
            "owner.world.pause"
        } else {
            "owner.world.resume"
        },
        "world",
        "all",
        obj! { "rooms" => affected, "reason" => reason },
    );
    let _ = app.store.save();
    Ok(Response::json(
        &obj! { "ok" => true, "rooms" => affected, "paused" => pause },
    ))
}

/// `POST /api/owner/rewrite` — replace the live question in a room.
pub fn rewrite(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let text_value = text(&body, "text")?;
    let options: Vec<String> = body
        .get("options")
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if options.len() < 2 {
        return Err(ApiError::bad_request("нужно минимум два варианта"));
    }
    let correct = number(&body, "correct_index")?.clamp(0, options.len() as i64 - 1) as usize;
    let Some(question) = Question::new(text_value, options, correct) else {
        return Err(ApiError::bad_request("некорректный вопрос"));
    };
    let Some(room) = app.rooms.get_mut(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let events = room.session.rewrite(question);
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    app.audit_ok(
        auth,
        "owner.rewrite",
        "room",
        &code,
        obj! { "correct_index" => correct },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `GET /api/owner/chronicle/:code` — the room's immutable history.
pub fn chronicle(app: &App, request: &Request) -> Result<Response, ApiError> {
    let code = request
        .params
        .get("code")
        .map(|code| code.to_uppercase())
        .unwrap_or_default();
    let Some(room) = app.rooms.get(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    Ok(Response::json(&obj! {
        "code" => room.code.clone(),
        "now" => room.session.now,
        "entries" => Value::Array(room.session.chronicle.iter().map(|entry| obj! {
            "at" => entry.at,
            "what" => entry.what.clone(),
            "actor" => entry.actor.map(Value::from).unwrap_or(Value::Null),
        }).collect()),
        "checkpoints" => Value::Array(room.session.checkpoints.iter().map(|checkpoint| obj! {
            "id" => checkpoint.id,
            "label" => checkpoint.label.clone(),
            "at" => checkpoint.at,
        }).collect()),
    }))
}

/// `POST /api/owner/rollback` — restore a checkpoint. Destructive by design, so
/// it is Owner-only and always audited with the number of restored seats.
pub fn rollback(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let checkpoint = number(&body, "checkpoint")?.unsigned_abs();
    let Some(room) = app.rooms.get_mut(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let restored = room
        .session
        .rollback(checkpoint)
        .map_err(|error| ApiError::unprocessable(error.code()))?;
    let events = vec![
        Event::Players,
        Event::StaffNotice {
            message: format!("мир откатан к контрольной точке #{checkpoint}"),
        },
    ];
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    app.audit_ok(
        auth,
        "owner.rollback",
        "room",
        &code,
        obj! { "checkpoint" => checkpoint, "players" => restored },
    );
    let _ = app.store.save();
    Ok(Response::json(
        &obj! { "ok" => true, "restored" => restored },
    ))
}

/// How many bots one `POST /api/rooms/bots` may add, and the ceiling for a
/// staff drop. The engine cap is the backstop; this keeps one request from
/// asking for a thousand.
const MAX_BOTS_PER_REQUEST: usize = 20;

/// `POST /api/rooms/bots` — fill your own room so you do not play alone.
///
/// Only the host may call this, and only in the lobby: a game already under way
/// would be changed under the players' feet. Staff use `/api/admin/bots`, which
/// has no such restriction.
pub fn room_bots(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let count = body
        .get("count")
        .as_i64()
        .map(|n| n.clamp(0, MAX_BOTS_PER_REQUEST as i64) as usize)
        .unwrap_or(1);
    let Some(room) = app.rooms.get(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    if room.session.host_user_id != auth.user_id {
        return Err(ApiError::forbidden(
            "только хозяин комнаты может звать ботов",
        ));
    }
    if room.session.phase != forgebrain_game::Phase::Lobby {
        return Err(ApiError::conflict(
            "ботов можно звать только в лобби — используйте панель",
        ));
    }
    let (added, bots, seated) = {
        let Some(room) = app.rooms.get_mut(&code) else {
            return Err(ApiError::not_found("комната не найдена"));
        };
        let added = room.session.send_bot(count);
        (added, room.session.bot_count(), room.session.seated_count())
    };
    let events = vec![forgebrain_game::Event::Players];
    crate::transport::deliver(app, &code, &events, None);
    app.audit_ok(
        auth,
        "room.bots.add",
        "room",
        &code,
        obj! { "added" => added, "seated" => seated },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "added" => added,
        "bots" => bots,
        "seated" => seated,
    }))
}

/// `POST /api/admin/bots` — drop bots into any room, in any phase.
///
/// This is the Cheater/Owner action: it reaches rooms the caller is not in. The
/// same engine cap applies, so it cannot be used to flood a room.
pub fn deploy_bots(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let count = body
        .get("count")
        .as_i64()
        .map(|n| n.clamp(0, MAX_BOTS_PER_REQUEST as i64) as usize)
        .unwrap_or(1);
    // `room` targets one room; omitting it drops bots into every live room, which
    // is the "chaos" reading of the power and is what staff asked for.
    let target = opt_text(&body, "room").map(|code| code.to_uppercase());
    let target_label = target.clone().unwrap_or_else(|| "*".to_string());
    let codes: Vec<String> = match target {
        Some(code) => {
            if !app.rooms.contains_key(&code) {
                return Err(ApiError::not_found("комната не найдена"));
            }
            vec![code]
        }
        None => app
            .rooms
            .iter()
            .filter(|(_, room)| !room.closed)
            .map(|(code, _)| code.clone())
            .collect(),
    };
    let mut total = 0;
    let mut per_room = Vec::new();
    for code in &codes {
        let added = {
            let Some(room) = app.rooms.get_mut(code) else {
                continue;
            };
            let added = room.session.send_bot(count);
            total += added;
            per_room.push(obj! {
                "room" => code.clone(),
                "added" => added,
                "bots" => room.session.bot_count(),
            });
            added
        };
        if added > 0 {
            let events = vec![forgebrain_game::Event::Players];
            crate::transport::deliver(app, code, &events, None);
        }
    }
    app.audit_ok(
        auth,
        "admin.bots.deploy",
        "room",
        &target_label,
        obj! { "requested" => count, "added" => total },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "added" => total,
        "rooms" => Value::Array(per_room),
    }))
}

/// Who may drive the bot panel of a room, and with what scope.
///
/// The decision is made here, on the server, from the stored session and the
/// room's own host field. Nothing the client sends is trusted: a `room` code is
/// only an address, never a permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BotRights {
    /// Owns the room: may do anything to its bots.
    Host,
    /// Admin or Owner: may act in any room.
    Staff,
}

/// Resolve the caller's rights over one room's bots.
fn bot_rights(auth: &Auth, room: &crate::rooms::Room) -> Result<BotRights, ApiError> {
    // Tier is read from the stored account, never from the request body.
    if auth.tier.at_least(forgebrain_permissions::Tier::Admin) {
        return Ok(BotRights::Staff);
    }
    if room.session.host_user_id == auth.user_id {
        return Ok(BotRights::Host);
    }
    Err(ApiError::forbidden(
        "управлять ботами может хозяин комнаты, администратор или владелец",
    ))
}

/// The room a bot action addresses, with the caller's rights already settled.
fn bot_room<'a>(
    app: &'a mut App,
    auth: &Auth,
    code: &str,
) -> Result<(BotRights, &'a mut crate::rooms::Room), ApiError> {
    let code = code.trim().to_uppercase();
    let Some(room) = app.rooms.get_mut(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let rights = bot_rights(auth, room)?;
    Ok((rights, room))
}

/// A room that has stopped taking new seats, whatever the caller's rights are.
fn refuse_finished(room: &crate::rooms::Room) -> Result<(), ApiError> {
    if room.closed || room.session.phase == Phase::Finished {
        return Err(ApiError::conflict("комната закрыта"));
    }
    if room.locked {
        return Err(ApiError::conflict("комната заблокирована"));
    }
    Ok(())
}

/// Turn request text into a difficulty, or a 400 that names the field.
fn parse_difficulty(raw: &str) -> Result<BotsDifficulty, ApiError> {
    BotsDifficulty::parse(raw)
        .ok_or_else(|| ApiError::bad_request("сложность: easy, medium, hard или expert"))
}

/// Turn request text into a temper, or a 400 that names the field.
fn parse_temper(raw: &str) -> Result<BotsTemper, ApiError> {
    BotsTemper::parse(raw)
        .ok_or_else(|| ApiError::bad_request("характер: calm, fast, analyst, risky или versatile"))
}

/// `GET /api/rooms/bots/list` — the panel state for one room.
///
/// Returns the bots with their profiles and the room's own limits, so the
/// client never has to guess what the server will accept.
pub fn bots_list(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = request
        .query_param("room")
        .map(|value| value.trim().to_uppercase())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("поле «room» обязательно"))?;
    let Some(room) = app.rooms.get(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    // Reading the roster is part of playing (everyone sees the seats); the
    // detailed numbers are not, so they are gated separately.
    let detailed = bot_rights(auth, room).is_ok();
    let bots: Vec<Value> = room
        .session
        .bot_profiles()
        .into_iter()
        .map(|profile| {
            if detailed {
                return profile;
            }
            // A rival sees the same row a human would: name, avatar, seat and
            // difficulty, but never the bot's numbers.
            obj! {
                "id" => profile.get("id").clone(),
                "sid" => profile.get("sid").clone(),
                "name" => profile.get("name").clone(),
                "avatar" => profile.get("avatar").clone(),
                "difficulty" => profile.get("difficulty").clone(),
                "difficulty_title" => profile.get("difficulty_title").clone(),
                "bot" => true,
            }
        })
        .collect();
    Ok(Response::json(&obj! {
        "ok" => true,
        "room" => code.clone(),
        "bots" => Value::Array(bots),
        "count" => room.session.bot_count(),
        "seated" => room.session.seated_count(),
        "max_players" => room.session.settings.max_players,
        "max_bots" => forgebrain_game::bots::MAX_BOTS_PER_ROOM,
        "can_manage" => detailed,
        "autofill" => room.autofill_bots,
        "lock" => room.locked,
        "closed" => room.closed,
        "phase" => room.session.phase.as_str(),
        "difficulties" => Value::Array(
            BotsDifficulty::ALL
                .iter()
                .map(|level| obj! {
                    "id" => level.as_str(),
                    "title" => level.title(),
                    "accuracy" => level.base_accuracy(),
                    "hesitation" => level.base_hesitation(),
                })
                .collect(),
        ),
        "tempers" => Value::Array(
            BotsTemper::ALL
                .iter()
                .map(|temper| obj! { "id" => temper.as_str(), "title" => temper.title() })
                .collect(),
        ),
        "avatars" => Value::Array(
            forgebrain_game::bots::AVATARS
                .iter()
                .map(|avatar| Value::from(*avatar))
                .collect(),
        ),
    }))
}

/// `POST /api/rooms/bots/update` — add, edit, remove, or toggle auto-fill.
///
/// One contract for the whole panel: `action` is the verb, everything else is
/// the arguments for that verb. Every branch re-checks the caller's rights and
/// the room's state; a refused action changes nothing. The room borrow is
/// dropped before anything is delivered, so events can never be queued against
/// a room that was edited halfway through.
pub fn bots_update(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let action = text(&body, "action")?;
    let mut audit = String::from("room.bots.");
    audit.push_str(&action);

    // Everything the branch needs, computed under one borrow.
    enum Outcome {
        Changed { added: Vec<String>, removed: usize },
        Unchanged,
    }
    let outcome = {
        let (rights, room) = bot_room(app, auth, &code)?;
        match action.as_str() {
            "add" => {
                refuse_finished(room)?;
                let count = body
                    .get("count")
                    .as_i64()
                    .map(|n| n.clamp(1, MAX_BOTS_PER_REQUEST as i64) as usize)
                    .unwrap_or(1);
                let difficulty = match body.get("difficulty").as_str() {
                    Some(raw) => Some(parse_difficulty(raw)?),
                    None => None,
                };
                let temper = match body.get("temper").as_str() {
                    Some(raw) => Some(parse_temper(raw)?),
                    None => None,
                };
                let avatar = body.get("avatar").as_str();
                let name = opt_text(&body, "name");
                if count > 1 && (name.is_some() || avatar.is_some()) {
                    return Err(ApiError::bad_request(
                        "имя и аватар задаются для одного бота",
                    ));
                }
                // Validate the whole request before touching the roster, so a
                // typo is a 400 that names the field, never a confusing
                // "no room left". The order matters: shape, then identity, then
                // capacity.
                if let Some(avatar) = avatar {
                    if !forgebrain_game::bots::AVATARS.contains(&avatar) {
                        return Err(ApiError::bad_request("аватар вне безопасного набора"));
                    }
                }
                if let Some(name) = &name {
                    let name = name.trim();
                    if name.is_empty() || name.chars().count() > 24 {
                        return Err(ApiError::bad_request("имя бота: 1–24 символа"));
                    }
                    let taken = room
                        .session
                        .players
                        .iter()
                        .any(|player| player.name.eq_ignore_ascii_case(name));
                    if taken {
                        return Err(ApiError::conflict("имя уже занято в этой комнате"));
                    }
                    if room.session.seated_count() >= room.session.settings.max_players {
                        return Err(ApiError::conflict("в комнате нет свободных мест для бота"));
                    }
                }
                let mut added = Vec::new();
                for _ in 0..count {
                    let level = difficulty
                        .unwrap_or_else(|| BotsDifficulty::ALL[room.session.bot_count() % 4]);
                    let mood = temper.unwrap_or(BotsTemper::Versatile);
                    // A name is taken from the palette unless one was asked for,
                    // and the palette skips names already at the table, so two
                    // bots in one room never share a label.
                    let wanted = match &name {
                        Some(name) => name.clone(),
                        None => room.session.free_bot_name(),
                    };
                    match room.session.add_bot_with(&wanted, level, mood, avatar) {
                        Some(sid) => added.push(sid),
                        None => {
                            if added.is_empty() {
                                // Say which ceiling was hit; both are 409.
                                let reason = if room.session.bot_count()
                                    >= forgebrain_game::bots::MAX_BOTS_PER_ROOM
                                {
                                    "достигнут предел ботов в комнате"
                                } else {
                                    "в комнате нет свободных мест для бота"
                                };
                                return Err(ApiError::conflict(reason));
                            }
                            // A partial add is honest about what it did.
                            break;
                        }
                    }
                }
                room.session.bump_bot_epoch();
                let _ = rights;
                Outcome::Changed { added, removed: 0 }
            }
            "remove" => {
                let sid = text(&body, "bot")?;
                if !room.session.remove_bot_by_sid(&sid) {
                    return Err(ApiError::not_found("бот не найден"));
                }
                room.session.bump_bot_epoch();
                Outcome::Changed {
                    added: Vec::new(),
                    removed: 1,
                }
            }
            "remove_all" => {
                let removed = room.session.clear_bots();
                room.session.bump_bot_epoch();
                Outcome::Changed {
                    added: Vec::new(),
                    removed,
                }
            }
            "configure" => {
                let sid = text(&body, "bot")?;
                let difficulty = match body.get("difficulty").as_str() {
                    Some(raw) => Some(parse_difficulty(raw)?),
                    None => None,
                };
                let temper = match body.get("temper").as_str() {
                    Some(raw) => Some(parse_temper(raw)?),
                    None => None,
                };
                let avatar = body.get("avatar").as_str();
                let name = opt_text(&body, "name");
                let ok =
                    room.session
                        .configure_bot(&sid, name.as_deref(), difficulty, temper, avatar);
                if !ok {
                    // Either not a bot, or the name is taken: a refusal the
                    // client can show, never a silent no-op.
                    return Err(ApiError::conflict(
                        "не удалось изменить бота: занятое имя или бот не найден",
                    ));
                }
                room.session.bump_bot_epoch();
                Outcome::Changed {
                    added: Vec::new(),
                    removed: 0,
                }
            }
            "autofill" => {
                refuse_finished(room)?;
                let on = body.get("on").as_bool().unwrap_or(true);
                room.autofill_bots = on;
                Outcome::Unchanged
            }
            // An unlisted verb is refused here, so a typo cannot reach a branch.
            _ => {
                return Err(ApiError::bad_request(
                    "действие: add, remove, remove_all, configure или autofill",
                ));
            }
        }
    };

    // The room borrow is gone: deliver, audit, answer.
    let (bots, seated, profiles, epoch) = {
        let Some(room) = app.rooms.get(&code) else {
            return Err(ApiError::not_found("комната не найдена"));
        };
        (
            room.session.bot_count(),
            room.session.seated_count(),
            room.session.bot_profiles(),
            room.session.bot_epoch(),
        )
    };
    let autofill = app.rooms.get(&code).is_some_and(|room| room.autofill_bots);
    if !matches!(outcome, Outcome::Unchanged) {
        let events = vec![Event::Players, Event::BotsChanged { epoch }];
        crate::transport::deliver(app, &code, &events, None);
    }
    let (added, removed) = match outcome {
        Outcome::Changed { added, removed } => (added, removed),
        Outcome::Unchanged => (Vec::new(), 0),
    };
    app.audit_ok(
        auth,
        &audit,
        "room",
        &code,
        obj! { "added" => added.len(), "removed" => removed, "bots" => bots },
    );
    Ok(Response::json(&obj! {
        "ok" => true,
        "added" => Value::Array(added.iter().map(|sid| Value::from(sid.as_str())).collect()),
        "removed" => removed,
        "bots" => bots,
        "seated" => seated,
        "autofill" => autofill,
        "profiles" => Value::Array(profiles),
    }))
}

/// `POST /api/rooms/bots/autofill` — top a lobby up to a target size with bots.
///
/// Kept separate from `update` because it is the one action a room may perform
/// on its own when a player trickles in; it still obeys `max_players` and the
/// engine's bot ceiling.
pub fn bots_autofill(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let code = text(&body, "room")?.to_uppercase();
    let target = body
        .get("target")
        .as_i64()
        .map(|n| n.clamp(1, 100) as usize)
        .unwrap_or(4);
    let (before, added, seated, bots, epoch) = {
        let (_rights, room) = bot_room(app, auth, &code)?;
        refuse_finished(room)?;
        if !room.autofill_bots {
            return Err(ApiError::conflict(
                "автодобавление ботов выключено для этой комнаты",
            ));
        }
        let before = room.session.seated_count();
        let added = room.session.add_lobby_bots(target);
        room.session.bump_bot_epoch();
        (
            before,
            added,
            room.session.seated_count(),
            room.session.bot_count(),
            room.session.bot_epoch(),
        )
    };
    let events = vec![Event::Players, Event::BotsChanged { epoch }];
    crate::transport::deliver(app, &code, &events, None);
    app.audit_ok(
        auth,
        "room.bots.autofill",
        "room",
        &code,
        obj! { "target" => target, "added" => added, "before" => before, "seated" => seated },
    );
    Ok(Response::json(&obj! {
        "ok" => true,
        "added" => added,
        "seated" => seated,
        "bots" => bots,
    }))
}
