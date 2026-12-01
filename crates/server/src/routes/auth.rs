//! Authentication routes: register, login, logout, current user.

use argon2::{PasswordHasher, PasswordVerifier};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use axum_extra::extract::cookie::Cookie;
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use validator::Validate;

use crate::config::Settings;
use crate::domain::role::Role;
use crate::error::{AppError, AppResult, ValidationError};
use crate::middleware::auth::{SessionCache, SESSION_COOKIE};
use crate::security::ClientIp;
use crate::services::audit;
use crate::AppState;

pub fn routes(state: AppState) -> Router<AppState> {
    let session_cache = state.session_cache.clone();
    // Only the endpoints that hash a password are throttled: `logout` and `me`
    // must keep working for a player who is already in a game.
    let credential = Router::new()
        .route("/register", post(register))
        .route("/login", post(login))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::auth_rate_limit,
        ));

    credential
        .route("/logout", post(logout))
        .route("/me", get(me))
        .layer(Extension(session_cache))
}

// ── DTOs ────────────────────────────────────────────────────

#[derive(Debug, Deserialize, Validate)]
struct RegisterInput {
    #[validate(length(min = 2, max = 20, message = "Имя: от 2 до 20 символов"))]
    username: String,
    #[validate(length(max = 128, message = "Пароль: от 12 до 128 символов"))]
    password: String,
}

/// Role a registration receives.
///
/// [`Role::Player`], unless the password is the deployment's `OWNER_CODE`: that
/// is the bootstrap path for a fresh install, and it is the only thing a request
/// body can do to get a hidden role. Everything else — cheater, admin, another
/// owner — is granted by an existing owner through `POST /api/admin/users/role`
/// or by an operator with direct database access. See `docs/roles.md`.
fn granted_role(settings: &Settings, password: &str) -> Role {
    if owner_code_matches(settings, password) {
        Role::Owner
    } else {
        Role::Player
    }
}

/// Constant-time comparison with the configured owner code.
fn owner_code_matches(settings: &Settings, password: &str) -> bool {
    codes_match(password, &settings.owner_code)
}

/// Constant-time comparison of a submitted password with the owner code.
///
/// A plain `==` stops at the first differing byte, and that timing difference is
/// enough to recover the code one character at a time over the network. An
/// unset code never matches — otherwise every empty submission would be an
/// owner.
fn codes_match(submitted: &str, configured: &str) -> bool {
    if configured.is_empty() {
        return false;
    }
    let (a, b) = (submitted.as_bytes(), configured.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Passwords must satisfy a floor: this is what stops a player from choosing a
/// guessable password for an account that later receives a hidden role.
fn password_floor_met(password: &str) -> bool {
    password.chars().count() >= 12
}

#[derive(Debug, Deserialize)]
struct LoginInput {
    username: String,
    password: String,
}

// ── Handlers ────────────────────────────────────────────────

async fn register(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    jar: CookieJar,
    Json(input): Json<RegisterInput>,
) -> AppResult<impl IntoResponse> {
    input
        .validate()
        .map_err(|e| AppError::Validation(ValidationError::new("username", e.to_string())))?;
    if !password_floor_met(&input.password) {
        return Err(AppError::Validation(ValidationError::new(
            "password",
            "Пароль: от 12 до 128 символов",
        )));
    }

    let role = granted_role(&state.settings, &input.password);

    let salt =
        argon2::password_hash::SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
    let argon2_hasher = argon2::Argon2::default();
    let hash = argon2_hasher
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("hash error: {e}")))?
        .to_string();

    let user_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, pwd_hash, role) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(&input.username)
    .bind(&hash)
    .bind(role.as_str())
    .fetch_one(state.db.pool())
    .await
    .map_err(|e: sqlx::Error| {
        if e.to_string().contains("duplicate") || e.to_string().contains("unique") {
            AppError::Conflict("Пользователь с таким именем уже существует".into())
        } else {
            AppError::Database(Box::new(e))
        }
    })?;

    let token = create_session(state.db.pool(), user_id, &ip).await?;
    let jar = set_session_cookie(jar, &token, &state);
    let user = fetch_user_response(state.db.pool(), user_id).await?;

    let mut response = (jar, Json(serde_json::json!({"ok": true, "user": user}))).into_response();
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}

