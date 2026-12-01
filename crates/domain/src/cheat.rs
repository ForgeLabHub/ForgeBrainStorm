//! Cheater powers: extra abilities available only to accounts with role `cheater`.
//!
//! Every power is spent from a per-game budget the server owns, so a modified
//! client cannot grant itself more uses. Effects that touch other players
//! (stealing points, freezing the clock) are applied by the server and then
//! announced, exactly like ordinary power-ups.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Points moved from the current leader to the cheater by [`CheatPower::Steal`].
pub const STEAL_POINTS: i64 = 50;
/// Seconds added to the round clock by [`CheatPower::Freeze`].
pub const CHEAT_FREEZE_SECS: u64 = 10;
/// Points taken from every other player by [`CheatPower::Leech`].
pub const LEECH_POINTS: i64 = 25;
/// Seconds a blinded player cannot answer.
pub const BLIND_SECS: u64 = 10;
/// Seconds of chaos effect (shuffled options).
pub const CHAOS_SECS: u64 = 15;
/// Seconds of shield protection.
pub const SHIELD_SECS: u64 = 20;
/// Seconds of overclock speed bonus.
pub const OVERCLOCK_SECS: u64 = 15;
/// Seconds of phantom invisibility.
pub const PHANTOM_SECS: u64 = 20;
/// Seconds of curse effect.
pub const CURSE_SECS: u64 = 15;
/// Points `Crown` pays when the caster beats the leader's answer time.
pub const CROWN_BONUS: i64 = 50;
/// Points `Magnet` pays per correct answer by another player.
pub const MAGNET_BONUS: i64 = 10;
/// Seconds `Magnet` pays for.
pub const MAGNET_SECS: u64 = 20;
/// Seconds `Nova` blinds everyone else for.
pub const NOVA_BLIND_SECS: u64 = 5;
/// Points `Nova` adds to the caster.
pub const NOVA_BONUS: i64 = 100;
/// Ceiling on points cheat powers may add inside one question.
///
/// The mode owns its scoring scale; a bonus power may top it up, never replace
/// it. Without a cap a stack of Magnet payouts and a Nova on the same question
/// would out-earn every honest answer in the game.
pub const MAX_CHEAT_BONUS_PER_QUESTION: i64 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// A private ability available to the `cheater` role.
pub enum CheatPower {
    // === Original 12 Powers ===
    /// Reveal the correct option to the cheater only.
    Peek,
    /// Add [`CHEAT_FREEZE_SECS`] to the round clock for everyone.
    Freeze,
    /// Take [`STEAL_POINTS`] from the current leader and keep them.
    Steal,
    /// Double the points of the next correct answer.
    Double,
    /// Take over another player's account: their points move to the cheater
    /// and they spend the rest of the game as a spectator.
    Hijack,
    /// Replace the current question with one the cheater writes. Answers
    /// already given are dropped, so the whole room answers the new text.
    Rewrite,
    /// Silence a player's chat for the rest of the game.
    Mute,
    /// Curse a player: their next answer scores nothing, even when correct.
    Jinx,
    /// Take [`LEECH_POINTS`] from every other active player at once.
    Leech,
    /// Blind a player for [`BLIND_SECS`]: they cannot answer and cannot see
    /// the options, which is worse than a curse because the round moves on.
    Blind,
    /// Trade scores with the current leader. A gamble: it can also drop the
    /// cheater to last place.
    Swap,
    /// Remove two wrong options for the cheater only, like the ordinary
    /// power-up but without spending the hand.
    Hint,

    // === New 12 Powers ===
    /// Shuffle answer options for all other players for [`CHAOS_SECS`].
    Chaos,
    /// Protect from one incoming cheat ability for [`SHIELD_SECS`].
    Shield,
    /// Undo last answer and get points back (once per question).
    Rewind,
    /// Gain bonus points when other players answer correctly.
    Magnet,
    /// Switch teams in team mode (if allowed).
    Portal,
    /// Increase speed bonus multiplier for [`OVERCLOCK_SECS`].
    Overclock,
    /// Hide actions from notifications for [`PHANTOM_SECS`].
    Phantom,
    /// Reduce streak bonus for target player for [`CURSE_SECS`].
    Curse,
    /// Bonus for beating leader's answer speed.
    Crown,
    /// Re-roll answer options or get a fresh question.
    Reroll,
    /// Create fake visual action without real effect.
    Decoy,
    /// Massive bonus with additional game effect.
    Nova,
}

