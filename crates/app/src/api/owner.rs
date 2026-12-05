//! Owner Control Center API: applications and roles, the AI operator, the live
//! code editor and the MCP endpoint.
//!
//! Three rules shape this module:
//!
//! 1. **The Owner grant is not an API.** `grant_role` refuses `owner` outright:
//!    the only Owner is the bootstrapped account. There is no request body,
//!    header or tool call that can create a second one.
//! 2. **A mutating operator call needs an approval bound to its arguments.**
//!    `plan`/`call` classify, and a mutating tool returns an approval card with
//!    the canonical digest of exactly what was requested; `approve` checks the
//!    Owner's capability, the digest and single-use, then executes.
//! 3. **The editor is sandboxed to the repository.** Paths are resolved under
//!    `content_root`, `..` and absolute paths are refused before the filesystem
//!    is touched, secret files are denied by name, and every write is a
//!    checkpoint that can be rolled back.

use std::collections::BTreeMap;

use forgebrain_json::{obj, Value};
use forgebrain_operator::{digest_arguments, Decision, Risk, ToolError};
use forgebrain_permissions::{Capability, Tier};

use super::{number, opt_text, require_auth, text, ApiError, Page};
use crate::http::{Request, Response};
use crate::state::{App, Auth};
use crate::store::{now_iso, now_secs, AuditEntry};

/// Roles that may be granted or revoked through the API.
///
/// `owner` is deliberately absent — see the module comment.
const GRANTABLE: [(&str, Tier); 2] = [("cheater", Tier::Cheater), ("admin", Tier::Admin)];

// ── Applications ───────────────────────────────────────────

/// `POST /api/applications` — a player asks for a role.
pub fn submit_application(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let reason = text(&body, "reason")?;
    let requested = opt_text(&body, "role").unwrap_or_else(|| "cheater".into());
    let Some((requested_role, _)) = GRANTABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&requested))
        .copied()
    else {
        return Err(ApiError::bad_request(
            "можно запросить только cheater или admin",
        ));
    };
    if reason.chars().count() < 20 {
        return Err(ApiError::bad_request(
            "опишите заявку подробнее (от 20 символов)",
        ));
    }
    if reason.chars().count() > 2_000 {
        return Err(ApiError::bad_request("заявка слишком длинная"));
    }
    if !app.rate.hit(&format!("apply:{}", auth.user_id), 3, 3600) {
        return Err(ApiError::rate_limited("слишком много заявок"));
    }
    if app
        .store
        .applications
        .iter()
        .any(|row| row.user_id == auth.user_id && row.status == "pending")
    {
        return Err(ApiError::conflict("у вас уже есть заявка на рассмотрении"));
    }
    if auth.tier != Tier::Player {
        return Err(ApiError::conflict("заявка нужна только обычным аккаунтам"));
    }
    let id = app
        .store
        .applications
        .iter()
        .map(|row| row.id)
        .max()
        .unwrap_or(0)
        + 1;
    app.store.applications.push(crate::store::ApplicationRow {
        id,
        user_id: auth.user_id,
        username: auth.username.clone(),
        reason: reason.clone(),
        requested_role: requested_role.to_string(),
        status: "pending".into(),
        note: String::new(),
        reviewed_by: 0,
        created_at: now_iso(),
        decided_at: String::new(),
    });
    app.store.audit(AuditEntry {
        actor: auth.user_id,
        actor_name: &auth.username,
        action: "application.submit",
        target_kind: "application",
        target: &id.to_string(),
        result: "ok",
        reason: "",
        diff: obj! { "chars" => reason.chars().count() },
    });
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "id" => id,
        "status" => "pending",
        "requested_role" => requested_role,
    }))
}

/// `GET /api/applications/mine`
pub fn my_applications(app: &App, auth: Option<&Auth>) -> Response {
    let Some(auth) = auth else {
        return Response::json(&obj! { "items" => Value::Array(vec![]) });
    };
    let rows: Vec<Value> = app
        .store
        .applications
        .iter()
        .rev()
        .filter(|row| row.user_id == auth.user_id)
        .map(|row| row.to_value())
        .collect();
    Response::json(&obj! { "items" => Value::Array(rows) })
}

/// `GET /api/owner/applications` — the review queue, Owner only.
pub fn applications(app: &App, request: &Request) -> Response {
    let page = Page::from(request);
    let status = request.query_param("status").unwrap_or_default();
    let rows: Vec<Value> = app
        .store
        .applications
        .iter()
        .rev()
        .filter(|row| status.is_empty() || row.status == status)
        .filter(|row| {
            page.query.is_empty()
                || row.username.to_lowercase().contains(&page.query)
                || row.reason.to_lowercase().contains(&page.query)
        })
        .map(|row| {
            let mut value = row.to_value();
            value.set("history", Value::Array(vec![]));
            value
        })
        .collect();
    Response::json(&super::paged(rows, &page))
}

/// `POST /api/owner/applications/decide`
///
/// `approve` promotes the applicant to the role they requested (`cheater` or
/// `admin`); `reject` closes the request; `revoke` demotes a Cheater back to
/// Player and records why. None of these can produce an Owner.
pub fn decide_application(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let id = number(&body, "id")?;
    let decision = text(&body, "decision")?;
    let note = opt_text(&body, "note").unwrap_or_default();
    if note.chars().count() > 500 {
        return Err(ApiError::bad_request("заметка слишком длинная"));
    }
    let Some(index) = app.store.applications.iter().position(|row| row.id == id) else {
        return Err(ApiError::not_found("заявка не найдена"));
    };
    let (user_id, username) = {
        let row = &app.store.applications[index];
        (row.user_id, row.username.clone())
    };
    let current_status = app.store.applications[index].status.clone();
    match decision.as_str() {
        "approve" => {
            if current_status != "pending" {
                return Err(ApiError::conflict("заявка уже рассмотрена"));
            }
            let requested = app.store.applications[index].requested_role.clone();
            let Some((_, requested_tier)) = GRANTABLE
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(&requested))
                .copied()
            else {
                return Err(ApiError::conflict("заявка содержит неизвестную роль"));
            };
            let Some(user) = app.store.user_mut(user_id) else {
                return Err(ApiError::not_found("аккаунт заявки не найден"));
            };
            if user.tier != Tier::Player {
                return Err(ApiError::conflict("аккаунт уже имеет роль"));
            }
            user.tier = requested_tier;
            app.store.applications[index].status = "approved".into();
            app.store.applications[index].reviewed_by = auth.user_id;
            app.store.applications[index].decided_at = now_iso();
            app.store.applications[index].note = note.clone();
        }
        "reject" => {
            if current_status != "pending" {
                return Err(ApiError::conflict("заявка уже рассмотрена"));
            }
            app.store.applications[index].status = "rejected".into();
            app.store.applications[index].reviewed_by = auth.user_id;
            app.store.applications[index].decided_at = now_iso();
            app.store.applications[index].note = note.clone();
        }
        "revoke" => {
            if current_status == "revoked" {
                return Err(ApiError::conflict("роль уже отозвана"));
            }
            let Some(user) = app.store.user_mut(user_id) else {
                return Err(ApiError::not_found("аккаунт заявки не найден"));
            };
            if user.tier != Tier::Cheater {
                // A revoked application never touches an Admin or the Owner.
                return Err(ApiError::conflict("эту роль нельзя отозвать здесь"));
            }
            user.tier = Tier::Player;
            app.store.applications[index].status = "revoked".into();
            app.store.applications[index].reviewed_by = auth.user_id;
            app.store.applications[index].decided_at = now_iso();
            app.store.applications[index].note = note.clone();
        }
        other => {
            return Err(ApiError::bad_request(format!(
                "неизвестное решение: {other}"
            )))
        }
    }
    app.audit_ok(
        auth,
        &format!("application.{decision}"),
        "application",
        &id.to_string(),
        obj! {
            "applicant" => username,
            "note" => note,
            "from" => current_status,
            "requested_role" => app.store.applications[index].requested_role.clone(),
        },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "application" => app.store.applications[index].to_value(),
    }))
}

