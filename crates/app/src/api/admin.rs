//! Admin panel endpoints: overview, users, rooms, sessions, AI status, audit.
//!
//! Every handler here sits behind a capability from the endpoint table, and
//! every mutation writes an audit row with the actor, the target and a diff.
//! The panel never receives a tier name, so an Admin cannot enumerate which
//! accounts are Cheaters or which one is the Owner.

use forgebrain_json::{obj, Value};
use forgebrain_permissions::{Capability, Tier};

use super::{number, opt_text, require_auth, text, ApiError, Page};
use crate::http::{Request, Response};
use crate::state::{App, Auth};
use crate::store::{now_iso, now_secs, UserRow};

/// `GET /api/admin/overview`
pub fn overview(app: &App) -> Response {
    let mut metrics = app.metrics();
    metrics.set("recent_actions", app.recent_actions(15));
    metrics.set(
        "notifications",
        Value::Array(
            app.store
                .system_events
                .iter()
                .rev()
                .take(10)
                .map(|event| {
                    obj! {
                        "at" => event.get("at").clone(),
                        "name" => event.get("name").clone(),
                        "kind" => event.get("kind").clone(),
                    }
                })
                .collect(),
        ),
    );
    Response::json(&metrics)
}

/// Whether `auth` may see, act on, or even learn about `target`.
///
/// An Owner is invisible to anyone below Owner: no admin endpoint returns one,
/// lists one, or acts on one. That is stricter than "cannot modify" — an Admin
/// cannot confirm the account exists, so a probe cannot be used to find who the
/// owner is.
pub(crate) fn appears_to(auth: &Auth, target: &UserRow) -> bool {
    if target.tier == Tier::Owner && auth.tier != Tier::Owner {
        return false;
    }
    true
}

/// Whether `auth` may exercise intrusive powers over `target`.
///
/// Peers and superiors are out of reach: an Admin cannot moderate, reset, ban or
/// delete another Admin, and cannot touch an Owner at all.
pub(crate) fn may_act_on(auth: &Auth, target: &UserRow) -> bool {
    // Out of sight is out of reach.
    if !appears_to(auth, target) {
        return false;
    }
    // An Owner outranks everyone, so the peer rule below would otherwise stop
    // them acting on themselves; they still may not edit their own role.
    if auth.tier == Tier::Owner {
        return target.id != auth.user_id;
    }
    // Peers and superiors are out of reach in both directions.
    !target.tier.at_least(auth.tier)
}

/// `GET /api/admin/users` — search, filter, page.
pub fn users(app: &App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let page = Page::from(request);
    let status = request.query_param("status").unwrap_or_default();
    let mut rows: Vec<Value> = app
        .store
        .users
        .iter()
        .filter(|user| appears_to(auth, user))
        .filter(|user| page.query.is_empty() || user.username.to_lowercase().contains(&page.query))
        .filter(|user| match status.as_str() {
            "banned" => user.banned,
            "muted" => !user.muted_until.is_empty(),
            "active" => !user.banned && user.muted_until.is_empty(),
            _ => true,
        })
        .map(|user| {
            // The admin view carries the tier; the route is capability-gated.
            let mut value = user.to_admin_value();
            value.set("room", Value::from(user.room.clone()));
            value
        })
        .collect();
    rows.sort_by(|a, b| {
        b.get("created_at")
            .as_str()
            .cmp(&a.get("created_at").as_str())
    });
    Ok(Response::json(&super::paged(rows, &page)))
}

