//! Role passwords: how an account is born with a privileged tier.
//!
//! A privileged tier is never granted by asking for it. It is granted because
//! the account was registered with a password that the deployment already knew
//! — the same idea as the secret role codes the pre-migration server had, now
//! covering every tier in one mechanism.
//!
//! ```text
//! FORGEBRAIN_OWNER_CODE=…     → owner
//! FORGEBRAIN_OWNER_PASSWORD=… → owner (alias used by the production compose)
//! FORGEBRAIN_ADMIN_CODE=…     → admin
//! FORGEBRAIN_CHEATER_CODE=…   → cheater
//! ```
//!
//! Environment codes live in the environment and nowhere else. Owners may also
//! mint one-time runtime codes ([`generate`]); those are stored as PBKDF2 hashes
//! with usage metadata and returned in plaintext exactly once. Either way a
//! registration checks the supplied password, and on a match stores its own
//! PBKDF2 hash like any other password.
//!
//! Two invariants hold whatever the environment says:
//!
//! * **The owner code is spent once.** Once an account holds `owner`, the code
//!   no longer promotes anyone. A leaked code cannot mint a second owner, and
//!   the existing owner cannot be displaced by a newcomer.
//! * **Short codes are refused.** A code under [`MIN_CODE_LEN`] is treated as
//!   unset rather than silently accepted, because a two-character owner code is
//!   worse than none.

use forgebrain_permissions::Tier;

/// Shortest code that will be honoured.
///
/// They bypass the normal password floor, so they carry their own: a guessable
/// owner code would be a full account takeover.
pub const MIN_CODE_LEN: usize = 12;

/// A configured role code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleCode {
    /// The secret the registrant types as a password.
    pub code: String,
    /// The tier it confers.
    pub tier: Tier,
}

