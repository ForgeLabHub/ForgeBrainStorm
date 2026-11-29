//! Leaderboard repository: rankings and statistics.
//!
//! This module provides database operations for the leaderboard, including
//! updating rankings, fetching top players, and retrieving user positions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::StorageResult;

/// Leaderboard entry.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct LeaderboardEntry {
    /// User ID.
    pub user_id: i64,
    /// Username.
    pub username: String,
    /// Total score across all games.
    pub total_score: i64,
    /// Total games played.
    pub games_played: i32,
    /// Total wins.
    pub wins: i32,
    /// Total time played (seconds).
    pub total_time: i32,
    /// Last seen timestamp.
    pub last_seen: DateTime<Utc>,
}

/// Leaderboard ranking with position.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaderboardRanking {
    /// Position (1-based).
    pub rank: i64,
    /// User ID.
    pub user_id: i64,
    /// Username.
    pub username: String,
    /// Total score.
    pub total_score: i64,
    /// Games played.
    pub games_played: i32,
    /// Wins.
    pub wins: i32,
    /// Win rate (0.0 to 1.0).
    pub win_rate: f64,
}

/// Leaderboard repository for database operations.
pub struct LeaderboardRepository {
    pool: PgPool,
}

impl LeaderboardRepository {
    /// Create a new leaderboard repository.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Update leaderboard after a game.
    pub async fn update_leaderboard(
        &self,
        user_id: i64,
        username: &str,
        score: i64,
        won: bool,
        duration_secs: i32,
    ) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO leaderboard (user_id, username, total_score, games_played, wins, total_time, last_seen)
             VALUES ($1, $2, $3, 1, $4, $5, NOW())
             ON CONFLICT (user_id) DO UPDATE SET
                total_score = leaderboard.total_score + EXCLUDED.total_score,
                games_played = leaderboard.games_played + 1,
                wins = leaderboard.wins + EXCLUDED.wins,
                total_time = leaderboard.total_time + EXCLUDED.total_time,
                last_seen = NOW()",
        )
        .bind(user_id)
        .bind(username)
        .bind(score)
        .bind(if won { 1 } else { 0 })
        .bind(duration_secs)
        .execute(&self.pool)
        .await
        .map_err(|e| e.into())?;
        Ok(())
    }

    /// Get top players.
    pub async fn get_top_players(&self, limit: i64) -> StorageResult<Vec<LeaderboardRanking>> {
        let entries = sqlx::query_as::<_, LeaderboardEntry>(
            "SELECT user_id, username, total_score, games_played, wins, total_time, last_seen
             FROM leaderboard
             ORDER BY total_score DESC
             LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        let rankings = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let win_rate = if entry.games_played > 0 {
                    entry.wins as f64 / entry.games_played as f64
                } else {
                    0.0
                };

                LeaderboardRanking {
                    rank: (index + 1) as i64,
                    user_id: entry.user_id,
                    username: entry.username,
                    total_score: entry.total_score,
                    games_played: entry.games_played,
                    wins: entry.wins,
                    win_rate,
                }
            })
            .collect();

        Ok(rankings)
    }

    /// Get user's rank.
    pub async fn get_user_rank(&self, user_id: i64) -> StorageResult<Option<i64>> {
        let rank = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) + 1
             FROM leaderboard
             WHERE total_score > (SELECT total_score FROM leaderboard WHERE user_id = $1)",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())?;

        if rank == 0 {
            Ok(None)
        } else {
            Ok(Some(rank))
        }
    }

    /// Get total player count.
    pub async fn get_player_count(&self) -> StorageResult<i64> {
        let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM leaderboard")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| e.into())?;

        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_leaderboard_entry_serialization() {
        let entry = LeaderboardEntry {
            user_id: 1,
            username: "test".to_string(),
            total_score: 1000,
            games_played: 10,
            wins: 5,
            total_time: 3600,
            last_seen: Utc::now(),
        };

        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("test"));
        assert!(json.contains("1000"));
    }
}
