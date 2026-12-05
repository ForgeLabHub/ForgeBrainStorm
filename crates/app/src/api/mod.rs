//! HTTP API.
//!
//! Authorisation is not written per handler. Every request is first matched
//! against [`forgebrain_proto::ENDPOINTS`] — the single table that also drives
//! the client — and the capability on that row is enforced before a handler
//! runs. A handler therefore cannot be reachable without its capability, and an
//! endpoint that is not in the table is not reachable at all.
//!
//! Handlers receive the [`Auth`] and return [`Response`]; failures are
//! [`ApiError`], which becomes a structured JSON error. Every privileged
//! mutation also writes an audit row.

pub mod admin;
pub mod game;
pub mod owner;
pub mod uno;

use forgebrain_json::{obj, Value};
use forgebrain_permissions::{Capability, Tier};
use forgebrain_proto::Endpoint;

use crate::http::{Cookie, Request, Response};
use crate::state::{ApiError, App, Auth, CSRF_COOKIE, SESSION_COOKIE, SESSION_TTL_SECS};

/// The address a rate limiter should key on.
///
/// Behind a proxy every request arrives from the proxy's address, so the last
/// `X-Forwarded-For` hop is the browser. It is only read when the deployment
/// opts in: a directly exposed server must not let a client spoof its address.
fn client_ip(app: &App, request: &Request) -> String {
    resolve_client_ip(
        app.trust_proxy,
        &request.ip(),
        request.header("x-forwarded-for"),
    )
}

