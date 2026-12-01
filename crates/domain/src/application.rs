//! Application system for requesting hidden roles (Cheater, Admin).
//!
//! Only Owner can approve applications.
//! Regular players cannot see the existence of hidden roles.

use crate::permissions::Role;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Status of a role application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStatus {
    /// Application submitted, awaiting review.
    Pending,
    /// Application approved by Owner.
    Approved,
    /// Application rejected by Owner.
    Rejected,
    /// Application withdrawn by applicant.
    Withdrawn,
    /// Role was revoked after approval.
    Revoked,
}

/// Type of role being requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationType {
    /// Requesting Cheater role (24 cheat powers).
    Cheater,
    /// Requesting Admin role (administrative privileges).
    Admin,
}

impl ApplicationType {
    /// Convert to Role.
    pub fn to_role(self) -> Role {
        match self {
            ApplicationType::Cheater => Role::Cheater,
            ApplicationType::Admin => Role::Admin,
        }
    }

    /// Description for UI.
    pub fn description(self) -> &'static str {
        match self {
            ApplicationType::Cheater => "Запрос роли Cheater (игровые способности)",
            ApplicationType::Admin => "Запрос роли Admin (административные права)",
        }
    }
}

/// A role application submitted by a player.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Application {
    /// Unique application ID.
    pub id: String,
    /// User ID of the applicant.
    pub applicant_id: i64,
    /// Username of the applicant (for display).
    pub applicant_username: String,
    /// Type of role being requested.
    pub application_type: ApplicationType,
    /// Current status.
    pub status: ApplicationStatus,
    /// Reason provided by applicant.
    pub reason: String,
    /// Internal notes from reviewer (Owner only).
    pub reviewer_notes: Option<String>,
    /// User ID of the reviewer (Owner who approved/rejected).
    pub reviewer_id: Option<i64>,
    /// When the application was submitted.
    pub created_at: DateTime<Utc>,
    /// When the application was last updated.
    pub updated_at: DateTime<Utc>,
    /// When the application was reviewed (approved/rejected).
    pub reviewed_at: Option<DateTime<Utc>>,
    /// When the role was revoked (if applicable).
    pub revoked_at: Option<DateTime<Utc>>,
}

impl Application {
    /// Create a new application.
    pub fn new(
        id: String,
        applicant_id: i64,
        applicant_username: String,
        application_type: ApplicationType,
        reason: String,
    ) -> Self {
        let now = Utc::now();
        Self {
            id,
            applicant_id,
            applicant_username,
            application_type,
            status: ApplicationStatus::Pending,
            reason,
            reviewer_notes: None,
            reviewer_id: None,
            created_at: now,
            updated_at: now,
            reviewed_at: None,
            revoked_at: None,
        }
    }

    /// Approve the application.
    pub fn approve(&mut self, reviewer_id: i64, notes: Option<String>) {
        self.status = ApplicationStatus::Approved;
        self.reviewer_id = Some(reviewer_id);
        self.reviewer_notes = notes;
        self.reviewed_at = Some(Utc::now());
        self.updated_at = Utc::now();
    }

    /// Reject the application.
    pub fn reject(&mut self, reviewer_id: i64, notes: Option<String>) {
        self.status = ApplicationStatus::Rejected;
        self.reviewer_id = Some(reviewer_id);
        self.reviewer_notes = notes;
        self.reviewed_at = Some(Utc::now());
        self.updated_at = Utc::now();
    }

    /// Withdraw the application (by applicant).
    pub fn withdraw(&mut self) {
        self.status = ApplicationStatus::Withdrawn;
        self.updated_at = Utc::now();
    }

    /// Revoke the role (after approval).
    pub fn revoke(&mut self, reviewer_id: i64, notes: Option<String>) {
        self.status = ApplicationStatus::Revoked;
        self.reviewer_id = Some(reviewer_id);
        self.reviewer_notes = notes;
        self.revoked_at = Some(Utc::now());
        self.updated_at = Utc::now();
    }

    /// Check if application is pending.
    pub fn is_pending(&self) -> bool {
        self.status == ApplicationStatus::Pending
    }

