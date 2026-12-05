//! UNO HTTP API: rooms, seating, turns and rematches.
//!
//! The endpoints are listed in [`forgebrain_proto::ENDPOINTS`], so the generic
//! dispatcher has already checked the caller's capability before a handler
//! runs. What remains here is room ownership and turn ownership: a client may
//! only act for its own account, and only when the engine says it is its turn.

use forgebrain_game::uno::{UnoError, UnoState};
use forgebrain_json::{obj, Value};

use crate::api::{require_auth, ApiError};
use crate::http::{Request, Response};
use crate::state::{App, Auth};
use crate::store::now_secs;
use crate::uno::UnoRoom;

/// Upper bound on simultaneously open UNO rooms.
const MAX_OPEN_UNO_ROOMS: usize = 200;

fn code_from(request: &Request) -> String {
    request
        .params
        .get("code")
        .map(|code| code.to_uppercase())
        .unwrap_or_default()
}

fn body_code(request: &Request) -> Result<String, ApiError> {
    let body = request.json().unwrap_or(Value::Null);
    body.get("code")
        .as_str()
        .map(|code| code.trim().to_uppercase())
        .filter(|code| !code.is_empty())
        .ok_or_else(|| ApiError::bad_request("поле «code» обязательно"))
}

fn map_uno_error(error: UnoError) -> ApiError {
    match error {
        UnoError::NotSeated
        | UnoError::NotYourTurn
        | UnoError::AlreadyStarted
        | UnoError::NotStarted
        | UnoError::Finished
        | UnoError::AlreadyJoined
        | UnoError::SelfCatch => ApiError::conflict(error.message()),
        UnoError::NotEnoughPlayers
        | UnoError::TooManyPlayers
        | UnoError::InvalidCard
        | UnoError::IllegalMove
        | UnoError::ColorRequired
        | UnoError::WildFourNotAllowed
        | UnoError::NothingToPass
        | UnoError::NotExposed => ApiError::bad_request(error.message()),
    }
}

/// `POST /api/uno/rooms` — create a table; the host is seated.
pub fn create(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    if app.uno_rooms.len() >= MAX_OPEN_UNO_ROOMS {
        return Err(ApiError::conflict(
            "слишком много открытых столов UNO, попробуйте позже",
        ));
    }
    if app
        .uno_rooms
        .values()
        .any(|room| !room.closed && room.state.index_of(auth.user_id).is_some())
    {
        return Err(ApiError::conflict("вы уже сидите за столом UNO"));
    }
    let body = request.json().unwrap_or(Value::Null);
    let max_players = body
        .get("max_players")
        .as_u64()
        .unwrap_or(4)
        .clamp(2, crate::uno::MAX_UNO_PLAYERS as u64) as usize;
    let code = loop {
        let candidate = super::candidate_code(&mut app.rng);
        if !app.uno_rooms.contains_key(&candidate) && !app.rooms.contains_key(&candidate) {
            break candidate;
        }
    };
    let now = now_secs();
    let seed = app.rng.u64();
    let room = UnoRoom::new(&code, auth.user_id, &auth.username, max_players, seed, now);
    app.uno_rooms.insert(code.clone(), room);
    app.audit_ok(
        auth,
        "uno.create",
        "uno_room",
        &code,
        obj! { "max_players" => max_players },
    );
    app.save_uno_rooms();
    Ok(Response::json(&obj! {
        "ok" => true,
        "code" => code.clone(),
        "path" => format!("/uno/{code}"),
    }))
}

/// `GET /api/uno/rooms` — open tables.
pub fn list(app: &App) -> Response {
    let rooms: Vec<Value> = app
        .uno_rooms
        .values()
        .filter(|room| !room.closed)
        .map(UnoRoom::summary)
        .collect();
    Response::json(&obj! { "rooms" => Value::Array(rooms) })
}

/// `GET /api/uno/rooms/:code` — the table as this viewer may see it.
pub fn state(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let code = code_from(request);
    let viewer = auth.map(|auth| auth.user_id).unwrap_or(0);
    let now = now_secs();
    let Some(room) = app.uno_rooms.get_mut(&code) else {
        return Err(ApiError::not_found("стол UNO не найден"));
    };
    if room.closed {
        return Err(ApiError::not_found("стол UNO закрыт"));
    }
    room.last_activity = now;
    if viewer != 0 {
        room.state.set_connected(viewer, true);
    }
    Ok(Response::json(&room.to_value(viewer)))
}

/// `POST /api/uno/rooms/join` — take a seat (or reconnect to one).
pub fn join(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = body_code(request)?;
    let now = now_secs();
    let value = {
        let Some(room) = app.uno_rooms.get_mut(&code) else {
            return Err(ApiError::not_found("стол UNO не найден"));
        };
        if room.closed {
            return Err(ApiError::not_found("стол UNO закрыт"));
        }
        let seated = room.state.index_of(auth.user_id).is_some();
        if !seated && room.state.phase != forgebrain_game::uno::UnoPhase::Lobby {
            return Err(ApiError::conflict("матч уже идёт"));
        }
        room.join(auth.user_id, &auth.username)
            .map_err(map_uno_error)?;
        room.last_activity = now;
        room.to_value(auth.user_id)
    };
    app.audit_ok(auth, "uno.join", "uno_room", &code, Value::Null);
    app.save_uno_rooms();
    Ok(Response::json(&value))
}