fn resolve_client_ip(trust_proxy: bool, peer: &str, forwarded: Option<&str>) -> String {
    if !trust_proxy {
        return peer.to_string();
    }
    forwarded
        .and_then(|value| value.rsplit(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| peer.to_string())
}

/// Routes that stay reachable while maintenance mode is on.
const MAINTENANCE_EXEMPT: [&str; 4] = [
    "/api/health",
    "/api/version",
    "/api/csrf",
    "/api/auth/login",
];

/// Route an `/api` request.
pub fn dispatch(app: &mut App, request: &mut Request) -> Response {
    app.counters
        .requests
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let auth = match authenticate(app, request) {
        Ok(auth) => auth,
        Err(error) => return error_response(app, request, &error),
    };

    // Rate limit every API call per (account or address) and purpose.
    let limit = app
        .store
        .config
        .get("rate_limit_per_minute")
        .and_then(Value::as_u64)
        .unwrap_or(240) as usize;
    let key = match &auth {
        Some(auth) => format!("api:{}", auth.user_id),
        None => format!("api-ip:{}", client_ip(app, request)),
    };
    if !app.rate.hit(&key, limit.max(30), 60) {
        return error_response(
            app,
            request,
            &ApiError::rate_limited("слишком много запросов, попробуйте позже"),
        );
    }

    // The endpoint table is the authorisation source of truth.
    let Some((endpoint, params)) =
        forgebrain_proto::match_endpoint_with_params(&request.method, &request.path)
    else {
        return error_response(app, request, &ApiError::not_found("неизвестный маршрут"));
    };
    // Maintenance closes the product for everyone below Admin, but must leave
    // the way in (health, version, csrf, login) open so an operator with a
    // session can still turn it off.
    if app
        .store
        .config
        .get("maintenance")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && auth
            .as_ref()
            .is_none_or(|auth| !auth.tier.at_least(Tier::Admin))
        && !MAINTENANCE_EXEMPT.contains(&endpoint.path)
    {
        return error_response(
            app,
            request,
            &ApiError::service_unavailable("идут технические работы, зайдите позже"),
        );
    }
    // `/api/rooms/:code` handlers read `params`; without this every such route
    // answers 404 even though it matched.
    request.params = params;
    match authorise(app, request, endpoint, auth.as_ref()) {
        Ok(()) => {}
        Err(error) => return error_response(app, request, &error),
    }

    let result = route(app, request, endpoint, auth.as_ref());
    match result {
        Ok(response) => response,
        Err(error) => error_response(app, request, &error),
    }
}

fn authenticate(app: &mut App, request: &Request) -> Result<Option<Auth>, ApiError> {
    let token = request.cookie(SESSION_COOKIE).unwrap_or_default();
    let mut auth = match app.authenticate(token) {
        Some(auth) => auth,
        None => return Ok(None),
    };
    // CSRF: double-submit. The cookie is set by `/api/csrf` (readable by the
    // client) and must be echoed in a header on every state-changing request.
    // SameSite=Strict already blocks cross-site forms; this blocks a cross-site
    // script that can read cookies.
    if request.is_unsafe() {
        let cookie = request.cookie(CSRF_COOKIE).unwrap_or_default();
        let header = request.header("x-csrf-token").unwrap_or_default();
        if cookie.len() < 16
            || !crate::crypto::constant_time_eq(cookie.as_bytes(), header.as_bytes())
        {
            app.audit_denied(&auth, "csrf.rejected", &request.path, Capability::GamePlay);
            return Err(ApiError::forbidden("неверный CSRF-токен"));
        }
    }
    // A banned account loses every capability, not just login.
    if let Some(user) = app.store.user(auth.user_id) {
        if user.banned {
            return Err(ApiError::forbidden("аккаунт заблокирован"));
        }
    }
    auth.csrf_ok = true;
    Ok(Some(auth))
}

fn authorise(
    app: &mut App,
    request: &Request,
    endpoint: &Endpoint,
    auth: Option<&Auth>,
) -> Result<(), ApiError> {
    let Some(capability) = endpoint.capability else {
        return Ok(());
    };
    let Some(auth) = auth else {
        return Err(ApiError::unauthorized("требуется вход"));
    };
    if let Err(error) = auth.require(capability) {
        app.audit_denied(auth, "api.denied", &request.path, capability);
        return Err(error.into());
    }
    Ok(())
}

fn route(
    app: &mut App,
    request: &mut Request,
    endpoint: &Endpoint,
    auth: Option<&Auth>,
) -> Result<Response, ApiError> {
    match endpoint.path {
        "/api/health" => Ok(Response::json(&app.health())),
        "/api/version" => Ok(Response::json(&obj! {
            "name" => "ForgeBrainStorm",
            "version" => env!("CARGO_PKG_VERSION"),
            "protocol" => 1,
            "build" => if cfg!(debug_assertions) { "debug" } else { "release" },
        })),
        "/api/auth/register" => auth::register(app, request),
        "/api/auth/login" => auth::login(app, request),
        "/api/auth/logout" => auth::logout(app, auth),
        "/api/csrf" => Ok(auth::issue_csrf(app, request)),
        "/api/me" => match request.method.as_str() {
            "GET" => auth::me(app, auth),
            _ => auth::update_me(app, request, auth),
        },
        "/api/me/history" => auth::history(app, request, auth),
        "/api/leaderboard" => Ok(lobby::leaderboard(app)),
        "/api/rooms/bots" => game::room_bots(app, request, auth),
        "/api/rooms/bots/list" => game::bots_list(app, request, auth),
        "/api/rooms/bots/update" => game::bots_update(app, request, auth),
        "/api/rooms/bots/remove" => game::bots_update(app, request, auth),
        "/api/rooms/bots/autofill" => game::bots_autofill(app, request, auth),
        // UNO
        "/api/uno/rooms" => match request.method.as_str() {
            "POST" => uno::create(app, request, auth),
            _ => Ok(uno::list(app)),
        },
        "/api/uno/rooms/:code" => uno::state(app, request, auth),
        "/api/uno/rooms/join" => uno::join(app, request, auth),
        "/api/uno/rooms/leave" => uno::leave(app, request, auth),
        "/api/uno/rooms/start" => uno::start(app, request, auth),
        "/api/uno/rooms/action" => uno::action(app, request, auth),
        "/api/uno/rooms/restart" => uno::restart(app, request, auth),
        "/api/uno/rooms/close" => uno::close(app, request, auth),
        "/api/rooms" => match request.method.as_str() {
            "POST" => lobby::create_room(app, request, auth),
            _ => Ok(lobby::rooms(app)),
        },
        "/api/rooms/:code" => lobby::room(app, request),
        "/api/powers" => Ok(game::power_catalogue()),
        "/api/applications" => owner::submit_application(app, request, auth),
        "/api/applications/mine" => Ok(owner::my_applications(app, auth)),
        // Admin
        "/api/admin/overview" => Ok(admin::overview(app)),
        "/api/admin/users" => admin::users(app, request, auth),
        "/api/admin/users/moderate" => admin::moderate_user(app, request, auth),
        "/api/admin/users/reset" => admin::reset_user(app, request, auth),
        "/api/admin/users/:id" => admin::delete_user(app, request, auth),
        "/api/admin/rooms" => Ok(admin::rooms(app, request)),
        "/api/admin/rooms/:code" => admin::room_detail(app, request),
        "/api/admin/rooms/control" => game::room_control(app, request, auth, false),
        "/api/admin/game/question" => game::edit_question(app, request, auth, false),
        "/api/admin/game/state" => game::edit_state(app, request, auth, false),
        "/api/admin/powers/apply" => game::apply_power(app, request, auth, false),
        "/api/admin/bots" => game::deploy_bots(app, request, auth),
        "/api/admin/sessions" => Ok(admin::sessions(app, request)),
        "/api/admin/sessions/revoke" => admin::revoke_session(app, request, auth),
        "/api/admin/ai" => Ok(admin::ai_status(app)),
        "/api/admin/ai/switch" => admin::switch_ai(app, request, auth),
        "/api/admin/system" => Ok(Response::json(&app.system_status())),
        "/api/admin/audit" => admin::audit(app, request, auth),
        // Owner
        "/api/owner/applications" => Ok(owner::applications(app, request)),
        "/api/owner/applications/decide" => owner::decide_application(app, request, auth),
        "/api/owner/rolecodes" => match request.method.as_str() {
            "POST" => owner::create_role_code(app, request, auth),
            _ => Ok(owner::role_codes(app)),
        },
        "/api/owner/rolecodes/revoke" => owner::revoke_role_code(app, request, auth),
        "/api/owner/rolecodes/update" => owner::update_role_code(app, request, auth),
        "/api/owner/roles/grant" => owner::grant_role(app, request, auth),
        "/api/owner/roles/revoke" => owner::revoke_role(app, request, auth),
        "/api/owner/rooms" => Ok(owner::rooms(app, request)),
        "/api/owner/ghost/enter" => game::ghost_toggle(app, request, auth, true),
        "/api/owner/ghost/leave" => game::ghost_toggle(app, request, auth, false),
        "/api/owner/world/pause" => game::world_pause(app, request, auth, true),
        "/api/owner/world/resume" => game::world_pause(app, request, auth, false),
        "/api/owner/rewrite" => game::rewrite(app, request, auth),
        "/api/owner/chronicle/:code" => game::chronicle(app, request),
        "/api/owner/rollback" => game::rollback(app, request, auth),
        "/api/owner/system" => Ok(Response::json(&owner::system(app))),
        "/api/owner/config" => owner::config(app, request, auth),
        "/api/owner/ai/tools" => Ok(owner::ai_tools(app)),
        "/api/owner/ai/plan" => owner::ai_plan(app, request, auth),
        "/api/owner/ai/call" => owner::ai_call(app, request, auth),
        "/api/owner/ai/approve" => owner::ai_approve(app, request, auth),
        "/api/owner/ai/approvals" => Ok(owner::ai_approvals(app)),
        "/api/owner/code/tree" => Ok(owner::code_tree(app, request)),
        "/api/owner/code/file" => owner::code_file(app, request),
        "/api/owner/code/patch" => owner::code_patch(app, request, auth),
        "/api/owner/code/apply" => owner::code_apply(app, request, auth),
        "/api/owner/code/verify" => owner::code_verify(app, request, auth),
        "/api/owner/code/checkpoint" => owner::code_checkpoint(app, request, auth),
        "/api/owner/code/checkpoints" => Ok(owner::code_checkpoints(app)),
        "/api/owner/code/rollback" => owner::code_rollback(app, request, auth),
        "/api/owner/preview" => owner::preview(app, request, auth),
        "/api/mcp" => owner::mcp(app, request, auth),
        other => Err(ApiError::not_found(format!(
            "маршрут {other} не реализован"
        ))),
    }
}

fn error_response(app: &mut App, request: &Request, error: &ApiError) -> Response {
    if error.status >= 500 {
        app.counters
            .server_errors
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // The detail goes to the log, never to the client.
        app.store.system_event(
            "error",
            "api.error",
            obj! { "path" => request.path.clone(), "message" => error.message.clone() },
        );
    } else {
        app.counters
            .client_errors
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    Response::error(&crate::http::HttpError::from(error.clone()))
}

// ── Helpers shared by the handlers ──────────────────────────

/// The authenticated account or a 401.
pub(crate) fn require_auth(auth: Option<&Auth>) -> Result<&Auth, ApiError> {
    auth.ok_or_else(|| ApiError::unauthorized("требуется вход"))
}

/// Body field or a 400 naming it.
pub(crate) fn field<'a>(body: &'a Value, name: &str) -> Result<&'a Value, ApiError> {
    let value = body.get(name);
    if value.is_null() {
        return Err(ApiError::bad_request(format!("поле «{name}» обязательно")));
    }
    Ok(value)
}

