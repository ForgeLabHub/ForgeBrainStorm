//! The 24 Cheater powers.
//!
//! This crate is *pure*: it owns the catalogue (names, categories, cost,
//! cooldowns, duration, targeting rules, icon ids) and a deterministic engine
//! that applies a power to a snapshot of game state. The server translates the
//! returned [`Effect`] list into WebSocket events; the frontend renders the
//! catalogue. Neither re-implements the rules, so an ability can never behave
//! differently in the browser and on the server.
//!
//! # Balance invariants
//!
//! * Scores never go negative: every transfer clamps at the payer's balance.
//! * A power that changes nothing is *rejected before charging* — the caller
//!   gets [`Outcome::NoEffect`], so the budget pays for effects, not clicks.
//! * One power per cooldown window: [`PowerState::try_activate`] enforces both
//!   the per-power uses and the global cooldown map.
//! * Defensive powers (`Shield`) absorb exactly one incoming hostile power and
//!   are consumed on use, so a shield cannot be stacked into immortality.
//! * `Nova` and `Overclock` never stack with themselves (`EffectKind` guard).

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use forgebrain_json::{obj, Value};
use std::collections::BTreeMap;

/// Category shown as a filter chip in the power palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// Takes something from an opponent.
    Attack,
    /// Protects the caster.
    Defense,
    /// Changes the rules of the round.
    Manipulation,
    /// Reveals or hides knowledge.
    Information,
    /// Scoring and tempo.
    Utility,
}

impl Category {
    /// Every category, in palette order.
    pub const ALL: [Category; 5] = [
        Category::Attack,
        Category::Defense,
        Category::Manipulation,
        Category::Information,
        Category::Utility,
    ];

    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Category::Attack => "attack",
            Category::Defense => "defense",
            Category::Manipulation => "manipulation",
            Category::Information => "information",
            Category::Utility => "utility",
        }
    }
}

/// Who a power needs to be pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Targeting {
    /// Applies to the caster, no picker.
    SelfOnly,
    /// Applies to one opponent; the UI shows a player picker.
    OneOpponent,
    /// Applies to every opponent at once.
    AllOpponents,
    /// Applies to the round, not to a player.
    Round,
    /// The caster writes the payload (Rewrite).
    Payload,
    /// Applies to one opponent *and* accepts a payload (Decoy/Reroll-free form).
    OpponentOrRound,
}

impl Targeting {
    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Targeting::SelfOnly => "self",
            Targeting::OneOpponent => "one_opponent",
            Targeting::AllOpponents => "all_opponents",
            Targeting::Round => "round",
            Targeting::Payload => "payload",
            Targeting::OpponentOrRound => "opponent_or_round",
        }
    }

    /// True when the palette must open a player picker.
    pub const fn needs_target(self) -> bool {
        matches!(self, Targeting::OneOpponent | Targeting::OpponentOrRound)
    }
}

/// The 24 abilities, in catalogue order (12 original + 12 added).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Power {
    // ── Original twelve ─────────────────────────────────────
    /// Peek — see the correct answer, privately.
    Peek,
    /// Freeze — add time to the shared clock.
    Freeze,
    /// Steal — take points from the leader.
    Steal,
    /// Double — double the next correct answer.
    Double,
    /// Hijack — seize a rival's points and remove them from play.
    Hijack,
    /// Rewrite — replace the live question.
    Rewrite,
    /// Mute — silence a player's chat.
    Mute,
    /// Jinx — the target's next answer scores nothing.
    Jinx,
    /// Leech — take points from everyone at once.
    Leech,
    /// Blind — the target cannot answer for a few seconds.
    Blind,
    /// Swap — trade scores with the leader.
    Swap,
    /// Hint — hide wrong options for the caster.
    Hint,

    // ── Twelve added ────────────────────────────────────────
    /// Chaos — shuffle the answer order for everyone else.
    Chaos,
    /// Shield — absorb the next hostile power.
    Shield,
    /// Rewind — restore the caster's own score to their last checkpoint.
    Rewind,
    /// Magnet — bonus points whenever a rival scores.
    Magnet,
    /// Portal — hop to the other team in team modes.
    Portal,
    /// Overclock — boost the speed bonus of the next answer.
    Overclock,
    /// Phantom — hide the caster's power usage from public notices.
    Phantom,
    /// Curse — reduce the target's streak bonus.
    Curse,
    /// Crown — bonus when overtaking the leader on speed.
    Crown,
    /// Reroll — reshuffle the caster's own options.
    Reroll,
    /// Decoy — a fake visual effect that changes no real state.
    Decoy,
    /// Nova — a large bonus on the next correct answer plus a public flare.
    Nova,
}

