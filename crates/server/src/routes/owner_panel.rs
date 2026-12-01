//! Owner routes: Owner Control Center API.
//! 
//! All routes require Owner role (except some stats that Admin can see).
//! 
//! Dashboard:
//!   GET  /api/owner/dashboard          — System stats
//!   GET  /api/owner/dashboard/errors   — Recent errors
//! 
//! Applications:
//!   GET    /api/owner/applications              — List all applications
//!   GET    /api/owner/applications/stats         — Application statistics
//!   GET    /api/owner/applications/:id           — View application
//!   POST   /api/owner/applications/:id/approve   — Approve application
//!   POST   /api/owner/applications/:id/reject    — Reject application
//!   POST   /api/owner/applications/:id/revoke    — Revoke approved role
//! 
//! Rooms (Owner control):
//!   GET    /api/owner/rooms            — List all rooms
//!   GET    /api/owner/rooms/:id        — Room details
//!   POST   /api/owner/rooms/:id/join   — Enter room as Owner (Ghost Mode)
//!   DELETE /api/owner/rooms/:id/leave  — Leave room
//!   POST   /api/owner/rooms/:id/pause  — Pause game
//!   POST   /api/owner/rooms/:id/resume — Resume game
//!   POST   /api/owner/rooms/:id/kick   — Kick player
//!   POST   /api/owner/rooms/:id/end    — End game
//! 
//! Users:
//!   GET    /api/owner/users            — List users
//!   GET    /api/owner/users/:id        — User details
//!   POST   /api/owner/users/:id/assign-role  — Assign hidden role
//! 
//! System:
//!   GET    /api/owner/system/config    — System configuration
//!   GET    /api/owner/system/logs      — System logs
//!   GET    /api/owner/system/health    — Health check

use crate::error::{AppError, AppResult, ValidationError};
use crate::middleware::auth::AuthContext;
use crate::services::{applications, ghost, owner_dashboard};
use axum::{
    extract::{Path, Query, State},
    routing::{delete, get, post},
    Json, Router,
};
use forgebrainstorm_domain::{Permission, permissions};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::state::AppState;

pub fn routes_panel() -> Router<AppState> {
    Router::new()
        // Dashboard
        .route("/dashboard", get(get_dashboard))
        .route("/dashboard/errors", get(get_dashboard_errors))
        // Applications
        .route("/applications", get(list_applications))
        .route("/applications/stats", get(get_application_stats))
        .route("/applications/:id", get(get_application))
        .route("/applications/:id/approve", post(approve_application))
        .route("/applications/:id/reject", post(reject_application))
        .route("/applications/:id/revoke", post(revoke_application))
        // Rooms
        .route("/rooms", get(list_rooms))
        .route("/rooms/:id", get(get_room))
        .route("/rooms/:id/join", post(join_room))
        .route("/rooms/:id/leave", delete(leave_room))
        .route("/rooms/:id/pause", post(pause_game))
        .route("/rooms/:id/resume", post(resume_game))
        .route("/rooms/:id/kick", post(kick_player))
        .route("/rooms/:id/end", post(end_game))
        // Users
        .route("/users", get(list_users))
        .route("/users/:id", get(get_user))
        .route("/users/:id/assign-role", post(assign_role))
        // System
        .route("/system/config", get(get_config))
        .route("/system/logs", get(get_logs))
        .route("/system/health", get(get_health))
}

// ============================================================================
// Dashboard
// ============================================================================

#[derive(Debug, Serialize)]
struct DashboardResponse {
    stats: owner_dashboard::DashboardStats,
    server: owner_dashboard::ServerStatus,
}

async fn get_dashboard(
    State(state): State<AppState>,
    auth: AuthContext,
) -> AppResult<Json<DashboardResponse>> {
    let user = auth.require_user()?;
    
    // Owner or Admin can view dashboard
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view dashboard".to_string(),
        ));
    }
    
    let stats = owner_dashboard::get_stats(&state).await?;
    let server = owner_dashboard::get_server_status(&state).await?;
    
    Ok(Json(DashboardResponse { stats, server }))
}

#[derive(Debug, Serialize)]
struct DashboardErrorsResponse {
    errors: Vec<owner_dashboard::ErrorLogEntry>,
    total: usize,
}

