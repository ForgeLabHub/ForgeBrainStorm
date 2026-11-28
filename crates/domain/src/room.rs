//! Room domain logic - pure business rules without I/O
//!
//! This module contains room state machine, settings, and game logic.
//! Infrastructure concerns (broadcast channels, timers, database) are in server crate.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::mode::GameMode;
use crate::player::Player;
use crate::proposal::{Proposal, ProposalType};

/// Room lifecycle states
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomState {
    /// Waiting for players to join
    Waiting,
    /// Starting the game
    Starting,
    /// Game in progress
    Playing,
    /// Game finished
    Finished,
    /// Error state
    Error,
}

impl std::fmt::Display for RoomState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RoomState::Waiting => write!(f, "waiting"),
            RoomState::Starting => write!(f, "starting"),
            RoomState::Playing => write!(f, "playing"),
            RoomState::Finished => write!(f, "finished"),
            RoomState::Error => write!(f, "error"),
        }
    }
}

/// Room settings - mutable by host before game starts
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSettings {
    /// Room topic for question generation
    pub topic: String,
    /// Game mode
    pub mode: GameMode,
    /// Maximum players allowed
    pub max_players: usize,
    /// Number of questions
    pub question_count: usize,
    /// Number of answer options per question
    pub num_options: usize,
    /// Timer duration in seconds
    pub timer_secs: u64,
    /// Difficulty level: easy, medium, hard
    pub difficulty: String,
    /// AI provider for question generation (None = auto)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_provider: Option<String>,
}

impl Default for RoomSettings {
    fn default() -> Self {
        Self {
            topic: "General Knowledge".into(),
            mode: GameMode::Classic,
            max_players: 30,
            question_count: 10,
            num_options: 4,
            timer_secs: 30,
            difficulty: "medium".into(),
            ai_provider: None,
        }
    }
}

impl RoomSettings {
    /// Clamp values to safe ranges
    pub fn clamp(&mut self) {
        self.question_count = self
            .mode
            .question_override()
            .unwrap_or_else(|| self.question_count.clamp(5, 30));
        self.num_options = self.num_options.clamp(2, 6);
        self.timer_secs = self
            .mode
            .timer_override()
            .unwrap_or_else(|| self.timer_secs.clamp(10, 120));
        self.topic.truncate(200);
        if !["easy", "medium", "hard"].contains(&self.difficulty.as_str()) {
            self.difficulty = "medium".into();
        }
    }
}

/// Room domain model - pure data and business logic
#[derive(Debug, Clone)]
pub struct Room {
    /// Unique room code (6 characters)
    pub code: String,
    /// Host user ID
    pub host_user_id: i64,
    /// Host display name
    pub host_name: String,
    /// Current room state
    pub state: RoomState,
    /// Room settings
    pub settings: RoomSettings,
    /// Players in the room (keyed by session ID)
    pub players: HashMap<String, Player>,
    /// Questions for the game
    pub questions: Vec<serde_json::Value>,
    /// Current question index
    pub current_q: usize,
    /// Game deadline (absolute time)
    pub deadline: Option<Instant>,
    /// When room was created
    pub created_at: Instant,
    /// Last activity timestamp
    pub last_activity: Instant,
    /// When game started
    pub started_at: Option<Instant>,
    /// Question token for idempotency
    pub question_token: u64,
    /// Active proposals
    pub proposals: Vec<Proposal>,
    /// Proposal counter for unique IDs
    proposal_counter: u64,
}

impl Room {
    /// Create a new room
    pub fn new(code: String, host_user_id: i64, host_name: String, settings: RoomSettings) -> Self {
        Self {
            code,
            host_user_id,
            host_name,
            state: RoomState::Waiting,
            settings,
            players: HashMap::new(),
            questions: Vec::new(),
            current_q: 0,
            deadline: None,
            created_at: Instant::now(),
            last_activity: Instant::now(),
            started_at: None,
            question_token: 0,
            proposals: Vec::new(),
            proposal_counter: 0,
        }
    }

    /// Update last activity timestamp
    pub fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    /// Calculate speed ratio (1.0 = full time, 0.0 = time's up)
    pub fn speed_ratio(&self) -> f64 {
        let Some(deadline) = self.deadline else {
            return 1.0;
        };
        let total = self.settings.timer_secs.max(1) as f64;
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64();
        (left / total).clamp(0.0, 1.0)
    }

    /// Transition to Starting state
    pub fn try_start(&mut self) -> bool {
        if self.state == RoomState::Waiting {
            self.state = RoomState::Starting;
            true
        } else {
            false
        }
    }

    /// Begin the game
    pub fn begin(&mut self) -> bool {
        match self.state {
            RoomState::Waiting => {}
            RoomState::Finished => self.reset_for_rematch(),
            _ => return false,
        }
        self.state = RoomState::Starting;
        true
    }