impl CheatPower {
    /// Every power, in the order the client renders the palette.
    pub const ALL: [CheatPower; 24] = [
        CheatPower::Peek,
        CheatPower::Freeze,
        CheatPower::Steal,
        CheatPower::Double,
        CheatPower::Hijack,
        CheatPower::Rewrite,
        CheatPower::Mute,
        CheatPower::Jinx,
        CheatPower::Leech,
        CheatPower::Blind,
        CheatPower::Swap,
        CheatPower::Hint,
        // New powers
        CheatPower::Chaos,
        CheatPower::Shield,
        CheatPower::Rewind,
        CheatPower::Magnet,
        CheatPower::Portal,
        CheatPower::Overclock,
        CheatPower::Phantom,
        CheatPower::Curse,
        CheatPower::Crown,
        CheatPower::Reroll,
        CheatPower::Decoy,
        CheatPower::Nova,
    ];

    /// Wire name sent to the client and used by `cheat_power`.
    pub fn as_str(self) -> &'static str {
        match self {
            CheatPower::Peek => "peek",
            CheatPower::Freeze => "freeze",
            CheatPower::Steal => "steal",
            CheatPower::Double => "double",
            CheatPower::Hijack => "hijack",
            CheatPower::Rewrite => "rewrite",
            CheatPower::Mute => "mute",
            CheatPower::Jinx => "jinx",
            CheatPower::Leech => "leech",
            CheatPower::Blind => "blind",
            CheatPower::Swap => "swap",
            CheatPower::Hint => "hint",
            // New powers
            CheatPower::Chaos => "chaos",
            CheatPower::Shield => "shield",
            CheatPower::Rewind => "rewind",
            CheatPower::Magnet => "magnet",
            CheatPower::Portal => "portal",
            CheatPower::Overclock => "overclock",
            CheatPower::Phantom => "phantom",
            CheatPower::Curse => "curse",
            CheatPower::Crown => "crown",
            CheatPower::Reroll => "reroll",
            CheatPower::Decoy => "decoy",
            CheatPower::Nova => "nova",
        }
    }

    /// Category for organizing powers in UI.
    pub fn category(self) -> &'static str {
        match self {
            // Attack
            CheatPower::Steal
            | CheatPower::Leech
            | CheatPower::Blind
            | CheatPower::Mute
            | CheatPower::Jinx
            | CheatPower::Curse
            | CheatPower::Chaos
            | CheatPower::Nova => "attack",
            // Defense
            CheatPower::Shield | CheatPower::Phantom | CheatPower::Decoy => "defense",
            // Manipulation
            CheatPower::Hijack
            | CheatPower::Swap
            | CheatPower::Portal
            | CheatPower::Rewrite
            | CheatPower::Rewind => "manipulation",
            // Information
            CheatPower::Peek | CheatPower::Hint | CheatPower::Crown => "information",
            // Utility
            CheatPower::Freeze
            | CheatPower::Double
            | CheatPower::Overclock
            | CheatPower::Magnet
            | CheatPower::Reroll => "utility",
        }
    }

    /// Powers that need another player picked as the victim.
    pub fn needs_target(self) -> bool {
        matches!(
            self,
            CheatPower::Hijack
                | CheatPower::Mute
                | CheatPower::Jinx
                | CheatPower::Blind
                | CheatPower::Curse
        )
    }

    /// Powers that only make sense while a question is live.
    pub fn needs_question(self) -> bool {
        matches!(
            self,
            CheatPower::Peek
                | CheatPower::Freeze
                | CheatPower::Double
                | CheatPower::Rewrite
                | CheatPower::Blind
                | CheatPower::Hint
                | CheatPower::Chaos
                | CheatPower::Shield
                | CheatPower::Rewind
                | CheatPower::Overclock
                | CheatPower::Crown
                | CheatPower::Reroll
                | CheatPower::Decoy
                | CheatPower::Nova
                | CheatPower::Magnet
                | CheatPower::Phantom
                | CheatPower::Curse
        )
    }

    /// Position in [`Self::ALL`], used to index the cooldown table.
    pub fn index(self) -> usize {
        // `ALL` lists every variant, so `position` always finds one; the
        // fallback keeps the function total without an `unwrap`.
        Self::ALL
            .iter()
            .position(|power| *power == self)
            .unwrap_or(0)
    }

    /// Parse a wire name; `None` for an unknown power.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|power| power.as_str() == value)
    }

    /// Uses granted at the start of every game.
    pub fn budget(self) -> u8 {
        match self {
            // Original powers
            CheatPower::Peek => 3,
            CheatPower::Freeze => 2,
            CheatPower::Steal => 1,
            CheatPower::Double => 2,
            CheatPower::Hijack => 1,
            CheatPower::Rewrite => 2,
            CheatPower::Mute => 2,
            CheatPower::Jinx => 2,
            CheatPower::Leech => 1,
            CheatPower::Blind => 2,
            CheatPower::Swap => 1,
            CheatPower::Hint => 2,
            // New powers - balanced budgets
            CheatPower::Chaos => 2,
            CheatPower::Shield => 2,
            CheatPower::Rewind => 1,
            CheatPower::Magnet => 1,
            CheatPower::Portal => 1,
            CheatPower::Overclock => 2,
            CheatPower::Phantom => 2,
            CheatPower::Curse => 2,
            CheatPower::Crown => 1,
            CheatPower::Reroll => 2,
            CheatPower::Decoy => 3,
            CheatPower::Nova => 1,
        }
    }

    /// Cooldown in seconds after using this power.
    pub fn cooldown(self) -> u64 {
        match self {
            // No cooldown for informational/utility
            CheatPower::Peek | CheatPower::Hint | CheatPower::Decoy => 0,
            // Short cooldown
            CheatPower::Freeze
            | CheatPower::Double
            | CheatPower::Rewind
            | CheatPower::Overclock
            | CheatPower::Reroll => 5,
            // Medium cooldown
            CheatPower::Steal
            | CheatPower::Mute
            | CheatPower::Jinx
            | CheatPower::Blind
            | CheatPower::Swap
            | CheatPower::Chaos
            | CheatPower::Shield
            | CheatPower::Magnet
            | CheatPower::Curse => 10,
            // Long cooldown for powerful abilities
            CheatPower::Hijack
            | CheatPower::Rewrite
            | CheatPower::Leech
            | CheatPower::Portal
            | CheatPower::Phantom
            | CheatPower::Crown
            | CheatPower::Nova => 15,
        }
    }

    /// Duration of the effect in seconds (if applicable).
    pub fn duration(self) -> Option<u64> {
        match self {
            CheatPower::Freeze => Some(CHEAT_FREEZE_SECS),
            CheatPower::Blind => Some(BLIND_SECS),
            CheatPower::Chaos => Some(CHAOS_SECS),
            CheatPower::Shield => Some(SHIELD_SECS),
            CheatPower::Overclock => Some(OVERCLOCK_SECS),
            CheatPower::Phantom => Some(PHANTOM_SECS),
            CheatPower::Curse => Some(CURSE_SECS),
            _ => None,
        }
    }

    /// Description for UI display.
    pub fn description(self) -> &'static str {
        match self {
            CheatPower::Peek => "Подсмотреть правильный ответ",
            CheatPower::Freeze => "Добавить время к таймеру",
            CheatPower::Steal => "Украсть очки у лидера",
            CheatPower::Double => "Удвоить очки за следующий ответ",
            CheatPower::Hijack => "Перехватить контроль над игроком",
            CheatPower::Rewrite => "Заменить текущий вопрос",
            CheatPower::Mute => "Заглушить игрока в чате",
            CheatPower::Jinx => "Проклясть: следующий ответ = 0 очков",
            CheatPower::Leech => "Высосать очки у всех игроков",
            CheatPower::Blind => "Ослепить игрока: он не видит варианты",
            CheatPower::Swap => "Обменяться очками с лидером",
            CheatPower::Hint => "Убрать 2 неправильных варианта",
            // New powers
            CheatPower::Chaos => "Перемешать варианты ответов у всех",
            CheatPower::Shield => "Защита от одной способности",
            CheatPower::Rewind => "Отменить последний ответ",
            CheatPower::Magnet => "Бонус за правильные ответы других",
            CheatPower::Portal => "Перейти в другую команду",
            CheatPower::Overclock => "Увеличить бонус за скорость",
            CheatPower::Phantom => "Скрыть свои действия от уведомлений",
            CheatPower::Curse => "Снизить бонус за серию у соперника",
            CheatPower::Crown => "Бонус за опережение лидера по скорости",
            CheatPower::Reroll => "Перемешать варианты или новый вопрос",
            CheatPower::Decoy => "Создать ложное визуальное действие",
            CheatPower::Nova => "Мощный бонус с дополнительным эффектом",
        }
    }
}