async fn login(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    jar: CookieJar,
    Json(input): Json<LoginInput>,
) -> AppResult<impl IntoResponse> {
    let row =
        sqlx::query_as::<_, (i64, String)>("SELECT id, pwd_hash FROM users WHERE username = $1")
            .bind(&input.username)
            .fetch_optional(state.db.pool())
            .await?;

    let (user_id, stored_hash) = match row {
        Some(r) => r,
        None => return Err(AppError::InvalidCredentials),
    };

    let parsed = argon2::PasswordHash::new(&stored_hash)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("corrupt hash: {e}")))?;
    if argon2::Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed)
        .is_err()
    {
        return Err(AppError::InvalidCredentials);
    }

    // Signing in with the owner code promotes an existing account. Without this
    // an install whose owner already registered would have to be fixed with
    // direct database access.
    if owner_code_matches(&state.settings, &input.password) {
        let promoted =
            sqlx::query("UPDATE users SET role = 'owner' WHERE id = $1 AND role <> 'owner'")
                .bind(user_id)
                .execute(state.db.pool())
                .await?;
        if promoted.rows_affected() > 0 {
            state.session_cache.invalidate_user(user_id);
            audit::log(
                state.db.pool(),
                user_id,
                &input.username,
                "owner_code_login",
                &input.username,
                "promoted by owner code",
            )
            .await?;
        }
    }

    let token = create_session(state.db.pool(), user_id, &ip).await?;
    let jar = set_session_cookie(jar, &token, &state);
    let user = fetch_user_response(state.db.pool(), user_id).await?;

    Ok((jar, Json(serde_json::json!({"ok": true, "user": user}))))
}

async fn logout(State(state): State<AppState>, jar: CookieJar) -> impl IntoResponse {
    if let Some(cookie) = jar.get(SESSION_COOKIE) {
        let token = cookie.value();
        let _ = sqlx::query("UPDATE sessions SET revoked_at = NOW() WHERE token = $1")
            .bind(token)
            .execute(state.db.pool())
            .await;
        state.session_cache.invalidate(token);
    }
    let jar = jar.remove(Cookie::from(SESSION_COOKIE));
    (jar, Json(serde_json::json!({"ok": true})))
}

async fn me(
    Extension(cache): Extension<SessionCache>,
    State(state): State<AppState>,
    jar: CookieJar,
) -> AppResult<impl IntoResponse> {
    let token = jar
        .get(SESSION_COOKIE)
        .map(|c| c.value().to_string())
        .ok_or(AppError::Unauthorized)?;
    let ctx = cache.get_or_load(&token).await?;
    let user = fetch_user_response(state.db.pool(), ctx.user_id).await?;
    Ok(Json(
        serde_json::json!({"ok": true, "logged_in": true, "user": user}),
    ))
}

// ── Helpers ─────────────────────────────────────────────────

async fn create_session(pool: &sqlx::PgPool, user_id: i64, ip: &str) -> AppResult<String> {
    let token = uuid::Uuid::new_v4().to_string();
    // The column is `INET`, so a value Postgres cannot parse must not abort the
    // login: resolve it first and store NULL when it is not an address.
    let address = ip
        .trim()
        .parse::<std::net::IpAddr>()
        .ok()
        .map(|addr| addr.to_string());
    sqlx::query(
        "INSERT INTO sessions (token, user_id, ip_address, expires_at)
         VALUES ($1, $2, $3::inet, NOW() + INTERVAL '1 day')",
    )
    .bind(&token)
    .bind(user_id)
    .bind(address)
    .execute(pool)
    .await?;
    Ok(token)
}

/// Cross-site deployments (SPA on Vercel, API elsewhere) need `SameSite=None`
/// or the browser drops the session cookie on every request.
fn same_site_policy(value: &str) -> axum_extra::extract::cookie::SameSite {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => axum_extra::extract::cookie::SameSite::None,
        "lax" => axum_extra::extract::cookie::SameSite::Lax,
        _ => axum_extra::extract::cookie::SameSite::Strict,
    }
}

fn set_session_cookie(jar: CookieJar, token: &str, state: &AppState) -> CookieJar {
    let mut cookie = Cookie::build((SESSION_COOKIE, token.to_string()))
        .path("/")
        .http_only(true)
        .same_site(same_site_policy(&state.settings.session_cookie_samesite));
    if state.settings.session_cookie_secure {
        cookie = cookie.secure(true);
    }
    jar.add(cookie.build())
}

async fn fetch_user_response(pool: &sqlx::PgPool, user_id: i64) -> AppResult<serde_json::Value> {
    let row = sqlx::query_as::<_, (String, i64, i32, i32, i32, i64, String)>(
        "SELECT u.username, u.xp, u.coins, u.games_played, u.wins, \
         COALESCE(l.total_score, 0), u.role \
         FROM users u LEFT JOIN leaderboard l ON l.user_id = u.id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;

    let level = ((row.1 as f64 / 100.0).sqrt().floor() as i32).max(1);
    Ok(serde_json::json!({
        "username": row.0,
        "xp": row.1,
        "coins": row.2,
        "games_played": row.3,
        "wins": row.4,
        "total_score": row.5,
        "level": level,
        "role": row.6,
    }))
}

#[cfg(test)]
mod tests {
    use super::codes_match;

    #[test]
    fn an_unset_code_never_matches() {
        assert!(!codes_match("", ""));
        assert!(!codes_match("177817781778", ""));
    }

    #[test]
    fn the_exact_code_matches() {
        assert!(codes_match("177817781778", "177817781778"));
    }

    #[test]
    fn everything_else_is_rejected() {
        assert!(!codes_match("177817781777", "177817781778"));
        assert!(!codes_match("17781778177", "177817781778"));
        assert!(!codes_match("1778177817788", "177817781778"));
        assert!(!codes_match("177817781778 ", "177817781778"));
    }
}
