//! Profile routes: the player's own card and their game history.

use axum::extract::{Query, State};
use axum::middleware;
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::middleware::auth::{auth_middleware, AuthContext};
use crate::services::history;
use crate::AppState;

/// Themes the client knows how to render; anything else is rejected so a stale
/// or hand-written request cannot leave a player with a blank UI.
const THEMES: [&str; 6] = ["dark", "light", "midnight", "sunset", "forest", "ocean"];
const BIO_MAX: usize = 280;
const AVATAR_MAX: usize = 512;
const COUNTRY_MAX: usize = 2;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_profile).put(update_profile))
        .route("/games", get(list_games))
        .route_layer(middleware::from_fn(auth_middleware))
}

#[derive(Debug, Deserialize)]
struct GamesQuery {
    limit: Option<i64>,
}

async fn list_games(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Query(query): Query<GamesQuery>,
) -> AppResult<impl axum::response::IntoResponse> {
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let games = history::recent_games(state.db.pool(), auth.user_id, limit).await?;
    Ok(Json(serde_json::json!({ "ok": true, "games": games })))
}

#[derive(sqlx::FromRow)]
struct ProfileRow {
    username: String,
    xp: i64,
    coins: i32,
    games_played: i32,
    wins: i32,
    total_score: i64,
    bio: String,
    country: String,
    theme: String,
    avatar: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn fetch_profile(pool: &sqlx::PgPool, user_id: i64) -> AppResult<serde_json::Value> {
    let row = sqlx::query_as::<_, ProfileRow>(
        "SELECT u.username, u.xp, u.coins, u.games_played, u.wins, \
         COALESCE(l.total_score, 0) AS total_score, u.bio, u.country, u.theme, \
         u.avatar, u.created_at \
         FROM users u LEFT JOIN leaderboard l ON l.user_id = u.id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Пользователь не найден".into()))?;

    let level = ((row.xp as f64 / 100.0).sqrt().floor() as i32).max(1);
    let win_rate = if row.games_played > 0 {
        f64::from(row.wins) / f64::from(row.games_played)
    } else {
        0.0
    };

    Ok(serde_json::json!({
        "username": row.username,
        "xp": row.xp,
        "coins": row.coins,
        "games_played": row.games_played,
        "wins": row.wins,
        "total_score": row.total_score,
        "level": level,
        "win_rate": (win_rate * 1000.0).round() / 1000.0,
        "bio": row.bio,
        "country": row.country,
        "theme": row.theme,
        "avatar": row.avatar,
        "created_at": row.created_at,
    }))
}

async fn get_profile(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> AppResult<impl axum::response::IntoResponse> {
    let profile = fetch_profile(state.db.pool(), auth.user_id).await?;
    Ok(Json(serde_json::json!({ "ok": true, "profile": profile })))
}

#[derive(Debug, Deserialize)]
struct UpdateProfileInput {
    bio: Option<String>,
    country: Option<String>,
    theme: Option<String>,
    avatar: Option<String>,
}

fn validate_text(value: &str, field: &str, max: usize) -> AppResult<String> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max {
        return Err(AppError::BadRequest(format!(
            "Поле {field} длиннее {max} символов"
        )));
    }
    Ok(trimmed.to_string())
}

async fn update_profile(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(input): Json<UpdateProfileInput>,
) -> AppResult<impl axum::response::IntoResponse> {
    if let Some(theme) = input.theme.as_deref() {
        if !THEMES.contains(&theme) {
            return Err(AppError::BadRequest("Неизвестная тема".into()));
        }
    }

    let bio = input
        .bio
        .as_deref()
        .map(|value| validate_text(value, "bio", BIO_MAX))
        .transpose()?;
    let country = input
        .country
        .as_deref()
        .map(|value| validate_text(value, "country", COUNTRY_MAX))
        .transpose()?;
    let avatar = input
        .avatar
        .as_deref()
        .map(|value| validate_text(value, "avatar", AVATAR_MAX))
        .transpose()?;

    sqlx::query(
        "UPDATE users SET \
         bio = COALESCE($2, bio), \
         country = COALESCE($3, country), \
         theme = COALESCE($4, theme), \
         avatar = COALESCE($5, avatar) \
         WHERE id = $1",
    )
    .bind(auth.user_id)
    .bind(bio)
    .bind(country)
    .bind(input.theme.as_deref())
    .bind(avatar)
    .execute(state.db.pool())
    .await?;

    let profile = fetch_profile(state.db.pool(), auth.user_id).await?;
    Ok(Json(serde_json::json!({ "ok": true, "profile": profile })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_text_trims_and_counts_characters() {
        assert_eq!(validate_text("  привет  ", "bio", 6).unwrap(), "привет");
        assert!(validate_text("привет!", "bio", 6).is_err());
    }

    #[test]
    fn only_known_themes_pass_the_guard() {
        assert!(THEMES.contains(&"midnight"));
        assert!(!THEMES.contains(&"Midnight"));
    }
}
