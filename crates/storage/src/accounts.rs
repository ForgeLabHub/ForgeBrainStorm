//! Account repository: user management and statistics.
//!
//! This module provides database operations for user accounts, including
//! registration, authentication, statistics updates, and coin management.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::{StorageError, StorageResult};

/// User account model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    /// User ID.
    pub id: i64,
    /// Username (unique).
    pub username: String,
    /// Password hash.
    #[serde(skip_serializing)]
    pub password_hash: String,
    /// User role (user, admin, cheater).
    pub role: String,
    /// Total games played.
    pub games_played: i32,
    /// Total score across all games.
    pub total_score: i64,
    /// Total wins.
    pub wins: i32,
    /// Experience points.
    pub xp: i64,
    /// Current coin balance.
    pub coins: i32,
    /// AI provider preference.
    pub ai_provider: Option<String>,
    /// Last seen timestamp.
    pub last_seen: Option<DateTime<Utc>>,
    /// Account creation timestamp.
    pub created_at: DateTime<Utc>,
}

/// User statistics summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserStats {
    /// User ID.
    pub user_id: i64,
    /// Username.
    pub username: String,
    /// Total games played.
    pub games_played: i32,
    /// Total wins.
    pub wins: i32,
    /// Total score.
    pub total_score: i64,
    /// Experience points.
    pub xp: i64,
    /// Coin balance.
    pub coins: i32,
    /// Win rate (0.0 to 1.0).
    pub win_rate: f64,
}

/// Account repository for database operations.
pub struct AccountRepository {
    pool: PgPool,
}

impl AccountRepository {
    /// Create a new account repository.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Find a user by ID.
    pub async fn find_by_id(&self, user_id: i64) -> StorageResult<User> {
        sqlx::query_as::<_, User>(
            "SELECT id, username, password_hash, role, games_played, total_score,
                    wins, xp, coins, ai_provider, last_seen, created_at
             FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())
    }

    /// Find a user by username.
    pub async fn find_by_username(&self, username: &str) -> StorageResult<User> {
        sqlx::query_as::<_, User>(
            "SELECT id, username, password_hash, role, games_played, total_score,
                    wins, xp, coins, ai_provider, last_seen, created_at
             FROM users WHERE username = $1",
        )
        .bind(username)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())
    }

    /// Create a new user.
    pub async fn create(
        &self,
        username: &str,
        password_hash: &str,
        role: &str,
    ) -> StorageResult<User> {
        sqlx::query_as::<_, User>(
            "INSERT INTO users (username, password_hash, role)
             VALUES ($1, $2, $3)
             RETURNING id, username, password_hash, role, games_played, total_score,
                       wins, xp, coins, ai_provider, last_seen, created_at",
        )
        .bind(username)
        .bind(password_hash)
        .bind(role)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())
    }

    /// Update user statistics after a game.
    pub async fn update_stats(
        &self,
        user_id: i64,
        score: i64,
        won: bool,
        xp_gain: i64,
    ) -> StorageResult<()> {
        sqlx::query(
            "UPDATE users SET
                games_played = games_played + 1,
                total_score = total_score + $2,
                wins = wins + $3,
                xp = xp + $4,
                last_seen = NOW()
             WHERE id = $1",
        )
        .bind(user_id)
        .bind(score)
        .bind(if won { 1 } else { 0 })
        .bind(xp_gain.max(0))
        .execute(&self.pool)
        .await
        .map_err(|e| e.into())?;
        Ok(())
    }

    /// Add coins to a user's balance.
    pub async fn add_coins(&self, user_id: i64, amount: i32) -> StorageResult<i32> {
        let coins = sqlx::query_scalar::<_, i32>(
            "UPDATE users SET coins = GREATEST(0, coins + $2) WHERE id = $1 RETURNING coins",
        )
        .bind(user_id)
        .bind(amount)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.into())?;
        Ok(coins)
    }

    /// Update user's AI provider preference.
    pub async fn update_ai_provider(
        &self,
        user_id: i64,
        provider: Option<&str>,
    ) -> StorageResult<()> {
        sqlx::query("UPDATE users SET ai_provider = $2 WHERE id = $1")
            .bind(user_id)
            .bind(provider)
            .execute(&self.pool)
            .await
            .map_err(|e| e.into())?;
        Ok(())
    }

    /// Get user statistics.
    pub async fn get_stats(&self, user_id: i64) -> StorageResult<UserStats> {
        let user = self.find_by_id(user_id).await?;
        let win_rate = if user.games_played > 0 {
            user.wins as f64 / user.games_played as f64
        } else {
            0.0
        };

        Ok(UserStats {
            user_id: user.id,
            username: user.username,
            games_played: user.games_played,
            wins: user.wins,
            total_score: user.total_score,
            xp: user.xp,
            coins: user.coins,
            win_rate,
        })
    }

    /// Check if username exists.
    pub async fn username_exists(&self, username: &str) -> StorageResult<bool> {
        let exists = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
            .bind(username)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| e.into())?;
        Ok(exists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_serialization() {
        let user = User {
            id: 1,
            username: "test".to_string(),
            password_hash: "hash".to_string(),
            role: "user".to_string(),
            games_played: 10,
            total_score: 1000,
            wins: 5,
            xp: 500,
            coins: 100,
            ai_provider: None,
            last_seen: None,
            created_at: Utc::now(),
        };

        let json = serde_json::to_string(&user).unwrap();
        assert!(!json.contains("password_hash"));
    }
}