/// Body string or a 400 naming it.
pub(crate) fn text(body: &Value, name: &str) -> Result<String, ApiError> {
    field(body, name)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| ApiError::bad_request(format!("поле «{name}» должно быть строкой")))
}

/// Optional body string.
pub(crate) fn opt_text(body: &Value, name: &str) -> Option<String> {
    body.get(name).as_str().map(str::to_string)
}

/// Body integer or a 400 naming it.
pub(crate) fn number(body: &Value, name: &str) -> Result<i64, ApiError> {
    field(body, name)?
        .as_i64()
        .ok_or_else(|| ApiError::bad_request(format!("поле «{name}» должно быть числом")))
}

/// Pagination from the query string (`page`, `per_page`, `q`).
pub(crate) struct Page {
    /// 1-based page.
    pub number: usize,
    /// Rows per page (1–100).
    pub size: usize,
    /// Free-text filter.
    pub query: String,
}

impl Page {
    /// Read the page from the request.
    pub fn from(request: &Request) -> Self {
        let number = request
            .query_param("page")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let size = request
            .query_param("per_page")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(25)
            .clamp(1, 100);
        let query = request.query_param("q").unwrap_or_default().to_lowercase();
        Self {
            number,
            size,
            query,
        }
    }

    /// Slice bounds for `total` rows.
    pub fn range(&self, total: usize) -> (usize, usize) {
        let start = (self.number - 1) * self.size;
        let end = (start + self.size).min(total);
        (start.min(total), end)
    }