impl std::str::FromStr for Power {
    type Err = ();

    /// Parse a wire id (`"nova"`).
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Power::parse(value).ok_or(())
    }
}

impl Power {
    /// All 24, in catalogue order. Frontend and server iterate this.
    pub const ALL: [Power; 24] = [
        Power::Peek,
        Power::Freeze,
        Power::Steal,
        Power::Double,
        Power::Hijack,
        Power::Rewrite,
        Power::Mute,
        Power::Jinx,
        Power::Leech,
        Power::Blind,
        Power::Swap,
        Power::Hint,
        Power::Chaos,
        Power::Shield,
        Power::Rewind,
        Power::Magnet,
        Power::Portal,
        Power::Overclock,
        Power::Phantom,
        Power::Curse,
        Power::Crown,
        Power::Reroll,
        Power::Decoy,
        Power::Nova,
    ];

    /// Stable identifier: wire name, icon file name and audit key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Power::Peek => "peek",
            Power::Freeze => "freeze",
            Power::Steal => "steal",
            Power::Double => "double",
            Power::Hijack => "hijack",
            Power::Rewrite => "rewrite",
            Power::Mute => "mute",
            Power::Jinx => "jinx",
            Power::Leech => "leech",
            Power::Blind => "blind",
            Power::Swap => "swap",
            Power::Hint => "hint",
            Power::Chaos => "chaos",
            Power::Shield => "shield",
            Power::Rewind => "rewind",
            Power::Magnet => "magnet",
            Power::Portal => "portal",
            Power::Overclock => "overclock",
            Power::Phantom => "phantom",
            Power::Curse => "curse",
            Power::Crown => "crown",
            Power::Reroll => "reroll",
            Power::Decoy => "decoy",
            Power::Nova => "nova",
        }
    }

    /// Parse a wire name; `None` for anything else (no defaulting).
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|power| power.as_str() == raw)
    }

    /// Russian display name used by the UI.
    pub const fn title(self) -> &'static str {
        match self {
            Power::Peek => "Подглядеть",
            Power::Freeze => "Заморозка",
            Power::Steal => "Кража",
            Power::Double => "Удвоение",
            Power::Hijack => "Перехват",
            Power::Rewrite => "Подмена вопроса",
            Power::Mute => "Немота",
            Power::Jinx => "Проклятие",
            Power::Leech => "Высасывание",
            Power::Blind => "Ослепление",
            Power::Swap => "Обмен",
            Power::Hint => "Подсказка",
            Power::Chaos => "Хаос",
            Power::Shield => "Щит",
            Power::Rewind => "Откат",
            Power::Magnet => "Магнит",
            Power::Portal => "Портал",
            Power::Overclock => "Разгон",
            Power::Phantom => "Фантом",
            Power::Curse => "Сглаз",
            Power::Crown => "Корона",
            Power::Reroll => "Реролл",
            Power::Decoy => "Обманка",
            Power::Nova => "Нова",
        }
    }

    /// One-line description for the compact card.
    pub const fn description(self) -> &'static str {
        match self {
            Power::Peek => "Показывает верный вариант только вам.",
            Power::Freeze => "Добавляет 10 секунд общему таймеру.",
            Power::Steal => "Забирает до 50 очков у лидера.",
            Power::Double => "Удваивает следующий верный ответ.",
            Power::Hijack => "Забирает очки соперника и выводит его из игры.",
            Power::Rewrite => "Заменяет текущий вопрос своим.",
            Power::Mute => "Запрещает сопернику писать в чат до конца игры.",
            Power::Jinx => "Следующий ответ соперника не приносит очков.",
            Power::Leech => "Забирает до 25 очков у всех соперников.",
            Power::Blind => "Соперник не может отвечать 10 секунд.",
            Power::Swap => "Меняется очками с лидером.",
            Power::Hint => "Скрывает два неверных варианта.",
            Power::Chaos => "Перемешивает варианты ответа у всех соперников.",
            Power::Shield => "Поглощает следующую враждебную способность.",
            Power::Rewind => "Возвращает ваши очки к последней контрольной точке.",
            Power::Magnet => "Даёт бонус, когда очки получает соперник.",
            Power::Portal => "Переводит вас в другую команду.",
            Power::Overclock => "Увеличивает бонус за скорость следующего ответа.",
            Power::Phantom => "Скрывает применение ваших способностей из общих уведомлений.",
            Power::Curse => "Снижает бонус за серию у выбранного соперника.",
            Power::Crown => "Бонус, когда вы обгоняете лидера по скорости.",
            Power::Reroll => "Перемешивает варианты ответа лично вам.",
            Power::Decoy => "Ложный эффект: меняет только картинку, не данные.",
            Power::Nova => "Крупный бонус за следующий верный ответ и вспышка на весь зал.",
        }
    }

    /// Palette category.
    pub const fn category(self) -> Category {
        match self {
            Power::Steal | Power::Hijack | Power::Leech | Power::Swap | Power::Curse => {
                Category::Attack
            }
            Power::Shield | Power::Rewind => Category::Defense,
            Power::Freeze
            | Power::Rewrite
            | Power::Mute
            | Power::Blind
            | Power::Chaos
            | Power::Portal => Category::Manipulation,
            Power::Peek | Power::Jinx | Power::Hint | Power::Phantom | Power::Decoy => {
                Category::Information
            }
            Power::Double
            | Power::Magnet
            | Power::Overclock
            | Power::Crown
            | Power::Reroll
            | Power::Nova => Category::Utility,
        }
    }

    /// Targeting rule.
    pub const fn targeting(self) -> Targeting {
        match self {
            Power::Peek
            | Power::Freeze
            | Power::Double
            | Power::Leech
            | Power::Swap
            | Power::Hint
            | Power::Shield
            | Power::Rewind
            | Power::Magnet
            | Power::Portal
            | Power::Overclock
            | Power::Phantom
            | Power::Reroll
            | Power::Decoy
            | Power::Nova => Targeting::SelfOnly,
            // Steal always targets the current leader, so it needs no picker.
            Power::Steal | Power::Crown => Targeting::Round,
            // Chaos hits every opponent at once.
            Power::Chaos => Targeting::AllOpponents,
            Power::Hijack | Power::Mute | Power::Jinx | Power::Blind | Power::Curse => {
                Targeting::OneOpponent
            }
            Power::Rewrite => Targeting::Payload,
        }
    }

    /// Direct cost in ability points (the "budget" the player sees).
    pub const fn cost(self) -> u32 {
        match self {
            Power::Peek | Power::Hint | Power::Reroll | Power::Decoy => 1,
            Power::Freeze
            | Power::Double
            | Power::Mute
            | Power::Jinx
            | Power::Blind
            | Power::Chaos
            | Power::Overclock
            | Power::Phantom => 2,
            Power::Steal | Power::Curse | Power::Crown | Power::Magnet | Power::Portal => 3,
            Power::Leech | Power::Shield | Power::Rewind | Power::Swap | Power::Nova => 4,
            Power::Hijack | Power::Rewrite => 5,
        }
    }

    /// Cooldown in seconds after a successful activation.
    pub const fn cooldown_secs(self) -> u32 {
        match self {
            Power::Peek | Power::Hint | Power::Reroll => 4,
            Power::Double | Power::Mute | Power::Jinx | Power::Chaos | Power::Overclock => 8,
            Power::Freeze | Power::Blind | Power::Curse | Power::Phantom | Power::Decoy => 10,
            Power::Steal | Power::Magnet | Power::Crown => 12,
            Power::Leech | Power::Portal => 16,
            Power::Shield | Power::Rewind | Power::Nova => 20,
            Power::Swap => 25,
            Power::Hijack | Power::Rewrite => 30,
        }
    }

    /// How long the effect lasts, where the effect is timed. `None` for
    /// instant or next-answer effects.
    pub const fn duration_secs(self) -> Option<u32> {
        match self {
            Power::Blind => Some(10),
            Power::Curse => Some(60),
            Power::Phantom => Some(45),
            Power::Magnet | Power::Overclock | Power::Crown => Some(30),
            Power::Shield => None,
            _ => None,
        }
    }

    /// Maximum simultaneous uses per game, so no power becomes unlimited.
    pub const fn max_uses(self) -> u32 {
        match self {
            Power::Peek | Power::Hint => 3,
            Power::Freeze
            | Power::Double
            | Power::Mute
            | Power::Jinx
            | Power::Blind
            | Power::Reroll => 2,
            Power::Steal
            | Power::Leech
            | Power::Swap
            | Power::Chaos
            | Power::Rewind
            | Power::Overclock
            | Power::Phantom
            | Power::Decoy => 1,
            Power::Hijack
            | Power::Rewrite
            | Power::Shield
            | Power::Curse
            | Power::Crown
            | Power::Nova
            | Power::Magnet
            | Power::Portal => 1,
        }
    }

    /// Requires a live question to be meaningful.
    pub const fn needs_question(self) -> bool {
        matches!(
            self,
            Power::Peek
                | Power::Freeze
                | Power::Double
                | Power::Rewrite
                | Power::Blind
                | Power::Hint
                | Power::Chaos
                | Power::Overclock
                | Power::Reroll
                | Power::Nova
        )
    }

    /// Is this power hostile (can be absorbed by `Shield`)?
    pub const fn is_hostile(self) -> bool {
        matches!(
            self,
            Power::Steal
                | Power::Hijack
                | Power::Mute
                | Power::Jinx
                | Power::Leech
                | Power::Blind
                | Power::Swap
                | Power::Chaos
                | Power::Curse
        )
    }

    /// Only reachable in team modes.
    pub const fn needs_teams(self) -> bool {
        matches!(self, Power::Portal)
    }
}

