//! Sandbox status tracking and history
//!
//! Tracks the lifecycle state of the sandbox:
//! - Current status
//! - Status history
//! - Restart count
//! - Last restart reason

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Current status of the sandbox
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxStatus {
    /// Sandbox is initializing
    Initializing,
    /// Sandbox is running normally
    Running,
    /// Sandbox is degraded (some features unavailable)
    Degraded,
    /// Sandbox is recovering from failure
    Recovering,
    /// Sandbox has been stopped
    Stopped,
    /// Sandbox has crashed
    Crashed,
}

impl std::fmt::Display for SandboxStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SandboxStatus::Initializing => write!(f, "initializing"),
            SandboxStatus::Running => write!(f, "running"),
            SandboxStatus::Degraded => write!(f, "degraded"),
            SandboxStatus::Recovering => write!(f, "recovering"),
            SandboxStatus::Stopped => write!(f, "stopped"),
            SandboxStatus::Crashed => write!(f, "crashed"),
        }
    }
}

/// Reason for sandbox restart
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartReason {
    /// Manual restart by admin
    Manual,
    /// Automatic restart due to health check failure
    HealthCheckFailure,
    /// Automatic restart due to OOM
    OutOfMemory,
    /// Automatic restart due to timeout
    Timeout,
    /// Automatic restart due to crash
    Crash,
    /// Unknown reason
    Unknown(String),
}

impl std::fmt::Display for RestartReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestartReason::Manual => write!(f, "manual"),
            RestartReason::HealthCheckFailure => write!(f, "health_check_failure"),
            RestartReason::OutOfMemory => write!(f, "out_of_memory"),
            RestartReason::Timeout => write!(f, "timeout"),
            RestartReason::Crash => write!(f, "crash"),
            RestartReason::Unknown(reason) => write!(f, "unknown: {}", reason),
        }
    }
}

/// Record of a status change
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusChange {
    /// Previous status
    pub from: SandboxStatus,
    /// New status
    pub to: SandboxStatus,
    /// When the change occurred
    pub timestamp: String,
    /// Reason for the change (if any)
    pub reason: Option<String>,
}

/// Sandbox status manager
pub struct StatusManager {
    state: Arc<RwLock<StatusState>>,
    max_history: usize,
}

/// Internal status state
#[derive(Debug)]
struct StatusState {
    current_status: SandboxStatus,
    status_history: VecDeque<StatusChange>,
    restart_count: u32,
    last_restart: Option<Instant>,
    last_restart_reason: Option<RestartReason>,
    started_at: Instant,
}

impl StatusManager {
    /// Create a new status manager
    pub fn new(max_history: usize) -> Self {
        Self {
            state: Arc::new(RwLock::new(StatusState {
                current_status: SandboxStatus::Initializing,
                status_history: VecDeque::with_capacity(max_history),
                restart_count: 0,
                last_restart: None,
                last_restart_reason: None,
                started_at: Instant::now(),
            })),
            max_history,
        }
    }

    /// Get current sandbox status
    pub async fn get_status(&self) -> SandboxStatus {
        self.state.read().await.current_status
    }

    /// Update sandbox status
    pub async fn set_status(&self, new_status: SandboxStatus, reason: Option<String>) {
        let mut state = self.state.write().await;
        let old_status = state.current_status;

        if old_status != new_status {
            let change = StatusChange {
                from: old_status,
                to: new_status,
                timestamp: chrono::Utc::now().to_rfc3339(),
                reason,
            };

            state.status_history.push_back(change);

            // Keep history bounded
            while state.status_history.len() > self.max_history {
                state.status_history.pop_front();
            }

            // Track restarts
            if new_status == SandboxStatus::Recovering {
                state.restart_count += 1;
                state.last_restart = Some(Instant::now());
            }

            state.current_status = new_status;
        }
    }

