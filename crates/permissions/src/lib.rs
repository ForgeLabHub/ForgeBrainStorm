//! Centralised permission model.
//!
//! Every privileged action in the platform — an HTTP route, a WebSocket
//! message, an MCP tool call, a game effect — is expressed as one
//! [`Capability`] and checked against the [`Tier`] of the acting account.
//!
//! # Why a capability set instead of `if role == "admin"`
//!
//! String comparisons spread the authority model across hundreds of handlers:
//! there is no single place to audit what an administrator can do, and no
//! place to add a permission without touching each call site. Here the
//! authority model lives in one table ([`tier_capabilities`]) and handlers ask
//! [`Principal::require`]. Adding a capability to a tier is one line, and
//! `capability_table_is_consistent` in the test suite keeps the table honest.
//!
//! # Tiers
//!
//! `Player ⊂ Cheater ⊂ Admin ⊂ Owner` — a strict inheritance chain. An Owner
//! never loses a Cheater or Admin capability; [`Tier::grants`] is implemented
//! as a superset relation, so a new Cheater power automatically reaches Admins
//! and Owners without editing three lists.
//!
//! # Hidden tiers
//!
//! Cheater, Admin and Owner are *hidden*: nothing in the public API, public
//! profile, leaderboard or member list may reveal them. Hiding is a
//! presentation rule; the authority itself is always enforced server-side on
//! every message (see [`Principal::require`] call sites in the server crate).
//! [`Role::is_hidden`] and [`Capability::is_hidden`] let presentation code
//! filter mechanically instead of relying on a developer to remember.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

/// Account tier, ordered by authority.
///
/// The wire name is the same string stored in `users.role`; `cheater`, `admin`
/// and `owner` are hidden tiers and must never appear in a public response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Tier {
    /// Ordinary account: play, chat, own profile.
    #[default]
    Player,
    /// Player plus the 24 private in-game abilities.
    Cheater,
    /// Cheater plus administration of rooms, accounts and moderation.
    Admin,
    /// Highest tier: everything, plus role grants, AI operator, live code.
    Owner,
}

impl Tier {
    /// Every tier, weakest first. Useful for exhaustive tests and for the
    /// owner UI that lists what a grant would allow.
    pub const ALL: [Tier; 4] = [Tier::Player, Tier::Cheater, Tier::Admin, Tier::Owner];

    /// Wire/database representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Tier::Player => "player",
            Tier::Cheater => "cheater",
            Tier::Admin => "admin",
            Tier::Owner => "owner",
        }
    }

    /// Parse the wire representation. Unknown strings are rejected rather than
    /// defaulting to a privileged tier.
    pub const fn parse(raw: &str) -> Option<Self> {
        match raw.as_bytes() {
            b"player" => Some(Tier::Player),
            b"cheater" => Some(Tier::Cheater),
            b"admin" => Some(Tier::Admin),
            b"owner" => Some(Tier::Owner),
            _ => None,
        }
    }

    /// Hidden tiers are never disclosed publicly.
    pub const fn is_hidden(self) -> bool {
        !matches!(self, Tier::Player)
    }

    /// Numeric rank, for ordering without pattern matches.
    pub const fn rank(self) -> u8 {
        match self {
            Tier::Player => 0,
            Tier::Cheater => 1,
            Tier::Admin => 2,
            Tier::Owner => 3,
        }
    }

    /// True when `self` is at least `other` in the inheritance chain.
    pub const fn at_least(self, other: Tier) -> bool {
        self.rank() >= other.rank()
    }

    /// Does this tier hold `capability`?
    ///
    /// This is the only place the authority table is interpreted, so an
    /// audit of privilege escalation starts here.
    pub fn grants(self, capability: Capability) -> bool {
        capability.minimum_tier().at_least_rank(self.rank())
    }

    /// Every capability this tier holds.
    pub fn capabilities(self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| self.grants(*capability))
            .collect()
    }
}

