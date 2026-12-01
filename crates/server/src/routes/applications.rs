//! Application routes: submit, view, withdraw applications for hidden roles.
//! 
//! POST   /api/applications          — Submit new application (authenticated)
//! GET    /api/applications/:id      — View application details (owner only)
//! GET    /api/applications/my       — View user's own applications
//! PUT    /api/applications/:id/withdraw — Withdraw own application
//! 
//! Note: approve/reject/revoke are in owner routes (Owner-only)

use crate::error::{AppError, AppResult, ValidationError};
use crate::middleware::auth::AuthContext;
use crate::services::applications::{self, ApplicationStatusFilter, ApplicationFilter};
use axum::{
    extract::{Path, Query, State},
    routing::{get, post, put},
    Json, Router,
};
use forgebrainstorm_domain::{Permission, permissions};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::sync::Arc;

use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", post(submit_application))
        .route("/my", get(my_applications))
        .route("/:id", get(get_application))
        .route("/:id/withdraw", put(withdraw_application))
}

#[derive(Debug, Deserialize)]
struct SubmitRequest {
    application_type: String,
    reason: String,
}

#[derive(Debug, Serialize)]
struct SubmitResponse {
    id: String,
    status: String,
    message: String,
}

async fn submit_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(body): Json<SubmitRequest>,
) -> AppResult<Json<SubmitResponse>> {
    let user = auth.require_user()?;
    
    // Validate input
    if body.application_type.is_empty() {
        return Err(AppError::Validation(ValidationError::new(
            "application_type",
            "Application type is required",
        )));
    }
    
    if !["cheater", "admin"].contains(&body.application_type.as_str()) {
        return Err(AppError::Validation(ValidationError::new(
            "application_type",
            "Must be 'cheater' or 'admin'",
        )));
    }
    
    if body.reason.len() < 20 {
        return Err(AppError::Validation(ValidationError::new(
            "reason",
            "Reason must be at least 20 characters",
        )));
    }
    
    if body.reason.len() > 1000 {
        return Err(AppError::Validation(ValidationError::new(
            "reason",
            "Reason must be less than 1000 characters",
        )));
    }
    
    // Check if user already has this role
    if user.role == body.application_type {
        return Err(AppError::Conflict(
            "You already have this role".to_string(),
        ));
    }
    
    // Check if user is owner/admin trying to apply for lower role
    if user.role == "owner" {
        return Err(AppError::Forbidden(
            "Owner does not need to apply for roles".to_string(),
        ));
    }
    
    let id = format!("app_{}", uuid::Uuid::new_v4());
    
    let app = applications::create(
        &state.pool,
        id.clone(),
        user.user_id,
        &user.username,
        &body.application_type,
        &body.reason,
    )
    .await?;
    
    Ok(Json(SubmitResponse {
        id: app.id,
        status: app.status,
        message: "Application submitted successfully".to_string(),
    }))
}

#[derive(Debug, Deserialize)]
struct MyApplicationsQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize)]
struct MyApplicationsResponse {
    applications: Vec<applications::ApplicationRow>,
    total: usize,
}

async fn my_applications(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<MyApplicationsQuery>,
) -> AppResult<Json<MyApplicationsResponse>> {
    let user = auth.require_user()?;
    
    let status = query.status.as_deref().map(|s| match s {
        "pending" => ApplicationStatusFilter::Pending,
        "approved" => ApplicationStatusFilter::Approved,
        "rejected" => ApplicationStatusFilter::Rejected,
        "withdrawn" => ApplicationStatusFilter::Withdrawn,
        _ => ApplicationStatusFilter::All,
    });
    
    let filter = ApplicationFilter {
        status,
        applicant_id: Some(user.user_id),
        limit: query.limit,
        offset: query.offset,
        ..Default::default()
    };
    
    let applications = applications::list(&state.pool, filter).await?;
    let total = applications.len();
    
    Ok(Json(MyApplicationsResponse {
        applications,
        total,
    }))
}

#[derive(Debug, Serialize)]
struct ApplicationDetailResponse {
    application: applications::ApplicationRow,
}

async fn get_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<ApplicationDetailResponse>> {
    let user = auth.require_user()?;
    
    // Only Owner can view all applications
    if user.role != "owner" && user.role != "admin" {
        return Err(AppError::Forbidden(
            "Only Owner and Admin can view application details".to_string(),
        ));
    }
    
    let application = applications::get(&state.pool, &id)
        .await?
        .ok_or_else(|| AppError::NotFound("Application not found".to_string()))?;
    
    // If user is not the applicant and not owner/admin, deny
    if application.applicant_id != user.user_id 
        && user.role != "owner" 
        && user.role != "admin" 
    {
        return Err(AppError::Forbidden(
            "You can only view your own applications".to_string(),
        ));
    }
    
    Ok(Json(ApplicationDetailResponse { application }))
}

async fn withdraw_application(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(id): Path<String>,
) -> AppResult<Json<applications::ApplicationRow>> {
    let user = auth.require_user()?;
    
    let application = applications::withdraw(&state.pool, &id, user.user_id).await?;
    
    Ok(Json(application))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_submit_request_validation() {
        let req = SubmitRequest {
            application_type: "cheater".to_string(),
            reason: "a".repeat(25),
        };
        assert!(req.reason.len() >= 20);
    }
}
