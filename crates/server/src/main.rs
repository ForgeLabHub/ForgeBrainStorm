//! BrainStorm Rust server entry point.
//!
//! Boots the Axum HTTP/WS server with Postgres, runs migrations, and
//! serves the application. Configuration is loaded from `config/default.toml`
//! and environment variables.

mod config;
mod db;
mod domain;
mod error;
mod metrics;
mod middleware;
mod routes;
mod sandbox;
mod security;
mod services;
mod ws;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::routing::get;
use axum::Router;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;
use tracing::info;
use tracing_subscriber::{fmt, EnvFilter};

use crate::config::Settings;
use crate::domain::room::RoomRegistry;
use crate::error::AppError;
use crate::middleware::auth::{SessionCache, SESSION_COOKIE};
#[cfg(feature = "rate-limit")]
use crate::middleware::rate_limit::RateLimiter;
use crate::sandbox::{
    HealthCheckManager, MetricsCollector, StatusManager, Watchdog, WatchdogConfig,
};
use crate::services::ai::router::AiRouter;
use crate::services::ai::{AiCapability, ProviderConfig, ProviderType};

/// Shared application state passed to all handlers.
#[derive(Clone)]
pub struct AppState {
    pub settings: Arc<Settings>,
    pub db: DbHandle,
    pub rooms: RoomRegistry,
    pub ai_router: Arc<AiRouter>,
    pub session_cache: SessionCache,
    pub health_manager: Arc<HealthCheckManager>,
    pub status_manager: Arc<StatusManager>,
    pub metrics_collector: Arc<MetricsCollector>,
    pub watchdog: Arc<tokio::sync::RwLock<Watchdog>>,
}

/// Database handle wrapper.
#[derive(Clone)]
pub struct DbHandle {
    pool: sqlx::PgPool,
}

impl DbHandle {
    pub fn new(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &sqlx::PgPool {
        &self.pool
    }

    pub async fn health_check(&self) -> error::AppResult<()> {
        db::health_check(&self.pool).await
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Pick up `.env` from the repo root (same convention as the Python entry point).
    let _ = dotenvy::dotenv();
    let _ = dotenvy::from_filename("../.env");

    // Initialise tracing (JSON format for structured logging).
    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("brainstorm=info")),
        )
        .json()
        .init();

    info!("loading configuration");
    let settings = Settings::load().unwrap_or_else(|e| {
        eprintln!("ERROR: configuration failed to load: {e}");
        std::process::exit(1);
    });
    info!(env = ?settings.env, listen = %settings.listen, "configuration loaded");

    // Initialise database pool + run migrations.
    info!("connecting to database");
    let pool = db::init_pool(&settings).await?;

    // Build AI router with multiple providers.
    info!("initializing AI router");
    let ai_configs: Vec<ProviderConfig> = settings
        .ai_providers
        .iter()
        .map(|c| {
            let provider_type = match c.provider_type.to_lowercase().as_str() {
                "gigachat" => ProviderType::GigaChat,
                "openai" => ProviderType::OpenAI,
                "openrouter" => ProviderType::OpenRouter,
                "ollama" => ProviderType::Ollama,
                "anthropic" => ProviderType::Anthropic,
                _ => ProviderType::Custom,
            };

            ProviderConfig {
                name: c.name.clone(),
                provider_type,
                api_key: c.api_key.clone(),
                api_endpoint: c.api_endpoint.clone(),
                model: c.model.clone(),
                max_concurrent: c.max_concurrent,
                timeout_secs: c.timeout_secs,
                capabilities: vec![
                    AiCapability::QuestionGeneration,
                    AiCapability::HintGeneration,
                    AiCapability::ExplanationGeneration,
                ],
                cost_per_1k_tokens: 0.0,
                enabled: c.enabled,
            }
        })
        .collect();

    let ai_router = Arc::new(AiRouter::new(ai_configs));
    if !settings.default_ai_provider.is_empty()
        && !ai_router.set_default_provider(&settings.default_ai_provider)
    {
        tracing::warn!(
            provider = %settings.default_ai_provider,
            "default_ai_provider is not enabled; using the first available provider"
        );
    }

    // Build shared state.
    let session_cache = SessionCache::new(Duration::from_secs(300), pool.clone());
    let rooms = RoomRegistry::new(settings.max_rooms);

    // Initialize sandbox lifecycle managers
    info!("initializing sandbox lifecycle managers");
    let version = env!("CARGO_PKG_VERSION").to_string();
    let health_manager = Arc::new(HealthCheckManager::new(version));
    let status_manager = Arc::new(StatusManager::new(100));
    let metrics_collector = Arc::new(MetricsCollector::new());

    let watchdog_config = WatchdogConfig::default();
    let watchdog = Arc::new(tokio::sync::RwLock::new(Watchdog::new(
        watchdog_config,
        health_manager.clone(),
        status_manager.clone(),
    )));