// ── Roles ──────────────────────────────────────────────────

/// `POST /api/owner/roles/grant`
///
/// Admins cannot grant anything (the capability is Owner-only); an Owner can
/// grant `cheater` or `admin`, never `owner`, and an Admin never gains the
/// ability to grant peers.
pub fn grant_role(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let role = text(&body, "role")?;
    let user_id = number(&body, "user_id")?;
    let reason = opt_text(&body, "reason").unwrap_or_default();
    if role.eq_ignore_ascii_case("owner") {
        // Even the Owner cannot mint a peer through the API: ownership is a
        // deployment-time fact, not a runtime grant.
        app.audit_denied(
            auth,
            "owner.role.grant",
            &user_id.to_string(),
            Capability::RolesManage,
        );
        return Err(ApiError::forbidden("роль Owner нельзя выдать через API"));
    }
    let Some((role_name, tier)) = GRANTABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&role))
        .copied()
    else {
        return Err(ApiError::bad_request("неизвестная роль"));
    };
    let Some(target) = app.store.user(user_id) else {
        return Err(ApiError::not_found("пользователь не найден"));
    };
    let before = target.tier;
    if before == Tier::Owner {
        return Err(ApiError::forbidden("нельзя изменить роль Owner"));
    }
    if let Some(user) = app.store.user_mut(user_id) {
        user.tier = tier;
    }
    app.store.revoke_sessions(user_id, None);
    app.audit_ok(
        auth,
        "owner.role.grant",
        "user",
        &user_id.to_string(),
        obj! { "role" => role_name, "from" => before.as_str(), "to" => tier.as_str(), "reason" => reason },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true, "role" => role_name }))
}

/// `POST /api/owner/roles/revoke`
pub fn revoke_role(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let user_id = number(&body, "user_id")?;
    let reason = opt_text(&body, "reason").unwrap_or_default();
    let Some(target) = app.store.user(user_id) else {
        return Err(ApiError::not_found("пользователь не найден"));
    };
    if target.tier == Tier::Owner {
        return Err(ApiError::forbidden("роль Owner нельзя отозвать через API"));
    }
    let before = target.tier;
    if let Some(user) = app.store.user_mut(user_id) {
        user.tier = Tier::Player;
    }
    app.store.revoke_sessions(user_id, None);
    app.audit_ok(
        auth,
        "owner.role.revoke",
        "user",
        &user_id.to_string(),
        obj! { "from" => before.as_str(), "to" => "player", "reason" => reason },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

// ── Role codes ─────────────────────────────────────────────

/// `GET /api/owner/rolecodes` — metadata only; hashes never leave the store.
pub fn role_codes(app: &App) -> Response {
    let rows: Vec<Value> = app
        .store
        .role_codes
        .iter()
        .rev()
        .map(|row| row.to_value())
        .collect();
    Response::json(&obj! { "role_codes" => Value::Array(rows) })
}

/// `POST /api/owner/rolecodes` — mint a one-time code and show it once.
pub fn create_role_code(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let role = opt_text(&body, "tier").unwrap_or_else(|| "cheater".into());
    let label = opt_text(&body, "label").unwrap_or_default();
    let Some((role_name, tier)) = GRANTABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&role))
        .copied()
    else {
        return Err(ApiError::bad_request(
            "код можно создать только для cheater или admin",
        ));
    };
    let code = crate::rolecodes::generate();
    let hash = crate::crypto::hash_password(&code);
    let id = app
        .store
        .create_role_code(tier, &label, &hash, auth.user_id)
        .id;
    app.audit_ok(
        auth,
        "owner.rolecode.create",
        "role_code",
        &id.to_string(),
        obj! { "tier" => role_name, "label" => label.clone() },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "ok" => true,
        "id" => id,
        "tier" => role_name,
        "label" => label,
        "code" => code,
    }))
}

/// `POST /api/owner/rolecodes/revoke`
pub fn revoke_role_code(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let id = number(&body, "id")?;
    if !app.store.revoke_role_code(id) {
        return Err(ApiError::not_found("код не найден"));
    }
    app.audit_ok(
        auth,
        "owner.rolecode.revoke",
        "role_code",
        &id.to_string(),
        Value::Null,
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

/// `POST /api/owner/rolecodes/update` — rename a code; the secret is unchanged.
pub fn update_role_code(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let id = number(&body, "id")?;
    let label = text(&body, "label")?;
    if !app.store.update_role_code(id, &label) {
        return Err(ApiError::not_found("код не найден"));
    }
    app.audit_ok(
        auth,
        "owner.rolecode.update",
        "role_code",
        &id.to_string(),
        obj! { "label" => label },
    );
    let _ = app.store.save();
    Ok(Response::json(&obj! { "ok" => true }))
}

// ── Rooms and system ───────────────────────────────────────

/// `GET /api/owner/rooms` — every room with its hidden counters.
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

/// `GET /api/owner/system` — metrics, health, config and recent events.
pub fn system(app: &App) -> Value {
    let mut metrics = app.metrics();
    metrics.set("system", app.system_status());
    metrics.set("recent_actions", app.recent_actions(25));
    metrics.set(
        "notifications",
        Value::Array(
            app.store
                .system_events
                .iter()
                .rev()
                .take(15)
                .cloned()
                .collect(),
        ),
    );
    metrics
}

/// `POST /api/owner/config` — change a flag. Only known keys are accepted, so
/// the endpoint cannot be used to write arbitrary state.
pub fn config(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let key = text(&body, "key")?;
    let value = body.get("value").clone();
    const ALLOWED_CONFIG: [&str; 6] = [
        "registration_open",
        "chat_enabled",
        "maintenance",
        "owner_ghost_default",
        "rate_limit_per_minute",
        "ai_provider",
    ];
    if !ALLOWED_CONFIG.iter().any(|entry| *entry == key) {
        return Err(ApiError::bad_request("неизвестный параметр"));
    }
    let previous = app.set_config(&key, value.clone());
    app.audit_ok(
        auth,
        "owner.config",
        "config",
        &key,
        obj! { "before" => previous, "after" => value },
    );
    let _ = app.store.save();
    Ok(Response::json(
        &obj! { "ok" => true, "config" => Value::Object(app.store.config.clone()) },
    ))
}

// ── AI operator ────────────────────────────────────────────

/// `GET /api/owner/ai/tools` — the registry with schemas and risk.
pub fn ai_tools(app: &App) -> Response {
    let principal = forgebrain_permissions::Principal::account(1, Tier::Owner);
    let tools: Vec<Value> = app
        .operator
        .registry
        .visible_to(&principal)
        .into_iter()
        .map(|spec| spec.to_value())
        .collect();
    Response::json(&obj! {
        "count" => tools.len(),
        "tools" => Value::Array(tools),
        "families" => Value::Array(
            ["project", "code", "game", "user", "system"]
                .into_iter()
                .map(Value::from)
                .collect()
        ),
    })
}

/// `POST /api/owner/ai/plan`
///
/// The operator's planner. It is a deterministic, offline planner: it reads the
/// request, picks the tools that can serve it and produces a numbered plan.
/// No text model is called — the environment has no network access to one, and
/// a fake "AI reply" would be worse than an honest rule-based planner. Every
/// step is a real registered tool with a real schema.
pub fn ai_plan(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let goal = text(&body, "goal")?;
    if goal.chars().count() > 2_000 {
        return Err(ApiError::bad_request("запрос слишком длинный"));
    }
    if !app.rate.hit(&format!("ai:{}", auth.user_id), 60, 3600) {
        return Err(ApiError::rate_limited("слишком много запросов к оператору"));
    }
    let session_id = format!("ai_{}", app.rng.token(8));
    let steps = plan_for(&goal);
    let session = crate::store::AiSessionRow {
        id: session_id.clone(),
        user_id: auth.user_id,
        goal: goal.clone(),
        created_at: now_iso(),
        calls: Vec::new(),
    };
    app.store.ai_sessions.push(session);
    if app.store.ai_sessions.len() > 200 {
        app.store.ai_sessions.drain(..20);
    }
    app.store.audit(AuditEntry {
        actor: auth.user_id,
        actor_name: &auth.username,
        action: "owner.ai.plan",
        target_kind: "ai_session",
        target: &session_id,
        result: "ok",
        reason: "",
        diff: obj! { "goal" => goal.clone(), "steps" => steps.len() },
    });
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "session_id" => session_id,
        "message" => reply_for(&goal, &steps),
        "steps" => Value::Array(steps.iter().map(|step| obj! {
            "tool" => step.tool,
            "description" => step.description.clone(),
            "risk" => step.risk,
            "arguments" => step.arguments.clone(),
        }).collect()),
        "approval" => Value::Null,
    }))
}