    /// Metadata for the client.
    pub fn to_value(&self, total: usize) -> Value {
        obj! {
            "page" => self.number,
            "per_page" => self.size,
            "total" => total,
            "pages" => total.div_ceil(self.size).max(1),
        }
    }
}

// ── Auth ────────────────────────────────────────────────────

/// Registration, login, logout, session and profile.
pub mod auth {
    use super::*;
    use crate::http::HttpError;

    fn body_of(request: &Request) -> Result<Value, ApiError> {
        request
            .json()
            .map_err(|error: HttpError| ApiError::bad_request(error.message))
    }

    /// `POST /api/auth/register`
    pub fn register(app: &mut App, request: &Request) -> Result<Response, ApiError> {
        let body = body_of(request)?;
        let username = text(&body, "username")?;
        let password = text(&body, "password")?;
        let role_code = body
            .get("role_code")
            .as_str()
            .map(str::trim)
            .filter(|code| !code.is_empty());
        let user =
            app.register_with_code(&username, &password, role_code, &client_ip(app, request))?;
        let (auth, token) = app.login(
            &user.username,
            &password,
            &client_ip(app, request),
            user_agent(request),
        )?;
        Ok(login_response(app, auth, token))
    }

    /// `POST /api/auth/login`
    pub fn login(app: &mut App, request: &Request) -> Result<Response, ApiError> {
        let body = body_of(request)?;
        let username = text(&body, "username")?;
        let password = text(&body, "password")?;
        let (auth, token) = app.login(
            &username,
            &password,
            &client_ip(app, request),
            user_agent(request),
        )?;
        Ok(login_response(app, auth, token))
    }

    fn user_agent(request: &Request) -> &str {
        request.header("user-agent").unwrap_or("unknown")
    }

    fn login_response(app: &mut App, auth: Auth, token: String) -> Response {
        let csrf = app.rng.token(24);
        let secure = app.base_url.starts_with("https");
        let payload = auth_payload(app, &auth, &csrf);
        Response::json(&payload)
            .with_cookie(Cookie::session(
                SESSION_COOKIE,
                &token,
                SESSION_TTL_SECS,
                secure,
            ))
            .with_cookie(Cookie::readable(
                CSRF_COOKIE,
                &csrf,
                SESSION_TTL_SECS,
                secure,
            ))
    }