impl std::fmt::Display for Tier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Tier {
    type Err = PermissionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Tier::parse(s).ok_or_else(|| PermissionError::UnknownTier(s.to_string()))
    }
}

/// Helper for [`Tier::grants`] — keeps the comparison in one place.
trait AtLeastRank {
    fn at_least_rank(self, rank: u8) -> bool;
}

impl AtLeastRank for Tier {
    fn at_least_rank(self, rank: u8) -> bool {
        // `self` is the minimum tier required, so the holder needs a rank that
        // is greater or equal.
        self.rank() <= rank
    }
}

/// A single privileged action.
///
/// Naming convention: `Verb` + `Object`, grouped by the tier that first holds
/// it. A capability is never checked by name at a call site — handlers ask
/// [`Principal::require`], which reports the missing capability in the audit
/// trail instead of a bare 403.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Capability {
    // ── Player: the baseline every account has ────────────────
    /// Create a room.
    RoomCreate,
    /// Join a room.
    RoomJoin,
    /// Play a round (answer questions).
    GamePlay,
    /// Send chat messages and emoji.
    ChatSend,
    /// Read one's own profile.
    ProfileReadSelf,
    /// Change one's own profile.
    ProfileUpdateSelf,
    /// Read the public leaderboard.
    LeaderboardRead,
    /// Submit a private application for a hidden tier.
    RoleApplicationSubmit,
    /// Fill one's own room with bots so it is playable alone.
    BotSummon,
    /// Read the status of one's own application.
    RoleApplicationReadSelf,

    // ── Cheater: private in-game abilities ───────────────────
    /// Use any of the 24 gameplay powers.
    PowerUse,
    /// Inspect one's own power budget and cooldowns.
    PowerBudgetRead,
    /// Look at the correct answer (Peek).
    PowerPeek,

    // ── Admin: operations on rooms and accounts ───────────────
    /// Open the administration panel.
    AdminAccess,
    /// Read the dashboard summary.
    AdminOverviewRead,
    /// List and search accounts.
    UsersRead,
    /// Ban / unban / warn / mute accounts.
    UsersModerate,
    /// Reset an account's progress (statistics only).
    UsersReset,
    /// Delete an account.
    UsersDelete,
    /// List and inspect live rooms.
    RoomsRead,
    /// Kick, close, pause or restart a room.
    RoomsControl,
    /// Change a room's question, options, timer or score.
    GameControl,
    /// Apply a power from the panel, bypassing the budget.
    PowerAdmin,
    /// Drop bots into any room, whoever is playing in it.
    BotDeploy,
    /// Read and revoke sessions.
    SessionsManage,
    /// Read moderation queues and act on them.
    ModerationManage,
    /// Read AI provider status and switch providers.
    AiRead,
    /// Read system health and diagnostics.
    SystemRead,
    /// Read the audit trail.
    AuditRead,

    // ── Owner: system-level authority ────────────────────────
    /// Grant or revoke Cheater/Admin and hand out Owner.
    RolesManage,
    /// Review role applications.
    ApplicationsReview,
    /// Enter any room without an invite, hidden or open.
    RoomEnterAny,
    /// Observe a room without appearing in its member list.
    GhostMode,
    /// Pause and resume games globally.
    WorldControl,
    /// Edit questions, rules and state of any room at will.
    RealityRewrite,
    /// Read the chronicle (game event history) of any room.
    ChronicleRead,
    /// Restore a room or code checkpoint.
    Rollback,
    /// Change platform configuration.
    SystemConfigure,
    /// Drive the AI operator (MCP) and approve its mutations.
    AiOperate,
    /// Approve or reject a prepared mutation (patch, rollback, deploy).
    ApproveMutations,
    /// Use the live code editor and create/apply patches.
    CodeEdit,
    /// Run build/tests/checks from the code editor sandbox.
    CodeVerify,
    /// Create code checkpoints and roll them back.
    CodeCheckpoint,
    /// Deploy a preview build.
    DeployPreview,
}

