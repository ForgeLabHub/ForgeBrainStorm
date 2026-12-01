//! Owner console HTTP API.
//!
//! Every route sits behind [`crate::middleware::auth::owner_middleware`], which
//! reads the role from the session cache, so an admin cannot reach it. The file
//! endpoints are a thin wrapper over [`crate::owner::files::Vault`]: the vault
//! owns the path rules and the backups, this module only shapes requests.

use axum::extract::{Query, State};
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;

use crate::error::{AppError, AppResult, ValidationError};
use crate::middleware::auth::{AuthContext, SessionCache};
use crate::AppState;

pub fn routes(session_cache: SessionCache) -> Router<AppState> {
    Router::new()
        .route("/status", get(status))
        .route("/files", get(list_or_read).post(write_file))
        .route("/files/patch", post(patch_file))
        .route("/backups", get(list_backups))
        .route("/backups/restore", post(restore_backup))
        .route_layer(middleware::from_fn(
            crate::middleware::auth::owner_middleware,
        ))
        .layer(Extension(session_cache))
}

/// The vault reports failures as plain strings; they are all path problems.
fn vault_error(message: String) -> AppError {
    AppError::Validation(ValidationError::new("path", message))
}

#[derive(Deserialize)]
struct PathQuery {
    #[serde(default)]
    path: String,
}

async fn status(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "ok": true,
        "code_edit": state.vault.enabled(),
        "root": state.vault.root().to_string_lossy(),
    }))
}

/// `GET /api/owner/files?path=` — a directory listing, or the file itself.
async fn list_or_read(
    State(state): State<AppState>,
    Query(query): Query<PathQuery>,
) -> AppResult<impl IntoResponse> {
    let path = query.path.trim();
    let listing = state.vault.list(path).map_err(vault_error)?;
    if listing["kind"] == "file" {
        return Ok(Json(state.vault.read(path).map_err(vault_error)?));
    }
    Ok(Json(listing))
}

#[derive(Deserialize)]
struct WriteInput {
    path: String,
    content: String,
}

async fn write_file(
    Extension(auth): Extension<AuthContext>,
    State(state): State<AppState>,
    Json(input): Json<WriteInput>,
) -> AppResult<impl IntoResponse> {
    let result = state
        .vault
        .write(&input.path, &input.content)
        .map_err(vault_error)?;
    crate::services::audit::log(
        state.db.pool(),
        auth.user_id,
        &auth.username,
        "owner_write",
        &input.path,
        &format!("{} bytes", input.content.len()),
    )
    .await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
struct PatchInput {
    path: String,
    search: String,
    replace: String,
}

async fn patch_file(
    Extension(auth): Extension<AuthContext>,
    State(state): State<AppState>,
    Json(input): Json<PatchInput>,
) -> AppResult<impl IntoResponse> {
    let result = state
        .vault
        .patch(&input.path, &input.search, &input.replace)
        .map_err(vault_error)?;
    crate::services::audit::log(
        state.db.pool(),
        auth.user_id,
        &auth.username,
        "owner_patch",
        &input.path,
        &format!("{} chars replaced", input.replace.len()),
    )
    .await?;
    Ok(Json(result))
}

async fn list_backups(State(state): State<AppState>) -> AppResult<impl IntoResponse> {
    Ok(Json(state.vault.backups().map_err(vault_error)?))
}

#[derive(Deserialize)]
struct RestoreInput {
    backup: String,
}

async fn restore_backup(
    Extension(auth): Extension<AuthContext>,
    State(state): State<AppState>,
    Json(input): Json<RestoreInput>,
) -> AppResult<impl IntoResponse> {
    let result = state.vault.restore(&input.backup).map_err(vault_error)?;
    crate::services::audit::log(
        state.db.pool(),
        auth.user_id,
        &auth.username,
        "owner_restore",
        &input.backup,
        "",
    )
    .await?;
    Ok(Json(result))
}
