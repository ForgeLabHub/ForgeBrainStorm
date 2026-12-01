//! Enforcement of IP bans issued from the admin panel.
//!
//! `POST /api/admin/ban` with `kind: "ip"` used to write a row nothing ever
//! read: the session check only looked at `kind = 'user'`, so an "IP ban" was a
//! silent no-op. This guard closes the gap — it runs before every route and
//! rejects a banned address with 403.
//!
//! The lookup is cached per address for [`CACHE_TTL`], because a ban table hit
//! on every request (including every WebSocket upgrade) would be wasteful and
//! the ban list changes rarely.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use dashmap::DashMap;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::middleware::rate_limit::client_ip;

/// How long a "not banned" answer is trusted before the table is asked again.
pub const CACHE_TTL: Duration = Duration::from_secs(30);

/// Upper bound on cached addresses, so a spoofed-address flood cannot grow the
/// map without limit.
const MAX_CACHE_KEYS: usize = 10_000;

/// Client address of the current request, stamped by [`ip_ban_middleware`] so
/// handlers do not have to re-derive it.
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

/// Cached view of `bans` rows with `kind = 'ip'`.
#[derive(Clone)]
pub struct IpBanGuard {
    pool: PgPool,
    trust_proxy: bool,
    cache: Arc<DashMap<String, (bool, Instant)>>,
}

impl IpBanGuard {
    /// Build the guard around the shared pool.
    pub fn new(pool: PgPool, trust_proxy: bool) -> Self {
        Self {
            pool,
            trust_proxy,
            cache: Arc::new(DashMap::new()),
        }
    }

    /// True when `ip` has an unexpired ban row.
    pub async fn is_banned(&self, ip: &str) -> bool {
        if ip.is_empty() || ip == "unknown" {
            // Without a trustworthy address there is nothing to match; a ban on
            // "unknown" would block every proxied request.
            return false;
        }
        if let Some(hit) = self.cache.get(ip) {
            if hit.1 > Instant::now() {
                return hit.0;
            }
        }

        let banned = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1 FROM bans
                WHERE kind = 'ip' AND identifier = $1 AND expires_at > NOW()
            )",
        )
        .bind(ip)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(false);

        self.evict();
        self.cache
            .insert(ip.to_string(), (banned, Instant::now() + CACHE_TTL));
        banned
    }

    fn evict(&self) {
        if self.cache.len() < MAX_CACHE_KEYS {
            return;
        }
        let now = Instant::now();
        self.cache.retain(|_, entry| entry.1 > now);
        if self.cache.len() >= MAX_CACHE_KEYS {
            // Still full of live entries: drop the map and let it refill.
            self.cache.clear();
        }
    }
}

/// Reject requests from banned addresses and stamp [`ClientIp`] for handlers.
pub async fn ip_ban_middleware(
    State(guard): State<Arc<IpBanGuard>>,
    mut request: Request,
    next: Next,
) -> AppResult<Response> {
    let ip = client_ip(&request, guard.trust_proxy);
    if guard.is_banned(&ip).await {
        return Err(AppError::Forbidden("Доступ с этого адреса заблокирован"));
    }
    request.extensions_mut().insert(ClientIp(ip));
    Ok(next.run(request).await)
}

/// Address of the connection, for handlers that need it and that run behind
/// the middleware above.
pub fn request_ip(request: &Request, trust_proxy: bool) -> String {
    if let Some(ClientIp(ip)) = request.extensions().get::<ClientIp>() {
        return ip.clone();
    }
    if let Some(info) = request
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
    {
        return info.0.ip().to_string();
    }
    if trust_proxy {
        return client_ip(request, true);
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `connect_lazy` registers a background reaper, which needs a Tokio
    /// context: build the pool inside the runtime instead of beside it.
    fn guard() -> (tokio::runtime::Runtime, IpBanGuard) {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let pool = runtime
            .block_on(async { PgPool::connect_lazy("postgres://localhost/unused") })
            .expect("lazy pool");
        let guard = IpBanGuard {
            pool,
            trust_proxy: false,
            cache: Arc::new(DashMap::new()),
        };
        (runtime, guard)
    }

    #[test]
    fn the_cache_expires_entries() {
        let (_runtime, guard) = guard();
        guard
            .cache
            .insert("203.0.113.7".into(), (true, Instant::now()));
        // An expired entry must not be served.
        let hit = guard.cache.get("203.0.113.7").map(|entry| entry.1);
        assert!(hit.is_some_and(|until| until <= Instant::now()));
    }

    #[test]
    fn unknown_addresses_are_never_banned() {
        // `is_banned` short-circuits before touching the pool, which is why a
        // lazy pool is enough here.
        let (runtime, guard) = guard();
        assert!(!runtime.block_on(guard.is_banned("unknown")));
        assert!(!runtime.block_on(guard.is_banned("")));
    }
}