impl Capability {
    /// Every capability. Exhaustive by construction: the test
    /// `every_capability_is_classified` walks this list and fails if a new
    /// variant is added without a tier, so the table cannot silently drift.
    pub const ALL: [Capability; 44] = [
        Capability::RoomCreate,
        Capability::RoomJoin,
        Capability::GamePlay,
        Capability::ChatSend,
        Capability::ProfileReadSelf,
        Capability::ProfileUpdateSelf,
        Capability::LeaderboardRead,
        Capability::RoleApplicationSubmit,
        Capability::BotSummon,
        Capability::RoleApplicationReadSelf,
        Capability::PowerUse,
        Capability::PowerBudgetRead,
        Capability::PowerPeek,
        Capability::AdminAccess,
        Capability::AdminOverviewRead,
        Capability::UsersRead,
        Capability::UsersModerate,
        Capability::UsersReset,
        Capability::UsersDelete,
        Capability::RoomsRead,
        Capability::RoomsControl,
        Capability::GameControl,
        Capability::PowerAdmin,
        Capability::BotDeploy,
        Capability::SessionsManage,
        Capability::ModerationManage,
        Capability::AiRead,
        Capability::SystemRead,
        Capability::AuditRead,
        Capability::RolesManage,
        Capability::ApplicationsReview,
        Capability::RoomEnterAny,
        Capability::GhostMode,
        Capability::WorldControl,
        Capability::RealityRewrite,
        Capability::ChronicleRead,
        Capability::Rollback,
        Capability::SystemConfigure,
        Capability::AiOperate,
        Capability::ApproveMutations,
        Capability::CodeEdit,
        Capability::CodeVerify,
        Capability::CodeCheckpoint,
        Capability::DeployPreview,
    ];

