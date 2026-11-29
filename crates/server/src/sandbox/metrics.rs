//! Sandbox metrics collection and reporting
//!
//! Tracks key metrics for monitoring:
//! - Resource usage (CPU, memory)
//! - Connection counts
//! - Request rates
//! - Error rates

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;

/// Sandbox metrics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxMetrics {
    /// Timestamp of the metrics snapshot
    pub timestamp: String,
    /// Uptime in seconds
    pub uptime_secs: u64,

    // Resource metrics
    /// Memory usage in MB
    pub memory_mb: f64,
    /// CPU usage percentage (0-100)
    pub cpu_percent: f64,

    // Connection metrics
    /// Active WebSocket connections
    pub active_connections: usize,
    /// Peak connections since start
    pub peak_connections: usize,
    /// Total connections since start
    pub total_connections: u64,

    // Room metrics
    /// Active game rooms
    pub active_rooms: usize,
    /// Peak rooms since start
    pub peak_rooms: usize,
    /// Total rooms created since start
    pub total_rooms_created: u64,

    // Request metrics
    /// Total HTTP requests
    pub total_requests: u64,
    /// Requests per second (average over last minute)
    pub requests_per_second: f64,
    /// Average request latency in ms
    pub avg_request_latency_ms: f64,

    // Error metrics
    /// Total errors
    pub total_errors: u64,
    /// Error rate (errors per minute)
    pub error_rate_per_minute: f64,

    // AI metrics
    /// Total AI requests
    pub ai_requests_total: u64,
    /// AI cache hits
    pub ai_cache_hits: u64,
    /// AI cache hit rate (0-1)
    pub ai_cache_hit_rate: f64,
    /// Average AI response time in ms
    pub ai_avg_response_time_ms: f64,
}

impl Default for SandboxMetrics {
    fn default() -> Self {
        Self {
            timestamp: chrono::Utc::now().to_rfc3339(),
            uptime_secs: 0,
            memory_mb: 0.0,
            cpu_percent: 0.0,
            active_connections: 0,
            peak_connections: 0,
            total_connections: 0,
            active_rooms: 0,
            peak_rooms: 0,
            total_rooms_created: 0,
            total_requests: 0,
            requests_per_second: 0.0,
            avg_request_latency_ms: 0.0,
            total_errors: 0,
            error_rate_per_minute: 0.0,
            ai_requests_total: 0,
            ai_cache_hits: 0,
            ai_cache_hit_rate: 0.0,
            ai_avg_response_time_ms: 0.0,
        }
    }
}

/// Metrics collector
pub struct MetricsCollector {
    state: Arc<RwLock<MetricsState>>,
    start_time: Instant,
}

/// Internal metrics state
#[derive(Debug)]
struct MetricsState {
    metrics: SandboxMetrics,
    // Sliding window for rate calculations
    request_timestamps: Vec<Instant>,
    error_timestamps: Vec<Instant>,
}