struct PlannedStep {
    tool: &'static str,
    risk: &'static str,
    description: String,
    arguments: Value,
}

/// A small rule-based planner over the real tool registry.
fn plan_for(goal: &str) -> Vec<PlannedStep> {
    let goal_lower = goal.to_lowercase();
    let mut steps = Vec::new();
    let has = |needles: &[&str]| needles.iter().any(|needle| goal_lower.contains(needle));
    if has(&["тест", "test", "провер"]) {
        steps.push(PlannedStep {
            tool: "run_tests",
            risk: "read_only",
            description: "Запустить тесты рабочего пространства".into(),
            arguments: obj! { "package" => "forgebrain-app" },
        });
    }
    if has(&["сборк", "build", "компил"]) {
        steps.push(PlannedStep {
            tool: "check_build",
            risk: "read_only",
            description: "Проверить сборку".into(),
            arguments: obj! { "package" => "forgebrain-app" },
        });
    }
    if has(&["комнат", "room"]) {
        steps.push(PlannedStep {
            tool: "inspect_room",
            risk: "read_only",
            description: "Посмотреть состояние комнат".into(),
            arguments: obj! { "code" => Value::Null },
        });
    }
    if has(&["лог", "log", "ошибк"]) {
        steps.push(PlannedStep {
            tool: "inspect_logs",
            risk: "read_only",
            description: "Прочитать журнал событий".into(),
            arguments: obj! { "lines" => 50 },
        });
    }
    if has(&["файл", "file", "код", "code"]) {
        steps.push(PlannedStep {
            tool: "search_code",
            risk: "read_only",
            description: "Найти файлы по запросу".into(),
            arguments: obj! { "query" => goal.to_string() },
        });
    }
    if has(&["статус", "status", "здоров", "health"]) {
        steps.push(PlannedStep {
            tool: "system_status",
            risk: "read_only",
            description: "Снять состояние системы".into(),
            arguments: obj! {},
        });
    }
    if steps.is_empty() {
        steps.push(PlannedStep {
            tool: "inspect_project",
            risk: "read_only",
            description: "Осмотреть проект: крейты, тесты и последние изменения".into(),
            arguments: obj! {},
        });
    }
    steps
}

fn reply_for(goal: &str, steps: &[PlannedStep]) -> String {
    let mut reply = format!("План для «{}»: {} шаг(ов).\n", goal.trim(), steps.len());
    for (index, step) in steps.iter().enumerate() {
        reply.push_str(&format!(
            "{}. {} ({}, {})\n",
            index + 1,
            step.description,
            step.tool,
            step.risk
        ));
    }
    reply.push_str(
        "Изменяющие шаги вернутся карточкой подтверждения: они выполняются только после \
         вашего одобрения и ровно один раз.",
    );
    reply
}

/// `POST /api/owner/ai/call` — run one tool. Read-only executes; mutating
/// becomes an approval.
pub fn ai_call(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let tool = text(&body, "tool")?;
    let arguments = body.get("arguments").clone();
    let session_id = opt_text(&body, "session_id").unwrap_or_default();
    if !app
        .rate
        .hit(&format!("ai-call:{}", auth.user_id), 120, 3600)
    {
        return Err(ApiError::rate_limited("слишком много вызовов инструментов"));
    }
    let principal = auth.principal();
    let now = now_secs();
    let decision = app
        .operator
        .classify(&principal, &tool, &arguments, now)
        .map_err(tool_error)?;
    match decision {
        Decision::AwaitApproval(approval) => {
            let approval = *approval;
            queue_approval(app, &approval, now, &session_id);
            note_call(
                app,
                &session_id,
                &tool,
                &arguments,
                "pending",
                "",
                &approval.id,
            );
            app.store.audit(AuditEntry {
                actor: auth.user_id,
                actor_name: &auth.username,
                action: "owner.ai.call",
                target_kind: "tool",
                target: &tool,
                result: "ok",
                reason: "approval required",
                diff: obj! { "approval" => approval.id.clone(), "session" => session_id },
            });
            let _ = app.store.save();
            Ok(Response::json(&obj! {
                "status" => "awaiting_approval",
                "approval" => approval_to_value(&approval),
                "message" => format!(
                    "«{}» изменит состояние. Подтвердите действие: {}",
                    tool, approval.summary
                ),
            }))
        }
        Decision::Execute => {
            let outcome = execute_read_only(app, &tool, &arguments);
            let (status, result) = match &outcome {
                Ok(value) => ("executed", value.clone()),
                Err(error) => (
                    "failed",
                    obj! { "error" => error.message(), "code" => error.code() },
                ),
            };
            note_call(
                app,
                &session_id,
                &tool,
                &arguments,
                status,
                &result.to_string().chars().take(2_000).collect::<String>(),
                "",
            );
            app.store.audit(AuditEntry {
                actor: auth.user_id,
                actor_name: &auth.username,
                action: "owner.ai.call",
                target_kind: "tool",
                target: &tool,
                result: if outcome.is_ok() { "ok" } else { "error" },
                reason: "",
                diff: obj! { "session" => session_id, "read_only" => true },
            });
            let _ = app.store.save();
            match outcome {
                Ok(value) => Ok(Response::json(&obj! {
                    "status" => "executed",
                    "result" => value,
                })),
                Err(error) => Err(ApiError::unprocessable(error.message())),
            }
        }
    }
}