#[derive(Debug, Deserialize)]
struct ErrorsQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn get_dashboard_errors(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ErrorsQuery>,
) -> AppResult<Json<DashboardErrorsResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view errors".to_string(),
        ));
    }
    
    let limit = query.limit.unwrap_or(50).min(100);
    let offset = query.offset.unwrap_or(0);
    
    let errors = owner_dashboard::get_recent_errors(&state.pool, limit, offset).await?;
    let total = errors.len();
    
    Ok(Json(DashboardErrorsResponse { errors, total }))
}

// ============================================================================
// Applications
// ============================================================================

#[derive(Debug, Deserialize)]
struct ApplicationsQuery {
    status: Option<String>,
    application_type: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize)]
struct ApplicationsResponse {
    applications: Vec<applications::ApplicationRow>,
    total: usize,
}

async fn list_applications(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ApplicationsQuery>,
) -> AppResult<Json<ApplicationsResponse>> {
    let user = auth.require_user()?;
    
    // Only Owner can list all applications
    if user.role != "owner" {
        return Err(AppError::Forbidden(
            "Only Owner can list all applications".to_string(),
        ));
    }
    
    let status = query.status.as_deref().map(|s| match s {
        "pending" => applications::ApplicationStatusFilter::Pending,
        "approved" => applications::ApplicationStatusFilter::Approved,
        "rejected" => applications::ApplicationStatusFilter::Rejected,
        "withdrawn" => applications::ApplicationStatusFilter::Withdrawn,
        "revoked" => applications::ApplicationStatusFilter::Revoked,
        _ => applications::ApplicationStatusFilter::All,
    });
    
    let filter = applications::ApplicationFilter {
        status,
        application_type: query.application_type,
        limit: query.limit,
        offset: query.offset,
        ..Default::default()
    };
    
    let apps = applications::list(&state.pool, filter).await?;
    let total = apps.len();
    
    Ok(Json(ApplicationsResponse {
        applications: apps,
        total,
    }))
}

async fn get_application_stats(
    State(state): State<AppState>,
    auth: AuthContext,
) -> AppResult<Json<applications::ApplicationStatsRow>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" {
        return Err(AppError::Forbidden(
            "Only Owner can view application stats".to_string(),
        ));
    }
    
    let stats = applications::stats(&state.pool).await?;
    Ok(Json(stats))
}

async fn get_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<applications::ApplicationRow>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" {
        return Err(AppError::Forbidden(
            "Only Owner can view application details".to_string(),
        ));
    }
    
    let app = applications::get(&state.pool, &id)
        .await?
        .ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;
    
    Ok(Json(app))
}

#[derive(Debug, Deserialize)]
struct ApproveRequest {
    notes: Option<String>,
}

async fn approve_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
    Json(body): Json<ApproveRequest>,
) -> AppResult<Json<applications::ApplicationRow>> {
    let user = auth.require_owner()?;
    
    let notes = body.notes.as_deref();
    let app = applications::approve(&state.pool, &id, user.user_id, &user.username, notes).await?;
    
    Ok(Json(app))
}

#[derive(Debug, Deserialize)]
struct RejectRequest {
    notes: Option<String>,
}

async fn reject_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
    Json(body): Json<RejectRequest>,
) -> AppResult<Json<applications::ApplicationRow>> {
    let user = auth.require_owner()?;
    
    let notes = body.notes.as_deref();
    let app = applications::reject(&state.pool, &id, user.user_id, &user.username, notes).await?;
    
    Ok(Json(app))
}

#[derive(Debug, Deserialize)]
struct RevokeRequest {
    notes: Option<String>,
}

async fn revoke_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
    Json(body): Json<RevokeRequest>,
) -> AppResult<Json<applications::ApplicationRow>> {
    let user = auth.require_owner()?;
    
    let notes = body.notes.as_deref();
    let app = applications::revoke(&state.pool, &id, user.user_id, &user.username, notes).await?;
    
    Ok(Json(app))
}

// ============================================================================
// Rooms (Owner Control)
// ============================================================================

#[derive(Debug, Deserialize)]
struct RoomsQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize)]
struct RoomsResponse {
    rooms: Vec<owner_dashboard::RoomInfo>,
    total: usize,
}

async fn list_rooms(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<RoomsQuery>,
) -> AppResult<Json<RoomsResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can list rooms".to_string(),
        ));
    }
    
    let limit = query.limit.unwrap_or(50).min(100);
    let offset = query.offset.unwrap_or(0);
    
    let rooms = owner_dashboard::list_rooms(&state.pool, &state.rooms, limit, offset).await?;
    let total = rooms.len();
    
    Ok(Json(RoomsResponse { rooms, total }))
}

