//! Player model and in-room state.

use std::time::Instant;

use crate::cheat::CheatPowers;
use crate::mode::SURVIVAL_LIVES;
use crate::power_up::PowerUp;

/// A player within a room.
#[derive(Debug, Clone)]
pub struct Player {
    /// Session identifier
    pub sid: String,
    /// Optional authenticated user ID
    pub user_id: Option<i64>,
    /// Username
    pub username: String,
    /// Display name
    pub display_name: String,
    /// Current score
    pub score: i64,
    /// Current win streak
    pub streak: u32,
    /// Total correct answers in this game
    pub total_correct: u32,
    /// Whether this player has answered the current question
    pub answered: bool,
    /// The answer index chosen (if any)
    pub answer_index: Option<usize>,
    /// When they answered
    pub answer_time: Option<Instant>,
    /// Lives remaining (survival mode)
    pub lives: u8,
    /// Infinite lives power-up active
    pub infinite_lives: bool,
    /// Is this player spectating only
    pub is_spectator: bool,
    /// Account has the `cheater` role
    pub is_cheat: bool,
    /// Cheater powers remaining
    pub cheat: CheatPowers,
    /// Team assignment
    pub team: Option<u8>,
    /// When the player joined the room
    pub joined_at: Instant,
    /// When the player disconnected (None if connected)
    pub disconnected_at: Option<Instant>,
    /// Power-ups in hand
    pub power_ups: Vec<PowerUp>,
    /// Double points power-up active
    pub double_points: bool,
    /// Chat silenced by cheater
    pub muted: bool,
    /// Cursed by cheater: next correct answer scores nothing
    pub jinxed: bool,
    /// Account taken over by cheater
    pub hijacked: bool,
    /// Blind duration from cheater power
    pub blind_until: Option<Instant>,
}

impl Player {
    /// Create a new player
    pub fn new(sid: String, username: String, display_name: String) -> Self {
        Self {
            sid,
            user_id: None,
            username,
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
            cheat: CheatPowers::default(),
            team: None,
            joined_at: Instant::now(),
            disconnected_at: None,
            power_ups: Vec::new(),
            double_points: false,
            muted: false,
            jinxed: false,
            hijacked: false,
            blind_until: None,
        }
    }

    /// Check if this player is disconnected
    pub fn is_disconnected(&self) -> bool {
        self.disconnected_at.is_some()
    }

    /// Check how long this player has been disconnected
    pub fn disconnect_duration(&self) -> Option<std::time::Duration> {
        self.disconnected_at.map(|t| t.elapsed())
    }

    /// Check if player has a specific power-up
    pub fn has_power_up(&self, kind: PowerUp) -> bool {
        self.power_ups.iter().any(|p| *p == kind)
    }

    /// Remove a power-up from hand
    pub fn remove_power_up(&mut self, kind: PowerUp) -> bool {
        let len_before = self.power_ups.len();
        self.power_ups.retain(|p| *p != kind);
        self.power_ups.len() < len_before
    }

    /// Reset player state for a new game
    pub fn reset_for_new_game(&mut self) {
        self.score = 0;
        self.streak = 0;
        self.total_correct = 0;
        self.answered = false;
        self.answer_index = None;
        self.answer_time = None;
        self.lives = SURVIVAL_LIVES;
        self.infinite_lives = false;
        self.disconnected_at = None;
        self.power_ups.clear();
        self.double_points = false;
        self.muted = false;
        self.jinxed = false;
        self.hijacked = false;
        self.blind_until = None;
        self.cheat = CheatPowers::default();
    }

    /// Serialize the reconnect state so a reload can restore the player.
    pub fn reconnect_state(&self) -> ReconnectState {
        ReconnectState {
            score: self.score,
            streak: self.streak,
            total_correct: self.total_correct,
            lives: self.lives,
            power_ups: self.power_ups.clone(),
            is_cheat: self.is_cheat,
            cheat: self.cheat.clone(),
            team: self.team,
        }
    }
}

/// State that must survive a page reload. A reload opens a new socket, and
/// handing out a fresh cheat budget (or lifting a curse) on reconnect would be
/// a free exploit, so the room copies this across instead of starting over.
#[derive(Debug, Clone, Default)]
pub struct ReconnectState {
    /// Score to restore
    pub score: i64,
    /// Streak to restore
    pub streak: u32,
    /// Total correct to restore
    pub total_correct: u32,
    /// Lives to restore
    pub lives: u8,
    /// Power-ups to restore
    pub power_ups: Vec<PowerUp>,
    /// Cheater flag to restore
    pub is_cheat: bool,
    /// Cheat powers to restore
    pub cheat: CheatPowers,
    /// Team to restore
    pub team: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_player_creation() {
        let player = Player::new("sid123".into(), "alice".into(), "Alice".into());
        assert_eq!(player.sid, "sid123");
        assert_eq!(player.score, 0);
        assert_eq!(player.lives, SURVIVAL_LIVES);
    }

    #[test]
    fn test_player_disconnect() {
        let mut player = Player::new("sid123".into(), "alice".into(), "Alice".into());
        assert!(!player.is_disconnected());

        player.disconnected_at = Some(Instant::now());
        assert!(player.is_disconnected());
    }

    #[test]
    fn test_player_reset() {
        let mut player = Player::new("sid123".into(), "alice".into(), "Alice".into());
        player.score = 100;
        player.streak = 5;
        player.answered = true;

        player.reset_for_new_game();
        assert_eq!(player.score, 0);
        assert_eq!(player.streak, 0);
        assert!(!player.answered);
    }
}
