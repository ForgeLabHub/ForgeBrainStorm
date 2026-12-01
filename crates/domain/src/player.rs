//! Player model and in-room state.

use std::time::Instant;

use tokio::sync::mpsc::UnboundedSender;

use crate::cheat::CheatPowers;
use crate::client::ClientInfo;
use crate::effects::{Effects, OVERCLOCK_FACTOR};
use crate::mode::{GameMode, SURVIVAL_LIVES};
use crate::power_up::PowerUp;

/// A player within a room.
#[derive(Debug, Clone)]
pub struct Player {
    /// Socket/session id, stable for the life of the connection.
    pub sid: String,
    /// Registered account, `None` for a guest.
    pub user_id: Option<i64>,
    /// Login name of the account, empty for a guest.
    pub username: String,
    /// Name shown in the room.
    pub display_name: String,
    /// Points earned in the current game.
    pub score: i64,
    /// Consecutive correct answers in the current game.
    pub streak: u32,
    /// Correct answers in the current game.
    pub total_correct: u32,
    /// Set once this player answered the current question.
    pub answered: bool,
    /// Index the player picked for the current question.
    pub answer_index: Option<usize>,
    /// When that answer landed, used for the speed bonus.
    pub answer_time: Option<Instant>,
    /// Lives left in survival modes.
    pub lives: u8,
    /// Mode without elimination: the lives counter is cosmetic.
    pub infinite_lives: bool,
    /// Watching instead of playing (eliminated, hijacked, or joined mid-game).
    pub is_spectator: bool,
    /// Account has the `cheater` role; the server, never the client, sets this.
    pub is_cheat: bool,
    /// Account has the `owner` role: the owner console and unlimited powers.
    pub is_owner: bool,
    /// Owner-only invisibility: hidden from every roster and untargetable.
    pub ghost: bool,
    /// Owner-only: spending a cheat power no longer uses up the budget.
    pub cheat_infinite: bool,
    /// Cheater powers left in this game.
    pub cheat: CheatPowers,
    /// Team index in team modes (see [`crate::mode::TEAM_NAMES`]).
    pub team: Option<u8>,
    /// Used to seat teams in join order.
    pub joined_at: Instant,
    /// When the socket dropped; `None` while connected.
    pub disconnected_at: Option<Instant>,
    /// Power-ups still in hand for this game.
    pub power_ups: Vec<PowerUp>,
    /// Armed by `DoublePoints`, spent by the next correct answer.
    pub double_points: bool,
    /// Chat silenced by a cheater for the rest of the game.
    pub muted: bool,
    /// Cursed by a cheater: the next answer scores nothing even when correct.
    pub jinxed: bool,
    /// Account taken over by a cheater; the player watches as a spectator.
    pub hijacked: bool,
    /// Until when a cheater's `blind` keeps this player from answering.
    pub blind_until: Option<Instant>,
    /// Timed effects of the new powers (shield, chaos, overclock, …).
    pub effects: Effects,
    /// Display order of the current question's options: `order[display]` is the
    /// canonical index. Set per player by `chaos`, cleared with every question.
    /// The server keeps the canonical index, so only this mapping changes.
    pub option_order: Option<Vec<usize>>,
    /// Points added by cheat powers for the current question, capped so a
    /// power cannot out-earn the mode's own scoring.
    pub bonus_this_question: i64,
    /// State before this player's last answer, so `rewind` can put it back.
    pub last_answer: Option<AnswerSnapshot>,
    /// This player's own socket. Private events (a hand, hidden options) must
    /// not go through the room broadcast or everyone would see them.
    pub outbox: Option<UnboundedSender<String>>,
    /// Where this socket connected from. Filled in at join time; a reload
    /// replaces it with the new connection's data.
    pub client: ClientInfo,
}

