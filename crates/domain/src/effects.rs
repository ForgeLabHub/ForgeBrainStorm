//! Timed effects a player carries, and the one-shot states around them.
//!
//! Before this module every effect was its own boolean or `Option<Instant>` on
//! [`crate::player::Player`], which worked while there were four of them. The
//! new powers add six more, so the timing rules live in one place: an effect is
//! *active* while its deadline is in the future, every check takes `now` so a
//! test can move time instead of sleeping, and [`Effects::prune`] drops expired
//! deadlines so a long game does not accumulate dead state.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Extra speed share `Overclock` adds, as a multiplier (25%).
pub const OVERCLOCK_FACTOR: f64 = 1.25;

/// Effect kinds, as the client names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    /// Incoming powers are absorbed once.
    Shield,
    /// The player's option order is shuffled.
    Chaos,
    /// The speed component of an answer is boosted.
    Overclock,
    /// The caster's actions are not announced.
    Phantom,
    /// The streak bonus is halved.
    Curse,
    /// Other players' correct answers pay a bonus.
    Magnet,
}

impl EffectKind {
    /// Wire name used by `status` events.
    pub fn as_str(self) -> &'static str {
        match self {
            EffectKind::Shield => "shield",
            EffectKind::Chaos => "chaos",
            EffectKind::Overclock => "overclock",
            EffectKind::Phantom => "phantom",
            EffectKind::Curse => "curse",
            EffectKind::Magnet => "magnet",
        }
    }
}

/// Per-player timed effects plus the armed `Crown`.
///
/// Every method takes `now` explicitly: the server passes `Instant::now()`,
/// tests pass a fixed instant, so no test has to sleep to cross an expiry.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Effects {
    shield_until: Option<Instant>,
    chaos_until: Option<Instant>,
    overclock_until: Option<Instant>,
    phantom_until: Option<Instant>,
    curse_until: Option<Instant>,
    magnet_until: Option<Instant>,
    /// `Crown` was used and waits for the next correct answer.
    crown_armed: bool,
}

impl Effects {
    /// Clear everything: a new game starts with a clean slate.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Drop expired deadlines. Harmless to call often; it is what keeps a long
    /// game from carrying stale `Instant`s around.
    pub fn prune(&mut self, now: Instant) {
        if self.shield_until.is_some_and(|until| until <= now) {
            self.shield_until = None;
        }
        if self.chaos_until.is_some_and(|until| until <= now) {
            self.chaos_until = None;
        }
        if self.overclock_until.is_some_and(|until| until <= now) {
            self.overclock_until = None;
        }
        if self.phantom_until.is_some_and(|until| until <= now) {
            self.phantom_until = None;
        }
        if self.curse_until.is_some_and(|until| until <= now) {
            self.curse_until = None;
        }
        if self.magnet_until.is_some_and(|until| until <= now) {
            self.magnet_until = None;
        }
    }

    /// True while the shield can still absorb a power.
    pub fn is_shielded(&self, now: Instant) -> bool {
        active(self.shield_until, now)
    }

    /// Consume the shield; returns false when there was nothing to absorb.
    ///
    /// A shield is spent by the power it blocks, never by an ordinary game
    /// event (a deadline, a wrong answer, an elimination).
    pub fn absorb_shield(&mut self, now: Instant) -> bool {
        if !self.is_shielded(now) {
            return false;
        }
        self.shield_until = None;
        true
    }

    /// Raise a shield; false when one is already up (the use is refunded).
    pub fn grant_shield(&mut self, now: Instant, secs: u64) -> bool {
        if self.is_shielded(now) {
            return false;
        }
        self.shield_until = Some(now + Duration::from_secs(secs));
        true
    }

    /// True while the player's option order is shuffled.
    pub fn has_chaos(&self, now: Instant) -> bool {
        active(self.chaos_until, now)
    }

    /// Apply (or refresh) the shuffle window.
    pub fn grant_chaos(&mut self, now: Instant, secs: u64) {
        self.chaos_until = Some(now + Duration::from_secs(secs));
    }

    /// True while the speed component is boosted.
    pub fn has_overclock(&self, now: Instant) -> bool {
        active(self.overclock_until, now)
    }

    /// Arm the speed boost; false when it is already running.
    pub fn grant_overclock(&mut self, now: Instant, secs: u64) -> bool {
        if self.has_overclock(now) {
            return false;
        }
        self.overclock_until = Some(now + Duration::from_secs(secs));
        true
    }

