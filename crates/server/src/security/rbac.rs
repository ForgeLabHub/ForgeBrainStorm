//! Role-Based Access Control (RBAC).
//!
//! Defines roles and permissions for the application:
//! - User: Can play games, view own profile
//! - Moderator: Can moderate chat, kick players
//! - Admin: Full access to all features
//!
//! Permissions are checked via middleware on protected routes.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use thiserror::Error;

/// RBAC errors.
#[derive(Debug, Error)]
pub enum RbacError {
    #[error("Insufficient permissions: required {required}, have {have}")]
    InsufficientPermissions { required: String, have: String },
    #[error("Unauthorized access")]
    Unauthorized,
    #[error("Invalid role: {0}")]
    InvalidRole(String),
}

impl IntoResponse for RbacError {
    fn into_response(self) -> Response {
        let status = match &self {
            RbacError::InsufficientPermissions { .. } => StatusCode::FORBIDDEN,
            RbacError::Unauthorized => StatusCode::UNAUTHORIZED,
            RbacError::InvalidRole(_) => StatusCode::BAD_REQUEST,
        };

        let body = serde_json::json!({
            "error": "rbac_error",
            "message": self.to_string()
        });
        (status, axum::Json(body)).into_response()
    }
}

/// Available permissions in the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    // User permissions
    ViewProfile,
    EditProfile,
    CreateRoom,
    JoinRoom,
    PlayGame,
    ViewLeaderboard,

    // Moderator permissions
    ModerateChat,
    KickPlayer,
    MutePlayer,
    ViewReports,

    // Admin permissions
    ManageUsers,
    ManageRooms,
    ManageSettings,
    ViewAnalytics,
    SystemAdmin,
}

impl Permission {
    /// Get all permissions.
    pub fn all() -> HashSet<Permission> {
        use Permission::*;
        [
            ViewProfile,
            EditProfile,
            CreateRoom,
            JoinRoom,
            PlayGame,
            ViewLeaderboard,
            ModerateChat,
            KickPlayer,
            MutePlayer,
            ViewReports,
            ManageUsers,
            ManageRooms,
            ManageSettings,
            ViewAnalytics,
            SystemAdmin,
        ]
        .iter()
        .cloned()
        .collect()
    }
}

/// User roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Regular user with basic permissions
    User,
    /// Moderator with chat management permissions
    Moderator,
    /// Administrator with full access
    Admin,
}

impl Role {
    /// Get permissions for this role.
    pub fn permissions(&self) -> HashSet<Permission> {
        use Permission::*;
        match self {
            Role::User => [
                ViewProfile,
                EditProfile,
                CreateRoom,
                JoinRoom,
                PlayGame,
                ViewLeaderboard,
            ]
            .iter()
            .cloned()
            .collect(),

            Role::Moderator => {
                let mut perms = Self::permissions(&Role::User);
                perms.extend([ModerateChat, KickPlayer, MutePlayer, ViewReports]);
                perms
            }

            Role::Admin => Permission::all(),
        }
    }

    /// Check if this role has a specific permission.
    pub fn has_permission(&self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }

    /// Check if this role has all required permissions.
    pub fn has_permissions(&self, required: &[Permission]) -> bool {
        let perms = self.permissions();
        required.iter().all(|p| perms.contains(p))
    }

    /// Parse role from string.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Result<Self, RbacError> {
        match s.to_lowercase().as_str() {
            "user" => Ok(Role::User),
            "moderator" => Ok(Role::Moderator),
            "admin" => Ok(Role::Admin),
            _ => Err(RbacError::InvalidRole(s.to_string())),
        }
    }

    /// Get role name as string.
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Moderator => "moderator",
            Role::Admin => "admin",
        }
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Role checker for middleware.
#[derive(Debug, Clone)]
pub struct RoleChecker {
    pub required_role: Role,
}

impl RoleChecker {
    /// Create a new role checker.
    pub fn new(required_role: Role) -> Self {
        Self { required_role }
    }

    /// Check if user has the required role.
    pub fn check(&self, user_role: Role) -> Result<(), RbacError> {
        // Admin always has access
        if user_role == Role::Admin {
            return Ok(());
        }

        // Check if user role matches or is higher
        let role_level = |role: Role| match role {
            Role::User => 0,
            Role::Moderator => 1,
            Role::Admin => 2,
        };

        if role_level(user_role) >= role_level(self.required_role) {
            Ok(())
        } else {
            Err(RbacError::InsufficientPermissions {
                required: self.required_role.to_string(),
                have: user_role.to_string(),
            })
        }
    }
}

/// Permission checker for middleware.
#[derive(Debug, Clone)]
pub struct PermissionChecker {
    pub required_permissions: Vec<Permission>,
}

impl PermissionChecker {
    /// Create a new permission checker.
    pub fn new(permissions: Vec<Permission>) -> Self {
        Self {
            required_permissions: permissions,
        }
    }

    /// Check if user has all required permissions.
    pub fn check(&self, user_role: Role) -> Result<(), RbacError> {
        if user_role.has_permissions(&self.required_permissions) {
            Ok(())
        } else {
            let missing: Vec<_> = self
                .required_permissions
                .iter()
                .filter(|p| !user_role.has_permission(**p))
                .collect();

            Err(RbacError::InsufficientPermissions {
                required: format!("{:?}", missing),
                have: user_role.to_string(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_role_permissions() {
        let user = Role::User;
        assert!(user.has_permission(Permission::ViewProfile));
        assert!(user.has_permission(Permission::CreateRoom));
        assert!(!user.has_permission(Permission::ManageUsers));

        let moderator = Role::Moderator;
        assert!(moderator.has_permission(Permission::ViewProfile));
        assert!(moderator.has_permission(Permission::ModerateChat));
        assert!(!moderator.has_permission(Permission::ManageUsers));

        let admin = Role::Admin;
        assert!(admin.has_permission(Permission::ViewProfile));
        assert!(admin.has_permission(Permission::ModerateChat));
        assert!(admin.has_permission(Permission::ManageUsers));
    }

    #[test]
    fn test_role_checker() {
        let checker = RoleChecker::new(Role::Moderator);

        assert!(checker.check(Role::User).is_err());
        assert!(checker.check(Role::Moderator).is_ok());
        assert!(checker.check(Role::Admin).is_ok()); // Admin always has access
    }

    #[test]
    fn test_permission_checker() {
        let checker =
            PermissionChecker::new(vec![Permission::ViewProfile, Permission::ModerateChat]);

        assert!(checker.check(Role::User).is_err());
        assert!(checker.check(Role::Moderator).is_ok());
        assert!(checker.check(Role::Admin).is_ok());
    }
}