    /// Reset room for a new game
    pub fn reset_for_rematch(&mut self) {
        self.state = RoomState::Waiting;
        self.questions.clear();
        self.current_q = 0;
        self.started_at = None;
        self.deadline = None;
        self.question_token += 1;
        self.players.retain(|_, player| !player.is_disconnected());
        for player in self.players.values_mut() {
            player.reset_for_new_game();
        }
        self.touch();
    }

    /// Assign players to teams
    pub fn assign_teams(&mut self) {
        if !self.settings.mode.is_team() {
            for player in self.players.values_mut() {
                player.team = None;
            }
            return;
        }

        let mut seats: Vec<(Instant, String)> = self
            .players
            .values()
            .map(|player| (player.joined_at, player.sid.clone()))
            .collect();
        seats.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));

        let coop = self.settings.mode.is_coop();
        for (index, (_, sid)) in seats.iter().enumerate() {
            if let Some(player) = self.players.get_mut(&sid) {
                player.team = Some(if coop {
                    0
                } else {
                    (index % crate::mode::TEAM_NAMES.len()) as u8
                });
            }
        }
    }

    /// Check if all players have answered
    pub fn all_answered(&self) -> bool {
        self.players
            .values()
            .filter(|p| !p.is_spectator && !p.is_disconnected())
            .all(|p| p.answered)
    }

    /// Move to next question
    pub fn advance_question(&mut self) -> bool {
        self.current_q += 1;
        self.current_q < self.questions.len()
    }

    /// Set questions and start playing
    pub fn set_questions(&mut self, questions: Vec<serde_json::Value>) {
        self.questions = questions;
        self.current_q = 0;
        self.question_token = 1;
        self.state = RoomState::Playing;
        self.started_at = Some(Instant::now());
        self.deadline = Some(Instant::now() + Duration::from_secs(self.settings.timer_secs));
        self.reset_answers();
        self.touch();
    }

    /// Reset all player answers
    pub fn reset_answers(&mut self) {
        for player in self.players.values_mut() {
            player.answered = false;
            player.answer_index = None;
            player.answer_time = None;
        }
    }

    /// Create a new proposal
    pub fn create_proposal(
        &mut self,
        proposer_sid: String,
        proposer_name: String,
        proposal_type: ProposalType,
        value: String,
        description: String,
    ) -> String {
        self.proposal_counter += 1;
        let id = format!("prop_{}_{}", self.code, self.proposal_counter);
        let proposal = Proposal::new(
            id.clone(),
            proposer_sid,
            proposer_name,
            proposal_type,
            value,
            description,
        );
        self.proposals.push(proposal);
        if self.proposals.len() > 50 {
            self.proposals.drain(0..self.proposals.len() - 50);
        }
        id
    }

    /// Get proposal by ID
    pub fn get_proposal(&self, id: &str) -> Option<&Proposal> {
        self.proposals.iter().find(|p| p.id == id)
    }

    /// Get mutable proposal by ID
    pub fn get_proposal_mut(&mut self, id: &str) -> Option<&mut Proposal> {
        self.proposals.iter_mut().find(|p| p.id == id)
    }

    /// Remove proposal by ID
    pub fn remove_proposal(&mut self, id: &str) -> bool {
        let len_before = self.proposals.len();
        self.proposals.retain(|p| p.id != id);
        self.proposals.len() < len_before
    }

    /// Get active proposals
    pub fn get_active_proposals(&self) -> Vec<&Proposal> {
        self.proposals.iter().filter(|p| p.active).collect()
    }
}

/// Generate a random 6-character room code
pub fn generate_room_code() -> String {
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| {
            let idx = rng.gen_range(0..26);
            (b'A' + idx) as char
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_room_creation() {
        let room = Room::new(
            "ABC123".into(),
            1,
            "Host".into(),
            RoomSettings::default(),
        );
        assert_eq!(room.code, "ABC123");
        assert_eq!(room.state, RoomState::Waiting);
    }

    #[test]
    fn test_room_state_transitions() {
        let mut room = Room::new(
            "ABC123".into(),
            1,
            "Host".into(),
            RoomSettings::default(),
        );

        // Can start from Waiting
        assert!(room.try_start());
        assert_eq!(room.state, RoomState::Starting);

        // Cannot start again
        assert!(!room.try_start());
    }

    #[test]
    fn test_room_settings_clamp() {
        let mut settings = RoomSettings {
            question_count: 100,
            num_options: 10,
            timer_secs: 300,
            ..Default::default()
        };
        settings.clamp();

        assert_eq!(settings.question_count, 30);
        assert_eq!(settings.num_options, 6);
        assert_eq!(settings.timer_secs, 120);
    }

    #[test]
    fn test_generate_room_code() {
        let code = generate_room_code();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_uppercase()));
    }
}