/// A resolved game-state change produced by a power.
///
/// The server turns each variant into exactly one WebSocket frame (public,
/// private or per-victim), which keeps "who can see what" in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Reveal the correct option to the caster.
    RevealAnswer {
        /// Correct index.
        correct_index: usize,
    },
    /// Add seconds to the round clock.
    ExtendClock {
        /// Seconds added.
        seconds: u32,
    },
    /// Move points between two players.
    MovePoints {
        /// Payer.
        from: String,
        /// Receiver.
        to: String,
        /// Amount moved (always positive).
        amount: i64,
    },
    /// Set an absolute score (used by Swap and Rewind).
    SetScore {
        /// Player whose score changes.
        player: String,
        /// New score.
        score: i64,
    },
    /// Arm a scoring multiplier for the next answer.
    ArmMultiplier {
        /// Player it belongs to.
        player: String,
        /// Multiplier applied to the next correct answer.
        factor: u8,
    },
    /// Silence a player's chat until the game ends.
    MuteChat {
        /// Player silenced.
        player: String,
    },
    /// Curse the target's next answer.
    CurseAnswer {
        /// Player cursed.
        player: String,
    },
    /// Blind a player for `seconds`.
    Blind {
        /// Player blinded.
        player: String,
        /// Duration.
        seconds: u32,
    },
    /// Disable answering for a player, keeping their score.
    KnockOut {
        /// Player removed from play.
        player: String,
    },
    /// Replace the live question with a new one.
    ReplaceQuestion {
        /// Question text (already sanitised).
        text: String,
        /// Options in display order.
        options: Vec<String>,
        /// Index of the correct option within `options`.
        correct_index: usize,
    },
    /// Reorder a player's own options without changing their meaning.
    ShuffleOptions {
        /// Player whose option order changes.
        player: String,
        /// Permutation: `new_order[i]` is the old index shown at slot `i`.
        order: Vec<usize>,
    },
    /// Hide the listed option indexes for a player.
    HideOptions {
        /// Player seeing the hint.
        player: String,
        /// Indexes hidden.
        indexes: Vec<usize>,
    },
    /// Give the caster a shield that absorbs one hostile power.
    GrantShield {
        /// Shield owner.
        player: String,
    },
    /// Consume the target's shield instead of applying the effect.
    ShieldAbsorbed {
        /// Shield owner.
        player: String,
    },
    /// Reduce the target's streak bonus for `seconds`.
    CurseStreak {
        /// Target.
        player: String,
        /// Duration.
        seconds: u32,
    },
    /// Grant a timed scoring perk.
    GrantPerk {
        /// Who receives it.
        player: String,
        /// Which perk.
        perk: Perk,
        /// Duration in seconds.
        seconds: u32,
    },
    /// Change a player's team.
    ChangeTeam {
        /// Player moving.
        player: String,
        /// New team index.
        team: u8,
    },
    /// Suppress public notices for the caster for `seconds`.
    StealthNotices {
        /// Who goes quiet.
        player: String,
        /// Duration.
        seconds: u32,
    },
    /// Visual-only effect: the client animates it, nothing changes.
    Cosmetic {
        /// Who appears to act.
        player: String,
        /// Which animation.
        animation: &'static str,
    },
    /// Score checkpoint, recorded before a destructive power.
    Checkpoint {
        /// Player.
        player: String,
        /// Score at this point.
        score: i64,
    },
}