/// State of one player immediately before their last answer.
///
/// `rewind` restores this so the question can be answered again; it never
/// records a *positive* payout, because repeating a correct answer would pay
/// the same question twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerSnapshot {
    /// Answer the player had recorded before, if any.
    pub index: Option<usize>,
    /// Score before the answer.
    pub score: i64,
    /// Streak before the answer.
    pub streak: u32,
    /// Correct answers before this one.
    pub total_correct: u32,
    /// Lives before the answer.
    pub lives: u8,
    /// Points the answer earned; `rewind` only undoes a zero.
    pub points: i64,
}

/// State that must survive a page reload. A reload opens a new socket, and
/// handing out a fresh cheat budget (or lifting a curse) on reconnect would be
/// a free exploit, so the room copies this across instead of starting over.
#[derive(Debug, Clone)]
pub struct ReconnectState {
    /// Points carried across the reload.
    pub score: i64,
    /// Streak carried across the reload.
    pub streak: u32,
    /// Correct answers carried across the reload.
    pub total_correct: u32,
    /// Lives carried across the reload.
    pub lives: u8,
    /// Power-ups carried across the reload.
    pub power_ups: Vec<PowerUp>,
    /// Armed double still armed after the reload.
    pub double_points: bool,
    /// Spectator flag.
    pub is_spectator: bool,
    /// No-elimination flag.
    pub infinite_lives: bool,
    /// Mute survives a reload, otherwise a refresh lifts it.
    pub muted: bool,
    /// Curse survives a reload.
    pub jinxed: bool,
    /// Hijack survives a reload.
    pub hijacked: bool,
    /// Blind deadline survives a reload.
    pub blind_until: Option<Instant>,
    /// Cheat budget left.
    pub cheat: CheatPowers,
    /// Team seat.
    pub team: Option<u8>,
    /// Cheater flag.
    pub is_cheat: bool,
    /// Owner flag.
    pub is_owner: bool,
    /// Ghost mode survives a reload: reappearing on refresh would defeat it.
    pub ghost: bool,
    /// Unlimited cheat budget survives a reload.
    pub cheat_infinite: bool,
    /// Timed effects survive a reload: lifting a shield by refreshing the page
    /// would be free invulnerability.
    pub effects: Effects,
    /// Shuffled option order survives a reload, otherwise a reload would undo
    /// the shuffle the player was given.
    pub option_order: Option<Vec<usize>>,
    /// Last-answer snapshot survives a reload, so `rewind` still works.
    pub last_answer: Option<AnswerSnapshot>,
}

impl Player {
    /// Create a player for `sid`; guests pass `None` for account fields.
    pub fn new(
        sid: String,
        display_name: String,
        user_id: Option<i64>,
        username: Option<String>,
    ) -> Self {
        Self {
            sid,
            user_id,
            username: username.unwrap_or_default(),
            display_name,
            score: 0,
            streak: 0,
            total_correct: 0,
            answered: false,
            answer_index: None,
            answer_time: None,
            lives: SURVIVAL_LIVES,
            infinite_lives: false,
            is_spectator: false,
            is_cheat: false,
            is_owner: false,
            ghost: false,
            cheat_infinite: false,
            cheat: CheatPowers::new(),
            team: None,
            joined_at: Instant::now(),
            disconnected_at: None,
            power_ups: Vec::new(),
            double_points: false,
            muted: false,
            jinxed: false,
            hijacked: false,
            blind_until: None,
            effects: Effects::default(),
            option_order: None,
            bonus_this_question: 0,
            last_answer: None,
            outbox: None,
            client: ClientInfo::default(),
        }
    }

    /// True while the socket is dropped.
    pub fn is_disconnected(&self) -> bool {
        self.disconnected_at.is_some()
    }

    /// How long the player has been away, or `None` while connected.
    pub fn disconnect_duration(&self) -> Option<std::time::Duration> {
        self.disconnected_at.map(|t| t.elapsed())
    }

    /// Is this power-up still in hand?
    pub fn has_power_up(&self, kind: PowerUp) -> bool {
        self.power_ups.contains(&kind)
    }

