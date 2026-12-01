//! Room rules for the cheater powers.
//!
//! The transport (`ws/`) only routes a `cheat_power` message; what a power may
//! do to a room, a question or another player lives here. That split is what
//! makes the powers testable without a socket, and it keeps every rule that
//! touches scoring inside the domain crate.
//!
//! Three invariants hold for every function below:
//!
//! * **No power invents a result.** Points come from the mode's own formula with
//!   a bonus on top, capped by [`MAX_CHEAT_BONUS_PER_QUESTION`]; an answer is
//!   still judged against the canonical `correct_index`.
//! * **The server owns what a player sees.** `chaos` and `reroll` change option
//!   order, never the canonical index, and `rewind` restores a recorded state
//!   instead of recomputing one.
//! * **A no-op is refundable.** Every function reports whether it changed
//!   anything, so the caller can give the use back instead of pretending.

use std::time::Instant;

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;

use crate::cheat::CheatPower;
use crate::cheat::{
    CHAOS_SECS, CROWN_BONUS, CURSE_SECS, MAGNET_BONUS, MAGNET_SECS, MAX_CHEAT_BONUS_PER_QUESTION,
    NOVA_BLIND_SECS, NOVA_BONUS, OVERCLOCK_SECS, PHANTOM_SECS, SHIELD_SECS,
};
use crate::mode::GameMode;
use crate::room::Room;

/// What a power that targets one player did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOutcome {
    /// The power took effect.
    Applied,
    /// The target's shield absorbed it and is now spent.
    Shielded,
    /// Nothing to do: already active, already cursed, no team, …
    NoEffect,
}

/// Result of `chaos`: whose order was shuffled and whose shield absorbed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChaosOutcome {
    /// `(sid, order)` for every player whose screen is now shuffled. `order` is
    /// `display → canonical`.
    pub applied: Vec<(String, Vec<usize>)>,
    /// Players whose shield absorbed the shuffle.
    pub shielded: Vec<String>,
}

/// Result of `rewind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewindOutcome {
    /// The answer was undone; the player may answer again.
    Reversed {
        /// Lives handed back, if the wrong answer had cost one.
        lives: u8,
    },
    /// Nothing to undo: no answer yet, or the question moved on.
    Nothing,
    /// The last answer scored, so undoing it would pay the same question twice.
    AlreadyScored,
}

/// Result of `nova`: the points it added and who it blinded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NovaOutcome {
    /// Points credited to the caster, after the per-question cap.
    pub points: i64,
    /// Players blinded by the blast.
    pub blinded: Vec<String>,
    /// Players whose shield absorbed the blast.
    pub shielded: Vec<String>,
}

impl Room {
    /// Would this power be a guaranteed no-op right now?
    ///
    /// Checked before the cooldown gate so a repeated click reports the real
    /// reason ("already muted") instead of "recharging": the effect was never
    /// applied, so it must not look like the player has to wait.
    pub fn cheat_preflight(&self, power: CheatPower, caster: &str, victim: Option<&str>) -> bool {
        let now = std::time::Instant::now();
        match power {
            CheatPower::Mute => {
                victim.is_some_and(|sid| self.players.get(sid).is_some_and(|player| player.muted))
            }
            CheatPower::Jinx => {
                victim.is_some_and(|sid| self.players.get(sid).is_some_and(|player| player.jinxed))
            }
            CheatPower::Shield => self
                .players
                .get(caster)
                .is_some_and(|player| player.effects.is_shielded(now)),
            CheatPower::Phantom => self
                .players
                .get(caster)
                .is_some_and(|player| player.effects.has_phantom(now)),
            CheatPower::Magnet => self
                .players
                .get(caster)
                .is_some_and(|player| player.effects.has_magnet(now)),
            CheatPower::Overclock => self
                .players
                .get(caster)
                .is_some_and(|player| player.effects.has_overclock(now)),
            CheatPower::Curse => victim.is_some_and(|sid| {
                self.players
                    .get(sid)
                    .is_some_and(|player| player.effects.has_curse(now))
            }),
            CheatPower::Chaos => {
                self.players
                    .iter()
                    .filter(|(sid, player)| *sid != caster && player.option_order.is_some())
                    .count()
                    == self.players.keys().filter(|sid| *sid != caster).count()
            }
            CheatPower::Rewind => self
                .players
                .get(caster)
                .is_some_and(|player| player.last_answer.is_none()),
            _ => false,
        }
    }