    /// True while the caster's actions stay unannounced.
    pub fn has_phantom(&self, now: Instant) -> bool {
        active(self.phantom_until, now)
    }

    /// Extend the silent window.
    pub fn grant_phantom(&mut self, now: Instant, secs: u64) {
        self.phantom_until = Some(now + Duration::from_secs(secs));
    }

    /// True while the streak bonus is halved.
    pub fn has_curse(&self, now: Instant) -> bool {
        active(self.curse_until, now)
    }

    /// Curse the player; false when a curse is already running on them.
    pub fn grant_curse(&mut self, now: Instant, secs: u64) -> bool {
        if self.has_curse(now) {
            return false;
        }
        self.curse_until = Some(now + Duration::from_secs(secs));
        true
    }

    /// True while other players' correct answers pay this player.
    pub fn has_magnet(&self, now: Instant) -> bool {
        active(self.magnet_until, now)
    }

    /// Switch the magnet on; false when it is already on.
    pub fn grant_magnet(&mut self, now: Instant, secs: u64) -> bool {
        if self.has_magnet(now) {
            return false;
        }
        self.magnet_until = Some(now + Duration::from_secs(secs));
        true
    }

    /// Is a `Crown` waiting for an answer?
    pub fn crown_armed(&self) -> bool {
        self.crown_armed
    }

    /// Arm `Crown`; false when it is already armed.
    pub fn arm_crown(&mut self) -> bool {
        if self.crown_armed {
            return false;
        }
        self.crown_armed = true;
        true
    }

    /// Spend the armed `Crown` and report whether it was armed at all.
    pub fn take_crown(&mut self) -> bool {
        std::mem::take(&mut self.crown_armed)
    }

    /// Active effects with the seconds left, for the player's own `status`.
    ///
    /// Only ever sent to the player the effects belong to: a shield is public
    /// when it fires, not while it waits.
    pub fn to_json(&self, now: Instant) -> Value {
        let mut items: Vec<Value> = Vec::new();
        for (kind, until) in [
            (EffectKind::Shield, self.shield_until),
            (EffectKind::Chaos, self.chaos_until),
            (EffectKind::Overclock, self.overclock_until),
            (EffectKind::Phantom, self.phantom_until),
            (EffectKind::Curse, self.curse_until),
            (EffectKind::Magnet, self.magnet_until),
        ] {
            if let Some(until) = until.filter(|until| *until > now) {
                let seconds = until.saturating_duration_since(now).as_secs();
                items.push(json!({"kind": kind.as_str(), "seconds": seconds}));
            }
        }
        json!({"active": items, "crown_armed": self.crown_armed})
    }
}

fn active(until: Option<Instant>, now: Instant) -> bool {
    until.is_some_and(|until| until > now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn a_shield_absorbs_exactly_one_power() {
        let now = t0();
        let mut effects = Effects::default();
        assert!(!effects.absorb_shield(now));
        assert!(effects.grant_shield(now, 20));
        assert!(effects.is_shielded(now));
        assert!(effects.absorb_shield(now));
        assert!(!effects.is_shielded(now));
        assert!(!effects.absorb_shield(now), "one shield, one absorption");
    }

    #[test]
    fn a_second_shield_is_refused_not_stacked() {
        let now = t0();
        let mut effects = Effects::default();
        assert!(effects.grant_shield(now, 20));
        assert!(!effects.grant_shield(now, 20));
    }

    #[test]
    fn effects_expire_on_their_own_deadline() {
        let now = t0();
        let mut effects = Effects::default();
        effects.grant_chaos(now, 15);
        effects.grant_curse(now, 10);
        assert!(effects.has_chaos(now + Duration::from_secs(14)));
        assert!(!effects.has_chaos(now + Duration::from_secs(16)));
        assert!(!effects.has_curse(now + Duration::from_secs(11)));

        effects.prune(now + Duration::from_secs(16));
        let status = effects.to_json(now + Duration::from_secs(16));
        assert!(status["active"].as_array().expect("array").is_empty());
    }

    #[test]
    fn an_armed_crown_pays_once() {
        let now = t0();
        let mut effects = Effects::default();
        assert!(!effects.crown_armed());
        assert!(effects.arm_crown());
        assert!(!effects.arm_crown());
        assert!(effects.take_crown());
        assert!(!effects.take_crown());
        assert!(effects.to_json(now)["crown_armed"] == serde_json::json!(false));
    }
}
