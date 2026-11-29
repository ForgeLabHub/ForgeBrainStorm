//! Account roles.
//!
//! A role belongs to the account (`users.role`), not to the session, so signing
//! in again never promotes or demotes anybody. Privilege is granted by an
//! existing administrator (`POST /api/admin/users/role`) or by the deployment's
//! `BOOTSTRAP_ADMIN_USERNAME`. Nothing a player types at registration can raise
//! their own role: the password is only ever compared against a stored hash.

use serde::{Deserialize, Serialize};

/// Role stored in `users.role` and sent to the client as `role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Ordinary player.
    #[default]
    Player,
    /// Player with private in-game abilities (see [`crate::cheat`]).
    Cheater,
    /// Can open the admin panel and act on other accounts.
    Admin,
}

impl Role {
    /// Wire representation used in the database and the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Cheater => "cheater",
            Role::Admin => "admin",
        }
    }

    /// Parse the wire representation; `None` for an unknown role.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "player" => Some(Role::Player),
            "cheater" => Some(Role::Cheater),
            "admin" => Some(Role::Admin),
            _ => None,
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

    /// Can open the admin panel and act on other accounts.
    pub fn can_administer(self) -> bool {
        self.is_admin()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_round_trip() {
        for role in [Role::Player, Role::Cheater, Role::Admin] {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
    }

    #[test]
    fn unknown_role_is_rejected() {
        assert_eq!(Role::parse("root"), None);
        assert_eq!(Role::parse(""), None);
    }

    #[test]
    fn only_admin_can_administer() {
        assert!(Role::Admin.can_administer());
        assert!(!Role::Cheater.can_administer());
        assert!(!Role::Player.can_administer());
    }
}