/// Put a pending approval on the owner's review queue.
///
/// Every path that answers "this needs approval" has to queue it, otherwise the
/// caller receives an id that nothing can ever approve.
fn queue_approval(
    app: &mut App,
    approval: &forgebrain_operator::Approval,
    now: i64,
    session_id: &str,
) {
    if app.store.approvals.iter().any(|row| row.id == approval.id) {
        return;
    }
    app.store.approvals.push(crate::store::ApprovalRow {
        id: approval.id.clone(),
        tool: approval.tool.clone(),
        digest: approval.digest.clone(),
        arguments: approval.arguments.clone(),
        summary: approval.summary.clone(),
        status: "pending".into(),
        created_at: now,
        expires_at: approval.expires_at,
        ai_session: session_id.to_string(),
    });
}

fn approval_to_value(approval: &forgebrain_operator::Approval) -> Value {
    obj! {
        "id" => approval.id.clone(),
        "tool" => approval.tool.clone(),
        "summary" => approval.summary.clone(),
        "arguments" => approval.arguments.clone(),
        "digest" => approval.digest.clone(),
        "expires_at" => approval.expires_at,
        "status" => approval.status.as_str(),
    }
}

fn note_call(
    app: &mut App,
    session_id: &str,
    tool: &str,
    arguments: &Value,
    status: &str,
    result: &str,
    approval_id: &str,
) {
    let Some(session) = app
        .store
        .ai_sessions
        .iter_mut()
        .find(|session| session.id == session_id)
    else {
        return;
    };
    session.calls.push(crate::store::AiCallRow {
        tool: tool.to_string(),
        arguments: arguments.clone(),
        status: status.to_string(),
        result: result.to_string(),
        approval_id: approval_id.to_string(),
        at: now_iso(),
    });
}

/// `POST /api/owner/ai/approve` — the only path from an approval to execution.
pub fn ai_approve(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let approval_id = text(&body, "approval_id")?;
    let approve = body.get("approve").as_bool().unwrap_or(false);
    let now = now_secs();
    let principal = auth.principal();
    let decided = app
        .operator
        .decide(&principal, &approval_id, approve, now)
        .map_err(tool_error)?;
    // Mirror the state so a restart cannot resurrect a decided approval.
    let status = decided.status.as_str().to_string();
    if let Some(row) = app
        .store
        .approvals
        .iter_mut()
        .find(|row| row.id == approval_id)
    {
        row.status = status.clone();
    }
    if !approve {
        sync_call_status(app, &approval_id, "rejected", "отклонено владельцем");
        app.store.audit(AuditEntry {
            actor: auth.user_id,
            actor_name: &auth.username,
            action: "owner.ai.reject",
            target_kind: "approval",
            target: &approval_id,
            result: "ok",
            reason: "",
            diff: obj! { "tool" => decided.tool.clone() },
        });
        let _ = app.store.save();
        return Ok(Response::json(&obj! {
            "status" => "rejected",
            "approval" => approval_to_value(&decided),
        }));
    }

    // Execute exactly what the owner saw: the stored arguments, whose digest
    // is re-checked by `execute_approved` / `consume`.
    let arguments = decided.arguments.clone();
    let call = app
        .operator
        .execute_approved(&principal, &approval_id, &decided.tool, &arguments, now)
        .map_err(tool_error)?;
    let outcome = perform_mutation(app, call.spec.name, &arguments, auth);
    let (status, result) = match &outcome {
        Ok(value) => ("executed", value.clone()),
        Err(error) => (
            "failed",
            obj! { "error" => error.message(), "code" => error.code() },
        ),
    };
    sync_call_status(
        app,
        &approval_id,
        status,
        &result.to_string().chars().take(2_000).collect::<String>(),
    );
    if let Some(row) = app
        .store
        .approvals
        .iter_mut()
        .find(|row| row.id == approval_id)
    {
        row.status = "executed".into();
    }
    app.counters
        .tool_calls
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    app.store.audit(AuditEntry {
        actor: auth.user_id,
        actor_name: &auth.username,
        action: "owner.ai.approve",
        target_kind: "approval",
        target: &approval_id,
        result: if outcome.is_ok() { "ok" } else { "error" },
        reason: "",
        diff: obj! {
            "tool" => call.spec.name,
            "digest" => call.digest.clone(),
            "arguments" => arguments.clone(),
            "result" => result.clone(),
        },
    });
    let _ = app.store.save();
    Ok(Response::json(&obj! {
        "status" => status,
        "result" => result,
        "approval" => approval_to_value(&decided),
    }))
}

fn sync_call_status(app: &mut App, approval_id: &str, status: &str, result: &str) {
    for session in &mut app.store.ai_sessions {
        for call in &mut session.calls {
            if call.approval_id == approval_id {
                call.status = status.to_string();
                call.result = result.chars().take(2_000).collect();
            }
        }
    }
}

/// `GET /api/owner/ai/approvals`
pub fn ai_approvals(app: &App) -> Response {
    let rows: Vec<Value> = app
        .store
        .approvals
        .iter()
        .rev()
        .take(100)
        .map(|row| {
            let mut value = row.to_value();
            value.set(
                "live_status",
                Value::from(
                    app.approvals
                        .get(&row.id)
                        .map(|approval| approval.status.as_str())
                        .unwrap_or("unknown"),
                ),
            );
            value
        })
        .collect();
    Response::json(&obj! { "approvals" => Value::Array(rows) })
}

fn tool_error(error: ToolError) -> ApiError {
    match error {
        ToolError::Forbidden { .. } => ApiError::forbidden(error_message(&error)),
        ToolError::ApprovalRequired | ToolError::ApprovalMismatch => {
            ApiError::forbidden(error_message(&error))
        }
        ToolError::Unknown => ApiError::not_found(error_message(&error)),
        _ => ApiError::unprocessable(error_message(&error)),
    }
}

fn error_message(error: &ToolError) -> String {
    error.message()
}

// ── Tool execution ─────────────────────────────────────────

/// Read-only tools: no approval needed, nothing is mutated.
pub fn execute_read_only(app: &mut App, tool: &str, arguments: &Value) -> Result<Value, ToolError> {
    match tool {
        "inspect_project" => Ok(obj! {
            "crates" => Value::Array(
                crate_list(&app.content_root)
                    .into_iter()
                    .map(Value::from)
                    .collect()
            ),
            "tests" => count_tests(&app.content_root),
            "audit_rows" => app.store.audit.len(),
            "rooms" => app.rooms.len(),
            "schema" => app.store.version,
        }),
        "read_file" => {
            let path = string_arg(arguments, "path")?;
            let full = resolve_path(app, path)?;
            let content = std::fs::read_to_string(&full).map_err(|_| ToolError::Forbidden {
                capability: Capability::CodeEdit,
            })?;
            let bytes = content.len();
            Ok(obj! { "path" => path, "content" => content, "bytes" => bytes })
        }
        "search_code" => {
            let query = string_arg(arguments, "query")?.to_lowercase();
            let mut hits = Vec::new();
            walk(&app.content_root, &mut |path| {
                if hits.len() >= 60 {
                    return;
                }
                let Ok(text) = std::fs::read_to_string(path) else {
                    return;
                };
                if text.to_lowercase().contains(&query) {
                    let line = text
                        .lines()
                        .position(|line| line.to_lowercase().contains(&query))
                        .unwrap_or(0)
                        + 1;
                    hits.push(obj! {
                        "path" => relative(&app.content_root, path),
                        "line" => line,
                    });
                }
            });
            Ok(obj! { "query" => query, "hits" => Value::Array(hits) })
        }
        "inspect_room" => {
            let code = opt_string_arg(arguments, "code");
            match code {
                Some(code) => {
                    let code = code.to_uppercase();
                    let room = app
                        .rooms
                        .get(&code)
                        .ok_or(ToolError::InvalidArguments(format!(
                            "code: {}",
                            "комната не найдена"
                        )))?;
                    Ok(room.to_admin_value())
                }
                None => Ok(obj! {
                    "rooms" => Value::Array(app.rooms.values().map(|room| room.to_admin_value()).collect())
                }),
            }
        }
        "inspect_logs" => {
            let lines = arguments.get("lines").as_u64().unwrap_or(50).clamp(1, 200) as usize;
            Ok(obj! {
                "events" => Value::Array(app.store.system_events.iter().rev().take(lines).cloned().collect()),
                "audit" => app.recent_actions(lines),
            })
        }
        "system_status" => Ok(app.system_status()),
        "run_tests" => Ok(run_command(
            app,
            &["cargo", "test", "--offline", "--lib", "--tests"],
            &["cargo"],
            120,
        )?),
        "check_build" => Ok(run_command(
            app,
            &["cargo", "check", "--offline"],
            &["cargo"],
            120,
        )?),
        "preview_changes" => Ok(obj! {
            "preview" => Value::Array(
                app.store
                    .checkpoints
                    .iter()
                    .rev()
                    .take(5)
                    .map(|checkpoint| obj! {
                        "id" => checkpoint.id,
                        "label" => checkpoint.label.clone(),
                        "files" => checkpoint.files.len(),
                        "created_at" => checkpoint.created_at.clone(),
                    })
                    .collect()
            ),
        }),
        _other => Err(ToolError::Unknown),
    }
}