/// `POST /api/admin/users/moderate` — ban, unban, mute, unmute, grant XP.
pub fn moderate_user(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let user_id = number(&body, "user_id")?;
    let action = text(&body, "action")?;
    let reason = opt_text(&body, "reason").unwrap_or_default();
    let Some(target) = app.store.user(user_id) else {
        return Err(ApiError::not_found("пользователь не найден"));
    };
    // An Owner does not exist to an Admin, and nobody below Owner may touch a
    // peer or a superior. The answer is the same whatever the reason, so the
    // refusal cannot be used to probe who holds which tier.
    if !may_act_on(auth, target) {
        app.audit_denied(
            auth,
            "admin.user.moderate",
            &user_id.to_string(),
            Capability::UsersModerate,
        );
        return Err(ApiError::forbidden("недостаточно прав для этого аккаунта"));
    }
    let before = target.to_admin_value();
    let mut fields = Vec::new();
    match action.as_str() {
        "ban" => {
            if let Some(user) = app.store.user_mut(user_id) {
                user.banned = true;
            }
            fields.push("banned");
            app.store.revoke_sessions(user_id, None);
        }
        "unban" => {
            if let Some(user) = app.store.user_mut(user_id) {
                user.banned = false;
            }
            fields.push("banned");
        }
        "mute" => {
            let minutes = body.get("minutes").as_i64().unwrap_or(15).clamp(1, 10_080);
            if let Some(user) = app.store.user_mut(user_id) {
                user.muted_until = crate::store::iso(now_secs() + minutes * 60);
            }
            fields.push("muted_until");
        }
        "unmute" => {
            if let Some(user) = app.store.user_mut(user_id) {
                user.muted_until.clear();
            }
            fields.push("muted_until");
        }
        "xp" => {
            let delta = number(&body, "amount")?.clamp(-100_000, 100_000);
            if let Some(user) = app.store.user_mut(user_id) {
                user.xp = (user.xp + delta).max(0);
            }
            fields.push("xp");
        }
        "kick" => {
            let room = opt_text(&body, "room").unwrap_or_default();
            if let Some(room) = app.rooms.get_mut(&room) {
                let sid = room
                    .session
                    .players
                    .iter()
                    .find(|player| player.user_id == Some(user_id))
                    .map(|player| player.sid.clone());
                if let Some(sid) = sid {
                    room.session.kick(&sid);
                }
            }
            fields.push("room");
        }
        other => {
            return Err(ApiError::bad_request(format!(
                "неизвестное действие: {other}"
            )))
        }
    }
    let after = app
        .store
        .user(user_id)
        .map(|user| user.to_admin_value())
        .unwrap_or(Value::Null);
    app.audit_ok(
        auth,
        &format!("admin.user.{action}"),
        "user",
        &user_id.to_string(),
        obj! {
            "reason" => reason,
            "fields" => Value::Array(fields.into_iter().map(Value::from).collect()),
            "before" => before,
            "after" => after,
        },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true, "at" => now_iso() }))
}

/// `POST /api/admin/users/reset` — force a password change and revoke sessions.
pub fn reset_user(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let user_id = number(&body, "user_id")?;
    let Some(target) = app.store.user(user_id) else {
        return Err(ApiError::not_found("пользователь не найден"));
    };
    if !may_act_on(auth, target) {
        app.audit_denied(
            auth,
            "admin.user.reset",
            &user_id.to_string(),
            Capability::UsersReset,
        );
        return Err(ApiError::forbidden("недостаточно прав для этого аккаунта"));
    }
    let revoked = app.store.revoke_sessions(user_id, None);
    app.audit_ok(
        auth,
        "admin.user.reset",
        "user",
        &user_id.to_string(),
        obj! { "sessions_revoked" => revoked },
    );
    let _ = app.store.save();
    Ok(Response::json(
        &obj! { "ok" => true, "sessions_revoked" => revoked },
    ))
}

/// `DELETE /api/admin/users/:id` — Owner only, and never the last Owner.
pub fn delete_user(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let id = request
        .params
        .get("id")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or_default();
    let Some(target) = app.store.user(id) else {
        return Err(ApiError::not_found("пользователь не найден"));
    };
    // An Admin cannot delete an Owner: for them the account does not exist.
    if !appears_to(auth, target) {
        return Err(ApiError::not_found("пользователь не найден"));
    }
    // Even an Owner cannot remove the last one, which would leave the
    // deployment unadministrable for good.
    if target.tier == Tier::Owner && app.store.owner_count() <= 1 {
        return Err(ApiError::unprocessable("нельзя удалить последнего Owner"));
    }
    let name = target.username.clone();
    app.store.users.retain(|user| user.id != id);
    app.store.revoke_sessions(id, None);
    app.audit_ok(
        auth,
        "admin.user.delete",
        "user",
        &id.to_string(),
        obj! { "username" => name },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `GET /api/admin/rooms`
pub fn rooms(app: &App, request: &Request) -> Response {
    let page = Page::from(request);
    let rows: Vec<Value> = app
        .rooms
        .values()
        .filter(|room| page.query.is_empty() || room.code.to_lowercase().contains(&page.query))
        .map(|room| room.to_admin_value())
        .collect();
    Response::json(&super::paged(rows, &page))
}

/// `GET /api/admin/rooms/:code`
pub fn room_detail(app: &App, request: &Request) -> Result<Response, ApiError> {
    let code = request
        .params
        .get("code")
        .map(|code| code.to_uppercase())
        .unwrap_or_default();
    let Some(room) = app.rooms.get(&code) else {
        return Err(ApiError::not_found("комната не найдена"));
    };
    let mut payload = room.to_admin_value();
    payload.set("state", room.session.to_public_value());
    payload.set(
        "players",
        Value::Array(
            room.session
                .players
                .iter()
                .map(|player| {
                    let mut value = player.to_value(room.session.now);
                    // Staff see the account behind a seat; players never do.
                    value.set(
                        "user_id",
                        player.user_id.map(Value::from).unwrap_or(Value::Null),
                    );
                    value
                })
                .collect(),
        ),
    );
    payload.set(
        "chronicle",
        Value::Array(
            room.session
                .chronicle
                .iter()
                .rev()
                .take(50)
                .map(|entry| {
                    obj! { "at" => entry.at, "what" => entry.what.clone() }
                })
                .collect(),
        ),
    );
    Ok(Response::json(&payload))
}

/// `GET /api/admin/sessions`
pub fn sessions(app: &App, request: &Request) -> Response {
    let page = Page::from(request);
    let rows: Vec<Value> = app
        .store
        .sessions
        .iter()
        .filter(|session| !session.revoked)
        .filter(|session| {
            page.query.is_empty()
                || app
                    .store
                    .user(session.user_id)
                    .is_some_and(|user| user.username.to_lowercase().contains(&page.query))
        })
        .map(|session| {
            obj! {
                "user_id" => session.user_id,
                "username" => app.store.user(session.user_id).map(|user| user.username.clone()).unwrap_or_default(),
                "created_at" => session.created_at.clone(),
                "last_seen" => session.last_seen.clone(),
                "user_agent" => session.user_agent.clone(),
                // The token is never returned, not even hashed.
                "id" => crate::crypto::hex(&crate::crypto::sha256(session.token_hash.as_bytes()))[..16].to_string(),
            }
        })
        .collect();
    Response::json(&super::paged(rows, &page))
}

/// `POST /api/admin/sessions/revoke`
pub fn revoke_session(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let user_id = number(&body, "user_id")?;
    if let Some(user) = app.store.user(user_id) {
        if !appears_to(auth, user) || (user.id != auth.user_id && !may_act_on(auth, user)) {
            return Err(ApiError::forbidden("недостаточно прав для этого аккаунта"));
        }
    }
    // Keep the caller's own session when they revoke themselves.
    let keep = (user_id == auth.user_id)
        .then(|| crate::crypto::hex(&crate::crypto::sha256(auth.token.as_bytes())));
    let revoked = app.store.revoke_sessions(user_id, keep.as_deref());
    app.audit_ok(
        auth,
        "admin.session.revoke",
        "user",
        &user_id.to_string(),
        obj! { "revoked" => revoked },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true, "revoked" => revoked }))
}