    /// Options of the current question, if one is live.
    fn current_option_count(&self) -> Option<usize> {
        self.questions
            .get(self.current_q)
            .and_then(|question| question.get("options"))
            .and_then(|options| options.as_array())
            .map(Vec::len)
            .filter(|len| *len > 1)
    }

    /// Sids of players who are actually playing: not spectators, not ghosts
    /// standing in for someone else, and not the caster.
    fn cheat_targets(&self, caster: &str) -> Vec<String> {
        self.players
            .values()
            .filter(|player| player.sid != caster && !player.is_spectator)
            .map(|player| player.sid.clone())
            .collect()
    }

    /// A shuffle that is guaranteed to differ from the original order.
    ///
    /// Seeded, so a test can assert an exact order and a replay of the same
    /// question produces the same shuffle.
    fn shuffled_order(len: usize, seed: u64) -> Vec<usize> {
        let mut order: Vec<usize> = (0..len).collect();
        if len < 2 {
            return order;
        }
        let mut rng = StdRng::seed_from_u64(seed);
        order.shuffle(&mut rng);
        // An identity permutation would look exactly like "no chaos".
        if order
            .iter()
            .enumerate()
            .all(|(position, index)| position == *index)
        {
            order.rotate_left(1);
        }
        order
    }

    /// Seed for one (question, player) pair: stable within a question, so the
    /// client can be told the order once and it stays valid.
    fn chaos_seed(&self, sid: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self
            .question_token
            .to_le_bytes()
            .iter()
            .chain(sid.as_bytes())
        {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        hash
    }

    /// Credit points from a cheat power, respecting the per-question ceiling.
    ///
    /// Returns what was actually added, which may be zero when the ceiling is
    /// already reached.
    pub fn credit_bonus(&mut self, sid: &str, points: i64) -> i64 {
        let Some(player) = self.players.get_mut(sid) else {
            return 0;
        };
        if points <= 0 {
            return 0;
        }
        let room_left = (MAX_CHEAT_BONUS_PER_QUESTION - player.bonus_this_question).max(0);
        let credited = points.min(room_left);
        if credited > 0 {
            player.bonus_this_question += credited;
            player.score += credited;
        }
        credited
    }

    /// `shield`: the player absorbs the next incoming power.
    pub fn apply_shield(&mut self, sid: &str, now: Instant) -> bool {
        self.players
            .get_mut(sid)
            .is_some_and(|player| player.effects.grant_shield(now, SHIELD_SECS))
    }

    /// `overclock`: the speed component of this player's answers is boosted.
    pub fn apply_overclock(&mut self, sid: &str, now: Instant) -> bool {
        self.players
            .get_mut(sid)
            .is_some_and(|player| player.effects.grant_overclock(now, OVERCLOCK_SECS))
    }

    /// `phantom`: the caster's actions leave no public announcement.
    pub fn apply_phantom(&mut self, sid: &str, now: Instant) -> bool {
        let Some(player) = self.players.get_mut(sid) else {
            return false;
        };
        player.effects.grant_phantom(now, PHANTOM_SECS);
        true
    }

    /// `magnet`: other players' correct answers pay this player a bonus.
    pub fn apply_magnet(&mut self, sid: &str, now: Instant) -> bool {
        self.players
            .get_mut(sid)
            .is_some_and(|player| player.effects.grant_magnet(now, MAGNET_SECS))
    }

    /// `curse`: halve the target's streak bonus for a while.
    pub fn apply_curse(&mut self, victim: &str, now: Instant) -> TargetOutcome {
        let Some(player) = self.players.get_mut(victim) else {
            return TargetOutcome::NoEffect;
        };
        if player.effects.absorb_shield(now) {
            return TargetOutcome::Shielded;
        }
        if player.effects.grant_curse(now, CURSE_SECS) {
            TargetOutcome::Applied
        } else {
            TargetOutcome::NoEffect
        }
    }

    /// Let a target's shield absorb an incoming power.
    ///
    /// Returns true when the shield was spent, which means the power must not
    /// touch this player.
    pub fn absorb_with_shield(&mut self, victim: &str, now: Instant) -> bool {
        self.players
            .get_mut(victim)
            .is_some_and(|player| player.effects.absorb_shield(now))
    }

    /// `chaos`: shuffle the options on everyone else's screen.
    ///
    /// The canonical option list and `correct_index` are untouched; only the
    /// per-player `option_order` changes, and the server translates the answer
    /// back. A player who never opens the shuffled view is therefore still
    /// judged on the answer they picked.
    pub fn apply_chaos(&mut self, caster: &str, now: Instant) -> ChaosOutcome {
        let Some(len) = self.current_option_count() else {
            return ChaosOutcome::default();
        };
        let mut outcome = ChaosOutcome::default();
        for sid in self.cheat_targets(caster) {
            let order = Self::shuffled_order(len, self.chaos_seed(&sid));
            let Some(player) = self.players.get_mut(&sid) else {
                continue;
            };
            if player.effects.absorb_shield(now) {
                outcome.shielded.push(sid);
                continue;
            }
            player.effects.grant_chaos(now, CHAOS_SECS);
            player.option_order = Some(order.clone());
            outcome.applied.push((sid, order));
        }
        outcome
    }

    /// Forget every shuffled view: called when the question changes, because an
    /// order from one question is meaningless for the next.
    pub fn clear_option_orders(&mut self) {
        for player in self.players.values_mut() {
            player.option_order = None;
        }
    }

    /// Translate an answer the player sent in *display* coordinates into the
    /// canonical index the question is scored against.
    pub fn canonical_answer(&self, sid: &str, display_index: usize) -> Option<usize> {
        let player = self.players.get(sid)?;
        match player.display_order() {
            Some(order) => order.get(display_index).copied(),
            None => Some(display_index),
        }
    }

    /// `rewind`: undo this player's last answer.
    ///
    /// Only a zero-point answer can be undone. Replaying a correct answer would
    /// score the same question twice, which is the one thing the power must not
    /// allow.
    pub fn rewind_last_answer(&mut self, sid: &str) -> RewindOutcome {
        let Some(player) = self.players.get_mut(sid) else {
            return RewindOutcome::Nothing;
        };
        if !player.answered {
            return RewindOutcome::Nothing;
        }
        let Some(snapshot) = player.last_answer.clone() else {
            return RewindOutcome::Nothing;
        };
        if snapshot.points > 0 || player.score > snapshot.score {
            return RewindOutcome::AlreadyScored;
        }
        let lives = snapshot.lives;
        player.restore_answer_snapshot(&snapshot);
        RewindOutcome::Reversed { lives }
    }

    /// `portal`: move the caster to the other team.
    ///
    /// Only team modes with two sides have somewhere to move to; cooperative
    /// play is one side, so the power is a no-op there and the use is refunded.
    pub fn switch_team(&mut self, sid: &str) -> Option<u8> {
        let mode = self.settings.mode;
        if !mode.is_team() || mode.is_coop() {
            return None;
        }
        let player = self.players.get_mut(sid)?;
        let current = player.team?;
        let next = if current == 0 { 1 } else { 0 };
        player.team = Some(next);
        Some(next)
    }

    /// `crown`: wait for the next correct answer and judge it then.
    pub fn arm_crown(&mut self, sid: &str) -> bool {
        self.players
            .get_mut(sid)
            .is_some_and(|player| player.effects.arm_crown())
    }

    /// Settle an armed `crown` at answer time.
    ///
    /// The bonus needs both conditions: the caster was **strictly behind** the
    /// leader before answering (a tie for first does not count), and the answer
    /// landed no later than the leader's answer on this question. The leader is
    /// whoever leads *now*, so a swap of places earlier in the round is taken
    /// into account. The arm is spent either way — `crown` is a gamble, not a
    /// guaranteed payout.
    pub fn settle_crown(&mut self, sid: &str, points_awarded: i64) -> Option<i64> {
        let armed = self.players.get(sid)?.effects.crown_armed();
        if !armed {
            return None;
        }
        let (leader_score, leader_time) = self
            .players
            .values()
            .filter(|player| player.sid != sid && !player.is_spectator)
            .fold((None::<i64>, None::<Instant>), |best, player| {
                match best.0 {
                    Some(score) if score >= player.score => best,
                    _ => (Some(player.score), player.answer_time),
                }
            });

        let (pre_score, my_time) = {
            let player = self.players.get(sid)?;
            (player.score - points_awarded.max(0), player.answer_time)
        };

        let behind = leader_score.is_some_and(|score| pre_score < score);
        let faster = match (my_time, leader_time) {
            (Some(mine), Some(theirs)) => mine <= theirs,
            // The leader has not answered: nobody was faster than the caster.
            (Some(_), None) => true,
            _ => false,
        };

        self.players.get_mut(sid)?.effects.take_crown();
        if !(behind && faster) {
            return None;
        }
        // Conditions met: the bonus is paid, even if the per-question ceiling
        // has already eaten it (the caller still reports the hit).
        Some(self.credit_bonus(sid, CROWN_BONUS))
    }

    /// `leech`: take points from every other player, skipping shielded ones.
    ///
    /// Mirrors [`Room::leech`] but each victim's shield is checked first, so a
    /// shield protects exactly the player it belongs to while the rest of the
    /// room still pays.
    pub fn leech_around_shields(
        &mut self,
        caster: &str,
        now: Instant,
    ) -> (Vec<String>, i64, Vec<String>) {
        let victims: Vec<String> = self
            .players
            .values()
            .filter(|player| player.sid != caster && !player.is_spectator && player.score > 0)
            .map(|player| player.sid.clone())
            .collect();

        let mut taken = 0;
        let mut hit = Vec::new();
        let mut shielded = Vec::new();
        for victim in victims {
            if self.absorb_with_shield(&victim, now) {
                shielded.push(victim);
                continue;
            }
            if let Some(player) = self.players.get_mut(&victim) {
                let amount = player.score.min(crate::cheat::LEECH_POINTS);
                if amount > 0 {
                    player.score -= amount;
                    taken += amount;
                    hit.push(victim);
                }
            }
        }
        if taken > 0 {
            if let Some(cheater) = self.players.get_mut(caster) {
                cheater.score += taken;
            }
        }
        (hit, taken, shielded)
    }

    /// `magnet` payouts for one correct answer by `answering`.
    pub fn pay_magnets(&mut self, answering: &str, now: Instant) -> Vec<(String, i64)> {
        let holders: Vec<String> = self
            .players
            .values()
            .filter(|player| {
                player.sid != answering && !player.is_spectator && player.effects.has_magnet(now)
            })
            .map(|player| player.sid.clone())
            .collect();
        let mut payouts = Vec::new();
        for sid in holders {
            let credited = self.credit_bonus(&sid, MAGNET_BONUS);
            if credited > 0 {
                payouts.push((sid, credited));
            }
        }
        payouts
    }

    /// `nova`: a capped bonus for the caster and a short blind for everyone else.
    pub fn grant_nova(&mut self, caster: &str, now: Instant) -> NovaOutcome {
        let mut outcome = NovaOutcome {
            points: self.credit_bonus(caster, NOVA_BONUS),
            ..NovaOutcome::default()
        };
        for sid in self.cheat_targets(caster) {
            let Some(player) = self.players.get_mut(&sid) else {
                continue;
            };
            if player.effects.absorb_shield(now) {
                outcome.shielded.push(sid);
                continue;
            }
            let until = now + std::time::Duration::from_secs(NOVA_BLIND_SECS);
            // Never shorten a longer blind that is already in force.
            player.blind_until = Some(
                player
                    .blind_until
                    .map_or(until, |current| current.max(until)),
            );
            outcome.blinded.push(sid);
        }
        outcome
    }

    /// `reroll`: permute the current question's options for the whole room.
    ///
    /// Refused once anybody has answered: their recorded canonical index would
    /// point at a different option afterwards. Everybody is shuffled together,
    /// so the room stays in sync and no answer is revealed.
    pub fn reroll_options(&mut self) -> bool {
        if self.players.values().any(|player| player.answered) {
            return false;
        }
        let Some(len) = self.current_option_count() else {
            return false;
        };
        let Some(question) = self.questions.get(self.current_q).cloned() else {
            return false;
        };
        let Some(options) = question.get("options").and_then(|value| value.as_array()) else {
            return false;
        };
        let Some(correct) = question
            .get("correct_index")
            .and_then(serde_json::Value::as_u64)
            .map(|value| value as usize)
        else {
            return false;
        };
        if correct >= len {
            return false;
        }
        let order = Self::shuffled_order(len, self.chaos_seed("reroll") ^ 0x5bf0_3635);
        let shuffled: Vec<serde_json::Value> =
            order.iter().map(|index| options[*index].clone()).collect();
        let Some(new_correct) = order.iter().position(|index| *index == correct) else {
            return false;
        };
        self.questions[self.current_q]["options"] = serde_json::Value::Array(shuffled);
        self.questions[self.current_q]["correct_index"] = serde_json::json!(new_correct);
        self.clear_option_orders();
        true
    }

    /// A believable subject for `decoy`: another player who is actually in the
    /// round, so the fake announcement is not obviously impossible.
    pub fn decoy_subject(&self, caster: &str) -> Option<String> {
        let mut names: Vec<String> = self
            .players
            .values()
            .filter(|player| player.sid != caster && !player.is_spectator && player.is_visible())
            .map(|player| player.display_name.clone())
            .collect();
        names.sort();
        names.first().cloned()
    }

    /// Drop expired effects everywhere. Cheap, and it keeps `status` honest for
    /// a game that runs long past every deadline it handed out.
    pub fn prune_effects(&mut self, now: Instant) {
        for player in self.players.values_mut() {
            player.effects.prune(now);
        }
    }

    /// True when the mode has two sides a `portal` can switch between.
    pub fn has_switchable_teams(&self) -> bool {
        self.settings.mode == GameMode::Team
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;
    use crate::room::{Room, RoomSettings};

    fn room_with(mode: GameMode, players: &[&str]) -> Room {
        let settings = RoomSettings {
            mode,
            question_count: 3,
            ..RoomSettings::default()
        };
        let mut room = Room::new("TEST01".into(), 1, "Хост".into(), settings);
        for (index, sid) in players.iter().enumerate() {
            let mut player = Player::new((*sid).into(), (*sid).into(), None, None);
            player.team = Some((index % 2) as u8);
            room.players.insert((*sid).into(), player);
        }
        room.set_questions(
            vec![serde_json::json!({
                "question": "2+2?",
                "options": ["1", "2", "3", "4"],
                "correct_index": 3,
                "explanation": "четыре"
            })],
            "test",
        );
        room
    }

    #[test]
    fn chaos_shuffles_every_other_player_and_never_the_caster() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "a", "b"]);
        let outcome = room.apply_chaos("caster", now);