    // Mark all components as healthy initially
    use crate::sandbox::{ComponentType, HealthStatus, SandboxStatus};
    health_manager
        .update_component(ComponentType::Database, HealthStatus::Healthy)
        .await;
    health_manager
        .update_component(ComponentType::WebSocket, HealthStatus::Healthy)
        .await;
    health_manager
        .update_component(ComponentType::AiProvider, HealthStatus::Healthy)
        .await;
    status_manager
        .set_status(SandboxStatus::Running, Some("Server started".to_string()))
        .await;

    let state = AppState {
        settings: Arc::new(settings.clone()),
        db: DbHandle::new(pool),
        rooms: rooms.clone(),
        ai_router,
        session_cache: session_cache.clone(),
        health_manager: health_manager.clone(),
        status_manager: status_manager.clone(),
        metrics_collector: metrics_collector.clone(),
        watchdog: watchdog.clone(),
    };

    // Build router.
    let cors = middleware::cors::build_cors_layer(&settings);
    #[cfg(feature = "rate-limit")]
    let rate_limiter = Arc::new(RateLimiter::new(
        settings.auth_rate_limit,
        settings.auth_rate_window,
    ));

    // Initialize security components
    use crate::security::{CsrfProtection, SecurityHeaders};
    let security_headers = if settings.env == "development" {
        SecurityHeaders::development()
    } else {
        SecurityHeaders::default()
    };
    let csrf_protection = CsrfProtection::new();

    let app = Router::new()
        .merge(routes::build_router(state.clone()))
        .route(
            "/ws",
            get(ws::ws_handler).layer(axum::middleware::from_fn_with_state(
                state.clone(),
                ws_auth_middleware,
            )),
        )
        .layer(cors)
        .layer(axum::middleware::from_fn(
            middleware::metrics::track_http_request,
        ))
        .layer(axum::middleware::from_fn(
            security::headers::security_headers_middleware,
        ))
        .layer(axum::middleware::from_fn(
            security::csrf::csrf_middleware,
        ))
        .layer(axum::Extension(security_headers))
        .layer(axum::Extension(csrf_protection))
        .layer(axum::Extension(session_cache.clone()))
        .layer(TraceLayer::new_for_http())
        .with_state(state);
    #[cfg(feature = "rate-limit")]
    let app = app.layer(axum::Extension(rate_limiter));

    // Start server with graceful shutdown.
    info!(addr = %settings.listen, "starting HTTP server");
    let listener = TcpListener::bind(settings.listen).await?;

    // Spawn background cleanup task and keep its handle.
    let cleanup_handle = {
        let rooms = rooms.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                interval.tick().await;
                let removed = rooms.cleanup_stale(Duration::from_secs(300));
                if removed > 0 {
                    info!(removed, "cleaned up stale rooms");
                }
            }
        })
    };

    // Spawn watchdog process for sandbox lifecycle management
    let watchdog_handle = {
        let watchdog = watchdog.clone();
        tokio::spawn(async move {
            let mut watchdog = watchdog.write().await;
            watchdog.start().await;
        })
    };
    info!("watchdog process started");

    // Graceful shutdown on SIGTERM or SIGINT.
    let shutdown_signal = async {
        let ctrl_c = async {
            tokio::signal::ctrl_c()
                .await
                .expect("failed to install Ctrl+C handler");
        };

        #[cfg(unix)]
        let terminate = async {
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("failed to install signal handler")
                .recv()
                .await;
        };

        #[cfg(not(unix))]
        let terminate = std::future::pending::<()>();

        tokio::select! {
            _ = ctrl_c => {},
            _ = terminate => {},
        }

        info!("shutdown signal received, starting graceful shutdown");
    };

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal)
    .await?;

    // Cleanup background tasks.
    cleanup_handle.abort();

    info!("server shutdown complete");

    Ok(())
}

/// Middleware for WebSocket authentication.
/// Extracts session from cookie, validates it, and injects AuthContext.
async fn ws_auth_middleware(
    State(state): State<AppState>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, AppError> {
    // Extract session cookie
    let cookie_header = req
        .headers()
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok());

    let session_token = cookie_header
        .and_then(|cookies| {
            cookies.split(';').find_map(|cookie| {
                let cookie = cookie.trim();
                if cookie.starts_with(&format!("{}=", SESSION_COOKIE)) {
                    cookie.strip_prefix(&format!("{}=", SESSION_COOKIE))
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| AppError::Unauthorized)?;

    // Validate session and get user context
    let auth_context = state.session_cache.get_or_load(session_token).await?;

    // Inject AuthContext into request extensions
    req.extensions_mut().insert(auth_context);

    Ok(next.run(req).await)
}