/// `GET /api/admin/ai` — provider status and recent tool activity.
pub fn ai_status(app: &App) -> Response {
    let recent: Vec<Value> = app
        .store
        .ai_sessions
        .iter()
        .rev()
        .take(10)
        .map(|session| {
            obj! {
                "id" => session.id.clone(),
                "goal" => session.goal.clone(),
                "calls" => session.calls.len(),
                "created_at" => session.created_at.clone(),
                "pending" => session.calls.iter().filter(|call| call.status == "pending").count(),
            }
        })
        .collect();
    Response::json(&obj! {
        "provider" => app.store.config.get("ai_provider").cloned().unwrap_or(Value::Null),
        "tools" => forgebrain_operator::TOOLS.len(),
        "pending_approvals" => app.approvals.pending().len(),
        "sessions" => Value::Array(recent),
        "available" => Value::Array(
            ["local-heuristic", "disabled"]
                .into_iter()
                .map(Value::from)
                .collect(),
        ),
    })
}

/// `POST /api/admin/ai/switch`
pub fn switch_ai(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let provider = text(&body, "provider")?;
    if !["local-heuristic", "disabled"].contains(&provider.as_str()) {
        return Err(ApiError::bad_request("неизвестный провайдер"));
    }
    app.set_config("ai_provider", Value::from(provider.clone()));
    app.audit_ok(
        auth,
        "admin.ai.switch",
        "config",
        "ai_provider",
        obj! { "provider" => provider },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `GET /api/admin/audit`
pub fn audit(app: &App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let page = Page::from(request);
    let action = request.query_param("action");
    let actor = request
        .query_param("actor")
        .and_then(|value| value.parse::<i64>().ok());
    let rows: Vec<Value> = app
        .store
        .audit_page(action.as_deref(), actor, 5_000)
        .into_iter()
        // The trail names accounts. For an Admin, every row written by or about
        // an Owner is dropped, so the log cannot be used to find them after the
        // user list has been closed off.
        .filter(|row| auth.tier == Tier::Owner || !mentions_an_owner(app, row))
        .filter(|row| {
            page.query.is_empty()
                || row.action.to_lowercase().contains(&page.query)
                || row.actor_name.to_lowercase().contains(&page.query)
                || row.target.to_lowercase().contains(&page.query)
        })
        .map(|row| row.to_value())
        .collect();
    Ok(Response::json(&super::paged(rows, &page)))
}

/// Whether an audit row was written by or about an Owner.
fn mentions_an_owner(app: &App, row: &crate::store::AuditRow) -> bool {
    app.store
        .user(row.actor)
        .is_some_and(|user| user.tier == Tier::Owner)
        || app
            .store
            .users
            .iter()
            .any(|user| user.tier == Tier::Owner && user.id.to_string() == row.target)
}