/// Remaining uses of each cheater power for one player in one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatPowers {
    // Original 12 powers
    peek: u8,
    freeze: u8,
    steal: u8,
    double: u8,
    hijack: u8,
    rewrite: u8,
    mute: u8,
    jinx: u8,
    leech: u8,
    blind: u8,
    swap: u8,
    hint: u8,
    // New 12 powers
    chaos: u8,
    shield: u8,
    rewind: u8,
    magnet: u8,
    portal: u8,
    overclock: u8,
    phantom: u8,
    curse: u8,
    crown: u8,
    reroll: u8,
    decoy: u8,
    nova: u8,
    /// When each power becomes usable again, indexed by [`CheatPower::index`].
    /// A power declares its own cooldown in [`CheatPower::cooldown`]; the table
    /// is what makes the declaration real.
    ready_at: [Option<Instant>; 24],
}

impl Default for CheatPowers {
    fn default() -> Self {
        Self::new()
    }
}

impl CheatPowers {
    /// Fresh hand: every power at its full budget.
    pub fn new() -> Self {
        Self {
            // Original powers
            peek: CheatPower::Peek.budget(),
            freeze: CheatPower::Freeze.budget(),
            steal: CheatPower::Steal.budget(),
            double: CheatPower::Double.budget(),
            hijack: CheatPower::Hijack.budget(),
            rewrite: CheatPower::Rewrite.budget(),
            mute: CheatPower::Mute.budget(),
            jinx: CheatPower::Jinx.budget(),
            leech: CheatPower::Leech.budget(),
            blind: CheatPower::Blind.budget(),
            swap: CheatPower::Swap.budget(),
            hint: CheatPower::Hint.budget(),
            // New powers
            chaos: CheatPower::Chaos.budget(),
            shield: CheatPower::Shield.budget(),
            rewind: CheatPower::Rewind.budget(),
            magnet: CheatPower::Magnet.budget(),
            portal: CheatPower::Portal.budget(),
            overclock: CheatPower::Overclock.budget(),
            phantom: CheatPower::Phantom.budget(),
            curse: CheatPower::Curse.budget(),
            crown: CheatPower::Crown.budget(),
            reroll: CheatPower::Reroll.budget(),
            decoy: CheatPower::Decoy.budget(),
            nova: CheatPower::Nova.budget(),
            ready_at: [None; 24],
        }
    }