    /// Take one copy of `kind` out of the hand.
    pub fn remove_power_up(&mut self, kind: PowerUp) -> bool {
        match self.power_ups.iter().position(|owned| *owned == kind) {
            Some(index) => {
                self.power_ups.remove(index);
                true
            }
            None => false,
        }
    }

    /// True while a `blind` power is in force. The deadline lives on the
    /// server, so a client that ignores the event still cannot answer.
    pub fn is_blind(&self) -> bool {
        self.blind_until.is_some_and(|until| until > Instant::now())
    }

    /// Apply an answer and return the points it earned.
    ///
    /// `speed` is the share of the clock left when the answer landed; only
    /// speed-scored modes use it. An armed `DoublePoints` is consumed here,
    /// whether the answer is right or not: the power-up buys one attempt, not
    /// one guaranteed hit.
    ///
    /// Cheater effects are folded in here rather than at the call sites, so the
    /// scoring rules stay in one place: `Overclock` raises the speed share (and
    /// is still clamped by the mode), `Curse` halves the streak that feeds the
    /// streak bonus. Neither can invent points out of nothing — both scale the
    /// mode's own formula.
    pub fn award(&mut self, correct: bool, mode: GameMode, speed: f64) -> i64 {
        self.award_at(correct, mode, speed, Instant::now())
    }

    /// [`Self::award`] with the clock supplied, so effect expiry is testable
    /// without sleeping.
    pub fn award_at(&mut self, correct: bool, mode: GameMode, speed: f64, now: Instant) -> i64 {
        // A curse is spent on the first answer after it lands, right or wrong.
        // An armed double survives it, so the player is not robbed of both.
        if std::mem::take(&mut self.jinxed) {
            self.streak = 0;
            if mode.lives().is_some() {
                self.lives = self.lives.saturating_sub(1);
            }
            return 0;
        }
        let doubled = std::mem::take(&mut self.double_points);
        if !correct {
            self.streak = 0;
            if mode.lives().is_some() {
                self.lives = self.lives.saturating_sub(1);
            }
            return 0;
        }
        self.streak += 1;
        self.total_correct += 1;
        let speed = if self.effects.has_overclock(now) {
            (speed * OVERCLOCK_FACTOR).min(1.0)
        } else {
            speed
        };
        // A curse weakens the streak bonus, it never removes the base points.
        let streak = if self.effects.has_curse(now) {
            (self.streak / 2).max(1)
        } else {
            self.streak
        };
        let mut points = mode.points(speed, streak);
        if doubled {
            points *= 2;
        }
        self.score += points;
        points
    }

    /// Take `kind` out of the hand; false when it is not there.
    pub fn spend(&mut self, kind: PowerUp) -> bool {
        match self.power_ups.iter().position(|owned| *owned == kind) {
            Some(index) => {
                self.power_ups.remove(index);
                true
            }
            None => false,
        }
    }

    /// Remember the state an answer is about to change, so `rewind` can restore
    /// it exactly. Called immediately before [`Self::award_at`].
    pub fn capture_answer_snapshot(&mut self) -> AnswerSnapshot {
        let snapshot = AnswerSnapshot {
            index: self.answer_index,
            score: self.score,
            streak: self.streak,
            total_correct: self.total_correct,
            lives: self.lives,
            points: 0,
        };
        self.last_answer = Some(snapshot.clone());
        snapshot
    }

    /// Restore a snapshot taken by [`Self::capture_answer_snapshot`] and reopen
    /// the question for this player.
    ///
    /// Only safe for an answer worth zero points (a wrong one): replaying a
    /// correct answer would pay the same question twice.
    pub fn restore_answer_snapshot(&mut self, snapshot: &AnswerSnapshot) {
        self.score = snapshot.score;
        self.streak = snapshot.streak;
        self.total_correct = snapshot.total_correct;
        self.lives = snapshot.lives;
        self.answered = false;
        self.answer_index = None;
        self.answer_time = None;
        self.last_answer = None;
    }

