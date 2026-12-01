//! Permission system for ForgeBrainStorm.
//!
//! Centralized permission checks for all actions in the system.
//! Roles: Player, Cheater, Admin, Owner (hierarchical)
//!
//! Hidden hierarchy: Cheater, Admin, Owner are not revealed to regular players.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Account roles in hierarchical order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Regular player with no special privileges.
    Player = 0,
    /// Hidden role with 24 cheat powers in games.
    Cheater = 1,
    /// Hidden role with administrative privileges.
    Admin = 2,
    /// Highest level: full system control, all Admin + Cheater powers + Owner-specific abilities.
    Owner = 3,
}

impl Role {
    /// Parse role from string.
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_lowercase().as_str() {
            "player" => Some(Role::Player),
            "cheater" => Some(Role::Cheater),
            "admin" => Some(Role::Admin),
            "owner" => Some(Role::Owner),
            _ => None,
        }
    }

    /// Wire representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Cheater => "cheater",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }

    /// Check if this role is hidden from regular players.
    pub fn is_hidden(self) -> bool {
        matches!(self, Role::Cheater | Role::Admin | Role::Owner)
    }

    /// Check if this role inherits permissions from another role.
    pub fn inherits(self, other: Role) -> bool {
        self >= other
    }

    /// Check if role can access admin panel.
    pub fn can_access_admin_panel(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// Check if role can access owner panel.
    pub fn can_access_owner_panel(self) -> bool {
        self == Role::Owner
    }

    /// Check if role can use cheat powers in games.
    pub fn can_use_cheat_powers(self) -> bool {
        matches!(self, Role::Cheater | Role::Admin | Role::Owner)
    }

    /// Check if role can assign other roles.
    pub fn can_assign_role(self, target_role: Role) -> bool {
        match self {
            Role::Player | Role::Cheater => false,
            Role::Admin => target_role == Role::Player, // Admin can only reset to Player
            Role::Owner => true,                        // Owner can assign any role
        }
    }

    /// Check if role can approve applications for hidden roles.
    pub fn can_approve_applications(self) -> bool {
        self == Role::Owner
    }

    /// Check if role can use ghost mode.
    pub fn can_use_ghost_mode(self) -> bool {
        self == Role::Owner
    }

    /// Check if role can manage rooms (kick, close, etc).
    pub fn can_manage_rooms(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// Check if role can manage users (ban, mute, etc).
    pub fn can_manage_users(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// Check if role can view audit logs.
    pub fn can_view_audit_logs(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// Check if role can execute system commands.
    pub fn can_execute_system_commands(self) -> bool {
        self == Role::Owner
    }
}

/// Specific permissions in the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    // === Game Permissions ===
    /// Can create rooms.
    CreateRooms,
    /// Can join rooms.
    JoinRooms,
    /// Can use power-ups (regular items).
    UsePowerUps,
    /// Can use cheat powers (hidden abilities).
    UseCheatPowers,
    /// Can see hidden information (correct answers, etc).
    SeeHiddenInfo,

    // === Chat Permissions ===
    /// Can send chat messages.
    SendChatMessages,
    /// Can send emojis.
    SendEmojis,

    // === Room Management ===
    /// Can kick players from rooms.
    KickPlayers,
    /// Can close rooms.
    CloseRooms,
    /// Can change room settings.
    ChangeRoomSettings,
    /// Can start games.
    StartGames,

    // === User Management ===
    /// Can ban users.
    BanUsers,
    /// Can mute users.
    MuteUsers,
    /// Can warn users.
    WarnUsers,
    /// Can view user profiles (detailed).
    ViewUserProfiles,

    // === Admin Permissions ===
    /// Can access admin panel.
    AccessAdminPanel,
    /// Can view admin statistics.
    ViewAdminStats,
    /// Can manage sessions.
    ManageSessions,
    /// Can view audit logs.
    ViewAuditLogs,

    // === Owner Permissions ===
    /// Can access owner panel.
    AccessOwnerPanel,
    /// Can assign roles.
    AssignRoles,
    /// Can approve applications.
    ApproveApplications,
    /// Can use ghost mode.
    UseGhostMode,
    /// Can execute system commands.
    ExecuteSystemCommands,
    /// Can manage AI.
    ManageAI,
    /// Can rollback changes.
    RollbackChanges,
    /// Can manage system configuration.
    ManageSystemConfig,
}

impl Permission {
    /// Get the minimum role required for this permission.
    pub fn required_role(self) -> Role {
        match self {
            // Player permissions
            Permission::CreateRooms
            | Permission::JoinRooms
            | Permission::UsePowerUps
            | Permission::SendChatMessages
            | Permission::SendEmojis => Role::Player,

            // Cheater permissions
            Permission::UseCheatPowers | Permission::SeeHiddenInfo => Role::Cheater,

            // Room management (Admin+)
            Permission::KickPlayers
            | Permission::CloseRooms
            | Permission::ChangeRoomSettings
            | Permission::StartGames => Role::Admin,

            // User management (Admin+)
            Permission::BanUsers
            | Permission::MuteUsers
            | Permission::WarnUsers
            | Permission::ViewUserProfiles => Role::Admin,

            // Admin panel (Admin+)
            Permission::AccessAdminPanel
            | Permission::ViewAdminStats
            | Permission::ManageSessions
            | Permission::ViewAuditLogs => Role::Admin,

            // Owner only
            Permission::AccessOwnerPanel
            | Permission::AssignRoles
            | Permission::ApproveApplications
            | Permission::UseGhostMode
            | Permission::ExecuteSystemCommands
            | Permission::ManageAI
            | Permission::RollbackChanges
            | Permission::ManageSystemConfig => Role::Owner,
        }
    }

    /// Check if a role has this permission.
    pub fn is_granted_to(self, role: Role) -> bool {
        role >= self.required_role()
    }

    /// Description for UI.
    pub fn description(self) -> &'static str {
        match self {
            Permission::CreateRooms => "Создание комнат",
            Permission::JoinRooms => "Присоединение к комнатам",
            Permission::UsePowerUps => "Использование обычных усилений",
            Permission::UseCheatPowers => "Использование чит-способностей",
            Permission::SeeHiddenInfo => "Просмотр скрытой информации",
            Permission::SendChatMessages => "Отправка сообщений в чат",
            Permission::SendEmojis => "Отправка эмодзи",
            Permission::KickPlayers => "Кик игроков",
            Permission::CloseRooms => "Закрытие комнат",
            Permission::ChangeRoomSettings => "Изменение настроек комнат",
            Permission::StartGames => "Начало игр",
            Permission::BanUsers => "Бан пользователей",
            Permission::MuteUsers => "Мут пользователей",
            Permission::WarnUsers => "Предупреждения пользователей",
            Permission::ViewUserProfiles => "Просмотр профилей пользователей",
            Permission::AccessAdminPanel => "Доступ к админ-панели",
            Permission::ViewAdminStats => "Просмотр админ-статистики",
            Permission::ManageSessions => "Управление сессиями",
            Permission::ViewAuditLogs => "Просмотр логов аудита",
            Permission::AccessOwnerPanel => "Доступ к Owner-панели",
            Permission::AssignRoles => "Назначение ролей",
            Permission::ApproveApplications => "Одобрение заявок",
            Permission::UseGhostMode => "Использование Ghost Mode",
            Permission::ExecuteSystemCommands => "Выполнение системных команд",
            Permission::ManageAI => "Управление AI",
            Permission::RollbackChanges => "Откат изменений",
            Permission::ManageSystemConfig => "Управление конфигурацией системы",
        }
    }
}

/// Permission checker for validating actions.
pub struct PermissionChecker;

impl PermissionChecker {
    /// Check if a role has a specific permission.
    pub fn check(role: Role, permission: Permission) -> Result<(), PermissionError> {
        if permission.is_granted_to(role) {
            Ok(())
        } else {
            Err(PermissionError::InsufficientPermissions {
                required: permission.required_role(),
                actual: role,
                permission,
            })
        }
    }

    /// Check if a role has all required permissions.
    pub fn check_all(role: Role, permissions: &[Permission]) -> Result<(), PermissionError> {
        for &permission in permissions {
            Self::check(role, permission)?;
        }
        Ok(())
    }

    /// Check if a role has any of the required permissions.
    pub fn check_any(role: Role, permissions: &[Permission]) -> Result<(), PermissionError> {
        if permissions.iter().any(|&p| p.is_granted_to(role)) {
            Ok(())
        } else {
            Err(PermissionError::InsufficientPermissions {
                required: permissions
                    .iter()
                    .map(|p| p.required_role())
                    .min()
                    .unwrap_or(Role::Player),
                actual: role,
                permission: permissions[0],
            })
        }
    }

    /// Get all permissions for a role.
    pub fn get_permissions(role: Role) -> HashSet<Permission> {
        let mut permissions = HashSet::new();

        // Add all permissions that are granted to this role
        let all_permissions = [
            Permission::CreateRooms,
            Permission::JoinRooms,
            Permission::UsePowerUps,
            Permission::UseCheatPowers,
            Permission::SeeHiddenInfo,
            Permission::SendChatMessages,
            Permission::SendEmojis,
            Permission::KickPlayers,
            Permission::CloseRooms,
            Permission::ChangeRoomSettings,
            Permission::StartGames,
            Permission::BanUsers,
            Permission::MuteUsers,
            Permission::WarnUsers,
            Permission::ViewUserProfiles,
            Permission::AccessAdminPanel,
            Permission::ViewAdminStats,
            Permission::ManageSessions,
            Permission::ViewAuditLogs,
            Permission::AccessOwnerPanel,
            Permission::AssignRoles,
            Permission::ApproveApplications,
            Permission::UseGhostMode,
            Permission::ExecuteSystemCommands,
            Permission::ManageAI,
            Permission::RollbackChanges,
            Permission::ManageSystemConfig,
        ];

        for permission in all_permissions {
            if permission.is_granted_to(role) {
                permissions.insert(permission);
            }
        }

        permissions
    }
}

/// Permission error types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionError {
    /// User doesn't have required permissions.
    InsufficientPermissions {
        /// Role needed for the action.
        required: Role,
        /// Role the user actually holds.
        actual: Role,
        /// The permission that was checked.
        permission: Permission,
    },
    /// Action requires approval but wasn't approved.
    ApprovalRequired {
        /// Identifier of the gated action.
        action: String,
    },
    /// Role assignment is not allowed.
    RoleAssignmentNotAllowed {
        /// Role the user currently holds.
        from_role: Role,
        /// Role the user tried to grant.
        to_role: Role,
    },
}