    /// Uses left for `power`.
    pub fn remaining(&self, power: CheatPower) -> u8 {
        match power {
            CheatPower::Peek => self.peek,
            CheatPower::Freeze => self.freeze,
            CheatPower::Steal => self.steal,
            CheatPower::Double => self.double,
            CheatPower::Hijack => self.hijack,
            CheatPower::Rewrite => self.rewrite,
            CheatPower::Mute => self.mute,
            CheatPower::Jinx => self.jinx,
            CheatPower::Leech => self.leech,
            CheatPower::Blind => self.blind,
            CheatPower::Swap => self.swap,
            CheatPower::Hint => self.hint,
            // New powers
            CheatPower::Chaos => self.chaos,
            CheatPower::Shield => self.shield,
            CheatPower::Rewind => self.rewind,
            CheatPower::Magnet => self.magnet,
            CheatPower::Portal => self.portal,
            CheatPower::Overclock => self.overclock,
            CheatPower::Phantom => self.phantom,
            CheatPower::Curse => self.curse,
            CheatPower::Crown => self.crown,
            CheatPower::Reroll => self.reroll,
            CheatPower::Decoy => self.decoy,
            CheatPower::Nova => self.nova,
        }
    }

    /// Spend one use. Returns `false` when the budget is exhausted.
    pub fn spend(&mut self, power: CheatPower) -> bool {
        let slot = match power {
            CheatPower::Peek => &mut self.peek,
            CheatPower::Freeze => &mut self.freeze,
            CheatPower::Steal => &mut self.steal,
            CheatPower::Double => &mut self.double,
            CheatPower::Hijack => &mut self.hijack,
            CheatPower::Rewrite => &mut self.rewrite,
            CheatPower::Mute => &mut self.mute,
            CheatPower::Jinx => &mut self.jinx,
            CheatPower::Leech => &mut self.leech,
            CheatPower::Blind => &mut self.blind,
            CheatPower::Swap => &mut self.swap,
            CheatPower::Hint => &mut self.hint,
            // New powers
            CheatPower::Chaos => &mut self.chaos,
            CheatPower::Shield => &mut self.shield,
            CheatPower::Rewind => &mut self.rewind,
            CheatPower::Magnet => &mut self.magnet,
            CheatPower::Portal => &mut self.portal,
            CheatPower::Overclock => &mut self.overclock,
            CheatPower::Phantom => &mut self.phantom,
            CheatPower::Curse => &mut self.curse,
            CheatPower::Crown => &mut self.crown,
            CheatPower::Reroll => &mut self.reroll,
            CheatPower::Decoy => &mut self.decoy,
            CheatPower::Nova => &mut self.nova,
        };
        if *slot == 0 {
            return false;
        }
        *slot -= 1;
        true
    }