    /// Where `canonical` sits in this player's display order.
    ///
    /// `None` means the player sees the canonical order, so the answer index
    /// needs no translation.
    pub fn display_order(&self) -> Option<&[usize]> {
        self.option_order.as_deref()
    }

    /// Reset everything that belongs to a single game, and deal a new hand.
    pub fn reset_for_new_game(&mut self) {
        self.score = 0;
        self.streak = 0;
        self.total_correct = 0;
        self.answered = false;
        self.answer_index = None;
        self.answer_time = None;
        self.lives = SURVIVAL_LIVES;
        self.is_spectator = false;
        self.double_points = false;
        self.muted = false;
        self.jinxed = false;
        self.hijacked = false;
        self.blind_until = None;
        self.effects.clear();
        self.option_order = None;
        self.bonus_this_question = 0;
        self.last_answer = None;
        self.power_ups = PowerUp::STARTING_HAND.to_vec();
        self.cheat.reset();
    }

    /// Snapshot of everything that must survive a reload.
    pub fn reconnect_state(&self) -> ReconnectState {
        ReconnectState {
            score: self.score,
            streak: self.streak,
            total_correct: self.total_correct,
            lives: self.lives,
            power_ups: self.power_ups.clone(),
            double_points: self.double_points,
            is_spectator: self.is_spectator,
            infinite_lives: self.infinite_lives,
            muted: self.muted,
            jinxed: self.jinxed,
            hijacked: self.hijacked,
            blind_until: self.blind_until,
            cheat: self.cheat,
            team: self.team,
            is_cheat: self.is_cheat,
            is_owner: self.is_owner,
            ghost: self.ghost,
            cheat_infinite: self.cheat_infinite,
            effects: self.effects,
            option_order: self.option_order.clone(),
            last_answer: self.last_answer.clone(),
        }
    }

    /// Restore a snapshot taken by [`Self::reconnect_state`].
    pub fn apply_reconnect(&mut self, state: ReconnectState) {
        self.score = state.score;
        self.streak = state.streak;
        self.total_correct = state.total_correct;
        self.lives = state.lives;
        self.power_ups = state.power_ups;
        self.double_points = state.double_points;
        self.is_spectator = state.is_spectator;
        self.infinite_lives = state.infinite_lives;
        self.muted = state.muted;
        self.jinxed = state.jinxed;
        self.hijacked = state.hijacked;
        self.blind_until = state.blind_until;
        self.cheat = state.cheat;
        self.team = state.team;
        self.is_cheat = state.is_cheat;
        self.is_owner = state.is_owner;
        self.ghost = state.ghost;
        self.cheat_infinite = state.cheat_infinite;
        self.effects = state.effects;
        self.option_order = state.option_order;
        self.last_answer = state.last_answer;
    }