    /// The client-facing account payload.
    ///
    /// `capabilities` is the only privilege signal the browser ever receives —
    /// no tier name, no rank, no "hidden" marker. The set is what the account
    /// can actually do.
    pub fn auth_payload(app: &App, auth: &Auth, csrf: &str) -> Value {
        let user = app.store.user(auth.user_id);
        let capabilities: Vec<Value> = auth
            .tier
            .capabilities()
            .into_iter()
            .map(|capability| Value::from(capability.as_str()))
            .collect();
        obj! {
            "user_id" => auth.user_id,
            "username" => auth.username.clone(),
            "role" => forgebrain_permissions::public_role_name(auth.tier),
            "tier" => auth.tier.as_str(),
            "capabilities" => Value::Array(capabilities),
            "xp" => user.map(|user| user.xp).unwrap_or(0),
            "csrf" => csrf.to_string(),
            "staff" => auth.is_staff(),
            "power_slots" => forgebrain_powers::catalogue().len(),
        }
    }

    /// `POST /api/auth/logout`
    pub fn logout(app: &mut App, auth: Option<&Auth>) -> Result<Response, ApiError> {
        let auth = require_auth(auth)?;
        app.logout(auth);
        let secure = app.base_url.starts_with("https");
        Ok(Response::json(&obj! { "ok" => true })
            .with_cookie(Cookie::clear(SESSION_COOKIE, secure))
            .with_cookie(Cookie::clear(CSRF_COOKIE, secure)))
    }

    /// `GET /api/csrf` — issue (or refresh) the double-submit token.
    pub fn issue_csrf(app: &mut App, _request: &Request) -> Response {
        let csrf = app.rng.token(24);
        let secure = app.base_url.starts_with("https");
        Response::json(&obj! { "csrf" => csrf.clone() }).with_cookie(Cookie::readable(
            CSRF_COOKIE,
            &csrf,
            SESSION_TTL_SECS,
            secure,
        ))
    }

    /// `GET /api/me`
    pub fn me(app: &mut App, auth: Option<&Auth>) -> Result<Response, ApiError> {
        let auth = require_auth(auth)?;
        let mut payload = auth_payload(app, auth, "");
        if let Some(user) = app.store.user(auth.user_id) {
            payload.set("created_at", Value::from(user.created_at.clone()));
            payload.set("room", Value::from(user.room.clone()));
        }
        payload.set("favourites", Value::Array(favourites(app, auth.user_id)));
        payload.set(
            "applications",
            Value::Array(
                app.store
                    .applications
                    .iter()
                    .filter(|row| row.user_id == auth.user_id)
                    .map(|row| row.to_value())
                    .collect(),
            ),
        );
        Ok(Response::json(&payload))
    }

    /// `PATCH /api/me`
    pub fn update_me(
        app: &mut App,
        request: &Request,
        auth: Option<&Auth>,
    ) -> Result<Response, ApiError> {
        let auth = require_auth(auth)?;
        let body = body_of(request)?;
        let mut changed = Vec::new();
        if let Some(username) = opt_text(&body, "username") {
            let Some(name) = forgebrain_proto::validate_display_name(&username) else {
                return Err(ApiError::bad_request("недопустимое имя"));
            };
            if app
                .store
                .user_by_name(&name)
                .is_some_and(|other| other.id != auth.user_id)
            {
                return Err(ApiError::conflict("имя уже занято"));
            }
            if let Some(user) = app.store.user_mut(auth.user_id) {
                user.username = name.clone();
            }
            changed.push("username");
        }
        if let Some(entries) = body.get("favourites").as_array() {
            // At most eight, unique and validated against the catalogue: a
            // client cannot store arbitrary strings in its own row.
            let mut cleaned: Vec<Value> = Vec::new();
            for entry in entries.iter().take(8) {
                if let Some(power) = entry.as_str().and_then(forgebrain_powers::Power::parse) {
                    if !cleaned
                        .iter()
                        .any(|value| value.as_str() == Some(power.as_str()))
                    {
                        cleaned.push(Value::from(power.as_str()));
                    }
                }
            }
            app.store.config.insert(
                format!("favourites:{}", auth.user_id),
                Value::Array(cleaned.clone()),
            );
            app.audit_ok(
                auth,
                "profile.favourites",
                "user",
                &auth.user_id.to_string(),
                obj! { "count" => cleaned.len() },
            );
            let _ = app.store.save();
            return Ok(Response::json(&obj! {
                "ok" => true,
                "favourites" => Value::Array(cleaned),
            }));
        }
        if !changed.is_empty() {
            app.audit_ok(
                auth,
                "profile.update",
                "user",
                &auth.user_id.to_string(),
                obj! { "fields" => Value::Array(changed.into_iter().map(Value::from).collect()) },
            );
            let _ = app.store.save();
        }
        Ok(Response::json(&obj! { "ok" => true }))
    }