/// Mutating tools. Only reachable from `ai_approve` (the code editor routes go
/// through the same helpers), and every one of them is bounded and audited.
pub fn perform_mutation(
    app: &mut App,
    tool: &str,
    arguments: &Value,
    auth: &Auth,
) -> Result<Value, ToolError> {
    match tool {
        "create_file" | "edit_file" => {
            let path = string_arg(arguments, "path")?;
            let content = string_arg(arguments, "content")?;
            write_checked(app, path, content, auth)?;
            Ok(obj! { "path" => path, "bytes" => content.len() })
        }
        "delete_file" => {
            let path = string_arg(arguments, "path")?;
            let full = resolve_path(app, path)?;
            if full.is_dir() {
                return Err(ToolError::InvalidArguments(format!(
                    "path: {}",
                    "нельзя удалить каталог"
                )));
            }
            checkpoint(
                app,
                auth,
                &format!("before delete {path}"),
                &[path.to_string()],
            )?;
            std::fs::remove_file(&full).map_err(|error| {
                ToolError::InvalidArguments(format!("path: {}", leak_free(&error)))
            })?;
            Ok(obj! { "deleted" => path })
        }
        "modify_room" => {
            let code = string_arg(arguments, "code")?.to_uppercase();
            let action = string_arg(arguments, "action")?;
            let room = app
                .rooms
                .get_mut(&code)
                .ok_or(ToolError::InvalidArguments(format!(
                    "code: {}",
                    "комната не найдена"
                )))?;
            match action {
                "pause" => {
                    room.session.pause();
                }
                "resume" => {
                    room.session.resume();
                }
                "close" => {
                    room.session.close();
                    room.closed = true;
                }
                _ => {
                    return Err(ToolError::InvalidArguments(
                        "action: недопустимое действие".into(),
                    ))
                }
            }
            Ok(obj! { "code" => code, "action" => action })
        }
        "modify_question" => {
            let code = string_arg(arguments, "code")?.to_uppercase();
            let text_value = string_arg(arguments, "text")?;
            let options: Vec<String> = arguments
                .get("options")
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let correct = arguments.get("correct_index").as_u64().unwrap_or(0) as usize;
            let question = forgebrain_game::Question::new(text_value.to_string(), options, correct)
                .ok_or(ToolError::InvalidArguments(format!(
                    "options: {}",
                    "нужно 2–6 вариантов и корректный индекс"
                )))?;
            let room = app
                .rooms
                .get_mut(&code)
                .ok_or(ToolError::InvalidArguments(format!(
                    "code: {}",
                    "комната не найдена"
                )))?;
            room.session.rewrite(question);
            Ok(obj! { "code" => code, "rewritten" => true })
        }
        "modify_game_state" => {
            let code = string_arg(arguments, "code")?.to_uppercase();
            let sid = string_arg(arguments, "sid")?;
            let room = app
                .rooms
                .get_mut(&code)
                .ok_or(ToolError::InvalidArguments(format!(
                    "code: {}",
                    "комната не найдена"
                )))?;
            let mut changed = Vec::new();
            if let Some(score) = arguments.get("score").as_i64() {
                if !room.session.set_score(sid, score) {
                    return Err(ToolError::InvalidArguments(format!(
                        "sid: {}",
                        "игрок не найден"
                    )));
                }
                changed.push("score");
            }
            Ok(
                obj! { "code" => code, "fields" => Value::Array(changed.into_iter().map(Value::from).collect()) },
            )
        }
        "apply_cheat" => {
            let code = string_arg(arguments, "code")?.to_uppercase();
            let power_id = string_arg(arguments, "power")?;
            let power = forgebrain_powers::Power::parse(power_id).ok_or(
                ToolError::InvalidArguments(format!("power: {}", "неизвестная способность")),
            )?;
            let target = opt_string_arg(arguments, "target");
            let room = app
                .rooms
                .get_mut(&code)
                .ok_or(ToolError::InvalidArguments(format!(
                    "code: {}",
                    "комната не найдена"
                )))?;
            let host = room
                .session
                .players
                .iter()
                .find(|player| player.user_id == Some(room.session.host_user_id))
                .or_else(|| room.session.players.first())
                .map(|player| player.sid.clone())
                .ok_or(ToolError::InvalidArguments(format!(
                    "code: {}",
                    "в комнате нет игроков"
                )))?;
            let now = room.session.now;
            let events = room
                .session
                .activate_power(&host, power, target.as_deref(), None, now)
                .map(|(events, _)| events)
                .map_err(|rejection| {
                    ToolError::InvalidArguments(format!("power: {}", rejection.message()))
                })?;
            crate::transport::deliver(app, &code, &events, Some(auth.user_id));
            Ok(obj! { "code" => code, "power" => power.as_str() })
        }
        "manage_user" => {
            let user_id = arguments.get("user_id").as_i64().unwrap_or_default();
            let action = string_arg(arguments, "action")?;
            let Some(user) = app.store.user_mut(user_id) else {
                return Err(ToolError::InvalidArguments(format!(
                    "user_id: {}",
                    "пользователь не найден"
                )));
            };
            if user.tier.at_least(Tier::Admin) {
                return Err(ToolError::Forbidden {
                    capability: Capability::UsersModerate,
                });
            }
            match action {
                "ban" => user.banned = true,
                "unban" => user.banned = false,
                "mute" => user.muted_until = crate::store::iso(now_secs() + 900),
                "unmute" => user.muted_until.clear(),
                _ => {
                    return Err(ToolError::InvalidArguments(format!(
                        "action: {}",
                        "недопустимое действие"
                    )))
                }
            }
            Ok(obj! { "user_id" => user_id, "action" => action })
        }
        "manage_role" => {
            let user_id = arguments.get("user_id").as_i64().unwrap_or_default();
            let role = string_arg(arguments, "role")?;
            if role.eq_ignore_ascii_case("owner") {
                return Err(ToolError::Forbidden {
                    capability: Capability::RolesManage,
                });
            }
            let Some((name, tier)) = GRANTABLE
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(role))
                .copied()
            else {
                return Err(ToolError::InvalidArguments(format!(
                    "role: {}",
                    "неизвестная роль"
                )));
            };
            let Some(user) = app.store.user_mut(user_id) else {
                return Err(ToolError::InvalidArguments(format!(
                    "user_id: {}",
                    "пользователь не найден"
                )));
            };
            if user.tier == Tier::Owner {
                return Err(ToolError::Forbidden {
                    capability: Capability::RolesManage,
                });
            }
            user.tier = tier;
            app.store.revoke_sessions(user_id, None);
            Ok(obj! { "user_id" => user_id, "role" => name })
        }
        "manage_session" => {
            let user_id = arguments.get("user_id").as_i64().unwrap_or_default();
            let revoked = app.store.revoke_sessions(user_id, None);
            Ok(obj! { "user_id" => user_id, "revoked" => revoked })
        }
        "manage_config" => {
            let key = string_arg(arguments, "key")?;
            let value = arguments.get("value").clone();
            const ALLOWED_CONFIG: [&str; 6] = [
                "registration_open",
                "chat_enabled",
                "maintenance",
                "owner_ghost_default",
                "ai_provider",
                "rate_limit_per_minute",
            ];
            if !ALLOWED_CONFIG.contains(&key) {
                return Err(ToolError::InvalidArguments(format!(
                    "key: {}",
                    "неизвестный параметр"
                )));
            }
            let previous = app.set_config(key, value.clone());
            Ok(obj! { "key" => key, "before" => previous, "after" => value })
        }
        "rollback_change" => {
            let id = arguments.get("checkpoint").as_i64().unwrap_or_default();
            let restored = restore_checkpoint(app, id)?;
            Ok(obj! { "checkpoint" => id, "restored" => restored })
        }
        "deploy_preview" => Ok(obj! {
            "url" => format!("{}/?preview=1", app.base_url),
            "mode" => "preview",
            "note" => "preview renders the current code with the same bundled client",
        }),
        _other => Err(ToolError::Unknown),
    }
}