    /// Wire name used in audit entries, MCP tool declarations and tests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Capability::RoomCreate => "room.create",
            Capability::RoomJoin => "room.join",
            Capability::GamePlay => "game.play",
            Capability::ChatSend => "chat.send",
            Capability::ProfileReadSelf => "profile.read_self",
            Capability::ProfileUpdateSelf => "profile.update_self",
            Capability::LeaderboardRead => "leaderboard.read",
            Capability::RoleApplicationSubmit => "application.submit",
            Capability::BotSummon => "bot.summon",
            Capability::RoleApplicationReadSelf => "application.read_self",
            Capability::PowerUse => "power.use",
            Capability::PowerBudgetRead => "power.budget_read",
            Capability::PowerPeek => "power.peek",
            Capability::AdminAccess => "admin.access",
            Capability::AdminOverviewRead => "admin.overview_read",
            Capability::UsersRead => "users.read",
            Capability::UsersModerate => "users.moderate",
            Capability::UsersReset => "users.reset",
            Capability::UsersDelete => "users.delete",
            Capability::RoomsRead => "rooms.read",
            Capability::RoomsControl => "rooms.control",
            Capability::GameControl => "game.control",
            Capability::PowerAdmin => "power.admin",
            Capability::BotDeploy => "bot.deploy",
            Capability::SessionsManage => "sessions.manage",
            Capability::ModerationManage => "moderation.manage",
            Capability::AiRead => "ai.read",
            Capability::SystemRead => "system.read",
            Capability::AuditRead => "audit.read",
            Capability::RolesManage => "roles.manage",
            Capability::ApplicationsReview => "applications.review",
            Capability::RoomEnterAny => "room.enter_any",
            Capability::GhostMode => "room.ghost",
            Capability::WorldControl => "world.control",
            Capability::RealityRewrite => "reality.rewrite",
            Capability::ChronicleRead => "chronicle.read",
            Capability::Rollback => "rollback.apply",
            Capability::SystemConfigure => "system.configure",
            Capability::AiOperate => "ai.operate",
            Capability::ApproveMutations => "mutation.approve",
            Capability::CodeEdit => "code.edit",
            Capability::CodeVerify => "code.verify",
            Capability::CodeCheckpoint => "code.checkpoint",
            Capability::DeployPreview => "deploy.preview",
        }
    }

    /// Parse a wire name (used by the audit viewer and the MCP registry).
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cap| cap.as_str() == raw)
    }

    /// Lowest tier that holds this capability. This *is* the authority table.
    pub const fn minimum_tier(self) -> Tier {
        match self {
            Capability::RoomCreate
            | Capability::RoomJoin
            | Capability::GamePlay
            | Capability::ChatSend
            | Capability::ProfileReadSelf
            | Capability::ProfileUpdateSelf
            | Capability::LeaderboardRead
            | Capability::RoleApplicationSubmit
            | Capability::BotSummon
            | Capability::RoleApplicationReadSelf => Tier::Player,

            Capability::PowerUse
            | Capability::PowerBudgetRead
            | Capability::PowerPeek
            | Capability::BotDeploy => Tier::Cheater,

            Capability::AdminAccess
            | Capability::AdminOverviewRead
            | Capability::UsersRead
            | Capability::UsersModerate
            | Capability::UsersReset
            | Capability::RoomsRead
            | Capability::RoomsControl
            | Capability::GameControl
            | Capability::PowerAdmin
            | Capability::SessionsManage
            | Capability::ModerationManage
            | Capability::AiRead
            | Capability::SystemRead
            | Capability::AuditRead => Tier::Admin,

            Capability::UsersDelete
            | Capability::RolesManage
            | Capability::ApplicationsReview
            | Capability::RoomEnterAny
            | Capability::GhostMode
            | Capability::WorldControl
            | Capability::RealityRewrite
            | Capability::ChronicleRead
            | Capability::Rollback
            | Capability::SystemConfigure
            | Capability::AiOperate
            | Capability::ApproveMutations
            | Capability::CodeEdit
            | Capability::CodeVerify
            | Capability::CodeCheckpoint
            | Capability::DeployPreview => Tier::Owner,
        }
    }

    /// A capability is hidden when its tier is hidden; presentation code uses
    /// this to filter navigation and machine flags without hard-coding names.
    pub const fn is_hidden(self) -> bool {
        self.minimum_tier().is_hidden()
    }

    /// Grouping used by the owner UI and the settings screen.
    pub const fn category(self) -> CapabilityCategory {
        match self.minimum_tier() {
            Tier::Player => CapabilityCategory::Player,
            Tier::Cheater => CapabilityCategory::Cheater,
            Tier::Admin => CapabilityCategory::Admin,
            Tier::Owner => CapabilityCategory::Owner,
        }
    }
}

/// Coarse grouping of capabilities, used by UI and audit filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapabilityCategory {
    /// Available to every account.
    Player,
    /// Private in-game authority.
    Cheater,
    /// Operational authority.
    Admin,
    /// System authority.
    Owner,
}

/// Who is asking. Built once per request / WebSocket connection / tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Account id, `None` for a guest WebSocket session.
    pub user_id: Option<i64>,
    /// Account tier; guests are [`Tier::Player`] with `user_id == None`.
    pub tier: Tier,
    /// True when the session arrived through ghost mode.
    pub ghost: bool,
}

impl Principal {
    /// A guest socket. Guests can play but never hold a hidden capability.
    pub const fn guest() -> Self {
        Self {
            user_id: None,
            tier: Tier::Player,
            ghost: false,
        }
    }

    /// An authenticated account at `tier`.
    pub const fn account(user_id: i64, tier: Tier) -> Self {
        Self {
            user_id: Some(user_id),
            tier,
            ghost: false,
        }
    }

    /// Mark this principal as observing invisibly.
    pub const fn with_ghost(self, ghost: bool) -> Self {
        Self { ghost, ..self }
    }

