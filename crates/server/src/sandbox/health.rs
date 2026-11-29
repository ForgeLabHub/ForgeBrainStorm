//! Health check endpoints for sandbox lifecycle management
//!
//! Implements Kubernetes-style health checks:
//! - `/healthz` - Liveness probe (is the process alive?)
//! - `/readyz` - Readiness probe (is it ready to accept traffic?)

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Health status of the sandbox
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    /// Sandbox is healthy and ready to serve
    Healthy,
    /// Sandbox is starting up
    Starting,
    /// Sandbox is unhealthy
    Unhealthy,
    /// Sandbox is in degraded state
    Degraded,
}

impl std::fmt::Display for HealthStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HealthStatus::Healthy => write!(f, "healthy"),
            HealthStatus::Starting => write!(f, "starting"),
            HealthStatus::Unhealthy => write!(f, "unhealthy"),
            HealthStatus::Degraded => write!(f, "degraded"),
        }
    }
}

/// Detailed health check result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthCheck {
    /// Overall health status
    pub status: HealthStatus,
    /// Timestamp of the check
    pub timestamp: String,
    /// Uptime in seconds
    pub uptime_secs: u64,
    /// Individual component statuses
    pub components: ComponentHealth,
    /// Version information
    pub version: String,
}

/// Health status of individual components
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentHealth {
    /// Database connection status
    pub database: HealthStatus,
    /// WebSocket server status
    pub websocket: HealthStatus,
    /// AI provider status
    pub ai_provider: HealthStatus,
    /// Memory usage (MB)
    pub memory_mb: u64,
    /// Active connections count
    pub active_connections: usize,
    /// Active rooms count
    pub active_rooms: usize,
}

/// Health check manager
pub struct HealthCheckManager {
    start_time: Instant,
    state: Arc<RwLock<HealthState>>,
    version: String,
}

/// Internal health state
#[derive(Debug)]
struct HealthState {
    status: HealthStatus,
    last_check: Instant,
    consecutive_failures: u32,
    components: ComponentHealth,
}

impl HealthCheckManager {
    /// Create a new health check manager
    pub fn new(version: impl Into<String>) -> Self {
        Self {
            start_time: Instant::now(),
            state: Arc::new(RwLock::new(HealthState {
                status: HealthStatus::Starting,
                last_check: Instant::now(),
                consecutive_failures: 0,
                components: ComponentHealth {
                    database: HealthStatus::Starting,
                    websocket: HealthStatus::Starting,
                    ai_provider: HealthStatus::Starting,
                    memory_mb: 0,
                    active_connections: 0,
                    active_rooms: 0,
                },
            })),
            version: version.into(),
        }
    }

    /// Perform a liveness check
    ///
    /// Returns true if the process is alive and should not be restarted
    pub async fn liveness_check(&self) -> bool {
        let state = self.state.read().await;
        // Process is alive if it hasn't failed too many times
        state.consecutive_failures < 3
    }

    /// Perform a readiness check
    ///
    /// Returns true if the sandbox is ready to accept traffic
    pub async fn readiness_check(&self) -> bool {
        let state = self.state.read().await;
        state.status == HealthStatus::Healthy || state.status == HealthStatus::Degraded
    }

    /// Get detailed health check result
    pub async fn get_health(&self) -> HealthCheck {
        let state = self.state.read().await;
        let uptime = self.start_time.elapsed();

        HealthCheck {
            status: state.status,
            timestamp: chrono::Utc::now().to_rfc3339(),
            uptime_secs: uptime.as_secs(),
            components: state.components.clone(),
            version: self.version.clone(),
        }
    }