impl std::fmt::Display for PermissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PermissionError::InsufficientPermissions {
                required,
                actual,
                permission,
            } => {
                write!(
                    f,
                    "Недостаточно прав для '{}': требуется {:?}, у вас {:?}",
                    permission.description(),
                    required,
                    actual
                )
            }
            PermissionError::ApprovalRequired { action } => {
                write!(f, "Действие '{}' требует подтверждения владельца", action)
            }
            PermissionError::RoleAssignmentNotAllowed { from_role, to_role } => {
                write!(
                    f,
                    "Назначение роли {:?} пользователем с ролью {:?} не разрешено",
                    to_role, from_role
                )
            }
        }
    }
}

impl std::error::Error for PermissionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_role_hierarchy() {
        assert!(Role::Owner > Role::Admin);
        assert!(Role::Admin > Role::Cheater);
        assert!(Role::Cheater > Role::Player);
    }

    #[test]
    fn test_role_inheritance() {
        assert!(Role::Owner.inherits(Role::Admin));
        assert!(Role::Owner.inherits(Role::Cheater));
        assert!(Role::Owner.inherits(Role::Player));

        assert!(Role::Admin.inherits(Role::Player));
        // Admin keeps every Cheater power, exactly like `is_cheater` says.
        assert!(Role::Admin.inherits(Role::Cheater));

        assert!(!Role::Player.inherits(Role::Cheater));
    }

    #[test]
    fn test_hidden_roles() {
        assert!(!Role::Player.is_hidden());
        assert!(Role::Cheater.is_hidden());
        assert!(Role::Admin.is_hidden());
        assert!(Role::Owner.is_hidden());
    }

    #[test]
    fn test_permission_checks() {
        // Player can create rooms
        assert!(Permission::CreateRooms.is_granted_to(Role::Player));

        // Only Cheater+ can use cheat powers
        assert!(!Permission::UseCheatPowers.is_granted_to(Role::Player));
        assert!(Permission::UseCheatPowers.is_granted_to(Role::Cheater));
        assert!(Permission::UseCheatPowers.is_granted_to(Role::Admin));
        assert!(Permission::UseCheatPowers.is_granted_to(Role::Owner));

        // Only Admin+ can access admin panel
        assert!(!Permission::AccessAdminPanel.is_granted_to(Role::Player));
        assert!(!Permission::AccessAdminPanel.is_granted_to(Role::Cheater));
        assert!(Permission::AccessAdminPanel.is_granted_to(Role::Admin));
        assert!(Permission::AccessAdminPanel.is_granted_to(Role::Owner));

        // Only Owner can assign roles
        assert!(!Permission::AssignRoles.is_granted_to(Role::Admin));
        assert!(Permission::AssignRoles.is_granted_to(Role::Owner));
    }

    #[test]
    fn test_permission_checker() {
        assert!(PermissionChecker::check(Role::Player, Permission::CreateRooms).is_ok());
        assert!(PermissionChecker::check(Role::Player, Permission::UseCheatPowers).is_err());
        assert!(PermissionChecker::check(Role::Cheater, Permission::UseCheatPowers).is_ok());
        assert!(PermissionChecker::check(Role::Admin, Permission::AccessAdminPanel).is_ok());
        assert!(PermissionChecker::check(Role::Owner, Permission::AssignRoles).is_ok());
    }

    #[test]
    fn test_role_assignment_permissions() {
        // Owner can assign any role
        assert!(Role::Owner.can_assign_role(Role::Player));
        assert!(Role::Owner.can_assign_role(Role::Cheater));
        assert!(Role::Owner.can_assign_role(Role::Admin));
        assert!(Role::Owner.can_assign_role(Role::Owner));

        // Admin can only reset to Player
        assert!(Role::Admin.can_assign_role(Role::Player));
        assert!(!Role::Admin.can_assign_role(Role::Cheater));
        assert!(!Role::Admin.can_assign_role(Role::Admin));
        assert!(!Role::Admin.can_assign_role(Role::Owner));

        // Cheater and Player cannot assign roles
        assert!(!Role::Cheater.can_assign_role(Role::Player));
        assert!(!Role::Player.can_assign_role(Role::Player));
    }

    #[test]
    fn test_get_permissions() {
        let player_perms = PermissionChecker::get_permissions(Role::Player);
        assert!(player_perms.contains(&Permission::CreateRooms));
        assert!(!player_perms.contains(&Permission::UseCheatPowers));

        let cheater_perms = PermissionChecker::get_permissions(Role::Cheater);
        assert!(cheater_perms.contains(&Permission::UseCheatPowers));
        assert!(!cheater_perms.contains(&Permission::AccessAdminPanel));

        let admin_perms = PermissionChecker::get_permissions(Role::Admin);
        assert!(admin_perms.contains(&Permission::AccessAdminPanel));
        assert!(!admin_perms.contains(&Permission::AssignRoles));

        let owner_perms = PermissionChecker::get_permissions(Role::Owner);
        assert!(owner_perms.contains(&Permission::AssignRoles));
        assert!(owner_perms.contains(&Permission::AccessOwnerPanel));
    }
}