impl MetricsCollector {
    /// Create a new metrics collector
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(MetricsState {
                metrics: SandboxMetrics::default(),
                request_timestamps: Vec::new(),
                error_timestamps: Vec::new(),
            })),
            start_time: Instant::now(),
        }
    }

    /// Get current metrics snapshot
    pub async fn get_metrics(&self) -> SandboxMetrics {
        let state = self.state.read().await;
        let mut metrics = state.metrics.clone();
        metrics.timestamp = chrono::Utc::now().to_rfc3339();
        metrics.uptime_secs = self.start_time.elapsed().as_secs();
        metrics
    }

    /// Update resource metrics
    pub async fn update_resource_metrics(&self, memory_mb: f64, cpu_percent: f64) {
        let mut state = self.state.write().await;
        state.metrics.memory_mb = memory_mb;
        state.metrics.cpu_percent = cpu_percent;
    }

    /// Record a new connection
    pub async fn record_connection(&self) {
        let mut state = self.state.write().await;
        state.metrics.active_connections += 1;
        state.metrics.total_connections += 1;

        if state.metrics.active_connections > state.metrics.peak_connections {
            state.metrics.peak_connections = state.metrics.active_connections;
        }
    }

    /// Record a connection closed
    pub async fn record_disconnection(&self) {
        let mut state = self.state.write().await;
        if state.metrics.active_connections > 0 {
            state.metrics.active_connections -= 1;
        }
    }

    /// Record a new room created
    pub async fn record_room_created(&self) {
        let mut state = self.state.write().await;
        state.metrics.active_rooms += 1;
        state.metrics.total_rooms_created += 1;

        if state.metrics.active_rooms > state.metrics.peak_rooms {
            state.metrics.peak_rooms = state.metrics.active_rooms;
        }
    }

    /// Record a room closed
    pub async fn record_room_closed(&self) {
        let mut state = self.state.write().await;
        if state.metrics.active_rooms > 0 {
            state.metrics.active_rooms -= 1;
        }
    }

    /// Record an HTTP request
    pub async fn record_request(&self, latency_ms: f64) {
        let mut state = self.state.write().await;
        state.metrics.total_requests += 1;

        // Update sliding window
        let now = Instant::now();
        state.request_timestamps.push(now);

        // Keep only last 60 seconds
        state
            .request_timestamps
            .retain(|t| now.duration_since(*t).as_secs() < 60);

        // Calculate requests per second
        if state.request_timestamps.len() > 1 {
            state.metrics.requests_per_second = state.request_timestamps.len() as f64 / 60.0;
        }

        // Update average latency (simple moving average)
        let current_avg = state.metrics.avg_request_latency_ms;
        let count = state.metrics.total_requests as f64;
        state.metrics.avg_request_latency_ms =
            (current_avg * (count - 1.0) + latency_ms) / count;
    }

    /// Record an error
    pub async fn record_error(&self) {
        let mut state = self.state.write().await;
        state.metrics.total_errors += 1;

        // Update sliding window
        let now = Instant::now();
        state.error_timestamps.push(now);

        // Keep only last 60 seconds
        state
            .error_timestamps
            .retain(|t| now.duration_since(*t).as_secs() < 60);

        // Calculate error rate per minute
        state.metrics.error_rate_per_minute = state.error_timestamps.len() as f64;
    }

    /// Record an AI request
    pub async fn record_ai_request(&self, response_time_ms: f64, cache_hit: bool) {
        let mut state = self.state.write().await;
        state.metrics.ai_requests_total += 1;

        if cache_hit {
            state.metrics.ai_cache_hits += 1;
        }

        // Update cache hit rate
        if state.metrics.ai_requests_total > 0 {
            state.metrics.ai_cache_hit_rate =
                state.metrics.ai_cache_hits as f64 / state.metrics.ai_requests_total as f64;
        }

        // Update average response time
        let current_avg = state.metrics.ai_avg_response_time_ms;
        let count = state.metrics.ai_requests_total as f64;
        state.metrics.ai_avg_response_time_ms =
            (current_avg * (count - 1.0) + response_time_ms) / count;
    }

    /// Reset all metrics
    pub async fn reset(&self) {
        let mut state = self.state.write().await;
        state.metrics = SandboxMetrics::default();
        state.request_timestamps.clear();
        state.error_timestamps.clear();
    }

    /// Get metrics summary (for logging)
    pub async fn get_summary(&self) -> String {
        let metrics = self.get_metrics().await;
        format!(
            "uptime={}s, memory={:.1}MB, cpu={:.1}%, connections={}/{}, rooms={}/{}, requests={}, errors={}, ai_hit_rate={:.1}%",
            metrics.uptime_secs,
            metrics.memory_mb,
            metrics.cpu_percent,
            metrics.active_connections,
            metrics.peak_connections,
            metrics.active_rooms,
            metrics.peak_rooms,
            metrics.total_requests,
            metrics.total_errors,
            metrics.ai_cache_hit_rate * 100.0
        )
    }
}

impl Default for MetricsCollector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_initial_metrics() {
        let collector = MetricsCollector::new();
        let metrics = collector.get_metrics().await;

        assert_eq!(metrics.active_connections, 0);
        assert_eq!(metrics.total_requests, 0);
        assert_eq!(metrics.total_errors, 0);
    }

    #[tokio::test]
    async fn test_record_connection() {
        let collector = MetricsCollector::new();

        collector.record_connection().await;
        collector.record_connection().await;

        let metrics = collector.get_metrics().await;
        assert_eq!(metrics.active_connections, 2);
        assert_eq!(metrics.total_connections, 2);
        assert_eq!(metrics.peak_connections, 2);

        collector.record_disconnection().await;
        let metrics = collector.get_metrics().await;
        assert_eq!(metrics.active_connections, 1);
        assert_eq!(metrics.total_connections, 2);
    }

    #[tokio::test]
    async fn test_record_request() {
        let collector = MetricsCollector::new();

        collector.record_request(100.0).await;
        collector.record_request(200.0).await;

        let metrics = collector.get_metrics().await;
        assert_eq!(metrics.total_requests, 2);
        assert!((metrics.avg_request_latency_ms - 150.0).abs() < 0.1);
    }

    #[tokio::test]
    async fn test_record_error() {
        let collector = MetricsCollector::new();

        collector.record_error().await;
        collector.record_error().await;

        let metrics = collector.get_metrics().await;
        assert_eq!(metrics.total_errors, 2);
        assert_eq!(metrics.error_rate_per_minute, 2.0);
    }

    #[tokio::test]
    async fn test_ai_metrics() {
        let collector = MetricsCollector::new();

        collector.record_ai_request(500.0, false).await;
        collector.record_ai_request(10.0, true).await;
        collector.record_ai_request(20.0, true).await;

        let metrics = collector.get_metrics().await;
        assert_eq!(metrics.ai_requests_total, 3);
        assert_eq!(metrics.ai_cache_hits, 2);
        assert!((metrics.ai_cache_hit_rate - 2.0 / 3.0).abs() < 0.01);
    }
}