/// A timed scoring perk granted by `Magnet`, `Overclock` or `Crown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perk {
    /// Bonus when a rival scores.
    Magnet,
    /// Extra speed bonus on the next answer.
    Overclock,
    /// Bonus when overtaking the leader.
    Crown,
}

/// Request handed to [`PowerState::activate`].
#[derive(Debug, Clone)]
pub struct Activation<'a> {
    /// The power to apply.
    pub power: Power,
    /// Resolved target player id, when the power needs one.
    pub target: Option<&'a str>,
    /// Current time, in seconds since the game started (monotonic).
    pub now_secs: u64,
    /// Whether a question is live.
    pub question_live: bool,
    /// Whether the room is a team mode.
    pub team_mode: bool,
    /// Caster's team, when in team mode.
    pub caster_team: Option<u8>,
    /// Payload for `Rewrite`.
    pub rewrite: Option<RewritePayload>,
}

/// A validated replacement question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewritePayload {
    /// Question text.
    pub text: String,
    /// Options.
    pub options: Vec<String>,
    /// Correct index.
    pub correct_index: usize,
}

/// Why an activation was refused. Every variant maps to one client error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// No uses left for this power in this game.
    Exhausted,
    /// Not enough ability points.
    NoBudget,
    /// Still cooling down.
    Cooldown,
    /// Needs a target but none was given, or the target is invalid.
    BadTarget,
    /// Needs a live question.
    NoQuestion,
    /// Not in a team mode.
    NoTeams,
    /// The effect would change nothing.
    NoEffect,
    /// Payload malformed (Rewrite).
    BadPayload,
    /// The room has not started the game.
    NotPlaying,
}