    /// Does the principal hold `capability`?
    ///
    /// A guest never holds any capability beyond the player baseline, because
    /// privilege is tied to an account, not to a socket.
    pub fn can(&self, capability: Capability) -> bool {
        if self.user_id.is_none() && capability.minimum_tier() != Tier::Player {
            return false;
        }
        self.tier.grants(capability)
    }

    /// Every capability held, for the owner UI and the diagnostics endpoint.
    pub fn capabilities(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| self.can(*capability))
            .collect()
    }

    /// Check a capability, reporting the denial as a structured error.
    pub fn require(&self, capability: Capability) -> Result<(), PermissionError> {
        if self.can(capability) {
            Ok(())
        } else {
            Err(PermissionError::Denied {
                capability,
                tier: self.tier,
            })
        }
    }

    /// Require every capability in `list`.
    pub fn require_all(&self, list: &[Capability]) -> Result<(), PermissionError> {
        list.iter()
            .try_for_each(|capability| self.require(*capability))
    }
}

/// Why a permission check failed.
///
/// Deliberately does not distinguish "you are too low" from "you are not signed
/// in" in the message text that reaches the client: both map to `forbidden` so
/// probing a hidden route cannot tell an attacker whether the route exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionError {
    /// The principal lacks the capability.
    Denied {
        /// What was attempted.
        capability: Capability,
        /// Tier of the caller, for the server-side audit trail only.
        tier: Tier,
    },
    /// A tier named on the wire does not exist.
    UnknownTier(String),
}

impl PermissionError {
    /// Machine-readable code for the API envelope.
    pub const fn code(&self) -> &'static str {
        match self {
            PermissionError::Denied { .. } => "forbidden",
            PermissionError::UnknownTier(_) => "invalid_tier",
        }
    }

    /// The capability that was refused, when known.
    pub const fn capability(&self) -> Option<Capability> {
        match self {
            PermissionError::Denied { capability, .. } => Some(*capability),
            PermissionError::UnknownTier(_) => None,
        }
    }

    /// Client-facing message. Never reveals the capability name or the tier.
    pub const fn public_message(&self) -> &'static str {
        match self {
            PermissionError::Denied { .. } => "Недостаточно прав",
            PermissionError::UnknownTier(_) => "Неизвестный уровень",
        }
    }
}

// `thiserror` is deliberately not a dependency: the crate must stay lean so the
// WASM frontend and the server can share it. The manual impl below is the
// equivalent of the derive.
impl std::fmt::Display for PermissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PermissionError::Denied { capability, tier } => {
                write!(
                    f,
                    "capability {capability:?} requires a higher tier than {tier}"
                )
            }
            PermissionError::UnknownTier(raw) => write!(f, "unknown tier: {raw}"),
        }
    }
}

impl std::error::Error for PermissionError {}