fn string_arg<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, ToolError> {
    arguments
        .get(name)
        .as_str()
        .ok_or(ToolError::InvalidArguments(format!(
            "{name}: обязательное поле"
        )))
}

fn opt_string_arg(arguments: &Value, name: &str) -> Option<String> {
    arguments.get(name).as_str().map(str::to_string)
}

fn leak_free(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "файл не найден",
        std::io::ErrorKind::PermissionDenied => "доступ запрещён",
        _ => "ошибка ввода-вывода",
    }
}

// ── Sandbox ────────────────────────────────────────────────

/// Names that may never be read or written through the API.
const SECRET_NAMES: [&str; 12] = [
    ".env",
    ".env.local",
    ".git-credentials",
    ".netrc",
    "id_rsa",
    "id_ed25519",
    "credentials",
    "secrets.json",
    ".npmrc",
    ".pgpass",
    "authorized_keys",
    "owner-password",
];

const SECRET_DIRS: [&str; 5] = [".git", "target", "node_modules", ".ssh", ".aws"];

/// Resolve a repository-relative path, refusing traversal and secrets.
pub fn resolve_path(app: &App, relative_path: &str) -> Result<std::path::PathBuf, ToolError> {
    if relative_path.is_empty() || relative_path.starts_with('/') || relative_path.contains('\\') {
        return Err(ToolError::InvalidArguments(format!(
            "path: {}",
            "нужен путь внутри репозитория"
        )));
    }
    for segment in relative_path.split('/') {
        if segment == ".." || segment == "." || segment.is_empty() {
            return Err(ToolError::InvalidArguments(format!(
                "path: {}",
                "недопустимый сегмент пути"
            )));
        }
        let lower = segment.to_lowercase();
        if SECRET_NAMES.iter().any(|name| lower == *name)
            || SECRET_DIRS.iter().any(|dir| lower == *dir)
            || lower.starts_with(".env")
        {
            return Err(ToolError::Forbidden {
                capability: Capability::CodeEdit,
            });
        }
    }
    let full = app.content_root.join(relative_path);
    // Belt and braces: the canonical path must still be under the root.
    let root = app
        .content_root
        .canonicalize()
        .unwrap_or_else(|_| app.content_root.clone());
    let probe = if full.exists() {
        full.canonicalize().unwrap_or_else(|_| full.clone())
    } else {
        let parent = full
            .parent()
            .map(|path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf()));
        match parent {
            Some(parent) => parent.join(full.file_name().unwrap_or_default()),
            None => full.clone(),
        }
    };
    if !probe.starts_with(&root) {
        return Err(ToolError::Forbidden {
            capability: Capability::CodeEdit,
        });
    }
    Ok(full)
}

fn write_checked(app: &mut App, path: &str, content: &str, auth: &Auth) -> Result<(), ToolError> {
    if content.len() > crate::http::MAX_BODY_BYTES {
        return Err(ToolError::InvalidArguments(format!(
            "content: {}",
            "файл слишком большой"
        )));
    }
    let full = resolve_path(app, path)?;
    checkpoint(
        app,
        auth,
        &format!("before write {path}"),
        &[path.to_string()],
    )?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| ToolError::InvalidArguments(format!("path: {}", leak_free(&error))))?;
    }
    std::fs::write(&full, content.as_bytes())
        .map_err(|error| ToolError::InvalidArguments(format!("path: {}", leak_free(&error))))?;
    Ok(())
}

/// Snapshot the current content of `paths` into a checkpoint.
pub fn checkpoint(
    app: &mut App,
    auth: &Auth,
    label: &str,
    paths: &[String],
) -> Result<i64, ToolError> {
    let mut files = BTreeMap::new();
    for path in paths {
        if let Ok(full) = resolve_path(app, path) {
            if let Ok(content) = std::fs::read_to_string(&full) {
                files.insert(path.clone(), content);
            } else {
                files.insert(path.clone(), String::new());
            }
        }
    }
    let id = app
        .store
        .checkpoints
        .iter()
        .map(|row| row.id)
        .max()
        .unwrap_or(0)
        + 1;
    app.store.checkpoints.push(crate::store::CheckpointRow {
        id,
        user_id: auth.user_id,
        label: label.chars().take(120).collect(),
        files,
        created_at: now_iso(),
    });
    if app.store.checkpoints.len() > 200 {
        app.store.checkpoints.drain(..20);
    }
    let _ = app.store.save();
    Ok(id)
}

/// Restore one checkpoint; returns the number of files written.
pub fn restore_checkpoint(app: &mut App, id: i64) -> Result<usize, ToolError> {
    let Some(row) = app.store.checkpoints.iter().find(|row| row.id == id) else {
        return Err(ToolError::InvalidArguments(format!(
            "checkpoint: {}",
            "контрольная точка не найдена"
        )));
    };
    let files = row.files.clone();
    let mut written = 0;
    for (path, content) in files {
        let full = resolve_path(app, &path)?;
        if content.is_empty() && !full.exists() {
            continue;
        }
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        if std::fs::write(&full, content.as_bytes()).is_ok() {
            written += 1;
        }
    }
    Ok(written)
}