#[derive(Debug, Serialize)]
struct RoomDetailResponse {
    room: owner_dashboard::RoomDetail,
}

async fn get_room(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<RoomDetailResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view room details".to_string(),
        ));
    }
    
    let room = owner_dashboard::get_room_detail(&state, &id).await?;
    
    Ok(Json(RoomDetailResponse { room }))
}

#[derive(Debug, Serialize)]
struct JoinRoomResponse {
    session_id: String,
    message: String,
}

async fn join_room(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<JoinRoomResponse>> {
    let user = auth.require_owner()?;
    
    // Start Ghost Mode session
    let session_id = ghost::start_session(
        &state.pool,
        user.user_id,
        &user.username,
        &id,
    )
    .await?;
    
    // Log to audit
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "ghost_mode_enter",
        &format!("room:{}", id),
        &format!("Started Ghost Mode session {}", session_id),
    )
    .await?;
    
    Ok(Json(JoinRoomResponse {
        session_id,
        message: "Entered Ghost Mode. You are now observing anonymously.".to_string(),
    }))
}

async fn leave_room(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let user = auth.require_owner()?;
    
    // End Ghost Mode session
    ghost::end_session(&state.pool, user.user_id, &id).await?;
    
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "ghost_mode_leave",
        &format!("room:{}", id),
        "Left Ghost Mode",
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": "Left Ghost Mode"
    })))
}

#[derive(Debug, Deserialize)]
struct PauseRequest {
    reason: Option<String>,
}

async fn pause_game(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
    Json(body): Json<PauseRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let user = auth.require_owner()?;
    
    // Get room
    let rooms = state.rooms.lock().await;
    let room = rooms.get(&id).ok_or_else(|| AppError::NotFound("Room not found".to_string()))?;
    
    // Pause the round timer
    // TODO: Implement actual pause logic in RoomService
    
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "game_pause",
        &format!("room:{}", id),
        body.reason.as_deref().unwrap_or("Paused by Owner"),
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": "Game paused"
    })))
}

async fn resume_game(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let user = auth.require_owner()?;
    
    // Resume the round timer
    // TODO: Implement actual resume logic in RoomService
    
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "game_resume",
        &format!("room:{}", id),
        "Resumed by Owner",
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": "Game resumed"
    })))
}

#[derive(Debug, Deserialize)]
struct KickRequest {
    player_session_id: String,
    reason: Option<String>,
}

async fn kick_player(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
    Json(body): Json<KickRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let user = auth.require_owner()?;
    
    // TODO: Implement kick logic in RoomService
    // This should:
    // 1. Find the player by session_id
    // 2. Remove them from the room
    // 3. Broadcast kick event
    // 4. Return their coins to them
    
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "kick_player",
        &format!("room:{},session:{}", id, body.player_session_id),
        body.reason.as_deref().unwrap_or("Kicked by Owner"),
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": "Player kicked"
    })))
}

async fn end_game(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let user = auth.require_owner()?;
    
    // TODO: Implement end game logic in RoomService
    // This should:
    // 1. Stop the current round
    // 2. Calculate final scores
    // 3. Distribute rewards
    // 4. End the game
    
    crate::services::audit::log(
        &state.pool,
        user.user_id,
        &user.username,
        "end_game",
        &format!("room:{}", id),
        "Game ended by Owner",
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": "Game ended"
    })))
}

// ============================================================================
// Users
// ============================================================================

#[derive(Debug, Deserialize)]
struct UsersQuery {
    search: Option<String>,
    role: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize)]
struct UsersResponse {
    users: Vec<owner_dashboard::UserInfo>,
    total: usize,
}

async fn list_users(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<UsersQuery>,
) -> AppResult<Json<UsersResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can list users".to_string(),
        ));
    }
    
    let limit = query.limit.unwrap_or(50).min(100);
    let offset = query.offset.unwrap_or(0);
    
    let users = owner_dashboard::list_users(&state.pool, query.search.as_deref(), query.role.as_deref(), limit, offset).await?;
    let total = users.len();
    
    Ok(Json(UsersResponse { users, total }))
}

#[derive(Debug, Serialize)]
struct UserDetailResponse {
    user: owner_dashboard::UserDetail,
}