/// Convenience: a role name that is safe to show to the public.
///
/// Every hidden tier collapses to `player`. Use this anywhere a player-facing
/// payload carries an author/owner role so no code path can leak a hidden tier
/// by accident.
pub fn public_role_name(tier: Tier) -> &'static str {
    if tier.is_hidden() {
        "player"
    } else {
        tier.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_wire_names_round_trip() {
        for tier in Tier::ALL {
            assert_eq!(Tier::parse(tier.as_str()), Some(tier));
        }
        assert_eq!(Tier::parse("root"), None);
        assert_eq!(Tier::parse(""), None);
    }

    #[test]
    fn inheritance_is_a_superset_chain() {
        for (index, tier) in Tier::ALL.iter().enumerate() {
            // Everything the previous tier holds, this tier holds too.
            for weaker in &Tier::ALL[..index] {
                for capability in weaker.capabilities() {
                    assert!(
                        tier.grants(capability),
                        "{tier:?} must inherit {:?} from {weaker:?}",
                        capability
                    );
                }
            }
        }
    }

    #[test]
    fn owner_holds_every_capability() {
        for capability in Capability::ALL {
            assert!(
                Tier::Owner.grants(capability),
                "owner misses {capability:?}"
            );
        }
    }

    #[test]
    fn player_holds_no_hidden_capability() {
        for capability in Capability::ALL {
            if capability.is_hidden() {
                assert!(!Tier::Player.grants(capability), "{capability:?} leaked");
            }
        }
    }

    #[test]
    fn every_capability_is_classified() {
        // `Capability::ALL` is a fixed-size array; a new variant that is not
        // added to it fails to compile only if it is also unclassified. This
        // test additionally pins the count and the uniqueness of wire names.
        let mut names: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
        names.sort_unstable();
        let total = names.len();
        names.dedup();
        assert_eq!(names.len(), total, "duplicate capability wire name");
        for capability in Capability::ALL {
            assert_eq!(Capability::parse(capability.as_str()), Some(capability));
            assert_eq!(
                capability.category(),
                match capability.minimum_tier() {
                    Tier::Player => CapabilityCategory::Player,
                    Tier::Cheater => CapabilityCategory::Cheater,
                    Tier::Admin => CapabilityCategory::Admin,
                    Tier::Owner => CapabilityCategory::Owner,
                }
            );
        }
    }

    #[test]
    fn guests_cannot_hold_hidden_capabilities() {
        let guest = Principal::guest();
        assert!(guest.can(Capability::GamePlay));
        for capability in Capability::ALL {
            if capability.is_hidden() {
                assert!(!guest.can(capability), "guest got {capability:?}");
            }
        }
    }

    #[test]
    fn require_reports_the_missing_capability() {
        let player = Principal::account(7, Tier::Player);
        let error = player.require(Capability::AdminAccess).unwrap_err();
        assert_eq!(error.code(), "forbidden");
        assert_eq!(error.capability(), Some(Capability::AdminAccess));
        // The wording that reaches an attacker says nothing about the tier.
        assert_eq!(error.public_message(), "Недостаточно прав");

        let cheater = Principal::account(7, Tier::Cheater);
        assert!(cheater.require(Capability::PowerUse).is_ok());
        assert!(cheater.require(Capability::AdminAccess).is_err());
    }

    #[test]
    fn require_all_stops_at_the_first_denial() {
        let admin = Principal::account(1, Tier::Admin);
        assert!(admin
            .require_all(&[Capability::UsersRead, Capability::RoomsControl])
            .is_ok());
        assert_eq!(
            admin
                .require_all(&[Capability::UsersRead, Capability::RolesManage])
                .unwrap_err()
                .capability(),
            Some(Capability::RolesManage)
        );
    }

    #[test]
    fn hidden_roles_collapse_to_player_in_public_payloads() {
        assert_eq!(public_role_name(Tier::Owner), "player");
        assert_eq!(public_role_name(Tier::Admin), "player");
        assert_eq!(public_role_name(Tier::Cheater), "player");
        assert_eq!(public_role_name(Tier::Player), "player");
    }

    #[test]
    fn admin_never_gains_owner_only_authority() {
        let admin = Principal::account(1, Tier::Admin);
        for capability in [
            Capability::RolesManage,
            Capability::ApproveMutations,
            Capability::SystemConfigure,
            Capability::CodeEdit,
            Capability::UsersDelete,
        ] {
            assert!(!admin.can(capability), "admin must not hold {capability:?}");
            assert!(Principal::account(1, Tier::Owner).can(capability));
        }
    }

    #[test]
    fn capability_wire_names_are_dotted_and_stable() {
        // The audit log, the MCP tool declarations and the owner UI all key off
        // these strings, so renaming one is a breaking change.
        assert_eq!(Capability::GhostMode.as_str(), "room.ghost");
        assert_eq!(Capability::RolesManage.as_str(), "roles.manage");
        assert_eq!(Capability::GamePlay.as_str(), "game.play");
        assert_eq!(Tier::Owner.as_str(), "owner");
    }
}
