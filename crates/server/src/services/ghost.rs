//! Ghost Mode service: anonymous observation of rooms.
//! 
//! Ghost Mode allows Owner (and potentially Admin) to observe rooms
//! without being visible to players. All observations are logged to audit.

use crate::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

/// Ghost session row from database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhostSessionRow {
    pub id: String,
    pub observer_id: i64,
    pub observer_username: String,
    pub room_id: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// Start a Ghost Mode session.
pub async fn start_session(
    pool: &PgPool,
    observer_id: i64,
    observer_username: &str,
    room_id: &str,
) -> AppResult<String> {
    // Check if observer already has an active session in this room
    let existing: Option<(String,)> = sqlx::query_as(
        "SELECT id FROM ghost_sessions 
         WHERE observer_id = $1 AND room_id = $2 AND ended_at IS NULL
         LIMIT 1"
    )
    .bind(observer_id)
    .bind(room_id)
    .fetch_optional(pool)
    .await?;
    
    if let Some((session_id,)) = existing {
        return Ok(session_id); // Return existing session
    }
    
    let session_id = format!("ghost_{}", uuid::Uuid::new_v4());
    
    sqlx::query(
        "INSERT INTO ghost_sessions (id, observer_id, observer_username, room_id)
         VALUES ($1, $2, $3, $4)"
    )
    .bind(&session_id)
    .bind(observer_id)
    .bind(observer_username)
    .bind(room_id)
    .execute(pool)
    .await?;
    
    Ok(session_id)
}

/// End a Ghost Mode session.
pub async fn end_session(
    pool: &PgPool,
    observer_id: i64,
    room_id: &str,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE ghost_sessions 
         SET ended_at = NOW()
         WHERE observer_id = $1 AND room_id = $2 AND ended_at IS NULL"
    )
    .bind(observer_id)
    .bind(room_id)
    .execute(pool)
    .await?;
    
    Ok(())
}

/// Get active Ghost Mode sessions for a room.
pub async fn get_active_sessions(
    pool: &PgPool,
    room_id: &str,
) -> AppResult<Vec<GhostSessionRow>> {
    let sessions = sqlx::query_as::<_, GhostSessionRow>(
        "SELECT id, observer_id, observer_username, room_id, started_at, ended_at
         FROM ghost_sessions
         WHERE room_id = $1 AND ended_at IS NULL
         ORDER BY started_at DESC"
    )
    .bind(room_id)
    .fetch_all(pool)
    .await?;
    
    Ok(sessions)
}

/// Get all active Ghost Mode sessions for an observer.
pub async fn get_observer_sessions(
    pool: &PgPool,
    observer_id: i64,
) -> AppResult<Vec<GhostSessionRow>> {
    let sessions = sqlx::query_as::<_, GhostSessionRow>(
        "SELECT id, observer_id, observer_username, room_id, started_at, ended_at
         FROM ghost_sessions
         WHERE observer_id = $1 AND ended_at IS NULL
         ORDER BY started_at DESC"
    )
    .bind(observer_id)
    .fetch_all(pool)
    .await?;
    
    Ok(sessions)
}

/// Log a Ghost Mode action (what the observer did/saw).
pub async fn log_action(
    pool: &PgPool,
    session_id: &str,
    action: &str,
    details: Option<&str>,
) -> AppResult<()> {
    // This could be extended to store in a separate table
    // For now, we rely on audit_log for action tracking
    
    Ok(())
}

/// Get Ghost Mode statistics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhostStats {
    pub active_sessions: i64,
    pub total_sessions_today: i64,
    pub unique_observers_today: i64,
}

pub async fn get_stats(pool: &PgPool) -> AppResult<GhostStats> {
    let active_sessions: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM ghost_sessions WHERE ended_at IS NULL"
    )
    .fetch_one(pool)
    .await?;
    
    let total_sessions_today: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM ghost_sessions 
         WHERE started_at >= CURRENT_DATE"
    )
    .fetch_one(pool)
    .await?;
    
    let unique_observers_today: (i64,) = sqlx::query_as(
        "SELECT COUNT(DISTINCT observer_id) FROM ghost_sessions 
         WHERE started_at >= CURRENT_DATE"
    )
    .fetch_one(pool)
    .await?;
    
    Ok(GhostStats {
        active_sessions: active_sessions.0,
        total_sessions_today: total_sessions_today.0,
        unique_observers_today: unique_observers_today.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_ghost_session_id_format() {
        let id = format!("ghost_{}", uuid::Uuid::new_v4());
        assert!(id.starts_with("ghost_"));
        assert!(id.len() > 10);
    }
}
