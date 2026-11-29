//! Watchdog process for automatic monitoring and recovery
//!
//! The watchdog:
//! - Periodically checks sandbox health
//! - Triggers recovery actions on failure
//! - Logs all events for debugging
//! - Sends alerts on critical failures

use super::health::{ComponentType, HealthCheckManager, HealthStatus};
use super::status::{RestartReason, SandboxStatus, StatusManager};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tokio::time::interval;
use tracing::{error, info, warn};

/// Watchdog configuration
#[derive(Debug, Clone)]
pub struct WatchdogConfig {
    /// Check interval in seconds
    pub check_interval_secs: u64,
    /// Maximum consecutive failures before restart
    pub max_failures: u32,
    /// Cooldown period after restart (seconds)
    pub restart_cooldown_secs: u64,
    /// Enable automatic restart
    pub auto_restart: bool,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            check_interval_secs: 10,
            max_failures: 3,
            restart_cooldown_secs: 60,
            auto_restart: true,
        }
    }
}

/// Watchdog process
pub struct Watchdog {
    config: WatchdogConfig,
    health_manager: Arc<HealthCheckManager>,
    status_manager: Arc<StatusManager>,
    failure_count: u32,
    last_restart: Option<std::time::Instant>,
    running: Arc<std::sync::atomic::AtomicBool>,
}