/// `POST /api/uno/rooms/leave` — vacate a seat; an empty table is removed.
pub fn leave(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = body_code(request)?;
    let Some(room) = app.uno_rooms.get_mut(&code) else {
        return Err(ApiError::not_found("стол UNO не найден"));
    };
    room.leave(auth.user_id);
    if room.is_empty() {
        app.uno_rooms.remove(&code);
    }
    app.audit_ok(auth, "uno.leave", "uno_room", &code, Value::Null);
    app.save_uno_rooms();
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `POST /api/uno/rooms/start` — the host deals the first hand.
pub fn start(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = body_code(request)?;
    let value = {
        let Some(room) = app.uno_rooms.get_mut(&code) else {
            return Err(ApiError::not_found("стол UNO не найден"));
        };
        if !room.is_host(auth.user_id) {
            return Err(ApiError::forbidden("начать матч может только хозяин стола"));
        }
        room.state.start().map_err(map_uno_error)?;
        room.recorded = false;
        room.last_activity = now_secs();
        room.to_value(auth.user_id)
    };
    app.audit_ok(auth, "uno.start", "uno_room", &code, Value::Null);
    app.save_uno_rooms();
    Ok(Response::json(&value))
}

/// `POST /api/uno/rooms/action` — play, draw, pass, declare or catch.
pub fn action(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request.json().unwrap_or(Value::Null);
    let code = body
        .get("code")
        .as_str()
        .map(|code| code.trim().to_uppercase())
        .filter(|code| !code.is_empty())
        .ok_or_else(|| ApiError::bad_request("поле «code» обязательно"))?;
    let parsed = UnoState::parse_action(body.get("action"))
        .ok_or_else(|| ApiError::bad_request("неизвестное действие UNO"))?;
    let mut finished = None;
    let value = {
        let Some(room) = app.uno_rooms.get_mut(&code) else {
            return Err(ApiError::not_found("стол UNO не найден"));
        };
        if room.closed {
            return Err(ApiError::not_found("стол UNO закрыт"));
        }
        if room.state.index_of(auth.user_id).is_none() {
            return Err(ApiError::forbidden("вы не за этим столом"));
        }
        match parsed {
            forgebrain_game::uno::UnoAction::Play {
                index,
                color,
                declare_uno,
            } => room.state.play(auth.user_id, index, color, declare_uno),
            forgebrain_game::uno::UnoAction::Draw => room.state.draw(auth.user_id),
            forgebrain_game::uno::UnoAction::Pass => room.state.pass(auth.user_id),
            forgebrain_game::uno::UnoAction::DeclareUno => room.state.declare_uno(auth.user_id),
            forgebrain_game::uno::UnoAction::Catch { target } => {
                room.state.catch_uno(auth.user_id, target)
            }
        }
        .map_err(map_uno_error)?;
        room.last_activity = now_secs();
        if room.state.phase == forgebrain_game::uno::UnoPhase::Finished && !room.recorded {
            room.recorded = true;
            finished = Some((
                room.state.winner,
                room.state
                    .players
                    .iter()
                    .map(|player| (player.user_id, player.name.clone()))
                    .collect::<Vec<_>>(),
                room.state.turn,
            ));
        }
        room.to_value(auth.user_id)
    };
    if let Some((winner, players, turns)) = finished {
        app.store.record_uno_match(&code, winner, &players, turns);
        app.audit_ok(
            auth,
            "uno.finish",
            "uno_room",
            &code,
            obj! { "winner" => winner.map(Value::from).unwrap_or(Value::Null) },
        );
    }
    app.save_uno_rooms();
    Ok(Response::json(&value))
}

/// `POST /api/uno/rooms/restart` — the host starts a rematch.
pub fn restart(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = body_code(request)?;
    let value = {
        let Some(room) = app.uno_rooms.get_mut(&code) else {
            return Err(ApiError::not_found("стол UNO не найден"));
        };
        if !room.is_host(auth.user_id) {
            return Err(ApiError::forbidden(
                "перезапустить матч может только хозяин стола",
            ));
        }
        if room.state.phase != forgebrain_game::uno::UnoPhase::Finished {
            return Err(ApiError::conflict("матч ещё не завершён"));
        }
        room.state.reset_for_rematch();
        if room.state.players.len() >= room.state.rules.min_players {
            room.state.start().map_err(map_uno_error)?;
        }
        room.recorded = false;
        room.last_activity = now_secs();
        room.to_value(auth.user_id)
    };
    app.audit_ok(auth, "uno.restart", "uno_room", &code, Value::Null);
    app.save_uno_rooms();
    Ok(Response::json(&value))
}

/// `POST /api/uno/rooms/close` — the host closes the table.
pub fn close(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let code = body_code(request)?;
    let Some(room) = app.uno_rooms.get(&code) else {
        return Err(ApiError::not_found("стол UNO не найден"));
    };
    if !room.is_host(auth.user_id) {
        return Err(ApiError::forbidden("закрыть стол может только хозяин"));
    }
    app.uno_rooms.remove(&code);
    app.audit_ok(auth, "uno.close", "uno_room", &code, Value::Null);
    app.save_uno_rooms();
    Ok(Response::json(&obj! { "ok" => true }))
}
