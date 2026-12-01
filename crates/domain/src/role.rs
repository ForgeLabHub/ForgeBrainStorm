//! Account roles and permissions.
//!
//! A role belongs to the account (`users.role`), not to the session, so signing
//! in again never promotes or demotes anybody. Privilege is granted by an
//! existing owner (`POST /api/admin/users/role`) or by an operator with direct
//! database access; registration always creates a `player`. There is no code,
//! username or request field that hands out a hidden role.
//!
//! Role hierarchy: Player < Cheater < Admin < Owner
//! Cheater, Admin, and Owner are hidden roles - regular players don't see them.

use serde::{Deserialize, Serialize};

/// Role stored in `users.role` and sent to the client as `role`.
///
/// # Hierarchy
///
/// - `Player`: Regular player with no special privileges
/// - `Cheater`: Hidden role with 24 cheat powers in games
/// - `Admin`: Hidden role with administrative privileges
/// - `Owner`: Highest level with full system control
///
/// # Hidden Roles
///
/// Cheater, Admin, and Owner are hidden from regular players.
/// They should not be revealed in:
/// - Public profiles
/// - Leaderboards
/// - Player lists
/// - Public API responses
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Ordinary player.
    #[default]
    Player,
    /// Player with private in-game abilities (see [`crate::cheat`]).
    /// Hidden from regular players.
    Cheater,
    /// Can open the admin panel and act on other accounts.
    /// Hidden from regular players.
    Admin,
    /// Highest level: full system control, all Admin + Cheater powers + Owner-specific abilities.
    /// Hidden from everyone except other Owners.
    Owner,
}

impl Role {
    /// Wire representation used in the database and the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Cheater => "cheater",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }

    /// Parse the wire representation; `None` for an unknown role.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "player" => Some(Role::Player),
            "cheater" => Some(Role::Cheater),
            "admin" => Some(Role::Admin),
            "owner" => Some(Role::Owner),
            _ => None,
        }
    }

    /// Every role, weakest first.
    pub const ALL: [Role; 4] = [Role::Player, Role::Cheater, Role::Admin, Role::Owner];

    /// Human label for the UI.
    pub fn label(self) -> &'static str {
        match self {
            Role::Player => "Игрок",
            Role::Cheater => "Читер",
            Role::Admin => "Админ",
            Role::Owner => "Владелец",
        }
    }

    /// True for administrators and owners.
    pub fn is_admin(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// True for cheaters (including Admin and Owner who inherit Cheater powers).
    pub fn is_cheater(self) -> bool {
        matches!(self, Role::Cheater | Role::Admin | Role::Owner)
    }

    /// True for owners only.
    pub fn is_owner(self) -> bool {
        matches!(self, Role::Owner)
    }

    /// Can open the admin panel and act on other accounts.
    pub fn can_administer(self) -> bool {
        self.is_admin()
    }

    /// Has the cheater palette. The owner keeps it without the budget limits.
    pub fn can_cheat(self) -> bool {
        matches!(self, Role::Cheater | Role::Owner)
    }

    /// Check if this role is hidden from regular players.
    pub fn is_hidden(self) -> bool {
        matches!(self, Role::Cheater | Role::Admin | Role::Owner)
    }

    /// Check if this role inherits permissions from another role.
    /// Owner > Admin > Cheater > Player
    pub fn inherits(self, other: Role) -> bool {
        self >= other
    }

    /// Check if this role can assign the target role.
    pub fn can_assign_role(self, target_role: Role) -> bool {
        match self {
            Role::Player | Role::Cheater => false,
            Role::Admin => target_role == Role::Player, // Admin can only reset to Player
            Role::Owner => true,                        // Owner can assign any role
        }
    }

    /// Can this role act on an account that currently holds `target`?
    ///
    /// Strictly below only: an admin may manage cheaters and players but never
    /// another admin, and the owner is the only role that may manage an owner.
    /// Equal roles are peers — letting peers delete or ban each other is how a
    /// single compromised admin account takes the deployment over.
    pub fn can_manage_account(self, target: Role) -> bool {
        self.is_owner() || self > target
    }

    /// Check if this role can approve applications for hidden roles.
    pub fn can_approve_applications(self) -> bool {
        self == Role::Owner
    }

    /// Check if this role can use ghost mode.
    pub fn can_use_ghost_mode(self) -> bool {
        self == Role::Owner
    }

    /// Role level for comparison (higher = more privileged).
    pub fn level(self) -> u8 {
        match self {
            Role::Player => 0,
            Role::Cheater => 1,
            Role::Admin => 2,
            Role::Owner => 3,
        }
    }

    /// Description for UI (for hidden roles, only shown to those with access).
    pub fn description(self) -> &'static str {
        match self {
            Role::Player => "Обычный игрок",
            Role::Cheater => "Игрок с чит-способностями (скрытая роль)",
            Role::Admin => "Администратор (скрытая роль)",
            Role::Owner => "Владелец системы (скрытая роль)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_round_trip() {
        for role in Role::ALL {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
    }

    #[test]
    fn unknown_role_is_rejected() {
        assert_eq!(Role::parse("root"), None);
        assert_eq!(Role::parse(""), None);
        assert_eq!(Role::parse("superadmin"), None);
    }

    #[test]
    fn only_admin_and_owner_can_administer() {
        assert!(Role::Admin.can_administer());
        assert!(Role::Owner.can_administer());
        assert!(!Role::Cheater.can_administer());
        assert!(!Role::Player.can_administer());
    }

    #[test]
    fn owner_keeps_the_cheater_palette() {
        assert!(Role::Cheater.can_cheat());
        assert!(Role::Owner.can_cheat());
        assert!(!Role::Admin.can_cheat());
    }

    #[test]
    fn the_ladder_is_ordered() {
        assert!(Role::Player < Role::Cheater);
        assert!(Role::Cheater < Role::Admin);
        assert!(Role::Admin < Role::Owner);
    }

    #[test]
    fn hidden_roles() {
        assert!(!Role::Player.is_hidden());
        assert!(Role::Cheater.is_hidden());
        assert!(Role::Admin.is_hidden());
        assert!(Role::Owner.is_hidden());
    }

    #[test]
    fn role_hierarchy() {
        assert!(Role::Owner > Role::Admin);
        assert!(Role::Admin > Role::Cheater);
        assert!(Role::Cheater > Role::Player);

        assert!(Role::Owner.inherits(Role::Admin));
        assert!(Role::Owner.inherits(Role::Cheater));
        assert!(Role::Owner.inherits(Role::Player));

        assert!(Role::Admin.inherits(Role::Player));
        assert!(!Role::Player.inherits(Role::Cheater));
    }

    #[test]
    fn cheater_inheritance() {
        // Owner and Admin inherit Cheater powers
        assert!(Role::Owner.is_cheater());
        assert!(Role::Admin.is_cheater());
        assert!(Role::Cheater.is_cheater());
        assert!(!Role::Player.is_cheater());
    }

    #[test]
    fn role_assignment_permissions() {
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
    fn owner_specific_permissions() {
        assert!(Role::Owner.can_approve_applications());
        assert!(Role::Owner.can_use_ghost_mode());

        assert!(!Role::Admin.can_approve_applications());
        assert!(!Role::Admin.can_use_ghost_mode());

        assert!(!Role::Cheater.can_approve_applications());
        assert!(!Role::Player.can_approve_applications());
    }

    #[test]
    fn an_admin_cannot_manage_the_owner() {
        assert!(!Role::Admin.can_manage_account(Role::Owner));
        assert!(!Role::Cheater.can_manage_account(Role::Owner));
        assert!(!Role::Player.can_manage_account(Role::Owner));
    }

    #[test]
    fn peers_cannot_manage_each_other() {
        // The owner is the deliberate exception: it is the one role allowed to
        // act on another owner, otherwise a rogue owner could never be removed.
        for role in [Role::Player, Role::Cheater, Role::Admin] {
            assert!(
                !role.can_manage_account(role),
                "{role:?} must not be able to manage another {role:?}"
            );
        }
    }

    #[test]
    fn only_the_owner_manages_owners() {
        assert!(Role::Owner.can_manage_account(Role::Owner));
    }

    #[test]
    fn management_follows_the_ladder() {
        assert!(Role::Owner.can_manage_account(Role::Admin));
        assert!(Role::Owner.can_manage_account(Role::Player));
        assert!(Role::Admin.can_manage_account(Role::Cheater));
        assert!(Role::Admin.can_manage_account(Role::Player));
        assert!(Role::Cheater.can_manage_account(Role::Player));
        assert!(!Role::Admin.can_manage_account(Role::Admin));
        assert!(!Role::Cheater.can_manage_account(Role::Cheater));
        assert!(!Role::Player.can_manage_account(Role::Cheater));
    }
}