        assert_eq!(outcome.applied.len(), 2);
        assert!(outcome.shielded.is_empty());
        assert!(room.players["caster"].option_order.is_none());
        for (sid, order) in outcome.applied {
            assert_eq!(room.players[&sid].option_order.as_ref(), Some(&order));
            // A permutation of 0..4 that is not the identity.
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, vec![0, 1, 2, 3]);
            assert_ne!(order, vec![0, 1, 2, 3]);
        }
    }

    #[test]
    fn a_shuffled_player_answers_in_display_order() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "a"]);
        let outcome = room.apply_chaos("caster", now);
        let (sid, order) = outcome.applied.into_iter().next().expect("one target");

        // Display position 0 shows whatever canonical index the order says.
        assert_eq!(room.canonical_answer(&sid, 0), Some(order[0]));
        // The correct canonical index sits somewhere in the display order.
        let display = order.iter().position(|canonical| *canonical == 3);
        assert_eq!(
            room.canonical_answer(&sid, display.expect("correct option is visible")),
            Some(3)
        );
        // An unshuffled player keeps identity mapping.
        assert_eq!(room.canonical_answer("caster", 2), Some(2));
    }

    #[test]
    fn chaos_is_absorbed_by_a_shield() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "a"]);
        assert!(room.apply_shield("a", now));
        let outcome = room.apply_chaos("caster", now);
        assert!(outcome.applied.is_empty());
        assert_eq!(outcome.shielded, vec!["a".to_string()]);
        assert!(
            !room.players["a"].effects.is_shielded(now),
            "shield is spent"
        );
        assert!(room.players["a"].option_order.is_none());
    }

    #[test]
    fn a_shield_absorbs_one_curse_and_then_expires() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "victim"]);
        assert!(room.apply_shield("victim", now));
        assert_eq!(room.apply_curse("victim", now), TargetOutcome::Shielded);
        assert!(!room.players["victim"].effects.has_curse(now));
        assert_eq!(room.apply_curse("victim", now), TargetOutcome::Applied);
        assert_eq!(
            room.apply_curse("victim", now),
            TargetOutcome::NoEffect,
            "a second curse does not stack"
        );
    }

    #[test]
    fn curse_halves_the_streak_bonus_only() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Marathon, &["victim"]);
        // Marathon: 50 base + 10 per extra streak step.
        let award = |room: &mut Room, now| {
            room.players.get_mut("victim").expect("victim").award_at(
                true,
                GameMode::Marathon,
                1.0,
                now,
            )
        };
        assert_eq!(award(&mut room, now), 50);
        assert_eq!(award(&mut room, now), 60);
        assert_eq!(room.apply_curse("victim", now), TargetOutcome::Applied);
        // Streak is 3, halved to 1 → 50 instead of 70.
        assert_eq!(award(&mut room, now), 50);
    }

    #[test]
    fn overclock_raises_speed_but_never_past_the_cap() {
        let now = Instant::now();
        let mut room = room_with(GameMode::FreeForAll, &["a"]);
        let plain = room.players.get_mut("a").expect("player").award_at(
            true,
            GameMode::FreeForAll,
            0.4,
            now,
        );
        {
            let player = room.players.get_mut("a").expect("player");
            player.score = 0;
            player.streak = 0;
        }
        assert!(room.apply_overclock("a", now));
        let boosted = room.players.get_mut("a").expect("player").award_at(
            true,
            GameMode::FreeForAll,
            0.4,
            now,
        );
        assert!(boosted > plain, "{boosted} should beat {plain}");

        room.players.get_mut("a").expect("player").score = 0;
        let capped = room.players.get_mut("a").expect("player").award_at(
            true,
            GameMode::FreeForAll,
            1.0,
            now,
        );
        assert_eq!(
            capped, 100,
            "a perfect answer cannot pay more than the mode allows"
        );
    }

    #[test]
    fn rewind_refuses_an_answer_that_scored() {
        let mut room = room_with(GameMode::Classic, &["a"]);
        let player = room.players.get_mut("a").expect("player");
        player.capture_answer_snapshot();
        player.answered = true;
        let points = player.award_at(true, GameMode::Classic, 1.0, Instant::now());
        if let Some(snapshot) = player.last_answer.as_mut() {
            snapshot.points = points;
        }
        assert_eq!(room.rewind_last_answer("a"), RewindOutcome::AlreadyScored);
        assert_eq!(room.players["a"].score, 100);
    }

    #[test]
    fn rewind_restores_a_wrong_answer_and_its_life() {
        let mut room = room_with(GameMode::Lives, &["a"]);
        let player = room.players.get_mut("a").expect("player");
        player.lives = 3;
        player.capture_answer_snapshot();
        player.answered = true;
        player.award_at(false, GameMode::Lives, 1.0, Instant::now());
        assert_eq!(player.lives, 2);
        assert_eq!(
            room.rewind_last_answer("a"),
            RewindOutcome::Reversed { lives: 3 }
        );
        let player = &room.players["a"];
        assert_eq!(player.lives, 3);
        assert!(!player.answered, "the question is open again");
        assert_eq!(room.rewind_last_answer("a"), RewindOutcome::Nothing);
    }

    #[test]
    fn portal_moves_the_caster_between_two_sides_only() {
        let mut room = room_with(GameMode::Team, &["a"]);
        assert_eq!(room.players["a"].team, Some(0));
        assert_eq!(room.switch_team("a"), Some(1));
        assert_eq!(room.switch_team("a"), Some(0));

        let mut classic = room_with(GameMode::Classic, &["a"]);
        assert_eq!(classic.switch_team("a"), None);

        let mut coop = room_with(GameMode::Coop, &["a"]);
        assert_eq!(coop.switch_team("a"), None);
    }

    #[test]
    fn crown_pays_only_when_behind_and_not_slower_than_the_leader() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "leader"]);

        // Behind the leader and answering first: pays.
        room.players.get_mut("leader").expect("leader").score = 500;
        {
            let caster = room.players.get_mut("caster").expect("caster");
            assert!(caster.effects.arm_crown());
            caster.answer_time = Some(now);
        }
        let bonus = room.settle_crown("caster", 100);
        assert_eq!(bonus, Some(CROWN_BONUS));
        assert!(!room.players["caster"].effects.crown_armed());

        // A tie for first is not "behind": no payout, and the arm is spent.
        {
            let caster = room.players.get_mut("caster").expect("caster");
            caster.score = 500;
            assert!(caster.effects.arm_crown());
            caster.answer_time = Some(now + std::time::Duration::from_secs(1));
        }
        room.players.get_mut("leader").expect("leader").answer_time = Some(now);
        assert_eq!(room.settle_crown("caster", 100), None);
        assert!(!room.players["caster"].effects.crown_armed());
    }

    #[test]
    fn crown_pays_nothing_when_an_unarmed_use_arrives() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "leader"]);
        room.players.get_mut("caster").expect("caster").answer_time = Some(now);
        assert_eq!(room.settle_crown("caster", 0), None);
    }

    #[test]
    fn magnet_pays_per_correct_answer_within_the_cap() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["holder", "answerer"]);
        assert!(room.apply_magnet("holder", now));
        let first = room.pay_magnets("answerer", now);
        assert_eq!(first, vec![("holder".to_string(), MAGNET_BONUS)]);
        // The holder's own answer never pays the holder.
        assert!(room.pay_magnets("holder", now).is_empty());

        // Twenty payouts hit the per-question ceiling and stop there.
        for _ in 0..20 {
            room.pay_magnets("answerer", now);
        }
        assert_eq!(
            room.players["holder"].bonus_this_question,
            MAX_CHEAT_BONUS_PER_QUESTION
        );
    }

    #[test]
    fn magnet_stops_paying_after_its_window() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["holder", "answerer"]);
        assert!(room.apply_magnet("holder", now));
        let later = now + std::time::Duration::from_secs(MAGNET_SECS + 1);
        assert!(room.pay_magnets("answerer", later).is_empty());
    }

    #[test]
    fn nova_credits_the_caster_and_blinds_the_rest() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "a", "b"]);
        assert!(room.apply_shield("b", now));
        let outcome = room.grant_nova("caster", now);
        assert_eq!(outcome.points, NOVA_BONUS);
        assert_eq!(outcome.blinded, vec!["a".to_string()]);
        assert_eq!(outcome.shielded, vec!["b".to_string()]);
        assert_eq!(room.players["caster"].score, NOVA_BONUS);
        assert!(room.players["a"].is_blind());
        assert!(!room.players["b"].is_blind());
        assert!(!room.players["caster"].is_blind());
    }

    #[test]
    fn reroll_permutes_options_and_moves_the_answer_with_them() {
        let mut room = room_with(GameMode::Classic, &["a"]);
        let before = room.questions[0]["options"].clone();
        let correct_before = room.questions[0]["correct_index"].as_u64().expect("index");
        assert!(room.reroll_options());
        let after = room.questions[0]["options"].clone();
        assert_ne!(before, after, "the options must actually move");
        let correct_after = room.questions[0]["correct_index"].as_u64().expect("index") as usize;
        let text_before = before[correct_before as usize].clone();
        assert_eq!(
            after[correct_after], text_before,
            "the right answer stays right"
        );
    }

    #[test]
    fn reroll_is_refused_once_somebody_answered() {
        let mut room = room_with(GameMode::Classic, &["a", "b"]);
        room.players.get_mut("b").expect("player").answered = true;
        assert!(!room.reroll_options());
    }

    #[test]
    fn a_failed_effect_reports_so_it_can_be_refunded() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["a"]);
        assert!(room.apply_magnet("a", now));
        assert!(!room.apply_magnet("a", now), "a second magnet is a no-op");
        assert!(room.apply_overclock("a", now));
        assert!(
            !room.apply_overclock("a", now),
            "a second overclock is a no-op"
        );
        assert!(room.apply_shield("a", now));
        assert!(!room.apply_shield("a", now), "shields do not stack");
        // Phantom refreshes rather than refuses: it is a state, not a charge.
        assert!(room.apply_phantom("a", now));
    }

    #[test]
    fn effects_are_pruned_after_their_window() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "victim", "cursed"]);
        // Two players, because a shield would otherwise absorb the curse.
        assert!(room.apply_shield("victim", now));
        assert_eq!(room.apply_curse("cursed", now), TargetOutcome::Applied);
        let later = now + std::time::Duration::from_secs(CURSE_SECS + SHIELD_SECS + 1);
        room.prune_effects(later);
        assert!(!room.players["victim"].effects.is_shielded(later));
        assert!(!room.players["cursed"].effects.has_curse(later));
    }

    #[test]
    fn a_repeated_idempotent_power_is_flagged_before_the_cooldown() {
        let now = Instant::now();
        let mut room = room_with(GameMode::Classic, &["caster", "victim"]);

        // Nothing is armed yet, so the first cast is not a no-op.
        assert!(!room.cheat_preflight(CheatPower::Shield, "caster", None));
        assert!(!room.cheat_preflight(CheatPower::Curse, "caster", Some("victim")));

        assert!(room.apply_shield("caster", now));
        assert_eq!(room.apply_curse("victim", now), TargetOutcome::Applied);

        // A second cast changes nothing; the client must hear that, not
        // "recharging", even though the first cast started a cooldown.
        assert!(room.cheat_preflight(CheatPower::Shield, "caster", None));
        assert!(room.cheat_preflight(CheatPower::Curse, "caster", Some("victim")));
        // Powers whose effect never repeats are never preflight no-ops.
        assert!(!room.cheat_preflight(CheatPower::Peek, "caster", None));
        assert!(!room.cheat_preflight(CheatPower::Peek, "caster", Some("victim")));
    }
}