    /// Give one use back: used when the target turned out to be invalid, so a
    /// mistyped name does not burn the budget.
    pub fn refund(&mut self, power: CheatPower) {
        let slot = match power {
            CheatPower::Peek => &mut self.peek,
            CheatPower::Freeze => &mut self.freeze,
            CheatPower::Steal => &mut self.steal,
            CheatPower::Double => &mut self.double,
            CheatPower::Hijack => &mut self.hijack,
            CheatPower::Rewrite => &mut self.rewrite,
            CheatPower::Mute => &mut self.mute,
            CheatPower::Jinx => &mut self.jinx,
            CheatPower::Leech => &mut self.leech,
            CheatPower::Blind => &mut self.blind,
            CheatPower::Swap => &mut self.swap,
            CheatPower::Hint => &mut self.hint,
            // New powers
            CheatPower::Chaos => &mut self.chaos,
            CheatPower::Shield => &mut self.shield,
            CheatPower::Rewind => &mut self.rewind,
            CheatPower::Magnet => &mut self.magnet,
            CheatPower::Portal => &mut self.portal,
            CheatPower::Overclock => &mut self.overclock,
            CheatPower::Phantom => &mut self.phantom,
            CheatPower::Curse => &mut self.curse,
            CheatPower::Crown => &mut self.crown,
            CheatPower::Reroll => &mut self.reroll,
            CheatPower::Decoy => &mut self.decoy,
            CheatPower::Nova => &mut self.nova,
        };
        *slot = slot.saturating_add(1).min(power.budget());
        // The cooldown belongs to the effect, not to the click: a refunded use
        // must not lock the power for the next ten seconds.
        self.ready_at[power.index()] = None;
    }

    /// Seconds left before `power` may be used again; 0 means "now".
    ///
    /// Rounded up to at least one second while it is running, so the client
    /// never shows "ready" for a power the server would still refuse.
    pub fn cooldown_left(&self, power: CheatPower, now: Instant) -> u64 {
        match self.ready_at[power.index()] {
            Some(ready) if ready > now => ready.saturating_duration_since(now).as_secs().max(1),
            _ => 0,
        }
    }

    /// Start the cooldown of `power` after a successful use.
    pub fn mark_used(&mut self, power: CheatPower, now: Instant) {
        let secs = power.cooldown();
        self.ready_at[power.index()] = (secs > 0).then(|| now + Duration::from_secs(secs));
    }

