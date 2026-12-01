//! Application service: CRUD for hidden role applications.
//!
//! Only Owner can approve/reject applications.
//! Regular users can only submit and view their own applications.

use crate::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

/// Application row from the database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationRow {
    pub id: String,
    pub applicant_id: i64,
    pub applicant_username: String,
    pub application_type: String,
    pub status: String,
    pub reason: String,
    pub reviewer_notes: Option<String>,
    pub reviewer_id: Option<i64>,
    pub reviewer_username: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// Status filter for applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStatusFilter {
    Pending,
    Approved,
    Rejected,
    Withdrawn,
    Revoked,
    All,
}

impl ApplicationStatusFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
            Self::Revoked => "revoked",
            Self::All => "all",
        }
    }
}

/// Filters for querying applications.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplicationFilter {
    pub status: Option<ApplicationStatusFilter>,
    pub application_type: Option<String>,
    pub applicant_id: Option<i64>,
    pub reviewer_id: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Create a new application.
pub async fn create(
    pool: &PgPool,
    id: String,
    applicant_id: i64,
    applicant_username: &str,
    application_type: &str,
    reason: &str,
) -> AppResult<ApplicationRow> {
    // Validate application_type
    if !["cheater", "admin"].contains(&application_type) {
        return Err(AppError::Validation(crate::error::ValidationError::new(
            "application_type",
            "Must be 'cheater' or 'admin'",
        )));
    }

    // Check if user already has a pending application of this type
    let existing: Option<(String,)> = sqlx::query_as(
        "SELECT id FROM applications 
         WHERE applicant_id = $1 AND application_type = $2 AND status = 'pending'
         LIMIT 1",
    )
    .bind(applicant_id)
    .bind(application_type)
    .fetch_optional(pool)
    .await?;

    if existing.is_some() {
        return Err(AppError::Conflict(
            "You already have a pending application of this type".to_string(),
        ));
    }

    // Check if user already has this role
    let current_role: Option<(String,)> = sqlx::query_as("SELECT role FROM users WHERE id = $1")
        .bind(applicant_id)
        .fetch_optional(pool)
        .await?;

    if let Some((role,)) = current_role {
        if role == application_type {
            return Err(AppError::Conflict("You already have this role".to_string()));
        }
    }

    let row = sqlx::query_as::<_, ApplicationRow>(
        "INSERT INTO applications (id, applicant_id, applicant_username, application_type, reason)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, applicant_id, applicant_username, application_type, status, reason,
                   reviewer_notes, reviewer_id, 
                   NULL::text as reviewer_username,
                   created_at, updated_at, reviewed_at, revoked_at",
    )
    .bind(&id)
    .bind(applicant_id)
    .bind(applicant_username)
    .bind(application_type)
    .bind(reason)
    .fetch_one(pool)
    .await?;

    Ok(row)
}