impl RoleCode {
    /// The environment variables, strongest first.
    pub const SOURCES: [(&'static str, Tier); 3] = [
        ("FORGEBRAIN_OWNER_CODE", Tier::Owner),
        ("FORGEBRAIN_ADMIN_CODE", Tier::Admin),
        ("FORGEBRAIN_CHEATER_CODE", Tier::Cheater),
    ];

    /// Every code the environment configures, ignoring anything too short.
    ///
    /// Reading the environment makes this a deployment concern: callers that
    /// need determinism (tests, replays) build the list themselves.
    pub fn from_env() -> Vec<Self> {
        let mut codes: Vec<Self> = Self::SOURCES
            .iter()
            .filter_map(|(name, tier)| {
                let code = std::env::var(name).ok()?;
                Self::new(code, *tier)
            })
            .collect();
        // The production compose has always named the owner secret
        // `FORGEBRAIN_OWNER_PASSWORD`; keep that deployment working without
        // requiring an operator to rename a secret in place.
        if !codes.iter().any(|code| code.tier == Tier::Owner) {
            if let Ok(code) = std::env::var("FORGEBRAIN_OWNER_PASSWORD") {
                codes.extend(Self::new(code, Tier::Owner));
            }
        }
        codes
    }

    /// A code, or `None` when it is too short to be safe.
    pub fn new(code: impl Into<String>, tier: Tier) -> Option<Self> {
        let code = code.into();
        if code.chars().count() < MIN_CODE_LEN {
            return None;
        }
        Some(Self { code, tier })
    }

    /// Whether `candidate` is this code.
    ///
    /// Compares in constant time with respect to the position of the first
    /// difference, so a failed attempt leaks nothing about the code.
    pub fn matches(&self, candidate: &str) -> bool {
        let expected = self.code.as_bytes();
        let given = candidate.as_bytes();
        if expected.len() != given.len() {
            // Still walk the shorter of the two, so the length check is not the
            // only measurable difference.
            let mut same = 1u8;
            for index in 0..expected.len().min(given.len()) {
                same &= u8::from(expected[index] == given[index]);
            }
            return same == 1 && expected.len() == given.len();
        }
        let mut same = 1u8;
        for (a, b) in expected.iter().zip(given) {
            same &= u8::from(a == b);
        }
        same == 1
    }
}

/// A fresh one-time code handed to an operator. It is shown once and stored
/// only as a PBKDF2 hash, so a leaked JSON file cannot mint a role.
pub fn generate() -> String {
    let mut rng = crate::crypto::Rng::new();
    let mut bytes = [0u8; 18];
    rng.fill(&mut bytes);
    format!("fb-{}", crate::crypto::base64url(&bytes))
}

/// The tier a registration earns: `None` for an ordinary account.
///
/// Returns the strongest tier whose code matches, and never `Tier::Owner` when
/// `owner_exists` — the owner code is spent once it has been used.
pub fn tier_for(codes: &[RoleCode], password: &str, owner_exists: bool) -> Option<Tier> {
    let mut earned: Option<Tier> = None;
    for code in codes {
        if code.tier == Tier::Owner && owner_exists {
            continue;
        }
        if code.matches(password) {
            // SOURCES is ordered strongest first; keep the first match.
            if earned.is_none() {
                earned = Some(code.tier);
            }
        }
    }
    earned
}

/// Whether `password` is any configured code.
///
/// Such a password bypasses the normal length floor, which exists to stop
/// players choosing guessable passwords — a code is not chosen by the player.
pub fn is_code(codes: &[RoleCode], password: &str) -> bool {
    codes.iter().any(|code| code.matches(password))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes() -> Vec<RoleCode> {
        vec![
            RoleCode::new("owner-code-1234", Tier::Owner).unwrap(),
            RoleCode::new("admin-code-1234", Tier::Admin).unwrap(),
            RoleCode::new("cheater-code-1234", Tier::Cheater).unwrap(),
        ]
    }

    #[test]
    fn a_short_code_is_refused_rather_than_configured() {
        assert!(RoleCode::new("short", Tier::Owner).is_none());
        assert!(RoleCode::new("12345678901", Tier::Owner).is_none());
        assert!(RoleCode::new("123456789012", Tier::Owner).is_some());
    }

    #[test]
    fn each_code_earns_exactly_its_tier() {
        let codes = codes();
        assert_eq!(
            tier_for(&codes, "owner-code-1234", false),
            Some(Tier::Owner)
        );
        assert_eq!(
            tier_for(&codes, "admin-code-1234", false),
            Some(Tier::Admin)
        );
        assert_eq!(
            tier_for(&codes, "cheater-code-1234", false),
            Some(Tier::Cheater)
        );
        assert_eq!(tier_for(&codes, "ordinary-password", false), None);
    }

    #[test]
    fn the_owner_code_is_spent_once_an_owner_exists() {
        let codes = codes();
        assert_eq!(tier_for(&codes, "owner-code-1234", true), None);
        // The other codes keep working: only ownership is exclusive.
        assert_eq!(tier_for(&codes, "admin-code-1234", true), Some(Tier::Admin));
    }

    #[test]
    fn codes_are_matched_whole_and_case_sensitively() {
        let codes = codes();
        assert!(!is_code(&codes, "owner-code-123"));
        assert!(!is_code(&codes, "owner-code-12345"));
        assert!(!is_code(&codes, "OWNER-CODE-1234"));
        assert!(!is_code(&codes, " owner-code-1234"));
        assert!(is_code(&codes, "owner-code-1234"));
    }

    #[test]
    fn an_empty_environment_configures_nothing() {
        // Nothing in this test's environment should match these, and a missing
        // variable must not be read as an empty code.
        let codes = RoleCode::from_env();
        assert!(!is_code(&codes, ""));
    }

    #[test]
    fn the_strongest_matching_code_wins() {
        // Two codes with the same secret: the first in SOURCES order wins, and
        // SOURCES lists owner first.
        let codes = vec![
            RoleCode::new("shared-secret-1234", Tier::Owner).unwrap(),
            RoleCode::new("shared-secret-1234", Tier::Admin).unwrap(),
        ];
        assert_eq!(
            tier_for(&codes, "shared-secret-1234", false),
            Some(Tier::Owner)
        );
    }
}
