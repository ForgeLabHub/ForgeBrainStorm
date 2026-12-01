//! Owner dashboard service: system stats, server status, errors.

use crate::error::AppResult;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::domain::Room;

/// Dashboard statistics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardStats {
    pub online_users: i64,
    pub total_users: i64,
    pub active_rooms: i64,
    pub active_games: i64,
    pub total_players_in_games: i64,
    pub active_websockets: i64,
    pub questions_count: i64,
    pub pending_applications: i64,
}

/// Server status information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerStatus {
    pub version: String,
    pub uptime_seconds: i64,
    pub memory_usage_mb: f64,
    pub cpu_usage_percent: f64,
    pub database_connected: bool,
}

/// Error log entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorLogEntry {
    pub id: i64,
    pub error_type: String,
    pub message: String,
    pub stack_trace: Option<String>,
    pub user_id: Option<i64>,
    pub username: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Room information for Owner panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomInfo {
    pub id: String,
    pub name: String,
    pub mode: String,
    pub status: String,
    pub player_count: usize,
    pub max_players: usize,
    pub spectator_count: usize,
    pub has_game: bool,
    pub round_number: Option<u32>,
    pub created_at: Option<DateTime<Utc>>,
}

/// Detailed room information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomDetail {
    pub id: String,
    pub name: String,
    pub mode: String,
    pub status: String,
    pub settings: serde_json::Value,
    pub players: Vec<PlayerInfo>,
    pub spectators: Vec<String>,
    pub current_question: Option<String>,
    pub round_number: Option<u32>,
    pub timer_seconds: Option<u32>,
}

/// Player information in a room.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub session_id: String,
    pub username: String,
    pub score: i64,
    pub coins: i32,
    pub is_host: bool,
    pub is_ready: bool,
    pub role: Option<String>,
}

/// User information for Owner panel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub avatar_url: Option<String>,
    pub games_played: i64,
    pub wins: i64,
    pub xp: i64,
    pub coins: i64,
    pub last_seen: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Detailed user information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserDetail {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub avatar_url: Option<String>,
    pub games_played: i64,
    pub wins: i64,
    pub losses: i64,
    pub xp: i64,
    pub coins: i64,
    pub last_seen: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub recent_games: Vec<serde_json::Value>,
    pub role_history: Vec<RoleHistoryEntry>,
}

/// Role history entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleHistoryEntry {
    pub id: i64,
    pub from_role: String,
    pub to_role: String,
    pub changed_by: i64,
    pub changed_by_username: Option<String>,
    pub reason: Option<String>,
    pub changed_at: DateTime<Utc>,
}

/// Get dashboard statistics.
pub async fn get_stats(state: &AppState) -> AppResult<DashboardStats> {
    let pool = &state.pool;
    let rooms = state.rooms.lock().await;
    let connections = state.connections.lock().await;

    // Count online users (unique user_ids in connections)
    let online_users = connections
        .values()
        .filter_map(|c| c.user_id)
        .collect::<std::collections::HashSet<_>>()
        .len() as i64;

    let active_websockets = connections.len() as i64;

    // Count active rooms and games
    let active_rooms = rooms.len() as i64;
    let active_games = rooms.values().filter(|r| r.game.is_some()).count() as i64;

    // Count total players in games
    let total_players_in_games = rooms
        .values()
        .filter_map(|r| r.game.as_ref())
        .map(|g| g.players.len())
        .sum::<usize>() as i64;

    // Get total users
    let total_users: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;

    // Get questions count
    let questions_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM questions")
        .fetch_one(pool)
        .await?;

    // Get pending applications
    let pending_applications: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM applications WHERE status = 'pending'")
            .fetch_one(pool)
            .await?;

    Ok(DashboardStats {
        online_users,
        total_users: total_users.0,
        active_rooms,
        active_games,
        total_players_in_games,
        active_websockets,
        questions_count: questions_count.0,
        pending_applications: pending_applications.0,
    })
}

/// Get server status.
pub async fn get_server_status(state: &AppState) -> AppResult<ServerStatus> {
    // Check database connection
    let database_connected = sqlx::query("SELECT 1").execute(&state.pool).await.is_ok();

    // TODO: Track actual uptime, memory, CPU
    let uptime = 0;
    let memory_mb = 0.0;
    let cpu_percent = 0.0;

    Ok(ServerStatus {
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_seconds: uptime,
        memory_usage_mb: memory_mb,
        cpu_usage_percent: cpu_percent,
        database_connected,
    })
}

/// Get recent errors from database.
pub async fn get_recent_errors(
    pool: &PgPool,
    limit: i64,
    offset: i64,
) -> AppResult<Vec<ErrorLogEntry>> {
    // TODO: Create error_logs table and implement this
    // For now, return empty
    Ok(vec![])
}

/// List rooms with details.
pub async fn list_rooms(
    pool: &PgPool,
    rooms: &Arc<Mutex<std::collections::HashMap<String, Room>>>,
    limit: i64,
    offset: i64,
) -> AppResult<Vec<RoomInfo>> {
    let rooms_lock = rooms.lock().await;

    let room_infos: Vec<RoomInfo> = rooms_lock
        .values()
        .skip(offset as usize)
        .take(limit as usize)
        .map(|room| {
            let (player_count, has_game, round_number) = if let Some(ref game) = room.game {
                (game.players.len(), true, Some(game.round_number))
            } else {
                (room.players.len(), false, None)
            };

            RoomInfo {
                id: room.id.clone(),
                name: room.name.clone(),
                mode: format!("{:?}", room.mode),
                status: "active".to_string(),
                player_count,
                max_players: room.max_players,
                spectator_count: room.spectators.len(),
                has_game,
                round_number,
                created_at: None, // TODO: Track room creation time
            }
        })
        .collect();

    Ok(room_infos)
}