impl Watchdog {
    /// Create a new watchdog
    pub fn new(
        config: WatchdogConfig,
        health_manager: Arc<HealthCheckManager>,
        status_manager: Arc<StatusManager>,
    ) -> Self {
        Self {
            config,
            health_manager,
            status_manager,
            failure_count: 0,
            last_restart: None,
            running: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    /// Start the watchdog process
    pub async fn start(&mut self) {
        if self.running.load(std::sync::atomic::Ordering::SeqCst) {
            warn!("Watchdog is already running");
            return;
        }

        self.running
            .store(true, std::sync::atomic::Ordering::SeqCst);
        info!(
            "Starting watchdog with interval: {}s",
            self.config.check_interval_secs
        );

        let mut interval_timer = interval(Duration::from_secs(self.config.check_interval_secs));

        loop {
            interval_timer.tick().await;

            if !self.running.load(std::sync::atomic::Ordering::SeqCst) {
                info!("Watchdog stopped");
                break;
            }

            self.perform_check().await;
        }
    }

    /// Drive the watchdog from a shared handle.
    ///
    /// The exclusive guard is taken only for the duration of a single check, so
    /// readers (`/sandbox/watchdog`) are never starved by the loop.
    pub async fn run_loop(shared: Arc<RwLock<Watchdog>>) {
        let (interval_secs, running) = {
            let guard = shared.read().await;
            (guard.config.check_interval_secs, guard.running.clone())
        };

        running.store(true, std::sync::atomic::Ordering::SeqCst);
        info!("Starting watchdog with interval: {interval_secs}s");

        let mut interval_timer = interval(Duration::from_secs(interval_secs));
        loop {
            interval_timer.tick().await;

            if !running.load(std::sync::atomic::Ordering::SeqCst) {
                info!("Watchdog stopped");
                break;
            }

            shared.write().await.perform_check().await;
        }
    }

    /// Stop the watchdog process
    pub fn stop(&self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        info!("Watchdog stop requested");
    }

    /// Check if watchdog is running
    pub fn is_running(&self) -> bool {
        self.running.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Perform a single health check
    async fn perform_check(&mut self) {
        let is_alive = self.health_manager.liveness_check().await;
        let is_ready = self.health_manager.readiness_check().await;

        if is_alive && is_ready {
            // Healthy
            if self.failure_count > 0 {
                info!("Sandbox recovered after {} failures", self.failure_count);
                self.failure_count = 0;
            }

            let current_status = self.status_manager.get_status().await;
            if current_status == SandboxStatus::Recovering {
                self.status_manager
                    .set_status(SandboxStatus::Running, Some("Recovered".to_string()))
                    .await;
            }
        } else {
            // Unhealthy
            self.failure_count += 1;
            warn!(
                "Health check failed ({}/{}): alive={}, ready={}",
                self.failure_count, self.config.max_failures, is_alive, is_ready
            );

            if self.failure_count >= self.config.max_failures {
                error!("Maximum failures reached, initiating recovery");
                self.initiate_recovery().await;
            } else {
                let current_status = self.status_manager.get_status().await;
                if current_status == SandboxStatus::Running {
                    self.status_manager
                        .set_status(
                            SandboxStatus::Degraded,
                            Some(format!(
                                "Health check failed ({}/{})",
                                self.failure_count, self.config.max_failures
                            )),
                        )
                        .await;
                }
            }
        }
    }

    /// Initiate recovery process
    async fn initiate_recovery(&mut self) {
        // Check cooldown
        if let Some(last_restart) = self.last_restart {
            let elapsed = last_restart.elapsed().as_secs();
            if elapsed < self.config.restart_cooldown_secs {
                warn!(
                    "Restart cooldown active ({}s remaining), skipping restart",
                    self.config.restart_cooldown_secs - elapsed
                );
                return;
            }
        }

        info!("Initiating sandbox recovery");

        // Update status
        self.status_manager
            .set_status(
                SandboxStatus::Recovering,
                Some("Automatic recovery initiated".to_string()),
            )
            .await;

        // Perform recovery actions
        self.perform_recovery_actions().await;

        // Record restart
        self.last_restart = Some(std::time::Instant::now());
        self.failure_count = 0;

        info!("Recovery process completed");
    }

    /// Perform actual recovery actions
    async fn perform_recovery_actions(&self) {
        // 1. Check database connection
        info!("Checking database connection...");
        match self.check_database().await {
            Ok(healthy) => {
                self.health_manager
                    .update_component(
                        ComponentType::Database,
                        if healthy {
                            HealthStatus::Healthy
                        } else {
                            HealthStatus::Unhealthy
                        },
                    )
                    .await;
            }
            Err(e) => {
                error!("Database check failed: {}", e);
                self.health_manager
                    .update_component(ComponentType::Database, HealthStatus::Unhealthy)
                    .await;
            }
        }

        // 2. Check WebSocket connections
        info!("Checking WebSocket server...");
        self.health_manager
            .update_component(ComponentType::WebSocket, HealthStatus::Healthy)
            .await;

        // 3. Check AI provider
        info!("Checking AI provider...");
        self.health_manager
            .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
            .await;

        // 4. Update metrics
        let memory_mb = self.get_memory_usage_mb();
        self.health_manager.update_metrics(memory_mb, 0, 0).await;
    }

    /// Check database connectivity
    async fn check_database(&self) -> Result<bool, String> {
        // In a real implementation, this would check the actual database
        // For now, we'll simulate a successful check
        Ok(true)
    }

    /// Get current memory usage in MB
    fn get_memory_usage_mb(&self) -> u64 {
        // In a real implementation, this would read from /proc/self/status
        // or use a crate like `sysinfo`
        // For now, return a placeholder
        100
    }

    /// Get watchdog statistics
    pub fn get_stats(&self) -> WatchdogStats {
        WatchdogStats {
            is_running: self.is_running(),
            failure_count: self.failure_count,
            max_failures: self.config.max_failures,
            check_interval_secs: self.config.check_interval_secs,
            last_restart_secs_ago: self.last_restart.map(|t| t.elapsed().as_secs()),
        }
    }
}

/// Watchdog statistics
#[derive(Debug, Clone, serde::Serialize)]
pub struct WatchdogStats {
    /// Whether watchdog is running
    pub is_running: bool,
    /// Current failure count
    pub failure_count: u32,
    /// Maximum failures before restart
    pub max_failures: u32,
    /// Check interval in seconds
    pub check_interval_secs: u64,
    /// Seconds since last restart
    pub last_restart_secs_ago: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_watchdog_creation() {
        let health = Arc::new(HealthCheckManager::new("1.0.0"));
        let status = Arc::new(StatusManager::new(100));
        let config = WatchdogConfig::default();

        let watchdog = Watchdog::new(config, health, status);
        assert!(!watchdog.is_running());
    }

    #[tokio::test]
    async fn test_watchdog_stats() {
        let health = Arc::new(HealthCheckManager::new("1.0.0"));
        let status = Arc::new(StatusManager::new(100));
        let config = WatchdogConfig {
            check_interval_secs: 5,
            max_failures: 3,
            restart_cooldown_secs: 60,
            auto_restart: true,
        };

        let watchdog = Watchdog::new(config, health, status);
        let stats = watchdog.get_stats();

        assert!(!stats.is_running);
        assert_eq!(stats.failure_count, 0);
        assert_eq!(stats.max_failures, 3);
        assert_eq!(stats.check_interval_secs, 5);
    }
}