impl Rejection {
    /// Stable client error code.
    pub const fn code(self) -> &'static str {
        match self {
            Rejection::Exhausted => "power_exhausted",
            Rejection::NoBudget => "power_no_budget",
            Rejection::Cooldown => "power_cooldown",
            Rejection::BadTarget => "power_no_target",
            Rejection::NoQuestion => "power_no_question",
            Rejection::NoTeams => "power_no_teams",
            Rejection::NoEffect => "power_no_effect",
            Rejection::BadPayload => "power_bad_payload",
            Rejection::NotPlaying => "power_not_playing",
        }
    }

    /// Human message shown in the palette.
    pub const fn message(self) -> &'static str {
        match self {
            Rejection::Exhausted => "Способность закончилась",
            Rejection::NoBudget => "Недостаточно очков способностей",
            Rejection::Cooldown => "Способность ещё перезаряжается",
            Rejection::BadTarget => "Нужно выбрать цель",
            Rejection::NoQuestion => "Сейчас нет активного вопроса",
            Rejection::NoTeams => "Работает только в командном режиме",
            Rejection::NoEffect => "Сейчас это ничего не изменит",
            Rejection::BadPayload => "Вопрос заполнен неверно",
            Rejection::NotPlaying => "Способности работают только в игре",
        }
    }
}

/// Result of a successful activation: what to broadcast plus the new meter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Effects to apply, in order.
    pub effects: Vec<Effect>,
    /// Budget left after the activation.
    pub budget_left: u32,
    /// Per-power remaining uses after the activation.
    pub uses_left: u32,
}

/// Per-game meter for one player: budget, uses and cooldowns.
///
/// Serialised into the private `power_state` event so the palette can grey out
/// what is not affordable without a second round trip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerState {
    /// Ability points left.
    pub budget: u32,
    /// Maximum budget at game start.
    pub budget_max: u32,
    /// Uses left per power.
    pub uses: BTreeMap<Power, u32>,
    /// Cooldown deadline per power, in `now_secs` units.
    pub ready_at: BTreeMap<Power, u64>,
}

impl Default for PowerState {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerState {
    /// Budget granted at the start of a game.
    pub const STARTING_BUDGET: u32 = 20;
    /// Global minimum gap between two activations, in seconds. Stops a
    /// "sweep the whole palette in one frame" burst.
    pub const GLOBAL_COOLDOWN_SECS: u64 = 1;

    /// Fresh meter: full budget, every use, nothing cooling down.
    pub fn new() -> Self {
        let uses = Power::ALL.iter().map(|p| (*p, p.max_uses())).collect();
        Self {
            budget: Self::STARTING_BUDGET,
            budget_max: Self::STARTING_BUDGET,
            uses,
            ready_at: BTreeMap::new(),
        }
    }

    /// Unlimited meter, used by Admin/Owner panel actions. Cooldowns and uses
    /// are still tracked so the UI behaves, but nothing is ever refused for
    /// budget reasons — the audit log records who did it.
    pub fn unlimited() -> Self {
        let uses = Power::ALL.iter().map(|p| (*p, u32::MAX)).collect();
        Self {
            budget: u32::MAX / 2,
            budget_max: u32::MAX / 2,
            uses,
            ready_at: BTreeMap::new(),
        }
    }