/// Get detailed room information.
pub async fn get_room_detail(state: &AppState, room_id: &str) -> AppResult<RoomDetail> {
    let rooms = state.rooms.lock().await;
    let room = rooms
        .get(room_id)
        .ok_or_else(|| crate::error::AppError::NotFound("Room not found".to_string()))?;

    let (players, current_question, round_number, timer_seconds) = if let Some(ref game) = room.game
    {
        let player_infos: Vec<PlayerInfo> = game
            .players
            .iter()
            .map(|p| {
                PlayerInfo {
                    session_id: p.session_id.clone(),
                    username: p.username.clone(),
                    score: p.score as i64,
                    coins: p.coins as i32,
                    is_host: p.session_id == room.host_id,
                    is_ready: true, // TODO: Track ready state
                    role: None,     // TODO: Add role if needed
                }
            })
            .collect();

        let question = game.current_question.as_ref().map(|q| q.text.clone());
        (
            player_infos,
            question,
            Some(game.round_number),
            game.timer_seconds,
        )
    } else {
        let player_infos: Vec<PlayerInfo> = room
            .players
            .iter()
            .map(|p| PlayerInfo {
                session_id: p.session_id.clone(),
                username: p.username.clone(),
                score: 0,
                coins: 0,
                is_host: p.session_id == room.host_id,
                is_ready: p.is_ready,
                role: None,
            })
            .collect();
        (player_infos, None, None, None)
    };

    let spectator_ids: Vec<String> = room
        .spectators
        .iter()
        .map(|s| s.session_id.clone())
        .collect();

    Ok(RoomDetail {
        id: room.id.clone(),
        name: room.name.clone(),
        mode: format!("{:?}", room.mode),
        status: "active".to_string(),
        settings: serde_json::json!({
            "max_players": room.max_players,
            "round_seconds": room.round_seconds,
            "max_rounds": room.max_rounds,
        }),
        players,
        spectators: spectator_ids,
        current_question,
        round_number,
        timer_seconds,
    })
}

/// List users with optional filters.
pub async fn list_users(
    pool: &PgPool,
    search: Option<&str>,
    role: Option<&str>,
    limit: i64,
    offset: i64,
) -> AppResult<Vec<UserInfo>> {
    let users = match (search, role) {
        (Some(search), Some(role)) => {
            sqlx::query_as::<_, UserInfo>(
                "SELECT id, username, role, avatar_url, games_played, wins, xp, coins, last_seen, created_at
                 FROM users
                 WHERE username ILIKE $1 AND role = $2
                 ORDER BY created_at DESC
                 LIMIT $3 OFFSET $4"
            )
            .bind(format!("%{}%", search))
            .bind(role)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        (Some(search), None) => {
            sqlx::query_as::<_, UserInfo>(
                "SELECT id, username, role, avatar_url, games_played, wins, xp, coins, last_seen, created_at
                 FROM users
                 WHERE username ILIKE $1
                 ORDER BY created_at DESC
                 LIMIT $2 OFFSET $3"
            )
            .bind(format!("%{}%", search))
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        (None, Some(role)) => {
            sqlx::query_as::<_, UserInfo>(
                "SELECT id, username, role, avatar_url, games_played, wins, xp, coins, last_seen, created_at
                 FROM users
                 WHERE role = $1
                 ORDER BY created_at DESC
                 LIMIT $2 OFFSET $3"
            )
            .bind(role)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        (None, None) => {
            sqlx::query_as::<_, UserInfo>(
                "SELECT id, username, role, avatar_url, games_played, wins, xp, coins, last_seen, created_at
                 FROM users
                 ORDER BY created_at DESC
                 LIMIT $1 OFFSET $2"
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
    };

    Ok(users)
}

/// Get detailed user information.
pub async fn get_user_detail(pool: &PgPool, user_id: i64) -> AppResult<UserDetail> {
    let user = sqlx::query_as::<_, UserDetail>(
        "SELECT id, username, role, avatar_url, games_played, wins, 
                games_played - wins as losses, xp, coins, last_seen, created_at
         FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| crate::error::AppError::NotFound("User not found".to_string()))?;

    // Get role history
    let role_history = sqlx::query_as::<_, RoleHistoryEntry>(
        "SELECT rh.id, rh.from_role, rh.to_role, rh.changed_by,
                u.username as changed_by_username, rh.reason, rh.changed_at
         FROM role_history rh
         LEFT JOIN users u ON rh.changed_by = u.id
         WHERE rh.user_id = $1
         ORDER BY rh.changed_at DESC
         LIMIT 20",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    Ok(UserDetail {
        id: user.id,
        username: user.username,
        role: user.role,
        avatar_url: user.avatar_url,
        games_played: user.games_played,
        wins: user.wins,
        losses: user.losses,
        xp: user.xp,
        coins: user.coins,
        last_seen: user.last_seen,
        created_at: user.created_at,
        recent_games: vec![], // TODO: Fetch recent games
        role_history,
    })
}