    /// Check if application is approved.
    pub fn is_approved(&self) -> bool {
        self.status == ApplicationStatus::Approved
    }
}

/// Summary of application for listing.
#[derive(Debug, Clone, Serialize)]
pub struct ApplicationSummary {
    /// Application identifier.
    pub id: String,
    /// Account that filed the application.
    pub applicant_id: i64,
    /// Applicant's display name.
    pub applicant_username: String,
    /// Role the applicant asks for.
    pub application_type: ApplicationType,
    /// Current review state.
    pub status: ApplicationStatus,
    /// Applicant's justification.
    pub reason: String,
    /// When the application was filed.
    pub created_at: DateTime<Utc>,
}

impl From<&Application> for ApplicationSummary {
    fn from(app: &Application) -> Self {
        Self {
            id: app.id.clone(),
            applicant_id: app.applicant_id,
            applicant_username: app.applicant_username.clone(),
            application_type: app.application_type,
            status: app.status,
            reason: app.reason.clone(),
            created_at: app.created_at,
        }
    }
}

/// Filter for querying applications.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplicationFilter {
    /// Filter by status.
    pub status: Option<ApplicationStatus>,
    /// Filter by application type.
    pub application_type: Option<ApplicationType>,
    /// Filter by applicant ID.
    pub applicant_id: Option<i64>,
    /// Filter by reviewer ID.
    pub reviewer_id: Option<i64>,
    /// Pagination offset.
    pub offset: Option<i64>,
    /// Pagination limit.
    pub limit: Option<i64>,
}

/// Statistics about applications.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplicationStats {
    /// All applications.
    pub total: i64,
    /// Applications awaiting review.
    pub pending: i64,
    /// Applications granted.
    pub approved: i64,
    /// Applications declined.
    pub rejected: i64,
    /// Applications cancelled by the applicant.
    pub withdrawn: i64,
    /// Approved applications later taken back.
    pub revoked: i64,
    /// Applications for the cheater role.
    pub cheater_applications: i64,
    /// Applications for the admin role.
    pub admin_applications: i64,
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_application_lifecycle() {
        let mut app = Application::new(
            "app_1".to_string(),
            1,
            "test_user".to_string(),
            ApplicationType::Cheater,
            "I want to use cheat powers".to_string(),
        );

        assert!(app.is_pending());
        assert_eq!(app.status, ApplicationStatus::Pending);

        app.approve(999, Some("Good player".to_string()));
        assert!(app.is_approved());
        assert_eq!(app.status, ApplicationStatus::Approved);
        assert_eq!(app.reviewer_id, Some(999));
        assert!(app.reviewed_at.is_some());
    }

    #[test]
    fn test_application_rejection() {
        let mut app = Application::new(
            "app_2".to_string(),
            2,
            "test_user_2".to_string(),
            ApplicationType::Admin,
            "I want admin access".to_string(),
        );

        app.reject(999, Some("Not ready yet".to_string()));
        assert_eq!(app.status, ApplicationStatus::Rejected);
        assert!(app.reviewed_at.is_some());
    }

    #[test]
    fn test_application_withdrawal() {
        let mut app = Application::new(
            "app_3".to_string(),
            3,
            "test_user_3".to_string(),
            ApplicationType::Cheater,
            "Request".to_string(),
        );

        app.withdraw();
        assert_eq!(app.status, ApplicationStatus::Withdrawn);
    }

    #[test]
    fn test_application_revocation() {
        let mut app = Application::new(
            "app_4".to_string(),
            4,
            "test_user_4".to_string(),
            ApplicationType::Cheater,
            "Request".to_string(),
        );

        app.approve(999, None);
        app.revoke(999, Some("Violated rules".to_string()));
        assert_eq!(app.status, ApplicationStatus::Revoked);
        assert!(app.revoked_at.is_some());
    }

    #[test]
    fn test_application_type_to_role() {
        assert_eq!(ApplicationType::Cheater.to_role(), Role::Cheater);
        assert_eq!(ApplicationType::Admin.to_role(), Role::Admin);
    }
}