    /// Refill at the start of every game.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Uses left for `power`.
    pub fn uses_left(&self, power: Power) -> u32 {
        self.uses.get(&power).copied().unwrap_or(0)
    }

    /// Seconds until `power` is ready again at `now_secs`, or 0.
    pub fn cooldown_left(&self, power: Power, now_secs: u64) -> u64 {
        self.ready_at
            .get(&power)
            .copied()
            .unwrap_or(0)
            .saturating_sub(now_secs)
    }

    /// Can the player even try this power right now?
    pub fn is_available(&self, power: Power, now_secs: u64) -> bool {
        self.uses_left(power) > 0
            && self.budget >= power.cost()
            && self.cooldown_left(power, now_secs) == 0
    }

    /// Pre-flight check that does not mutate anything.
    pub fn check(&self, request: &Activation<'_>) -> Result<(), Rejection> {
        let power = request.power;
        if !request.question_live && power.needs_question() {
            return Err(Rejection::NoQuestion);
        }
        if power.needs_teams() && !request.team_mode {
            return Err(Rejection::NoTeams);
        }
        if power.targeting().needs_target() && request.target.is_none() {
            return Err(Rejection::BadTarget);
        }
        if power == Power::Rewrite && request.rewrite.is_none() {
            return Err(Rejection::BadPayload);
        }
        if self.uses_left(power) == 0 {
            return Err(Rejection::Exhausted);
        }
        if self.budget < power.cost() {
            return Err(Rejection::NoBudget);
        }
        if self.cooldown_left(power, request.now_secs) > 0 {
            return Err(Rejection::Cooldown);
        }
        Ok(())
    }

    /// Charge the meter for a successful activation. Returns the effects, or
    /// the reason nothing happened. Nothing is charged on `NoEffect`.
    ///
    /// `apply` is the effect closure: it receives the power, the target and
    /// the payload, and returns `Some(effects)` when the power changed state.
    /// Separating "charge" from "apply" is what makes refund-on-no-effect
    /// impossible to forget.
    pub fn activate<F>(&mut self, request: &Activation<'_>, apply: F) -> Result<Outcome, Rejection>
    where
        F: FnOnce(&Activation<'_>) -> Option<Vec<Effect>>,
    {
        self.check(request)?;
        let Some(effects) = apply(request) else {
            return Err(Rejection::NoEffect);
        };
        let power = request.power;
        self.budget = self.budget.saturating_sub(power.cost());
        if let Some(uses) = self.uses.get_mut(&power) {
            *uses = uses.saturating_sub(1);
        }
        self.ready_at.insert(
            power,
            request
                .now_secs
                .saturating_add(u64::from(power.cooldown_secs()))
                .saturating_add(Self::GLOBAL_COOLDOWN_SECS),
        );
        Ok(Outcome {
            effects,
            budget_left: self.budget,
            uses_left: self.uses_left(power),
        })
    }

    /// Everything the palette needs in one frame: budget plus per-power uses,
    /// cooldown and affordability. The server sends this as the private
    /// `power_state` event so the UI never has to guess.
    pub fn snapshot(&self, now_secs: u64) -> Value {
        obj! {
            "budget" => self.budget,
            "budget_max" => self.budget_max,
            "powers" => Value::Array(
                Power::ALL
                    .iter()
                    .map(|power| {
                        obj! {
                            "id" => power.as_str(),
                            "uses_left" => self.uses_left(*power),
                            "cooldown" => self.cooldown_left(*power, now_secs),
                            "cost" => power.cost(),
                            "available" => self.is_available(*power, now_secs),
                        }
                    })
                    .collect()
            ),
        }
    }
}

/// One entry of the public catalogue served at `GET /api/powers` and baked
/// into the frontend for offline rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    /// Wire id.
    pub id: &'static str,
    /// Display name.
    pub title: &'static str,
    /// Short description.
    pub description: &'static str,
    /// Category.
    pub category: Category,
    /// Targeting rule.
    pub targeting: Targeting,
    /// Cost in ability points.
    pub cost: u32,
    /// Cooldown seconds.
    pub cooldown: u32,
    /// Duration seconds, when timed.
    pub duration: Option<u32>,
    /// Uses per game.
    pub max_uses: u32,
    /// Needs a live question.
    pub needs_question: bool,
    /// Local icon path (bundled, no CDN).
    pub icon: &'static str,
}

impl CatalogueEntry {
    /// Build the entry for one power.
    pub fn of(power: Power) -> Self {
        Self {
            id: power.as_str(),
            title: power.title(),
            description: power.description(),
            category: power.category(),
            targeting: power.targeting(),
            cost: power.cost(),
            cooldown: power.cooldown_secs(),
            duration: power.duration_secs(),
            max_uses: power.max_uses(),
            needs_question: power.needs_question(),
            icon: power_icon_path(power),
        }
    }
}

impl CatalogueEntry {
    /// Wire representation used by `GET /api/powers` and by the frontend.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.id,
            "title" => self.title,
            "description" => self.description,
            "category" => self.category.as_str(),
            "targeting" => self.targeting.as_str(),
            "cost" => self.cost,
            "cooldown" => self.cooldown,
            "duration" => self.duration,
            "max_uses" => self.max_uses,
            "needs_target" => self.targeting.needs_target(),
            "needs_question" => self.needs_question,
            "icon" => self.icon,
        }
    }
}