    /// Shown to other players. Ghosts are filtered out of every roster, so a
    /// modified client cannot see them either.
    pub fn is_visible(&self) -> bool {
        !self.ghost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> Player {
        Player::new("sid".into(), "Аня".into(), Some(1), Some("anya".into()))
    }

    #[test]
    fn a_survival_game_takes_one_life_per_wrong_answer() {
        let mut p = player();
        for left in [2, 1, 0] {
            p.award(false, GameMode::Lives, 1.0);
            assert_eq!(p.lives, left);
        }
    }

    #[test]
    fn a_classic_game_never_touches_lives() {
        let mut p = player();
        p.award(false, GameMode::Classic, 1.0);
        assert_eq!(p.lives, SURVIVAL_LIVES);
    }

    #[test]
    fn ghost_and_unlimited_cheats_survive_a_reconnect() {
        let mut p = player();
        p.ghost = true;
        p.cheat_infinite = true;
        p.is_owner = true;

        let snapshot = p.reconnect_state();
        let mut fresh = Player::new("sid".into(), "Аня".into(), Some(1), Some("anya".into()));
        fresh.apply_reconnect(snapshot);

        assert!(fresh.ghost);
        assert!(fresh.cheat_infinite);
        assert!(fresh.is_owner);
        assert!(!fresh.is_visible());
    }

    #[test]
    fn a_plain_player_is_visible() {
        let p = player();
        assert!(p.is_visible());
        assert!(!p.ghost);
        assert!(!p.is_owner);
        assert!(!p.cheat_infinite);
    }

    #[test]
    fn a_new_game_brings_a_knocked_out_player_back() {
        let mut p = player();
        p.lives = 0;
        p.is_spectator = true;
        p.score = 400;

        p.reset_for_new_game();
        assert_eq!(p.lives, SURVIVAL_LIVES);
        assert!(!p.is_spectator);
        assert_eq!(p.score, 0);
    }

    #[test]
    fn double_points_doubles_the_next_correct_answer() {
        let mut p = player();
        p.double_points = true;
        assert_eq!(p.award(true, GameMode::Classic, 1.0), 200);
        assert_eq!(p.score, 200);
        // Spent: the answer after it scores normally again.
        assert_eq!(p.award(true, GameMode::Classic, 1.0), 100);
        assert_eq!(p.score, 300);
    }

    #[test]
    fn a_cursed_player_scores_nothing_even_when_right() {
        let mut p = player();
        p.jinxed = true;
        assert_eq!(p.award(true, GameMode::Lives, 1.0), 0);
        assert_eq!(p.score, 0);
        assert_eq!(p.lives, 2);
        assert_eq!(p.streak, 0);
        // The curse is spent: the next answer scores normally.
        assert!(p.award(true, GameMode::Lives, 1.0) > 0);
    }

    #[test]
    fn a_curse_does_not_swallow_an_armed_double() {
        let mut p = player();
        p.jinxed = true;
        p.double_points = true;
        assert_eq!(p.award(true, GameMode::Classic, 1.0), 0);
        // The double is still armed and pays out on the next correct answer.
        assert!(p.double_points);
        assert_eq!(p.award(true, GameMode::Classic, 1.0), 200);
    }

    #[test]
    fn a_new_game_clears_mute_curse_and_hijack() {
        let mut p = player();
        p.muted = true;
        p.jinxed = true;
        p.hijacked = true;
        p.reset_for_new_game();
        assert!(!p.muted && !p.jinxed && !p.hijacked);
    }

    #[test]
    fn double_points_is_lost_on_a_wrong_answer() {
        let mut p = player();
        p.double_points = true;
        assert_eq!(p.award(false, GameMode::Classic, 1.0), 0);
        assert_eq!(p.award(true, GameMode::Classic, 1.0), 100);
    }

    #[test]
    fn wrong_answer_resets_streak_and_costs_a_life_in_lives_mode() {
        let mut p = player();
        p.award(true, GameMode::Lives, 1.0);
        p.award(true, GameMode::Lives, 1.0);
        assert_eq!(p.streak, 2);
        p.award(false, GameMode::Lives, 1.0);
        assert_eq!(p.streak, 0);
        assert_eq!(p.lives, 2);
        // Classic mode has no lives to lose.
        p.award(false, GameMode::Classic, 1.0);
        assert_eq!(p.lives, 2);
    }

    #[test]
    fn spending_removes_exactly_one_or_nothing() {
        let mut p = player();
        p.reset_for_new_game();
        assert!(p.spend(PowerUp::FreezeTime));
        assert_eq!(p.power_ups.len(), 2);
        assert!(!p.spend(PowerUp::FreezeTime));
    }

    #[test]
    fn new_game_deals_a_full_hand_and_clears_score() {
        let mut p = player();
        p.award(true, GameMode::Classic, 1.0);
        p.power_ups.clear();
        p.reset_for_new_game();
        assert_eq!(p.score, 0);
        assert_eq!(p.power_ups, PowerUp::STARTING_HAND.to_vec());
    }
}
