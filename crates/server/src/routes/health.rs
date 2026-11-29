//! Health check routes for Kubernetes-style probes
//!
//! Endpoints:
//! - `GET /healthz` - Liveness probe
//! - `GET /readyz` - Readiness probe
//! - `GET /health` - Detailed health check
//! - `GET /metrics` - Prometheus-compatible metrics
//! - `GET /sandbox/status` - Sandbox status report

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

use crate::sandbox::{HealthCheck, SandboxStatusReport, WatchdogStats};
use crate::AppState;

/// Build health check routes
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(liveness_check))
        .route("/livez", get(liveness_check))
        .route("/readyz", get(readiness_check))
        .route("/health", get(detailed_health_check))
        .route("/metrics", get(metrics))
        .route("/sandbox/status", get(sandbox_status))
        .route("/sandbox/watchdog", get(watchdog_stats))
}

/// Liveness probe endpoint
///
/// Returns 200 if the process is alive, 503 otherwise
async fn liveness_check(State(state): State<AppState>) -> Response {
    let is_alive = state.health_manager.liveness_check().await;

    if is_alive {
        (StatusCode::OK, Json(json!({ "status": "alive" }))).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "unhealthy" })),
        )
            .into_response()
    }
}

/// Readiness probe endpoint
///
/// Returns 200 if ready to accept traffic, 503 otherwise
async fn readiness_check(State(state): State<AppState>) -> Response {
    let is_ready = state.health_manager.readiness_check().await;

    if is_ready {
        (StatusCode::OK, Json(json!({ "status": "ready" }))).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not_ready" })),
        )
            .into_response()
    }
}

/// Detailed health check endpoint
///
/// Returns comprehensive health information
async fn detailed_health_check(State(state): State<AppState>) -> Json<HealthCheck> {
    Json(state.health_manager.get_health().await)
}

/// Sandbox status report endpoint
///
/// Returns full sandbox lifecycle status
async fn sandbox_status(State(state): State<AppState>) -> Json<SandboxStatusReport> {
    Json(state.status_manager.get_report().await)
}

/// Watchdog statistics endpoint
///
/// Returns watchdog process statistics
async fn watchdog_stats(State(state): State<AppState>) -> Json<WatchdogStats> {
    Json(state.watchdog.read().await.get_stats())
}

/// Metrics endpoint (Prometheus-compatible format)
///
/// Returns metrics in Prometheus text format
async fn metrics(State(state): State<AppState>) -> String {
    let metrics = state.metrics_collector.get_metrics().await;

    // Format as Prometheus metrics
    let mut output = String::new();

    // Resource metrics
    output.push_str("# HELP sandbox_memory_mb Current memory usage in MB\n");
    output.push_str("# TYPE sandbox_memory_mb gauge\n");
    output.push_str(&format!("sandbox_memory_mb {}\n", metrics.memory_mb));

    output.push_str("# HELP sandbox_cpu_percent Current CPU usage percentage\n");
    output.push_str("# TYPE sandbox_cpu_percent gauge\n");
    output.push_str(&format!("sandbox_cpu_percent {}\n", metrics.cpu_percent));

    output.push_str("# HELP sandbox_uptime_seconds Sandbox uptime in seconds\n");
    output.push_str("# TYPE sandbox_uptime_seconds counter\n");
    output.push_str(&format!("sandbox_uptime_seconds {}\n", metrics.uptime_secs));

    // Connection metrics
    output.push_str("# HELP sandbox_active_connections Current active WebSocket connections\n");
    output.push_str("# TYPE sandbox_active_connections gauge\n");
    output.push_str(&format!(
        "sandbox_active_connections {}\n",
        metrics.active_connections
    ));

    output.push_str("# HELP sandbox_peak_connections Peak WebSocket connections\n");
    output.push_str("# TYPE sandbox_peak_connections gauge\n");
    output.push_str(&format!(
        "sandbox_peak_connections {}\n",
        metrics.peak_connections
    ));

    output.push_str("# HELP sandbox_total_connections_total Total connections since start\n");
    output.push_str("# TYPE sandbox_total_connections_total counter\n");
    output.push_str(&format!(
        "sandbox_total_connections_total {}\n",
        metrics.total_connections
    ));

    // Room metrics
    output.push_str("# HELP sandbox_active_rooms Current active game rooms\n");
    output.push_str("# TYPE sandbox_active_rooms gauge\n");
    output.push_str(&format!("sandbox_active_rooms {}\n", metrics.active_rooms));

    output.push_str("# HELP sandbox_total_rooms_created_total Total rooms created since start\n");
    output.push_str("# TYPE sandbox_total_rooms_created_total counter\n");
    output.push_str(&format!(
        "sandbox_total_rooms_created_total {}\n",
        metrics.total_rooms_created
    ));

    // Request metrics
    output.push_str("# HELP sandbox_requests_total Total HTTP requests\n");
    output.push_str("# TYPE sandbox_requests_total counter\n");
    output.push_str(&format!(
        "sandbox_requests_total {}\n",
        metrics.total_requests
    ));

    output.push_str("# HELP sandbox_requests_per_second Current requests per second\n");
    output.push_str("# TYPE sandbox_requests_per_second gauge\n");
    output.push_str(&format!(
        "sandbox_requests_per_second {}\n",
        metrics.requests_per_second
    ));

    output.push_str("# HELP sandbox_avg_request_latency_ms Average request latency in ms\n");
    output.push_str("# TYPE sandbox_avg_request_latency_ms gauge\n");
    output.push_str(&format!(
        "sandbox_avg_request_latency_ms {}\n",
        metrics.avg_request_latency_ms
    ));

    // Error metrics
    output.push_str("# HELP sandbox_errors_total Total errors\n");
    output.push_str("# TYPE sandbox_errors_total counter\n");
    output.push_str(&format!("sandbox_errors_total {}\n", metrics.total_errors));

    output.push_str("# HELP sandbox_error_rate_per_minute Error rate per minute\n");
    output.push_str("# TYPE sandbox_error_rate_per_minute gauge\n");
    output.push_str(&format!(
        "sandbox_error_rate_per_minute {}\n",
        metrics.error_rate_per_minute
    ));

    // AI metrics
    output.push_str("# HELP sandbox_ai_requests_total Total AI requests\n");
    output.push_str("# TYPE sandbox_ai_requests_total counter\n");
    output.push_str(&format!(
        "sandbox_ai_requests_total {}\n",
        metrics.ai_requests_total
    ));

    output.push_str("# HELP sandbox_ai_cache_hit_rate AI cache hit rate (0-1)\n");
    output.push_str("# TYPE sandbox_ai_cache_hit_rate gauge\n");
    output.push_str(&format!(
        "sandbox_ai_cache_hit_rate {}\n",
        metrics.ai_cache_hit_rate
    ));

    output.push_str("# HELP sandbox_ai_avg_response_time_ms Average AI response time in ms\n");
    output.push_str("# TYPE sandbox_ai_avg_response_time_ms gauge\n");
    output.push_str(&format!(
        "sandbox_ai_avg_response_time_ms {}\n",
        metrics.ai_avg_response_time_ms
    ));

    // Counters and histograms registered in the global registry (HTTP, WS, AI).
    output.push_str(&crate::metrics::encode_metrics());

    output
}
