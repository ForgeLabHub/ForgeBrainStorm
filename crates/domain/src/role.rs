//! Account roles.
//!
//! A role belongs to the account (`users.role`), not to the session, so signing
//! in again never promotes or demotes anybody. Privilege is granted by an
//! existing administrator (`POST /api/admin/users/role`), by the deployment's
//! `BOOTSTRAP_ADMIN_USERNAME`, or by special passwords known only to the system
//! operators (these are intentionally undocumented for security reasons).
//!
//! Roles form a ladder: `player < cheater < admin < owner`. Each step keeps
//! what the step below it can do, which is why the capability helpers
//! (`can_administer`, `can_cheat`) exist instead of matching variants by hand.

use serde::{Deserialize, Serialize};

/// Role stored in `users.role` and sent to the client as `role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Ordinary player.
    #[default]
    Player,
    /// Player with private in-game abilities (see [`crate::cheat`]).
    Cheater,
    /// Can open the admin panel and act on other accounts.
    Admin,
    /// Runs the deployment: every admin and cheater ability, plus the owner
    /// console (AI actions, ghost mode, live code edits).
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

    /// True for administrators.
    pub fn is_admin(self) -> bool {
        matches!(self, Role::Admin)
    }

    /// True for cheaters.
    pub fn is_cheater(self) -> bool {
        matches!(self, Role::Cheater)
    }

    /// True for the deployment owner.
    pub fn is_owner(self) -> bool {
        matches!(self, Role::Owner)
    }

    /// Can open the admin panel and act on other accounts.
    pub fn can_administer(self) -> bool {
        matches!(self, Role::Admin | Role::Owner)
    }

    /// Has the cheater palette. The owner keeps it without the budget limits.
    pub fn can_cheat(self) -> bool {
        matches!(self, Role::Cheater | Role::Owner)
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
}