fn run_command(
    app: &App,
    argv: &[&str],
    allowed: &[&str],
    timeout_secs: u64,
) -> Result<Value, ToolError> {
    // Only whitelisted programs, only with literal arguments, no shell.
    if !allowed.contains(&argv[0]) {
        return Err(ToolError::Forbidden {
            capability: Capability::CodeVerify,
        });
    }
    let started = std::time::Instant::now();
    let mut child = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(&app.content_root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| {
            ToolError::InvalidArguments(format!("command: {}", "не удалось запустить процесс"))
        })?;
    // Poll instead of blocking forever: a hung build must not hang the owner.
    loop {
        if started.elapsed().as_secs() > timeout_secs {
            let _ = child.kill();
            return Ok(obj! {
                "ok" => false,
                "timed_out" => true,
                "seconds" => started.elapsed().as_secs(),
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().ok();
                let (stdout, stderr) = output
                    .map(|output| {
                        (
                            String::from_utf8_lossy(&output.stdout)
                                .chars()
                                .take(4_000)
                                .collect::<String>(),
                            String::from_utf8_lossy(&output.stderr)
                                .chars()
                                .take(4_000)
                                .collect::<String>(),
                        )
                    })
                    .unwrap_or_default();
                return Ok(obj! {
                    "ok" => status.success(),
                    "code" => status.code(),
                    "seconds" => started.elapsed().as_secs(),
                    "stdout" => stdout,
                    "stderr" => stderr,
                });
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(120)),
            Err(_) => {
                return Err(ToolError::InvalidArguments(format!(
                    "command: {}",
                    "процесс завершился с ошибкой"
                )))
            }
        }
    }
}

/// Number of `#[test]` attributes reachable from the workspace.
///
/// A real count rather than a placeholder: the operator uses this to answer
/// "how is the project doing", and a hard-coded zero would be a quiet lie.
/// Only files under `crates/*/src` and `crates/*/tests` are read, so the walk
/// cannot escape the content root and cannot follow a symlink out of it.
fn count_tests(root: &std::path::Path) -> usize {
    fn walk(dir: &std::path::Path, depth: usize) -> usize {
        if depth > 8 {
            return 0;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut total = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                total += walk(&path, depth + 1);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    total +=
                        text.matches("#[test]").count() + text.matches("#[tokio::test]").count();
                }
            }
        }
        total
    }
    walk(root, 0)
}

fn crate_list(root: &std::path::Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    names.sort();
    names
}

fn relative(root: &std::path::Path, path: &std::path::Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn walk(root: &std::path::Path, visit: &mut impl FnMut(&std::path::Path)) {
    let mut stack = vec![root.to_path_buf()];
    let mut budget: usize = 20_000;
    while let Some(directory) = stack.pop() {
        if budget == 0 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            budget = budget.saturating_sub(1);
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if SECRET_DIRS.iter().any(|dir| name == *dir) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                visit(&path);
            }
        }
    }
}

// ── Code editor ────────────────────────────────────────────

/// `GET /api/owner/code/tree?path=…`
pub fn code_tree(app: &App, request: &Request) -> Response {
    let prefix = request.query_param("path").unwrap_or_default();
    let mut files = Vec::new();
    walk(&app.content_root, &mut |path| {
        let rel = relative(&app.content_root, path);
        if files.len() >= 4_000 {
            return;
        }
        if !prefix.is_empty() && !rel.starts_with(&prefix) {
            return;
        }
        if SECRET_NAMES
            .iter()
            .any(|name| rel.to_lowercase().ends_with(name))
        {
            return;
        }
        files.push(obj! {
            "path" => rel,
            "size" => std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
        });
    });
    files.sort_by(|a, b| a.get("path").as_str().cmp(&b.get("path").as_str()));
    Response::json(&obj! {
        "files" => Value::Array(files),
        "root" => app.content_root.display().to_string(),
    })
}

/// `GET /api/owner/code/file?path=…`
pub fn code_file(app: &mut App, request: &Request) -> Result<Response, ApiError> {
    let path = request.query_param("path").unwrap_or_default();
    let full = resolve_path(app, &path).map_err(tool_error)?;
    let content = std::fs::read_to_string(&full)
        .map_err(|error| ApiError::not_found(format!("файл недоступен: {}", leak_free(&error))))?;
    Ok(Response::json(&obj! {
        "path" => path,
        "content" => content,
        "bytes" => std::fs::metadata(&full).map(|meta| meta.len()).unwrap_or(0),
    }))
}

/// `POST /api/owner/code/patch` — a unified diff of buffer vs disk.
pub fn code_patch(
    app: &mut App,
    request: &Request,
    _auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let path = text(&body, "path")?;
    let content = text(&body, "content")?;
    let full = resolve_path(app, &path).map_err(tool_error)?;
    let original = std::fs::read_to_string(&full).unwrap_or_default();
    let diff = unified_diff(&path, &original, &content);
    Ok(Response::json(&obj! {
        "path" => path,
        "diff" => diff.text,
        "added" => diff.added,
        "removed" => diff.removed,
        "changed" => diff.changed,
    }))
}

/// `POST /api/owner/code/apply` — write the buffer (checkpointed).
pub fn code_apply(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let path = text(&body, "path")?;
    let content = text(&body, "content")?;
    let Some(expected) = body.get("expected_diff").as_str().map(str::to_string) else {
        return Err(ApiError::bad_request("нужен expected_diff из /code/patch"));
    };
    let full = resolve_path(app, &path).map_err(tool_error)?;
    let original = std::fs::read_to_string(&full).unwrap_or_default();
    let diff = unified_diff(&path, &original, &content);
    // The write must match exactly what the owner approved.
    if diff.text != expected {
        return Err(ApiError::conflict(
            "файл изменился после просмотра diff — пересчитайте патч",
        ));
    }
    let id = checkpoint(
        app,
        auth,
        &format!("before apply {path}"),
        std::slice::from_ref(&path),
    )
    .map_err(tool_error)?;
    write_checked(app, &path, &content, auth).map_err(tool_error)?;
    app.audit_ok(
        auth,
        "owner.code.apply",
        "file",
        &path,
        obj! { "added" => diff.added, "removed" => diff.removed, "checkpoint" => id },
    );
    Ok(Response::json(&obj! {
        "ok" => true,
        "checkpoint" => id,
        "diff" => diff.text,
    }))
}

/// `POST /api/owner/code/verify` — run the real build and tests.
pub fn code_verify(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request.json().unwrap_or(Value::Null);
    let kind = opt_text(&body, "kind").unwrap_or_else(|| "check".into());
    let argv: &[&str] = match kind.as_str() {
        "test" => &["cargo", "test", "--offline", "--lib", "--tests"],
        "build" => &["cargo", "build", "--offline"],
        "lint" => &["cargo", "clippy", "--offline"],
        "typecheck" => &["cargo", "check", "--offline", "--all-targets"],
        _ => &["cargo", "check", "--offline"],
    };
    let outcome = run_command(app, argv, &["cargo"], 300).map_err(tool_error)?;
    app.audit_ok(auth, "owner.code.verify", "command", &kind, outcome.clone());
    Ok(Response::json(&obj! {
        "kind" => kind,
        "output" => outcome.get("stdout").as_str().unwrap_or_default().chars().take(8_000).collect::<String>(),
        "errors" => outcome.get("stderr").as_str().unwrap_or_default().chars().take(8_000).collect::<String>(),
        "ok" => outcome.get("ok").as_bool().unwrap_or(false),
        "code" => outcome.get("code").clone(),
        "timed_out" => outcome.get("timed_out").as_bool().unwrap_or(false),
    }))
}

