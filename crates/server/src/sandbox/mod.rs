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

pub use health::{HealthCheck, HealthStatus};
pub use metrics::SandboxMetrics;
pub use status::SandboxStatus;
pub use watchdog::Watchdog;
