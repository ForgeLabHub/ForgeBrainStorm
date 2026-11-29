//! OpenHands Sandbox Lifecycle Manager
//!
//! This module manages the lifecycle of the OpenHands sandbox environment:
//! - Health checks (liveness and readiness)
//! - Automatic recovery and restart
//! - Watchdog process for monitoring
//! - Status tracking and metrics

pub mod health;
pub mod metrics;
pub mod status;
pub mod watchdog;

pub use health::{ComponentType, HealthCheck, HealthCheckManager, HealthStatus};
pub use metrics::{MetricsCollector, SandboxMetrics};
pub use status::{SandboxStatus, SandboxStatusReport, StatusManager};
pub use watchdog::{Watchdog, WatchdogConfig, WatchdogStats};
