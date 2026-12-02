//! Game-facing API: the power catalogue plus the staff/owner controls that act
//! on a live room (room control, question editing, state edits, powers, ghost
//! mode, world pause, rewrite, chronicle, rollback).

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
