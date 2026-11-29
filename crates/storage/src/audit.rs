//! Audit log repository: append-only audit trail for admin actions.
//!
//! This module provides database operations for audit logging, including
//! recording admin actions and retrieving audit history.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::StorageResult;

/// Audit log entry.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct AuditEntry {
    /// Entry ID.
    pub id: i64,
    /// Actor user ID.
    pub actor_id: i64,
    /// Actor username.
    pub actor_name: String,
    /// Action performed.
    pub action: String,
    /// Target of the action.
    pub target: String,
    /// Reason for the action.
    pub reason: String,
    /// When the action was performed.
    pub created_at: DateTime<Utc>,
}

/// Audit repository for database operations.
pub struct AuditRepository {
    pool: PgPool,
}

impl AuditRepository {
    /// Create a new audit repository.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Record an admin action in the audit log.
    pub async fn log(
        &self,
        actor_id: i64,
        actor_name: &str,
        action: &str,
        target: &str,
        reason: &str,
    ) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO audit_log (actor_id, actor_name, action, target, reason)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(actor_id)
        .bind(actor_name)
        .bind(action)
        .bind(target)
        .bind(reason)
        .execute(&self.pool)
        .await
        .map_err(|e| e.into())?;
        Ok(())
    }

    /// Get recent audit entries.
    pub async fn get_recent(&self, limit: i64) -> StorageResult<Vec<AuditEntry>> {
        let entries = sqlx::query_as::<_, AuditEntry>(
            "SELECT id, actor_id, actor_name, action, target, reason, created_at
             FROM audit_log
             ORDER BY created_at DESC
             LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(entries)
    }

    /// Get audit entries for a specific actor.
    pub async fn get_by_actor(
        &self,
        actor_id: i64,
        limit: i64,
    ) -> StorageResult<Vec<AuditEntry>> {
        let entries = sqlx::query_as::<_, AuditEntry>(
            "SELECT id, actor_id, actor_name, action, target, reason, created_at
             FROM audit_log
             WHERE actor_id = $1
             ORDER BY created_at DESC
             LIMIT $2",
        )
        .bind(actor_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(entries)
    }

    /// Get audit entries for a specific action type.
    pub async fn get_by_action(
        &self,
        action: &str,
        limit: i64,
    ) -> StorageResult<Vec<AuditEntry>> {
        let entries = sqlx::query_as::<_, AuditEntry>(
            "SELECT id, actor_id, actor_name, action, target, reason, created_at
             FROM audit_log
             WHERE action = $1
             ORDER BY created_at DESC
             LIMIT $2",
        )
        .bind(action)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(entries)
    }

    /// Delete old audit entries (older than specified days).
    pub async fn cleanup_old_entries(&self, days: i32) -> StorageResult<u64> {
        let result = sqlx::query(
            "DELETE FROM audit_log WHERE created_at < NOW() - INTERVAL '$1 days'",
        )
        .bind(days)
        .execute(&self.pool)
        .await
        .map_err(|e| e.into())?;

        Ok(result.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audit_entry_serialization() {
        let entry = AuditEntry {
            id: 1,
            actor_id: 42,
            actor_name: "admin".to_string(),
            action: "ban_user".to_string(),
            target: "user123".to_string(),
            reason: "spam".to_string(),
            created_at: Utc::now(),
        };

        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("admin"));
        assert!(json.contains("ban_user"));
    }
}