    /// Cooldowns as wire data, for the caster's own panel.
    pub fn cooldowns_json(&self, now: Instant) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for power in CheatPower::ALL {
            let left = self.cooldown_left(power, now);
            if left > 0 {
                map.insert(power.as_str().to_owned(), left.into());
            }
        }
        serde_json::Value::Object(map)
    }

    /// Refill every power, e.g. when a rematch starts.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Wire representation for the player's private event.
    pub fn to_json(self) -> serde_json::Value {
        let mut powers = serde_json::Map::new();
        for power in CheatPower::ALL {
            powers.insert(power.as_str().to_owned(), self.remaining(power).into());
        }
        serde_json::Value::Object(powers)
    }

    /// The ceilings behind `to_json`, so the panel can draw "2 of 3 left"
    /// without duplicating the balance table in TypeScript.
    pub fn limits_json(&self) -> serde_json::Value {
        let mut powers = serde_json::Map::new();
        for power in CheatPower::ALL {
            powers.insert(power.as_str().to_owned(), power.budget().into());
        }
        serde_json::Value::Object(powers)
    }

    /// Uses left across the whole palette.
    pub fn remaining_total(&self) -> u16 {
        CheatPower::ALL
            .iter()
            .map(|power| u16::from(self.remaining(*power)))
            .sum()
    }

    /// Uses the palette starts the game with.
    pub fn total(&self) -> u16 {
        CheatPower::ALL
            .iter()
            .map(|power| u16::from(power.budget()))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spending_stops_at_zero() {
        let mut powers = CheatPowers::new();
        assert!(powers.spend(CheatPower::Steal));
        assert!(!powers.spend(CheatPower::Steal));
        assert_eq!(powers.remaining(CheatPower::Steal), 0);
    }

    #[test]
    fn budgets_are_independent() {
        let mut powers = CheatPowers::new();
        while powers.spend(CheatPower::Peek) {}
        assert_eq!(powers.remaining(CheatPower::Peek), 0);
        assert_eq!(powers.remaining(CheatPower::Freeze), 2);
    }

    #[test]
    fn wire_names_round_trip() {
        for power in CheatPower::ALL {
            assert_eq!(CheatPower::parse(power.as_str()), Some(power));
        }
        assert_eq!(CheatPower::parse("nope"), None);
    }

    #[test]
    fn reset_restores_everything() {
        let mut powers = CheatPowers::new();
        powers.spend(CheatPower::Peek);
        powers.spend(CheatPower::Steal);
        powers.reset();
        assert_eq!(powers, CheatPowers::new());
    }

    #[test]
    fn wire_totals_track_the_balance_table() {
        let mut powers = CheatPowers::new();
        let start: u16 = powers.total();
        assert_eq!(powers.remaining_total(), start);
        let from_table: u16 = CheatPower::ALL
            .iter()
            .map(|power| u16::from(power.budget()))
            .sum();
        assert_eq!(start, from_table);
        // The ceilings never move, the remaining total does.
        let limits = powers.limits_json();
        assert!(powers.spend(CheatPower::Peek));
        assert_eq!(powers.remaining_total(), start - 1);
        assert_eq!(powers.limits_json(), limits);
        assert_eq!(limits["peek"], serde_json::json!(CheatPower::Peek.budget()));
    }

    #[test]
    fn the_aggressive_powers_are_rationed() {
        let mut powers = CheatPowers::new();
        assert_eq!(powers.remaining(CheatPower::Hijack), 1);
        assert!(powers.spend(CheatPower::Hijack));
        assert!(!powers.spend(CheatPower::Hijack));
        // Taking an account must not eat the other budgets.
        assert_eq!(powers.remaining(CheatPower::Rewrite), 2);
        assert_eq!(powers.remaining(CheatPower::Mute), 2);
        assert_eq!(powers.remaining(CheatPower::Jinx), 2);
    }

    #[test]
    fn only_victim_powers_ask_for_a_target() {
        for power in CheatPower::ALL {
            let expected = matches!(
                power,
                CheatPower::Hijack
                    | CheatPower::Mute
                    | CheatPower::Jinx
                    | CheatPower::Blind
                    | CheatPower::Curse
            );
            assert_eq!(power.needs_target(), expected, "{power:?}");
        }
    }

    #[test]
    fn question_powers_are_flagged_so_they_cannot_fizzle() {
        for power in CheatPower::ALL {
            let expected = !matches!(
                power,
                CheatPower::Steal
                    | CheatPower::Hijack
                    | CheatPower::Mute
                    | CheatPower::Jinx
                    | CheatPower::Leech
                    | CheatPower::Swap
                    | CheatPower::Portal
            );
            assert_eq!(power.needs_question(), expected, "{power:?}");
        }
    }

    #[test]
    fn the_new_powers_are_rationed_too() {
        let mut powers = CheatPowers::new();
        assert_eq!(powers.remaining(CheatPower::Swap), 1);
        assert_eq!(powers.remaining(CheatPower::Leech), 1);
        assert_eq!(powers.remaining(CheatPower::Blind), 2);
        assert_eq!(powers.remaining(CheatPower::Hint), 2);
        assert!(powers.spend(CheatPower::Swap));
        assert!(!powers.spend(CheatPower::Swap));
    }

    #[test]
    fn a_refund_cannot_exceed_the_starting_budget() {
        let mut powers = CheatPowers::new();
        powers.refund(CheatPower::Hijack);
        assert_eq!(powers.remaining(CheatPower::Hijack), 1);
    }

    #[test]
    fn the_wire_budget_covers_every_power() {
        let json = CheatPowers::new().to_json();
        for power in CheatPower::ALL {
            assert!(json[power.as_str()].is_u64(), "missing {power:?}");
        }
        assert_eq!(
            json.as_object().map(|map| map.len()),
            Some(CheatPower::ALL.len())
        );
    }
}