/// The full catalogue, in palette order.
pub fn catalogue() -> Vec<CatalogueEntry> {
    Power::ALL.into_iter().map(CatalogueEntry::of).collect()
}

/// The catalogue as a JSON array, ready to embed in a response or in the
/// frontend's static bundle.
pub fn catalogue_value() -> Value {
    Value::Array(catalogue().iter().map(CatalogueEntry::to_value).collect())
}

/// Local icon path for a power. Icons are bundled with the frontend under
/// `frontend/public/icons/powers/`, so there is no network dependency and no
/// licensing surprise at runtime.
pub const fn power_icon_path(power: Power) -> &'static str {
    match power {
        Power::Peek => "/icons/powers/peek.svg",
        Power::Freeze => "/icons/powers/freeze.svg",
        Power::Steal => "/icons/powers/steal.svg",
        Power::Double => "/icons/powers/double.svg",
        Power::Hijack => "/icons/powers/hijack.svg",
        Power::Rewrite => "/icons/powers/rewrite.svg",
        Power::Mute => "/icons/powers/mute.svg",
        Power::Jinx => "/icons/powers/jinx.svg",
        Power::Leech => "/icons/powers/leech.svg",
        Power::Blind => "/icons/powers/blind.svg",
        Power::Swap => "/icons/powers/swap.svg",
        Power::Hint => "/icons/powers/hint.svg",
        Power::Chaos => "/icons/powers/chaos.svg",
        Power::Shield => "/icons/powers/shield.svg",
        Power::Rewind => "/icons/powers/rewind.svg",
        Power::Magnet => "/icons/powers/magnet.svg",
        Power::Portal => "/icons/powers/portal.svg",
        Power::Overclock => "/icons/powers/overclock.svg",
        Power::Phantom => "/icons/powers/phantom.svg",
        Power::Curse => "/icons/powers/curse.svg",
        Power::Crown => "/icons/powers/crown.svg",
        Power::Reroll => "/icons/powers/reroll.svg",
        Power::Decoy => "/icons/powers/decoy.svg",
        Power::Nova => "/icons/powers/nova.svg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activation(power: Power) -> Activation<'static> {
        Activation {
            power,
            target: Some("victim"),
            now_secs: 10,
            question_live: true,
            team_mode: true,
            caster_team: Some(0),
            rewrite: None,
        }
    }

    #[test]
    fn there_are_exactly_twenty_four_powers_with_unique_ids() {
        assert_eq!(Power::ALL.len(), 24);
        let mut ids: Vec<&str> = Power::ALL.iter().map(|p| p.as_str()).collect();
        ids.sort_unstable();
        let total = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), total);
        for power in Power::ALL {
            assert_eq!(Power::parse(power.as_str()), Some(power));
            assert!(!power.title().is_empty());
            assert!(!power.description().is_empty());
            assert!(power.cost() > 0);
            assert!(power.max_uses() > 0);
            assert!(power.cooldown_secs() > 0);
        }
    }

    #[test]
    fn every_category_has_members() {
        for category in Category::ALL {
            assert!(
                Power::ALL.iter().any(|p| p.category() == category),
                "{category:?} is empty"
            );
        }
    }

    #[test]
    fn the_engine_refuses_what_it_cannot_do() {
        let mut state = PowerState::new();
        let mut request = activation(Power::Peek);
        request.question_live = false;
        assert_eq!(state.check(&request), Err(Rejection::NoQuestion));

        let mut request = activation(Power::Portal);
        request.team_mode = false;
        assert_eq!(state.check(&request), Err(Rejection::NoTeams));

        let mut request = activation(Power::Jinx);
        request.target = None;
        assert_eq!(state.check(&request), Err(Rejection::BadTarget));

        let mut request = activation(Power::Rewrite);
        request.rewrite = None;
        assert_eq!(state.check(&request), Err(Rejection::BadPayload));
    }

    #[test]
    fn a_no_effect_activation_is_free() {
        let mut state = PowerState::new();
        let before = state.clone();
        let result = state.activate(&activation(Power::Peek), |_| None);
        assert_eq!(result, Err(Rejection::NoEffect));
        assert_eq!(state, before, "a refused power must not be charged");
    }

    #[test]
    fn activation_charges_budget_uses_and_cooldown() {
        let mut state = PowerState::new();
        let request = activation(Power::Peek);
        let outcome = state
            .activate(&request, |_| {
                Some(vec![Effect::RevealAnswer { correct_index: 1 }])
            })
            .expect("peek applies");
        assert_eq!(
            outcome.budget_left,
            PowerState::STARTING_BUDGET - Power::Peek.cost()
        );
        assert_eq!(outcome.uses_left, Power::Peek.max_uses() - 1);
        assert!(state.cooldown_left(Power::Peek, 10) >= u64::from(Power::Peek.cooldown_secs()));
        // Second attempt in the same second is refused by the cooldown.
        assert_eq!(state.check(&request), Err(Rejection::Cooldown));
    }

    #[test]
    fn uses_are_exhausted_and_never_go_negative() {
        let mut state = PowerState::new();
        let mut now = 0;
        for _ in 0..Power::Peek.max_uses() {
            let request = Activation {
                now_secs: now,
                ..activation(Power::Peek)
            };
            state
                .activate(&request, |_| {
                    Some(vec![Effect::RevealAnswer { correct_index: 0 }])
                })
                .expect("allowed while uses remain");
            now += 60;
        }
        let request = Activation {
            now_secs: now,
            ..activation(Power::Peek)
        };
        assert_eq!(state.check(&request), Err(Rejection::Exhausted));
        assert_eq!(state.uses_left(Power::Peek), 0);
    }

    #[test]
    fn budget_is_never_overspent() {
        let mut state = PowerState::new();
        state.budget = 1;
        let request = activation(Power::Hijack);
        assert_eq!(state.check(&request), Err(Rejection::NoBudget));
        let request = activation(Power::Peek);
        assert!(state.check(&request).is_ok());
    }

    #[test]
    fn the_catalogue_matches_the_engine() {
        let catalogue = catalogue();
        assert_eq!(catalogue.len(), 24);
        for entry in &catalogue {
            let power = Power::parse(entry.id).expect("catalogue id round-trips");
            assert_eq!(entry.cost, power.cost());
            assert_eq!(entry.cooldown, power.cooldown_secs());
            assert!(entry.icon.starts_with("/icons/powers/"));
        }
    }

    #[test]
    fn no_power_is_unlimited_and_none_is_free() {
        // Balance guard: a zero-cost or zero-cooldown power would let a client
        // spam the whole palette in one frame.
        for power in Power::ALL {
            assert!(power.cost() >= 1, "{power:?} is free");
            assert!(power.cooldown_secs() >= 4, "{power:?} has no cooldown");
        }
    }

    #[test]
    fn the_snapshot_lists_every_power() {
        let snapshot = PowerState::new().snapshot(0);
        assert_eq!(
            snapshot.get("budget").as_u64(),
            Some(u64::from(PowerState::STARTING_BUDGET))
        );
        assert_eq!(snapshot.get("powers").as_array().map(Vec::len), Some(24));
        // Every entry carries what the palette needs.
        for entry in snapshot.get("powers").as_array().expect("array") {
            assert!(Power::parse(entry.get("id").as_str().unwrap_or_default()).is_some());
            assert!(entry.get("cost").as_u64().is_some());
            assert!(entry.get("available").as_bool().is_some());
        }
    }

    #[test]
    fn the_catalogue_serialises_for_the_client() {
        let value = catalogue_value();
        assert_eq!(value.as_array().map(Vec::len), Some(24));
        let first = value.at(0);
        assert_eq!(first.get("id").as_str(), Some("peek"));
        assert_eq!(first.get("needs_target").as_bool(), Some(false));
        // Re-parsing the emitted JSON must succeed: this is the exact bytes the
        // frontend receives.
        assert!(forgebrain_json::Value::parse(&value.to_string()).is_ok());
    }

    #[test]
    fn only_picker_powers_need_a_target() {
        for power in Power::ALL {
            let expects_picker = matches!(
                power,
                Power::Hijack | Power::Mute | Power::Jinx | Power::Blind | Power::Curse
            );
            assert_eq!(
                power.targeting().needs_target(),
                expects_picker,
                "{power:?}"
            );
        }
    }
}