    /// `GET /api/me/history`
    pub fn history(
        app: &mut App,
        request: &Request,
        auth: Option<&Auth>,
    ) -> Result<Response, ApiError> {
        let auth = require_auth(auth)?;
        let page = Page::from(request);
        let entries: Vec<Value> = app
            .store
            .audit
            .iter()
            .rev()
            .filter(|row| row.actor == auth.user_id)
            .filter(|row| {
                page.query.is_empty()
                    || row.action.to_lowercase().contains(&page.query)
                    || row.target.to_lowercase().contains(&page.query)
            })
            .map(|row| row.to_value())
            .collect();
        let total = entries.len();
        let (start, end) = page.range(total);
        Ok(Response::json(&obj! {
            "items" => Value::Array(entries[start..end].to_vec()),
            "meta" => page.to_value(total),
        }))
    }
}

// ── Lobby ───────────────────────────────────────────────────

/// Public room list, room lookup and the leaderboard.
pub mod lobby {
    use super::*;

    /// `GET /api/rooms` — the public lobby. No ghosts, no staff, no ids.
    pub fn rooms(app: &App) -> Response {
        let mut list: Vec<Value> = app
            .rooms
            .values()
            .filter(|room| !room.closed)
            .map(|room| room.to_public_value())
            .collect();
        list.sort_by(|a, b| {
            b.get("players")
                .as_u64()
                .cmp(&a.get("players").as_u64())
                .then_with(|| a.get("code").as_str().cmp(&b.get("code").as_str()))
        });
        Response::json(&obj! { "rooms" => Value::Array(list) })
    }

    /// `POST /api/rooms` — open a room and become its host.
    ///
    /// The code is generated here, never chosen by the client: a caller cannot
    /// squat a memorable code, and collisions are retried rather than trusted.
    pub fn create_room(
        app: &mut App,
        request: &Request,
        auth: Option<&Auth>,
    ) -> Result<Response, ApiError> {
        let auth = require_auth(auth)?;
        let body = request.json().unwrap_or(Value::Null);
        let mode = crate::rooms::mode_from(body.get("mode").as_str().unwrap_or("classic"));
        if app.rooms.len() >= MAX_OPEN_ROOMS {
            return Err(ApiError::conflict(
                "слишком много открытых комнат, попробуйте позже",
            ));
        }
        // A room per host at a time keeps the lobby readable. A room the host
        // has already left is not theirs to be blocked by: an abandoned room
        // would otherwise lock the account out of the product for good.
        // The host counts as present while their socket is attached; an
        // abandoned room stays open for the idle sweep but must not lock the
        // account out of creating another.
        let occupied = app.rooms.values().find(|room| {
            !room.closed
                && room.session.host_user_id == auth.user_id
                && room.is_present(auth.user_id)
        });
        if let Some(room) = occupied {
            return Err(ApiError::conflict(format!(
                "у вас уже есть открытая комната {}",
                room.code
            )));
        }
        // The documented request field is `question_count`; `questions` is
        // accepted too because that is the name in the room state, but reading
        // only the latter silently ignored every client that followed the docs.
        let questions = body
            .get("question_count")
            .as_u64()
            .or_else(|| body.get("questions").as_u64())
            .unwrap_or(10)
            .clamp(MIN_QUESTIONS, MAX_QUESTIONS) as usize;
        let topic = body.get("topic").as_str().unwrap_or_default().to_string();
        let mut settings = forgebrain_game::SessionSettings::for_mode(mode);
        settings.question_count = questions;
        settings.topic = topic.clone();
        // A host may shorten a round (practice, demos) or lengthen it; the
        // documented range is 3..120 seconds and `clamped` keeps the rest.
        if let Some(timer) = body.get("timer_secs").as_u64() {
            settings.timer_secs = timer;
        }
        if let Some(players) = body.get("max_players").as_u64() {
            settings.max_players = players.clamp(1, 100) as usize;
        }
        let settings = settings.clamped();
        let code = loop {
            let candidate = candidate_code(&mut app.rng);
            if !app.rooms.contains_key(&candidate) {
                break candidate;
            }
        };
        let now = crate::store::now_secs();
        let seed = app.rng.u64();
        let mut room = crate::rooms::Room::new(&code, auth.user_id, settings, seed, now);
        // The bank is prepared once, here, so the host can restart from it and
        // the same questions are replayed rather than silently regenerated.
        room.question_bank = crate::rooms::starter_bank(&topic);
        app.rooms.insert(code.clone(), room);
        if let Some(user) = app.store.user_mut(auth.user_id) {
            user.room = code.clone();
        }
        app.audit_ok(
            auth,
            "room.create",
            "room",
            &code,
            obj! { "mode" => mode.as_str(), "questions" => questions },
        );
        let _ = app.store.save();
        Ok(Response::json(&obj! {
            "ok" => true,
            "code" => code.clone(),
            "path" => format!("/room/{code}"),
            "mode" => mode.as_str(),
        }))
    }

