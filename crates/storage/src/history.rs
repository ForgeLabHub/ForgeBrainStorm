//! Game history repository: persisting finished games and retrieving history.
//!
//! This module provides database operations for game history, including
//! saving game results, retrieving recent games, and generating statistics.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tracing::warn;

use crate::error::{StorageError, StorageResult};

/// Room-level context shared by every player of one finished game.
#[derive(Debug, Clone)]
pub struct GameInfo {
    /// Room code.
    pub room_code: String,
    /// Game topic.
    pub topic: String,
    /// Game mode.
    pub mode: String,
    /// Number of players.
    pub players: i32,
    /// Game duration in seconds.
    pub duration_secs: i32,
}

/// One player's result inside a finished game.
#[derive(Debug, Clone)]
pub struct GameOutcome {
    /// User ID.
    pub user_id: i64,
    /// Username.
    pub username: String,
    /// Final score.
    pub score: i64,
    /// Final place (1-based).
    pub place: i32,
}

/// Recent game record for profile page.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RecentGame {
    /// Room code.
    pub room_code: String,
    /// Game topic.
    pub topic: String,
    /// Game mode.
    pub mode: String,
    /// Player's score.
    pub score: i64,
    /// Player's place.
    pub place: i32,
    /// Number of players.
    pub players: i32,
    /// Game duration in seconds.
    pub duration_secs: i32,
    /// When the game was played.
    pub played_at: DateTime<Utc>,
}

/// Room history record.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RoomHistory {
    /// Room code.
    pub room_code: String,
    /// Game mode.
    pub mode: String,
    /// Game topic.
    pub topic: String,
    /// Game duration in seconds.
    pub duration_secs: i32,
    /// Players JSON (array of player results).
    pub players_json: serde_json::Value,
    /// When the game was played.
    pub played_at: DateTime<Utc>,
}

/// History repository for database operations.
pub struct HistoryRepository {
    pool: PgPool,
}

impl HistoryRepository {
    /// Create a new history repository.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Save a finished game for all players.
    pub async fn save_game(
        &self,
        info: &GameInfo,
        outcomes: &[GameOutcome],
    ) -> StorageResult<()> {
        // Save individual player records
        for outcome in outcomes {
            if let Err(error) = sqlx::query(
                "INSERT INTO user_games
                    (user_id, room_code, topic, mode, score, place, players, duration_secs)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(outcome.user_id)
            .bind(&info.room_code)
            .bind(&info.topic)
            .bind(&info.mode)
            .bind(outcome.score)
            .bind(outcome.place)
            .bind(info.players)
            .bind(info.duration_secs)
            .execute(&self.pool)
            .await
            {
                warn!(user_id = outcome.user_id, %error, "failed to save user game");
            }
        }

        // Save room history
        let players_json = serde_json::to_value(prepare_players(outcomes))?;
        if let Err(error) = sqlx::query(
            "INSERT INTO room_history (room_code, mode, topic, duration_secs, players_json)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(&info.room_code)
        .bind(&info.mode)
        .bind(&info.topic)
        .bind(info.duration_secs)
        .bind(players_json)
        .execute(&self.pool)
        .await
        {
            warn!(room = %info.room_code, %error, "failed to save room history");
        }

        Ok(())
    }

    /// Get recent games for a user.
    pub async fn get_recent_games(
        &self,
        user_id: i64,
        limit: i64,
    ) -> StorageResult<Vec<RecentGame>> {
        let games = sqlx::query_as::<_, RecentGame>(
            "SELECT room_code, topic, mode, score, place, players, duration_secs, played_at
             FROM user_games
             WHERE user_id = $1
             ORDER BY played_at DESC
             LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(games)
    }

    /// Get room history.
    pub async fn get_room_history(&self, limit: i64) -> StorageResult<Vec<RoomHistory>> {
        let history = sqlx::query_as::<_, RoomHistory>(
            "SELECT room_code, mode, topic, duration_secs, players_json, played_at
             FROM room_history
             ORDER BY played_at DESC
             LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(history)
    }

    /// Get game count for a user.
    pub async fn get_game_count(&self, user_id: i64) -> StorageResult<i64> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM user_games WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(count)
    }

    /// Delete old game history (older than specified days).
    pub async fn cleanup_old_games(&self, days: i32) -> StorageResult<u64> {
        let result = sqlx::query(
            "DELETE FROM user_games WHERE played_at < NOW() - INTERVAL '$1 days'",
        )
        .bind(days)
        .execute(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(result.rows_affected())
    }
}

/// Prepare players array for JSON storage.
fn prepare_players(outcomes: &[GameOutcome]) -> Vec<serde_json::Value> {
    outcomes
        .iter()
        .map(|outcome| {
            serde_json::json!({
                "user_id": outcome.user_id,
                "username": outcome.username,
                "score": outcome.score,
                "place": outcome.place,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prepare_players() {
        let outcomes = vec![
            GameOutcome {
                user_id: 1,
                username: "alice".to_string(),
                score: 100,
                place: 1,
            },
            GameOutcome {
                user_id: 2,
                username: "bob".to_string(),
                score: 80,
                place: 2,
            },
        ];

        let players = prepare_players(&outcomes);
        assert_eq!(players.len(), 2);
        assert_eq!(players[0]["username"], "alice");
        assert_eq!(players[1]["score"], 80);
    }
}