async fn get_user(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<i64>,
) -> AppResult<Json<UserDetailResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view user details".to_string(),
        ));
    }
    
    let user_detail = owner_dashboard::get_user_detail(&state.pool, id).await?;
    
    Ok(Json(UserDetailResponse { user: user_detail }))
}

#[derive(Debug, Deserialize)]
struct AssignRoleRequest {
    role: String,
    reason: String,
}

async fn assign_role(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(user_id): Path<i64>,
    Json(body): Json<AssignRoleRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let actor = auth.require_owner()?;
    
    // Validate role
    if !["player", "cheater", "admin"].contains(&body.role.as_str()) {
        return Err(AppError::Validation(ValidationError::new(
            "role",
            "Must be 'player', 'cheater', or 'admin'",
        )));
    }
    
    if body.reason.len() < 10 {
        return Err(AppError::Validation(ValidationError::new(
            "reason",
            "Reason must be at least 10 characters",
        )));
    }
    
    // Get current user role
    let current_role: Option<(String,)> = sqlx::query_as(
        "SELECT role FROM users WHERE id = $1"
    )
    .bind(user_id)
    .fetch_optional(&state.pool)
    .await?;
    
    let current_role = current_role.ok_or_else(|| AppError::NotFound("User not found".to_string()))?.0;
    
    // Prevent Owner from being demoted by anyone except themselves
    if current_role == "owner" && actor.user_id != user_id {
        return Err(AppError::Forbidden(
            "Cannot change Owner role".to_string(),
        ));
    }
    
    // Update user role
    sqlx::query(
        "UPDATE users SET role = $1 WHERE id = $2"
    )
    .bind(&body.role)
    .bind(user_id)
    .execute(&state.pool)
    .await?;
    
    // Log to role_history
    sqlx::query(
        "INSERT INTO role_history (user_id, from_role, to_role, changed_by, reason)
         VALUES ($1, $2, $3, $4, $5)"
    )
    .bind(user_id)
    .bind(&current_role)
    .bind(&body.role)
    .bind(actor.user_id)
    .bind(&body.reason)
    .execute(&state.pool)
    .await?;
    
    crate::services::audit::log(
        &state.pool,
        actor.user_id,
        &actor.username,
        "assign_role",
        &format!("user:{}:{}->{}", user_id, current_role, body.role),
        &body.reason,
    )
    .await?;
    
    Ok(Json(serde_json::json!({
        "message": format!("Role changed from {} to {}", current_role, body.role),
        "user_id": user_id,
        "old_role": current_role,
        "new_role": body.role
    })))
}

// ============================================================================
// System
// ============================================================================

#[derive(Debug, Serialize)]
struct ConfigResponse {
    config: serde_json::Value,
}

async fn get_config(
    State(state): State<AppState>,
    auth: AuthContext,
) -> AppResult<Json<ConfigResponse>> {
    let user = auth.require_owner()?;
    
    // Get non-sensitive config values
    let config = serde_json::json!({
        "game": {
            "max_players_per_room": 8,
            "default_round_seconds": 30,
            "min_players_to_start": 2,
        },
        "server": {
            "version": env!("CARGO_PKG_VERSION"),
        }
    });
    
    Ok(Json(ConfigResponse { config }))
}

#[derive(Debug, Deserialize)]
struct LogsQuery {
    level: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize)]
struct LogsResponse {
    logs: Vec<serde_json::Value>,
    total: usize,
}

async fn get_logs(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<LogsQuery>,
) -> AppResult<Json<LogsResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view logs".to_string(),
        ));
    }
    
    // TODO: Implement actual log querying from database or log service
    // For now, return empty
    Ok(Json(LogsResponse {
        logs: vec![],
        total: 0,
    }))
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: String,
    database: String,
    uptime_seconds: i64,
}

async fn get_health(
    State(state): State<AppState>,
    auth: AuthContext,
) -> AppResult<Json<HealthResponse>> {
    let user = auth.require_user()?;
    
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view health".to_string(),
        ));
    }
    
    // Check database connection
    let db_status = match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("error: {}", e),
    };
    
    // TODO: Track actual uptime
    let uptime = 0;
    
    Ok(Json(HealthResponse {
        status: if db_status == "ok" { "healthy" } else { "degraded" }.to_string(),
        database: db_status,
        uptime_seconds: uptime,
    }))
}