    /// Update component health status
    pub async fn update_component(&self, component: ComponentType, status: HealthStatus) {
        let mut state = self.state.write().await;

        match component {
            ComponentType::Database => state.components.database = status,
            ComponentType::WebSocket => state.components.websocket = status,
            ComponentType::AiProvider => state.components.ai_provider = status,
        }

        // Update overall status based on components
        state.status = self.calculate_overall_status(&state.components);
        state.last_check = Instant::now();

        if status == HealthStatus::Unhealthy {
            state.consecutive_failures += 1;
        } else {
            state.consecutive_failures = 0;
        }
    }

    /// Update metrics
    pub async fn update_metrics(
        &self,
        memory_mb: u64,
        active_connections: usize,
        active_rooms: usize,
    ) {
        let mut state = self.state.write().await;
        state.components.memory_mb = memory_mb;
        state.components.active_connections = active_connections;
        state.components.active_rooms = active_rooms;
    }

    /// Calculate overall health status from component statuses
    fn calculate_overall_status(&self, components: &ComponentHealth) -> HealthStatus {
        let statuses = [
            components.database,
            components.websocket,
            components.ai_provider,
        ];

        if statuses.iter().all(|&s| s == HealthStatus::Healthy) {
            HealthStatus::Healthy
        } else if statuses.iter().any(|&s| s == HealthStatus::Unhealthy) {
            HealthStatus::Unhealthy
        } else if statuses.iter().any(|&s| s == HealthStatus::Starting) {
            HealthStatus::Starting
        } else {
            HealthStatus::Degraded
        }
    }

    /// Get the health state (for testing)
    #[cfg(test)]
    pub(crate) async fn get_status(&self) -> HealthStatus {
        self.state.read().await.status
    }
}

/// Component types that can be health-checked
#[derive(Debug, Clone, Copy)]
pub enum ComponentType {
    Database,
    WebSocket,
    AiProvider,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_initial_status_is_starting() {
        let manager = HealthCheckManager::new("1.0.0");
        assert_eq!(manager.get_status().await, HealthStatus::Starting);
    }

    #[tokio::test]
    async fn test_healthy_when_all_components_healthy() {
        let manager = HealthCheckManager::new("1.0.0");

        manager
            .update_component(ComponentType::Database, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::WebSocket, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
            .await;

        assert_eq!(manager.get_status().await, HealthStatus::Healthy);
    }

    #[tokio::test]
    async fn test_unhealthy_when_component_unhealthy() {
        let manager = HealthCheckManager::new("1.0.0");

        manager
            .update_component(ComponentType::Database, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::WebSocket, HealthStatus::Unhealthy)
            .await;
        manager
            .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
            .await;

        assert_eq!(manager.get_status().await, HealthStatus::Unhealthy);
    }

    #[tokio::test]
    async fn test_degraded_when_component_degraded() {
        let manager = HealthCheckManager::new("1.0.0");

        manager
            .update_component(ComponentType::Database, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::WebSocket, HealthStatus::Degraded)
            .await;
        manager
            .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
            .await;

        assert_eq!(manager.get_status().await, HealthStatus::Degraded);
    }

    #[tokio::test]
    async fn test_liveness_check() {
        let manager = HealthCheckManager::new("1.0.0");

        // Initially should be alive
        assert!(manager.liveness_check().await);

        // After 3 failures, should be dead
        manager
            .update_component(ComponentType::Database, HealthStatus::Unhealthy)
            .await;
        manager
            .update_component(ComponentType::Database, HealthStatus::Unhealthy)
            .await;
        manager
            .update_component(ComponentType::Database, HealthStatus::Unhealthy)
            .await;

        assert!(!manager.liveness_check().await);
    }

    #[tokio::test]
    async fn test_readiness_check() {
        let manager = HealthCheckManager::new("1.0.0");

        // Initially not ready (starting)
        assert!(!manager.readiness_check().await);

        // Mark all components healthy
        manager
            .update_component(ComponentType::Database, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::WebSocket, HealthStatus::Healthy)
            .await;
        manager
            .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
            .await;

        // Now should be ready
        assert!(manager.readiness_check().await);
    }
}