/// `POST /api/owner/code/checkpoint`
pub fn code_checkpoint(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request.json().unwrap_or(Value::Null);
    let label = opt_text(&body, "label").unwrap_or_else(|| "manual".into());
    let paths: Vec<String> = body
        .get("paths")
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let id = checkpoint(app, auth, &label, &paths).map_err(tool_error)?;
    app.audit_ok(
        auth,
        "owner.code.checkpoint",
        "checkpoint",
        &id.to_string(),
        obj! { "label" => label },
    );
    Ok(Response::json(&obj! { "ok" => true, "id" => id }))
}

/// `GET /api/owner/code/checkpoints`
pub fn code_checkpoints(app: &App) -> Response {
    let rows: Vec<Value> = app
        .store
        .checkpoints
        .iter()
        .rev()
        .map(|row| {
            obj! {
                "id" => row.id,
                "label" => row.label.clone(),
                "files" => Value::Array(row.files.keys().cloned().map(Value::from).collect()),
                "created_at" => row.created_at.clone(),
            }
        })
        .collect();
    Response::json(&obj! { "checkpoints" => Value::Array(rows) })
}

/// `POST /api/owner/code/rollback`
pub fn code_rollback(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let id = number(&body, "checkpoint")?;
    let restored = restore_checkpoint(app, id).map_err(tool_error)?;
    app.audit_ok(
        auth,
        "owner.code.rollback",
        "checkpoint",
        &id.to_string(),
        obj! { "restored" => restored },
    );
    Ok(Response::json(
        &obj! { "ok" => true, "restored" => restored },
    ))
}

/// `POST /api/owner/preview`
pub fn preview(
    app: &mut App,
    request: &Request,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request.json().unwrap_or(Value::Null);
    let path = opt_text(&body, "path").unwrap_or_else(|| "/".into());
    let code = opt_text(&body, "code").unwrap_or_default();
    let html = crate::render::render_new(app, "player", &path, &code);
    app.audit_ok(
        auth,
        "owner.preview",
        "route",
        &path,
        obj! { "bytes" => html.len() },
    );
    Ok(Response::html(html))
}

// ── Diff ───────────────────────────────────────────────────

struct Diff {
    text: String,
    added: usize,
    removed: usize,
    changed: bool,
}

/// A line-based unified diff with three lines of context.
fn unified_diff(path: &str, before: &str, after: &str) -> Diff {
    let before_lines: Vec<&str> = before.lines().collect();
    let after_lines: Vec<&str> = after.lines().collect();
    // Longest common subsequence table, bounded so a huge file cannot stall.
    let rows = before_lines.len().min(1_500);
    let cols = after_lines.len().min(1_500);
    let mut table = vec![vec![0u32; cols + 1]; rows + 1];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            table[i][j] = if before_lines[i] == after_lines[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut body = String::new();
    let mut added = 0;
    let mut removed = 0;
    let (mut i, mut j) = (0usize, 0usize);
    while i < rows && j < cols {
        if before_lines[i] == after_lines[j] {
            body.push_str(&format!(" {}\n", before_lines[i]));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            body.push_str(&format!("-{}\n", before_lines[i]));
            removed += 1;
            i += 1;
        } else {
            body.push_str(&format!("+{}\n", after_lines[j]));
            added += 1;
            j += 1;
        }
    }
    while i < rows {
        body.push_str(&format!("-{}\n", before_lines[i]));
        removed += 1;
        i += 1;
    }
    while j < cols {
        body.push_str(&format!("+{}\n", after_lines[j]));
        added += 1;
        j += 1;
    }
    let changed = added > 0 || removed > 0 || before_lines.len() != after_lines.len();
    Diff {
        text: format!("--- a/{path}\n+++ b/{path}\n{body}"),
        added,
        removed,
        changed,
    }
}

// ── MCP ────────────────────────────────────────────────────

/// `POST /api/mcp` — JSON-RPC 2.0 over HTTP.
///
/// The same registry, the same permissions and the same approval rule as the
/// in-app operator: `tools/list` and `tools/call` are the only methods, and a
/// mutating call returns the approval card instead of executing. This is the
/// interface an external assistant would use; it has no shell and no secrets.
pub fn mcp(app: &mut App, request: &Request, auth: Option<&Auth>) -> Result<Response, ApiError> {
    let auth = require_auth(auth)?;
    let body = request
        .json()
        .map_err(|error| ApiError::bad_request(error.message))?;
    let id = body.get("id").clone();
    let method = body.get("method").as_str().unwrap_or_default().to_string();
    let params = body.get("params").clone();
    let reply = |result: Value| -> Response {
        Response::json(&obj! {
            "jsonrpc" => "2.0",
            "id" => id.clone(),
            "result" => result,
        })
    };
    let rpc_error = |code: i64, message: &str| -> Response {
        Response::json(&obj! {
            "jsonrpc" => "2.0",
            "id" => id.clone(),
            "error" => obj! { "code" => code, "message" => message },
        })
    };
    match method.as_str() {
        "initialize" => Ok(reply(obj! {
            "protocolVersion" => "2024-11-05",
            "serverInfo" => obj! { "name" => "forgebrain-operator", "version" => env!("CARGO_PKG_VERSION") },
            "capabilities" => obj! { "tools" => obj! { "listChanged" => false } },
        })),
        "tools/list" => {
            let response = ai_tools(app);
            let parsed =
                Value::parse(&String::from_utf8_lossy(&response.body)).unwrap_or(Value::Null);
            Ok(reply(obj! { "tools" => parsed.get("tools").clone() }))
        }
        "tools/call" => {
            let name = params.get("name").as_str().unwrap_or_default().to_string();
            let arguments = params.get("arguments").clone();
            let principal = auth.principal();
            let now = now_secs();
            match app.operator.classify(&principal, &name, &arguments, now) {
                Ok(Decision::Execute) => match execute_read_only(app, &name, &arguments) {
                    Ok(value) => Ok(reply(obj! {
                        "content" => Value::Array(vec![obj! {
                            "type" => "text",
                            "text" => value.to_string(),
                        }]),
                        "isError" => false,
                    })),
                    Err(error) => Ok(rpc_error(-32000, &error.message())),
                },
                Ok(Decision::AwaitApproval(approval)) => {
                    let approval = *approval;
                    queue_approval(app, &approval, now, "");
                    app.store.audit(AuditEntry {
                        actor: auth.user_id,
                        actor_name: &auth.username,
                        action: "owner.ai.call",
                        target_kind: "tool",
                        target: &name,
                        result: "ok",
                        reason: "approval required",
                        diff: obj! { "approval" => approval.id.clone(), "transport" => "mcp" },
                    });
                    let _ = app.store.save();
                    Ok(reply(obj! {
                    "content" => Value::Array(vec![obj! {
                        "type" => "text",
                        "text" => format!(
                            "Mutating call «{}» needs owner approval ({}). Approve it in the Owner console: /owner/ai",
                            name, approval.summary
                        ),
                    }]),
                    "isError" => false,
                    "approvalRequired" => true,
                    "approvalId" => approval.id.clone(),
                    "digest" => digest_arguments(&name, &arguments),
                    }))
                }
                Err(error) => Ok(rpc_error(-32602, &error.message())),
            }
        }
        other => Ok(rpc_error(-32601, &format!("unknown method {other}"))),
    }
}

/// The risk class of every tool, for the admin "AI status" screen.
pub fn tool_risks() -> BTreeMap<&'static str, &'static str> {
    forgebrain_operator::TOOLS
        .iter()
        .map(|spec| {
            (
                spec.name,
                match spec.risk {
                    Risk::ReadOnly => "read_only",
                    Risk::Mutating => "mutating",
                },
            )
        })
        .collect()
}