/// Get a single application by ID.
pub async fn get(pool: &PgPool, id: &str) -> AppResult<Option<ApplicationRow>> {
    let row = sqlx::query_as::<_, ApplicationRow>(
        "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                a.reason, a.reviewer_notes, a.reviewer_id,
                u.username as reviewer_username,
                a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
         FROM applications a
         LEFT JOIN users u ON a.reviewer_id = u.id
         WHERE a.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// List applications with filters.
pub async fn list(pool: &PgPool, filter: ApplicationFilter) -> AppResult<Vec<ApplicationRow>> {
    let mut conditions = vec!["1=1".to_string()];
    let mut bind_idx = 0;

    // We'll build the query dynamically
    let limit = filter.limit.unwrap_or(50).min(100);
    let offset = filter.offset.unwrap_or(0);

    if let Some(status) = filter.status {
        if status != ApplicationStatusFilter::All {
            conditions.push(format!("a.status = '{}'", status.as_str()));
        }
    }
    if let Some(ref app_type) = filter.application_type {
        conditions.push(format!("a.application_type = '{}'", app_type));
    }
    if let Some(applicant_id) = filter.applicant_id {
        bind_idx += 1;
        conditions.push(format!("a.applicant_id = ${}", bind_idx + 10));
    }
    if let Some(reviewer_id) = filter.reviewer_id {
        bind_idx += 1;
        conditions.push(format!("a.reviewer_id = ${}", bind_idx + 10));
    }

    let where_clause = conditions.join(" AND ");
    let query = format!(
        "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                a.reason, a.reviewer_notes, a.reviewer_id,
                u.username as reviewer_username,
                a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
         FROM applications a
         LEFT JOIN users u ON a.reviewer_id = u.id
         WHERE {}
         ORDER BY a.created_at DESC
         LIMIT {} OFFSET {}",
        where_clause, limit, offset
    );

    let mut q = sqlx::query_as::<_, ApplicationRow>(&query);

    if let Some(applicant_id) = filter.applicant_id {
        q = q.bind(applicant_id);
    }
    if let Some(reviewer_id) = filter.reviewer_id {
        q = q.bind(reviewer_id);
    }

    // Simpler approach: build full query with binds
    let rows = build_list_query(pool, &filter).await?;
    Ok(rows)
}

async fn build_list_query(
    pool: &PgPool,
    filter: &ApplicationFilter,
) -> AppResult<Vec<ApplicationRow>> {
    let limit = filter.limit.unwrap_or(50).min(100);
    let offset = filter.offset.unwrap_or(0);

    let rows = match (
        &filter.status,
        &filter.application_type,
        filter.applicant_id,
        filter.reviewer_id,
    ) {
        (Some(status), None, None, None) if *status != ApplicationStatusFilter::All => {
            sqlx::query_as::<_, ApplicationRow>(
                "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                        a.reason, a.reviewer_notes, a.reviewer_id,
                        u.username as reviewer_username,
                        a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
                 FROM applications a
                 LEFT JOIN users u ON a.reviewer_id = u.id
                 WHERE a.status = $1
                 ORDER BY a.created_at DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(status.as_str())
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        (None, Some(app_type), None, None) => {
            sqlx::query_as::<_, ApplicationRow>(
                "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                        a.reason, a.reviewer_notes, a.reviewer_id,
                        u.username as reviewer_username,
                        a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
                 FROM applications a
                 LEFT JOIN users u ON a.reviewer_id = u.id
                 WHERE a.application_type = $1
                 ORDER BY a.created_at DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(app_type)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        (None, None, Some(applicant_id), None) => {
            sqlx::query_as::<_, ApplicationRow>(
                "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                        a.reason, a.reviewer_notes, a.reviewer_id,
                        u.username as reviewer_username,
                        a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
                 FROM applications a
                 LEFT JOIN users u ON a.reviewer_id = u.id
                 WHERE a.applicant_id = $1
                 ORDER BY a.created_at DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(applicant_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        _ => {
            // Default: return all recent applications
            sqlx::query_as::<_, ApplicationRow>(
                "SELECT a.id, a.applicant_id, a.applicant_username, a.application_type, a.status,
                        a.reason, a.reviewer_notes, a.reviewer_id,
                        u.username as reviewer_username,
                        a.created_at, a.updated_at, a.reviewed_at, a.revoked_at
                 FROM applications a
                 LEFT JOIN users u ON a.reviewer_id = u.id
                 ORDER BY a.created_at DESC
                 LIMIT $1 OFFSET $2",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
    };

    Ok(rows)
}

/// Approve an application. Only Owner can call this.
pub async fn approve(
    pool: &PgPool,
    id: &str,
    reviewer_id: i64,
    reviewer_username: &str,
    notes: Option<&str>,
) -> AppResult<ApplicationRow> {
    // Start transaction
    let mut tx = pool.begin().await?;

    // Get the application
    let app: Option<(String, i64, String, String)> = sqlx::query_as(
        "SELECT id, applicant_id, application_type, status FROM applications WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    let (app_id, applicant_id, app_type, status) =
        app.ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;

    if status != "pending" {
        return Err(AppError::InvalidState(format!(
            "Application is already {}",
            status
        )));
    }

    // Update application status
    sqlx::query(
        "UPDATE applications 
         SET status = 'approved', reviewer_id = $2, reviewer_notes = $3, reviewed_at = NOW()
         WHERE id = $1",
    )
    .bind(id)
    .bind(reviewer_id)
    .bind(notes)
    .execute(&mut *tx)
    .await?;

    // Update user role
    sqlx::query("UPDATE users SET role = $2 WHERE id = $1")
        .bind(applicant_id)
        .bind(&app_type)
        .execute(&mut *tx)
        .await?;

    // Log to role_history
    let old_role = if app_type == "admin" {
        "player"
    } else {
        "player"
    };
    sqlx::query(
        "INSERT INTO role_history (user_id, from_role, to_role, changed_by, application_id, reason)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(applicant_id)
    .bind(old_role)
    .bind(&app_type)
    .bind(reviewer_id)
    .bind(id)
    .bind(format!("Application approved by {}", reviewer_username))
    .execute(&mut *tx)
    .await?;

    // Log to audit_log
    crate::services::audit::log(
        pool,
        reviewer_id,
        reviewer_username,
        "approve_application",
        &format!("app:{}:{}", id, app_type),
        notes.unwrap_or(""),
    )
    .await?;

    tx.commit().await?;

    get(pool, id)
        .await?
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Application disappeared")))
}

/// Reject an application. Only Owner can call this.
pub async fn reject(
    pool: &PgPool,
    id: &str,
    reviewer_id: i64,
    reviewer_username: &str,
    notes: Option<&str>,
) -> AppResult<ApplicationRow> {
    let app: Option<(String, String)> =
        sqlx::query_as("SELECT id, status FROM applications WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;

    let (app_id, status) =
        app.ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;

    if status != "pending" {
        return Err(AppError::InvalidState(format!(
            "Application is already {}",
            status
        )));
    }

    sqlx::query(
        "UPDATE applications 
         SET status = 'rejected', reviewer_id = $2, reviewer_notes = $3, reviewed_at = NOW()
         WHERE id = $1",
    )
    .bind(id)
    .bind(reviewer_id)
    .bind(notes)
    .execute(pool)
    .await?;

    crate::services::audit::log(
        pool,
        reviewer_id,
        reviewer_username,
        "reject_application",
        &format!("app:{}", id),
        notes.unwrap_or(""),
    )
    .await?;

    get(pool, id)
        .await?
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Application disappeared")))
}

/// Withdraw an application. Only the applicant can call this.
pub async fn withdraw(pool: &PgPool, id: &str, applicant_id: i64) -> AppResult<ApplicationRow> {
    let app: Option<(String, i64, String)> =
        sqlx::query_as("SELECT id, applicant_id, status FROM applications WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;

    let (app_id, owner_id, status) =
        app.ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;

    if owner_id != applicant_id {
        return Err(AppError::Forbidden(
            "You can only withdraw your own applications".to_string(),
        ));
    }

    if status != "pending" {
        return Err(AppError::InvalidState(format!(
            "Application is already {}",
            status
        )));
    }

    sqlx::query("UPDATE applications SET status = 'withdrawn' WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;

    get(pool, id)
        .await?
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Application disappeared")))
}

/// Revoke a previously approved application. Only Owner can call this.
pub async fn revoke(
    pool: &PgPool,
    id: &str,
    reviewer_id: i64,
    reviewer_username: &str,
    notes: Option<&str>,
) -> AppResult<ApplicationRow> {
    let mut tx = pool.begin().await?;

    let app: Option<(String, i64, String, String)> = sqlx::query_as(
        "SELECT id, applicant_id, application_type, status FROM applications WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;

    let (app_id, applicant_id, app_type, status) =
        app.ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;

    if status != "approved" {
        return Err(AppError::InvalidState(
            "Only approved applications can be revoked".to_string(),
        ));
    }

    sqlx::query(
        "UPDATE applications 
         SET status = 'revoked', reviewer_notes = $2, revoked_at = NOW()
         WHERE id = $1",
    )
    .bind(id)
    .bind(notes)
    .execute(&mut *tx)
    .await?;

    // Reset user role to player
    sqlx::query("UPDATE users SET role = 'player' WHERE id = $1")
        .bind(applicant_id)
        .execute(&mut *tx)
        .await?;

    sqlx::query(
        "INSERT INTO role_history (user_id, from_role, to_role, changed_by, application_id, reason)
         VALUES ($1, $2, 'player', $3, $4, $5)",
    )
    .bind(applicant_id)
    .bind(&app_type)
    .bind(reviewer_id)
    .bind(id)
    .bind(format!(
        "Role revoked by {}: {}",
        reviewer_username,
        notes.unwrap_or("")
    ))
    .execute(&mut *tx)
    .await?;

    crate::services::audit::log(
        pool,
        reviewer_id,
        reviewer_username,
        "revoke_role",
        &format!("app:{}:{}", id, app_type),
        notes.unwrap_or(""),
    )
    .await?;

    tx.commit().await?;

    get(pool, id)
        .await?
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Application disappeared")))
}

/// Get application statistics.
pub async fn stats(pool: &PgPool) -> AppResult<ApplicationStatsRow> {
    let row = sqlx::query_as::<_, ApplicationStatsRow>(
        "SELECT 
            COUNT(*) as total,
            COUNT(*) FILTER (WHERE status = 'pending') as pending,
            COUNT(*) FILTER (WHERE status = 'approved') as approved,
            COUNT(*) FILTER (WHERE status = 'rejected') as rejected,
            COUNT(*) FILTER (WHERE status = 'withdrawn') as withdrawn,
            COUNT(*) FILTER (WHERE status = 'revoked') as revoked,
            COUNT(*) FILTER (WHERE application_type = 'cheater') as cheater_applications,
            COUNT(*) FILTER (WHERE application_type = 'admin') as admin_applications
         FROM applications",
    )
    .fetch_one(pool)
    .await?;

    Ok(row)
}

/// Application statistics row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplicationStatsRow {
    pub total: i64,
    pub pending: i64,
    pub approved: i64,
    pub rejected: i64,
    pub withdrawn: i64,
    pub revoked: i64,
    pub cheater_applications: i64,
    pub admin_applications: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_application_status_filter() {
        assert_eq!(ApplicationStatusFilter::Pending.as_str(), "pending");
        assert_eq!(ApplicationStatusFilter::Approved.as_str(), "approved");
        assert_eq!(ApplicationStatusFilter::All.as_str(), "all");
    }
}
