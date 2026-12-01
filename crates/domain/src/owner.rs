//! Owner powers and Ghost Mode functionality.
//!
//! Owner is the highest level account with full system control.
//! Ghost Mode allows Owner to observe rooms without being seen.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Owner-specific powers beyond Admin and Cheater abilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerPower {
    /// Observe and control multiple rooms simultaneously.
    Omnipresence,
    /// Pause all game processes globally.
    WorldPause,
    /// Resume paused game processes.
    WorldResume,
    /// Change game rules and room state.
    RealityRewrite,
    /// View complete history of game events.
    Chronicle,
    /// Restore game to previous checkpoint.
    Rollback,
    /// Hidden observation of rooms (Ghost Mode).
    GhostWalk,
    /// Control access to rooms.
    MasterKey,
    /// Create and modify game modes via AI.
    Architect,
    /// Create new functions via AI.
    Genesis,
    /// Override game parameters.
    Override,
    /// Multi-step AI task execution with confirmation.
    CommandAI,
}

impl OwnerPower {
    /// Wire name for API/WebSocket.
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerPower::Omnipresence => "omnipresence",
            OwnerPower::WorldPause => "world_pause",
            OwnerPower::WorldResume => "world_resume",
            OwnerPower::RealityRewrite => "reality_rewrite",
            OwnerPower::Chronicle => "chronicle",
            OwnerPower::Rollback => "rollback",
            OwnerPower::GhostWalk => "ghost_walk",
            OwnerPower::MasterKey => "master_key",
            OwnerPower::Architect => "architect",
            OwnerPower::Genesis => "genesis",
            OwnerPower::Override => "override",
            OwnerPower::CommandAI => "command_ai",
        }
    }

    /// Parse from wire name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "omnipresence" => Some(OwnerPower::Omnipresence),
            "world_pause" => Some(OwnerPower::WorldPause),
            "world_resume" => Some(OwnerPower::WorldResume),
            "reality_rewrite" => Some(OwnerPower::RealityRewrite),
            "chronicle" => Some(OwnerPower::Chronicle),
            "rollback" => Some(OwnerPower::Rollback),
            "ghost_walk" => Some(OwnerPower::GhostWalk),
            "master_key" => Some(OwnerPower::MasterKey),
            "architect" => Some(OwnerPower::Architect),
            "genesis" => Some(OwnerPower::Genesis),
            "override" => Some(OwnerPower::Override),
            "command_ai" => Some(OwnerPower::CommandAI),
            _ => None,
        }
    }

    /// Description for UI.
    pub fn description(self) -> &'static str {
        match self {
            OwnerPower::Omnipresence => "Наблюдение и управление несколькими комнатами",
            OwnerPower::WorldPause => "Глобальная пауза игровых процессов",
            OwnerPower::WorldResume => "Продолжение остановленных процессов",
            OwnerPower::RealityRewrite => "Изменение игровых правил и состояния",
            OwnerPower::Chronicle => "Просмотр истории игровых событий",
            OwnerPower::Rollback => "Восстановление контрольных точек",
            OwnerPower::GhostWalk => "Скрытое наблюдение за комнатами",
            OwnerPower::MasterKey => "Управление доступом к комнатам",
            OwnerPower::Architect => "Создание и изменение режимов через AI",
            OwnerPower::Genesis => "Создание новых функций через AI",
            OwnerPower::Override => "Изменение игровых параметров",
            OwnerPower::CommandAI => "Многошаговое выполнение задач AI",
        }
    }

    /// Category for organization.
    pub fn category(self) -> &'static str {
        match self {
            OwnerPower::Omnipresence | OwnerPower::GhostWalk | OwnerPower::MasterKey => {
                "observation"
            }
            OwnerPower::WorldPause | OwnerPower::WorldResume => "global_control",
            OwnerPower::RealityRewrite | OwnerPower::Override | OwnerPower::Rollback => {
                "modification"
            }
            OwnerPower::Chronicle => "analytics",
            OwnerPower::Architect | OwnerPower::Genesis | OwnerPower::CommandAI => "ai_control",
        }
    }

    /// Whether this power requires approval for use.
    pub fn requires_approval(self) -> bool {
        matches!(
            self,
            OwnerPower::WorldPause
                | OwnerPower::WorldResume
                | OwnerPower::RealityRewrite
                | OwnerPower::Rollback
                | OwnerPower::Genesis
                | OwnerPower::CommandAI
        )
    }
}

/// Ghost Mode session for hidden observation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhostSession {
    /// Unique session ID.
    pub id: String,
    /// Owner's user ID.
    pub owner_id: i64,
    /// Room code being observed.
    pub room_code: String,
    /// When the session started.
    pub started_at: DateTime<Utc>,
    /// When the session ended (if ended).
    pub ended_at: Option<DateTime<Utc>>,
    /// Actions taken during the session.
    pub actions: Vec<GhostAction>,
    /// Whether the session is currently active.
    pub is_active: bool,
}

impl GhostSession {
    /// Create a new ghost session.
    pub fn new(id: String, owner_id: i64, room_code: String) -> Self {
        Self {
            id,
            owner_id,
            room_code,
            started_at: Utc::now(),
            ended_at: None,
            actions: Vec::new(),
            is_active: true,
        }
    }

    /// End the ghost session.
    pub fn end(&mut self) {
        self.ended_at = Some(Utc::now());
        self.is_active = false;
    }

    /// Record an action taken during ghost session.
    pub fn record_action(&mut self, action: GhostAction) {
        self.actions.push(action);
    }
}