    /// Record a restart event
    pub async fn record_restart(&mut self, reason: RestartReason) {
        let mut state = self.state.write().await;
        state.restart_count += 1;
        state.last_restart = Some(Instant::now());
        state.last_restart_reason = Some(reason);
    }

    /// Get restart statistics
    pub async fn get_restart_stats(&self) -> RestartStats {
        let state = self.state.read().await;
        RestartStats {
            total_restarts: state.restart_count,
            last_restart: state.last_restart.map(|t| t.elapsed().as_secs()),
            last_restart_reason: state.last_restart_reason.clone(),
        }
    }

    /// Get status history
    pub async fn get_history(&self) -> Vec<StatusChange> {
        self.state
            .read()
            .await
            .status_history
            .iter()
            .cloned()
            .collect()
    }

    /// Get uptime in seconds
    pub async fn get_uptime_secs(&self) -> u64 {
        self.state.read().await.started_at.elapsed().as_secs()
    }

    /// Check if sandbox is healthy
    pub async fn is_healthy(&self) -> bool {
        let status = self.get_status().await;
        matches!(status, SandboxStatus::Running | SandboxStatus::Degraded)
    }
}

/// Restart statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestartStats {
    /// Total number of restarts
    pub total_restarts: u32,
    /// Seconds since last restart
    pub last_restart: Option<u64>,
    /// Reason for last restart
    pub last_restart_reason: Option<RestartReason>,
}

/// Full sandbox status report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxStatusReport {
    /// Current status
    pub status: SandboxStatus,
    /// Uptime in seconds
    pub uptime_secs: u64,
    /// Restart statistics
    pub restart_stats: RestartStats,
    /// Recent status changes
    pub recent_changes: Vec<StatusChange>,
}

impl StatusManager {
    /// Get a full status report
    pub async fn get_report(&self) -> SandboxStatusReport {
        let state = self.state.read().await;

        SandboxStatusReport {
            status: state.current_status,
            uptime_secs: state.started_at.elapsed().as_secs(),
            restart_stats: RestartStats {
                total_restarts: state.restart_count,
                last_restart: state.last_restart.map(|t| t.elapsed().as_secs()),
                last_restart_reason: state.last_restart_reason.clone(),
            },
            recent_changes: state
                .status_history
                .iter()
                .rev()
                .take(10)
                .cloned()
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_initial_status() {
        let manager = StatusManager::new(100);
        assert_eq!(manager.get_status().await, SandboxStatus::Initializing);
    }

    #[tokio::test]
    async fn test_status_change() {
        let manager = StatusManager::new(100);

        manager.set_status(SandboxStatus::Running, None).await;
        assert_eq!(manager.get_status().await, SandboxStatus::Running);

        manager
            .set_status(SandboxStatus::Degraded, Some("High memory".to_string()))
            .await;
        assert_eq!(manager.get_status().await, SandboxStatus::Degraded);
    }

    #[tokio::test]
    async fn test_status_history() {
        let manager = StatusManager::new(100);

        manager.set_status(SandboxStatus::Running, None).await;
        manager.set_status(SandboxStatus::Degraded, None).await;
        manager.set_status(SandboxStatus::Running, None).await;

        let history = manager.get_history().await;
        assert_eq!(history.len(), 3);
    }

    #[tokio::test]
    async fn test_history_bounded() {
        let manager = StatusManager::new(3);

        for _ in 0..10 {
            manager.set_status(SandboxStatus::Running, None).await;
            manager.set_status(SandboxStatus::Degraded, None).await;
        }

        let history = manager.get_history().await;
        assert_eq!(history.len(), 3);
    }

    #[tokio::test]
    async fn test_is_healthy() {
        let manager = StatusManager::new(100);

        assert!(!manager.is_healthy().await);

        manager.set_status(SandboxStatus::Running, None).await;
        assert!(manager.is_healthy().await);

        manager.set_status(SandboxStatus::Crashed, None).await;
        assert!(!manager.is_healthy().await);
    }
}