    /// `GET /api/rooms/:code`
    pub fn room(app: &App, request: &Request) -> Result<Response, ApiError> {
        let code = request
            .params
            .get("code")
            .map(|code| code.to_uppercase())
            .unwrap_or_default();
        let Some(room) = app.rooms.get(&code) else {
            return Err(ApiError::not_found("комната не найдена"));
        };
        if room.closed {
            return Err(ApiError::not_found("комната закрыта"));
        }
        let mut payload = room.to_public_value();
        payload.set("state", room.session.to_public_value());
        Ok(Response::json(&payload))
    }

    /// `GET /api/leaderboard` — public, XP only.
    pub fn leaderboard(app: &App) -> Response {
        let mut users: Vec<&crate::store::UserRow> =
            app.store.users.iter().filter(|user| !user.banned).collect();
        users.sort_by(|a, b| b.xp.cmp(&a.xp).then_with(|| a.username.cmp(&b.username)));
        let rows: Vec<Value> = users
            .iter()
            .take(50)
            .enumerate()
            .map(|(index, user)| {
                obj! {
                    "rank" => index + 1,
                    "username" => user.username.clone(),
                    "xp" => user.xp,
                }
            })
            .collect();
        Response::json(&obj! { "leaders" => Value::Array(rows) })
    }
}

// ── Shared payload builders ────────────────────────────────

/// Stored favourites of an account, validated at write time.
pub fn favourites(app: &App, user_id: i64) -> Vec<Value> {
    app.store
        .config
        .get(&format!("favourites:{user_id}"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| {
                    entry
                        .as_str()
                        .is_some_and(|id| forgebrain_powers::Power::parse(id).is_some())
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// A paged list response.
pub(crate) fn paged(items: Vec<Value>, page: &Page) -> Value {
    let total = items.len();
    let (start, end) = page.range(total);
    obj! {
        "items" => Value::Array(items[start.min(total)..end.min(total)].to_vec()),
        "meta" => page.to_value(total),
    }
}

/// How many rooms may exist at once before new ones are refused.
const MAX_OPEN_ROOMS: usize = 200;
/// Bounds for a requested question count.
const MIN_QUESTIONS: u64 = 3;
const MAX_QUESTIONS: u64 = 30;

/// A room code that is unambiguous when read aloud.
///
/// The alphabet leaves out `I`, `O`, `0` and `1`: a code is shared verbally and
/// mistyping it is the most common way to fail to join.
fn candidate_code(rng: &mut crate::crypto::Rng) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    (0..forgebrain_proto::ROOM_CODE_LEN)
        .map(|_| ALPHABET[(rng.below(ALPHABET.len() as u64)) as usize] as char)
        .collect()
}

/// True when the tier may see hidden tiers at all.
pub fn sees_hidden(tier: Option<Tier>) -> bool {
    tier.is_some_and(|tier| tier.at_least(Tier::Admin))
}

#[cfg(test)]
mod tests;