/// Action taken during ghost session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhostAction {
    /// Type of action.
    pub action_type: GhostActionType,
    /// When the action was taken.
    pub timestamp: DateTime<Utc>,
    /// Additional data about the action.
    pub data: serde_json::Value,
}

/// Types of actions that can be taken in ghost mode.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GhostActionType {
    /// Joined room in ghost mode.
    Joined,
    /// Left ghost mode.
    Left,
    /// Observed question.
    ObservedQuestion,
    /// Applied cheat power.
    AppliedCheat,
    /// Modified room state.
    ModifiedState,
    /// Kicked player.
    KickedPlayer,
    /// Changed settings.
    ChangedSettings,
    /// Other action.
    Other(String),
}

/// Owner action log entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnerAction {
    /// Unique action ID.
    pub id: String,
    /// Owner's user ID.
    pub owner_id: i64,
    /// Type of action.
    pub action_type: String,
    /// Target type (user, room, game, etc).
    pub target_type: Option<String>,
    /// Target ID.
    pub target_id: Option<String>,
    /// Action parameters.
    pub parameters: serde_json::Value,
    /// Action result.
    pub result: Option<serde_json::Value>,
    /// When the action was performed.
    pub created_at: DateTime<Utc>,
}

impl OwnerAction {
    /// Create a new owner action.
    pub fn new(
        id: String,
        owner_id: i64,
        action_type: String,
        parameters: serde_json::Value,
    ) -> Self {
        Self {
            id,
            owner_id,
            action_type,
            target_type: None,
            target_id: None,
            parameters,
            result: None,
            created_at: Utc::now(),
        }
    }

    /// Set target information.
    pub fn with_target(mut self, target_type: String, target_id: String) -> Self {
        self.target_type = Some(target_type);
        self.target_id = Some(target_id);
        self
    }

    /// Set result.
    pub fn with_result(mut self, result: serde_json::Value) -> Self {
        self.result = Some(result);
        self
    }
}

/// Checkpoint for rollback functionality.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameCheckpoint {
    /// Unique checkpoint ID.
    pub id: String,
    /// Room code.
    pub room_code: String,
    /// Checkpoint data.
    pub data: CheckpointData,
    /// When the checkpoint was created.
    pub created_at: DateTime<Utc>,
    /// Description/note for the checkpoint.
    pub description: Option<String>,
}

/// Data stored in a checkpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointData {
    /// Game state.
    pub game_state: serde_json::Value,
    /// Player states.
    pub players: Vec<serde_json::Value>,
    /// Current question.
    pub current_question: Option<serde_json::Value>,
    /// Questions queue.
    pub questions: Vec<serde_json::Value>,
    /// Room settings.
    pub settings: serde_json::Value,
}

/// Owner control center statistics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnerStats {
    /// Total online users.
    pub online_users: i64,
    /// Active rooms.
    pub active_rooms: i64,
    /// Active games.
    pub active_games: i64,
    /// Total users.
    pub total_users: i64,
    /// Recent registrations.
    pub recent_registrations: i64,
    /// Pending applications.
    pub pending_applications: i64,
    /// Active ghost sessions.
    pub active_ghost_sessions: i64,
    /// System status.
    pub system_status: SystemStatus,
}

/// System status information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemStatus {
    /// Backend status.
    pub backend: ServiceStatus,
    /// WebSocket status.
    pub websocket: ServiceStatus,
    /// AI status.
    pub ai: ServiceStatus,
    /// Database status.
    pub database: ServiceStatus,
    /// Redis status (if applicable).
    pub redis: Option<ServiceStatus>,
}

/// Status of a service.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    /// Whether the service is healthy.
    pub healthy: bool,
    /// Latency in milliseconds.
    pub latency_ms: Option<i64>,
    /// Error message if unhealthy.
    pub error: Option<String>,
    /// Additional metrics.
    pub metrics: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_owner_power_parse() {
        assert_eq!(OwnerPower::parse("ghost_walk"), Some(OwnerPower::GhostWalk));
        assert_eq!(
            OwnerPower::parse("world_pause"),
            Some(OwnerPower::WorldPause)
        );
        assert_eq!(OwnerPower::parse("invalid"), None);
    }

    #[test]
    fn test_owner_power_requires_approval() {
        assert!(OwnerPower::WorldPause.requires_approval());
        assert!(OwnerPower::Rollback.requires_approval());
        assert!(!OwnerPower::GhostWalk.requires_approval());
        assert!(!OwnerPower::Chronicle.requires_approval());
    }

    #[test]
    fn test_ghost_session_lifecycle() {
        let mut session = GhostSession::new("ghost_1".to_string(), 1, "ABC123".to_string());

        assert!(session.is_active);
        assert!(session.ended_at.is_none());

        session.record_action(GhostAction {
            action_type: GhostActionType::Joined,
            timestamp: Utc::now(),
            data: serde_json::json!({}),
        });

        assert_eq!(session.actions.len(), 1);

        session.end();
        assert!(!session.is_active);
        assert!(session.ended_at.is_some());
    }

    #[test]
    fn test_owner_action_builder() {
        let action = OwnerAction::new(
            "action_1".to_string(),
            1,
            "assign_role".to_string(),
            serde_json::json!({"role": "admin"}),
        )
        .with_target("user".to_string(), "123".to_string())
        .with_result(serde_json::json!({"success": true}));

        assert_eq!(action.action_type, "assign_role");
        assert_eq!(action.target_type, Some("user".to_string()));
        assert_eq!(action.target_id, Some("123".to_string()));
        assert!(action.result.is_some());
    }
}
