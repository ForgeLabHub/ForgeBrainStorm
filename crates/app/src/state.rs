//! Application state: accounts, sessions, CSRF, rate limiting and counters.
//!
//! Everything that needs a lock lives in [`App`]; the request handler takes
//! `&mut App` for the whole request so a command and its audit entry cannot be
//! split by an interleaving write.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use forgebrain_json::{arr, obj, Value};
use forgebrain_operator::{Approval, ApprovalStatus, ApprovalStore, Operator};
use forgebrain_permissions::{Capability, Principal, Tier};

use crate::crypto::{self, Rng};
use crate::rooms::Room;
use crate::store::{now_iso, now_secs, AuditEntry, Store, UserRow};
use crate::uno::UnoRoom;

/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "fb_session";
/// Name of the CSRF cookie (readable by JS; the double-submit token).
pub const CSRF_COOKIE: &str = "fb_csrf";
/// How long a login session lives.
pub const SESSION_TTL_SECS: i64 = 14 * 24 * 3600;

/// Process-wide counters, exported by `/api/admin/system`.
#[derive(Debug, Default)]
pub struct Counters {
    /// HTTP requests served.
    pub requests: AtomicU64,
    /// Requests rejected with 4xx.
    pub client_errors: AtomicU64,
    /// Requests that panicked or failed internally.
    pub server_errors: AtomicU64,
    /// WebSocket connections opened.
    pub ws_connections: AtomicU64,
    /// WebSocket frames sent.
    pub ws_frames: AtomicU64,
    /// Successful logins.
    pub logins: AtomicU64,
    /// Denied capability checks.
    pub denied: AtomicU64,
    /// Tool calls executed through the operator.
    pub tool_calls: AtomicU64,
}

impl Counters {
    /// Snapshot for diagnostics.
    pub fn to_value(&self) -> Value {
        obj! {
            "requests" => self.requests.load(Ordering::Relaxed),
            "client_errors" => self.client_errors.load(Ordering::Relaxed),
            "server_errors" => self.server_errors.load(Ordering::Relaxed),
            "ws_connections" => self.ws_connections.load(Ordering::Relaxed),
            "ws_frames" => self.ws_frames.load(Ordering::Relaxed),
            "logins" => self.logins.load(Ordering::Relaxed),
            "denied" => self.denied.load(Ordering::Relaxed),
            "tool_calls" => self.tool_calls.load(Ordering::Relaxed),
        }
    }
}

/// Sliding-window rate limiter, keyed by client and purpose.
#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: BTreeMap<String, Vec<i64>>,
}

impl RateLimiter {
    /// Register a hit; returns false when the window is already full.
    pub fn hit(&mut self, key: &str, limit: usize, window_secs: i64) -> bool {
        let now = now_secs();
        // A limiter that cannot grow keeps a hostile client from exhausting RAM.
        if self.buckets.len() > 20_000 {
            self.buckets.retain(|_, hits| {
                hits.last()
                    .is_some_and(|last| now - *last < window_secs.max(60))
            });
        }
        let hits = self.buckets.entry(key.to_string()).or_default();
        hits.retain(|at| now - *at < window_secs);
        if hits.len() >= limit {
            return false;
        }
        hits.push(now);
        true
    }

    /// How many hits remain in the current window.
    pub fn remaining(&self, key: &str, limit: usize, window_secs: i64) -> usize {
        let now = now_secs();
        self.buckets
            .get(key)
            .map(|hits| hits.iter().filter(|at| now - **at < window_secs).count())
            .map(|used| limit.saturating_sub(used))
            .unwrap_or(limit)
    }
}

/// A verified browser session.
#[derive(Debug, Clone, PartialEq)]
pub struct Auth {
    /// Account id.
    pub user_id: i64,
    /// Handle.
    pub username: String,
    /// Absolute tier (never sent to the client as such — only capabilities).
    pub tier: Tier,
    /// Raw session token, needed to revoke this session from itself.
    pub token: String,
    /// True when the request carried a valid CSRF token (or was a GET).
    pub csrf_ok: bool,
}

impl Auth {
    /// The permission subject for this request.
    pub fn principal(&self) -> Principal {
        Principal::account(self.user_id, self.tier)
    }

    /// Capability check that also records a denial.
    pub fn require(
        &self,
        capability: Capability,
    ) -> Result<(), forgebrain_permissions::PermissionError> {
        self.principal().require(capability)
    }

    /// True when the account is staff (admin or owner) — used only for audit
    /// detail, never for authorisation decisions.
    pub fn is_staff(&self) -> bool {
        self.tier.at_least(Tier::Admin)
    }
}

/// Everything the process owns.
pub struct App {
    /// Durable tables.
    pub store: Store,
    /// Live rooms by code.
    pub rooms: BTreeMap<String, Room>,
    /// Live UNO rooms by code.
    pub uno_rooms: BTreeMap<String, UnoRoom>,
    /// Pending and decided approvals (mirrored into `store.approvals`).
    pub approvals: ApprovalStore,
    /// MCP tool registry and policy.
    pub operator: Operator,
    /// CSPRNG.
    pub rng: Rng,
    /// Process start, unix seconds.
    pub started_at: i64,
    /// Counters.
    pub counters: Counters,
    /// Rate limiter.
    pub rate: RateLimiter,
    /// Repository root, the only place the code editor may touch.
    pub content_root: PathBuf,
    /// Global pause switch (`World Pause`).
    pub world_paused: bool,
    /// Public base URL, used for previews and links.
    pub base_url: String,
    /// Trust the last `X-Forwarded-For` hop for the client address. Only enable
    /// behind a reverse proxy that overwrites or appends the header.
    pub trust_proxy: bool,
    /// Set once the owner account exists.
    pub owner_ready: bool,
    /// Role codes from the environment. Empty means registration can only
    /// create ordinary accounts.
    pub role_codes: Vec<crate::rolecodes::RoleCode>,
}

impl App {
    /// Build the process state; `data` is the JSON document path.
    pub fn open(data: PathBuf, content_root: PathBuf) -> std::io::Result<Self> {
        let store = Store::open(data)?;
        let mut app = Self {
            store,
            rooms: BTreeMap::new(),
            uno_rooms: BTreeMap::new(),
            approvals: ApprovalStore::new(),
            operator: Operator::new(),
            rng: Rng::new(),
            started_at: now_secs(),
            counters: Counters::default(),
            rate: RateLimiter::default(),
            content_root,
            world_paused: false,
            base_url: "http://localhost".into(),
            trust_proxy: false,
            owner_ready: false,
            role_codes: crate::rolecodes::RoleCode::from_env(),
        };
        app.bootstrap_owner();
        app.restore_approvals();
        app.restore_uno_rooms();
        app.store.system_event(
            "system",
            "server.started",
            obj! { "at" => now_iso(), "schema" => app.store.version },
        );
        let _ = app.store.save();
        Ok(app)
    }

    /// An in-memory instance for tests.
    pub fn in_memory(content_root: PathBuf) -> Self {
        let mut store = Store::new();
        for key in [
            "registration_open",
            "owner_ghost_default",
            "chat_enabled",
            "ai_provider",
            "rate_limit_per_minute",
            "maintenance",
        ] {
            let value = if key == "registration_open" || key == "chat_enabled" {
                Value::Bool(true)
            } else if key == "rate_limit_per_minute" {
                Value::from(240)
            } else if key == "ai_provider" {
                Value::from("local-heuristic")
            } else {
                Value::Bool(false)
            };
            store.config.insert(key.to_string(), value);
        }
        let mut app = Self {
            store,
            rooms: BTreeMap::new(),
            uno_rooms: BTreeMap::new(),
            approvals: ApprovalStore::new(),
            operator: Operator::new(),
            rng: Rng::seeded(42),
            started_at: now_secs(),
            counters: Counters::default(),
            rate: RateLimiter::default(),
            content_root,
            world_paused: false,
            base_url: "http://localhost".into(),
            trust_proxy: false,
            owner_ready: false,
            role_codes: crate::rolecodes::RoleCode::from_env(),
        };
        app.bootstrap_owner();
        app
    }

    /// Ensure the deployment has an owner.
    ///
    /// Ownership is earned exactly like the other privileged tiers: by
    /// registering with the code from the environment
    /// ([`crate::rolecodes::RoleCode::SOURCES`]). This method therefore creates
    /// nothing when `FORGEBRAIN_OWNER_CODE` is unset — an unconfigured
    /// deployment has no owner, which is safer than one with a guessable one.
    ///
    /// When the code *is* set the account is created here as well, so a fresh
    /// deployment reaches a working state without a manual registration; the
    /// code stays usable for whoever registers it instead.
    pub fn bootstrap_owner(&mut self) {
        if self.store.owner_count() > 0 {
            self.owner_ready = true;
            return;
        }
        let Some(code) = self
            .role_codes
            .iter()
            .find(|code| code.tier == Tier::Owner)
            .map(|code| code.code.clone())
        else {
            // No owner code configured: no owner. Registration with
            // `FORGEBRAIN_OWNER_CODE` is how one comes into being.
            return;
        };
        let password = code;
        let username =
            std::env::var("FORGEBRAIN_OWNER_USERNAME").unwrap_or_else(|_| "owner".into());
        let hash = crypto::hash_password(&password);
        let user = self.store.create_user(&username, &hash, Tier::Owner);
        let id = user.id;
        self.store.audit(AuditEntry {
            actor: id,
            actor_name: &username,
            action: "system.bootstrap",
            target_kind: "user",
            target: &id.to_string(),
            result: "ok",
            reason: "owner code configured",
            diff: obj! { "tier" => "owner" },
        });
        self.owner_ready = true;
    }

    /// Reload UNO rooms mirrored into the store. A damaged row is skipped.
    fn restore_uno_rooms(&mut self) {
        for value in &self.store.uno_rooms {
            if let Some(room) = UnoRoom::from_storage(value) {
                self.uno_rooms.insert(room.code.clone(), room);
            }
        }
    }

    /// Mirror live UNO rooms into the store and persist. Called after every
    /// mutation so a restart resumes the same hands and turn.
    pub fn save_uno_rooms(&mut self) {
        self.store.uno_rooms = self.uno_rooms.values().map(UnoRoom::to_storage).collect();
        let _ = self.store.save();
    }

    /// Rebuild the approval store from disk after a restart. A mirrored
    /// approval that was already approved stays approved; nothing is widened.
    fn restore_approvals(&mut self) {
        for row in &self.store.approvals {
            let status = match row.status.as_str() {
                "approved" => ApprovalStatus::Approved,
                "rejected" => ApprovalStatus::Rejected,
                "executed" => ApprovalStatus::Executed,
                "expired" => ApprovalStatus::Expired,
                // Anything unrecognised is treated as still pending: the safe
                // direction (it re-prompts the owner rather than authorising).
                _ => ApprovalStatus::Pending,
            };
            self.approvals.restore(Approval {
                id: row.id.clone(),
                tool: row.tool.clone(),
                digest: row.digest.clone(),
                arguments: row.arguments.clone(),
                requested_by: 0,
                summary: row.summary.clone(),
                status,
                expires_at: row.expires_at,
                consumed: row.status == "executed",
            });
        }
    }

    // ── Accounts ────────────────────────────────────────────

    /// Register a player. Refuses duplicates, reserved names and closed
    /// registration; the first account is always allowed (bootstrap).
    pub fn register(
        &mut self,
        username: &str,
        password: &str,
        ip: &str,
    ) -> Result<UserRow, ApiError> {
        self.register_with_code(username, password, None, ip)
    }

    /// Register with an optional role code. The code is separate from the
    /// password so a one-time code never becomes the account's login secret.
    /// Passing `None` keeps the historical path where the code itself was the
    /// password; the browser always sends the explicit field.
    pub fn register_with_code(
        &mut self,
        username: &str,
        password: &str,
        role_code: Option<&str>,
        ip: &str,
    ) -> Result<UserRow, ApiError> {
        if !self.rate.hit(&format!("register:{ip}"), 5, 600) {
            return Err(ApiError::rate_limited("слишком много попыток регистрации"));
        }
        let Some(name) = forgebrain_proto::validate_display_name(username) else {
            return Err(ApiError::bad_request(
                "имя: 2–24 символа, буквы, цифры, «_» и «-»",
            ));
        };
        let explicit_code = role_code.map(str::trim).filter(|code| !code.is_empty());
        if explicit_code.is_some_and(|code| code.chars().count() > 200) {
            return Err(ApiError::bad_request("код роли слишком длинный"));
        }
        let code = explicit_code.unwrap_or(password);
        // A role code used as the password is exempt from the floor: the player
        // did not choose it. An explicit code is separate from the password, so
        // the password must still meet the normal minimum.
        let env_tier =
            crate::rolecodes::tier_for(&self.role_codes, code, self.store.owner_count() > 0);
        let stored_code = self
            .store
            .match_role_code(code)
            .map(|row| (row.id, row.tier));
        let is_code = env_tier.is_some() || stored_code.is_some();
        if explicit_code.is_some() && !is_code {
            return Err(if self.store.has_role_code(code) {
                ApiError::conflict("код уже использован или отозван")
            } else {
                ApiError::bad_request("код роли не найден")
            });
        }
        if explicit_code.is_none() && !is_code && self.store.has_role_code(password) {
            return Err(ApiError::conflict("код уже использован или отозван"));
        }
        if (explicit_code.is_some() || !is_code) && password.chars().count() < 8 {
            return Err(ApiError::bad_request("пароль короче 8 символов"));
        }
        if password.len() > 200 {
            return Err(ApiError::bad_request("пароль слишком длинный"));
        }
        // Names that would read as a role, impersonate staff or collide with a
        // system account are refused. The list is checked case-insensitively
        // and applies to every registration path.
        const RESERVED: [&str; 12] = [
            "owner",
            "admin",
            "cheater",
            "moderator",
            "mod",
            "staff",
            "root",
            "system",
            "support",
            "forgebrain",
            "gm",
            "op",
        ];
        if RESERVED
            .iter()
            .any(|reserved| name.eq_ignore_ascii_case(reserved))
        {
            return Err(ApiError::bad_request("это имя зарезервировано"));
        }
        if self.store.user_by_name(&name).is_some() {
            return Err(ApiError::conflict("имя уже занято"));
        }
        let open = self
            .store
            .config
            .get("registration_open")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !open {
            return Err(ApiError::forbidden("регистрация закрыта"));
        }
        // A registration is born with the tier its password earns. This is the
        // only path to a privileged tier: registration has no tier parameter.
        // Environment codes win; a runtime code is consumed once.
        let (tier, spent_code) = match (env_tier, stored_code) {
            (Some(tier), _) => (tier, None),
            (None, Some((id, tier))) => (tier, Some(id)),
            (None, None) => (Tier::Player, None),
        };
        if tier == Tier::Owner && self.store.owner_count() > 0 {
            // tier_for already refuses this; the check stays as a belt and brace
            // so a future caller cannot bypass it.
            return Err(ApiError::conflict("владелец уже существует"));
        }
        let hash = crypto::hash_password(password);
        let id = self.store.create_user(&name, &hash, tier).id;
        if let Some(code_id) = spent_code {
            self.store.consume_role_code(code_id, id);
        }
        if tier == Tier::Owner {
            // The owner code is now spent: it will not promote anyone else.
            self.owner_ready = true;
        }
        let public = self.store.user(id).expect("just created").to_public_value();
        self.store.audit(AuditEntry {
            actor: id,
            actor_name: &name,
            action: "auth.register",
            target_kind: "user",
            target: &id.to_string(),
            result: "ok",
            reason: "",
            diff: Value::Null,
        });
        let _ = self.store.save();
        Ok(UserRow {
            id,
            username: public
                .get("username")
                .as_str()
                .unwrap_or_default()
                .to_string(),
            password: String::new(),
            // The stored tier, not a default: registration is how a code
            // becomes a role, and callers read this back.
            tier,
            xp: 0,
            created_at: public
                .get("created_at")
                .as_str()
                .unwrap_or_default()
                .to_string(),
            banned: false,
            muted_until: String::new(),
            last_seen: now_iso(),
            room: String::new(),
        })
    }

    /// Authenticate and open a session.
    pub fn login(
        &mut self,
        username: &str,
        password: &str,
        ip: &str,
        user_agent: &str,
    ) -> Result<(Auth, String), ApiError> {
        // Two windows: per account (credential stuffing) and per address.
        if !self.rate.hit(&format!("login:{ip}"), 20, 300) {
            return Err(ApiError::rate_limited("слишком много попыток входа"));
        }
        let account_key = format!("login-user:{}", username.to_lowercase());
        if !self.rate.hit(&account_key, 10, 300) {
            self.store.system_event(
                "security",
                "login.throttled",
                obj! { "username" => username, "ip" => ip },
            );
            return Err(ApiError::rate_limited("слишком много попыток входа"));
        }
        let Some(user) = self.store.user_by_name(username) else {
            // Same error and roughly the same work as a wrong password.
            let _ = crypto::verify_password(password, DUMMY_HASH);
            return Err(ApiError::unauthorized("неверный логин или пароль"));
        };
        if !crypto::verify_password(password, &user.password) {
            self.store.system_event(
                "security",
                "login.failed",
                obj! { "username" => username, "ip" => ip },
            );
            return Err(ApiError::unauthorized("неверный логин или пароль"));
        }
        if user.banned {
            return Err(ApiError::forbidden("аккаунт заблокирован"));
        }
        let (user_id, name, tier) = (user.id, user.username.clone(), user.tier);
        let token = self.rng.token(32);
        let token_hash = crypto::hex(&crypto::sha256(token.as_bytes()));
        self.store.add_session(&token_hash, user_id, user_agent);
        if let Some(user) = self.store.user_mut(user_id) {
            user.last_seen = now_iso();
        }
        self.counters.logins.fetch_add(1, Ordering::Relaxed);
        self.store.audit(AuditEntry {
            actor: user_id,
            actor_name: &name,
            action: "auth.login",
            target_kind: "user",
            target: &user_id.to_string(),
            result: "ok",
            reason: "",
            diff: Value::Null,
        });
        let _ = self.store.save();
        Ok((
            Auth {
                user_id,
                username: name,
                tier,
                token: token.clone(),
                csrf_ok: false,
            },
            token,
        ))
    }

    /// Resolve a session cookie.
    pub fn authenticate(&mut self, token: &str) -> Option<Auth> {
        if token.len() < 20 {
            return None;
        }
        let token_hash = crypto::hex(&crypto::sha256(token.as_bytes()));
        let (user_id, username, tier, created_at) = {
            let user = self.store.session_user(&token_hash)?;
            let row = self
                .store
                .sessions
                .iter()
                .find(|row| row.token_hash == token_hash)?;
            (
                user.id,
                user.username.clone(),
                user.tier,
                row.created_at.clone(),
            )
        };
        // Expiry.
        if let Some(created) = crate::store::parse_iso(&created_at) {
            if now_secs() - created > SESSION_TTL_SECS {
                self.store.sessions.iter_mut().for_each(|row| {
                    if row.token_hash == token_hash {
                        row.revoked = true;
                    }
                });
                return None;
            }
        }
        for row in &mut self.store.sessions {
            if row.token_hash == token_hash {
                row.last_seen = now_iso();
            }
        }
        Some(Auth {
            user_id,
            username,
            tier,
            token: token.to_string(),
            csrf_ok: false,
        })
    }

    /// Revoke a single session.
    pub fn logout(&mut self, auth: &Auth) {
        let token_hash = crypto::hex(&crypto::sha256(auth.token.as_bytes()));
        let mut revoked = 0;
        for row in &mut self.store.sessions {
            if row.token_hash == token_hash && !row.revoked {
                row.revoked = true;
                revoked += 1;
            }
        }
        self.store.audit(AuditEntry {
            actor: auth.user_id,
            actor_name: &auth.username,
            action: "auth.logout",
            target_kind: "session",
            target: &auth.user_id.to_string(),
            result: "ok",
            reason: &format!("{revoked} session revoked"),
            diff: Value::Null,
        });
        let _ = self.store.save();
    }

    // ── Audit ───────────────────────────────────────────────

    /// Record a denied capability check.
    pub fn audit_denied(
        &mut self,
        auth: &Auth,
        action: &str,
        target: &str,
        capability: Capability,
    ) {
        self.counters.denied.fetch_add(1, Ordering::Relaxed);
        self.store.audit(AuditEntry {
            actor: auth.user_id,
            actor_name: &auth.username,
            action,
            target_kind: "capability",
            target,
            result: "denied",
            reason: &format!("missing {}", capability.as_str()),
            diff: obj! { "capability" => capability.as_str(), "tier" => auth.tier.as_str() },
        });
    }

    /// Record a successful privileged action.
    pub fn audit_ok(&mut self, auth: &Auth, action: &str, kind: &str, target: &str, diff: Value) {
        self.store.audit(AuditEntry {
            actor: auth.user_id,
            actor_name: &auth.username,
            action,
            target_kind: kind,
            target,
            result: "ok",
            reason: "",
            diff,
        });
    }

    // ── Diagnostics ─────────────────────────────────────────

    /// Health payload.
    pub fn health(&self) -> Value {
        obj! {
            "status" => "ok",
            "uptime_secs" => now_secs() - self.started_at,
            "rooms" => self.rooms.len(),
            "schema" => self.store.version,
            "version" => env!("CARGO_PKG_VERSION"),
        }
    }

    /// Aggregate numbers for the owner overview and the admin panel.
    pub fn metrics(&self) -> Value {
        let online: usize = self
            .rooms
            .values()
            .map(|room| {
                room.members
                    .values()
                    .filter(|member| member.is_live())
                    .count()
            })
            .sum();
        let playing = self
            .rooms
            .values()
            .filter(|room| room.session.phase != forgebrain_game::Phase::Lobby)
            .count();
        let pending_applications = self
            .store
            .applications
            .iter()
            .filter(|row| row.status == "pending")
            .count();
        let open_approvals = self
            .store
            .approvals
            .iter()
            .filter(|row| row.status == "pending")
            .count();
        obj! {
            "online" => online,
            "rooms" => self.rooms.len(),
            "playing" => playing,
            "users" => self.store.users.len(),
            "signups_24h" => self.recent_signups(86_400),
            "sessions" => self.store.sessions.iter().filter(|row| !row.revoked).count(),
            "applications" => pending_applications,
            "approvals" => open_approvals,
            "audit_rows" => self.store.audit.len(),
            "tools" => forgebrain_operator::TOOLS.len(),
            "counters" => self.counters.to_value(),
            "world_paused" => self.world_paused,
            "uptime_secs" => now_secs() - self.started_at,
            "load" => arr![load_average().0, load_average().1, load_average().2],
            "ai" => obj! {
                "provider" => self.store.config.get("ai_provider").cloned().unwrap_or(Value::Null),
                "pending_approvals" => open_approvals,
                "tool_calls" => self.counters.tool_calls.load(Ordering::Relaxed),
            },
            "db" => obj! {
                "schema" => self.store.version,
                "path" => self.store.path().map(|path| path.display().to_string()).unwrap_or_else(|| "memory".into()),
                "bytes" => self.store.path().and_then(|path| std::fs::metadata(path).ok()).map(|meta| meta.len()).unwrap_or(0),
                "users" => self.store.users.len(),
                "audit" => self.store.audit.len(),
            },
        }
    }

    fn recent_signups(&self, window: i64) -> usize {
        let now = now_secs();
        self.store
            .users
            .iter()
            .filter(|user| {
                crate::store::parse_iso(&user.created_at)
                    .map(|at| now - at <= window)
                    .unwrap_or(false)
            })
            .count()
    }

    /// Recent audit rows for the dashboard.
    pub fn recent_actions(&self, limit: usize) -> Value {
        Value::Array(
            self.store
                .audit_page(None, None, limit)
                .into_iter()
                .map(|row| row.to_value())
                .collect(),
        )
    }

    /// The system page payload.
    pub fn system_status(&self) -> Value {
        let (load1, load5, load15) = load_average();
        obj! {
            "pid" => std::process::id(),
            "uptime_secs" => now_secs() - self.started_at,
            "threads" => std::thread::available_parallelism().map(|value| value.get()).unwrap_or(1),
            "load_1" => load1,
            "load_5" => load5,
            "load_15" => load15,
            "memory" => memory_usage(),
            "counters" => self.counters.to_value(),
            "world_paused" => self.world_paused,
            "config" => Value::Object(self.store.config.clone()),
            "recent_events" => arr![Value::Array(self.store.system_events.iter().rev().take(40).cloned().collect())].at(0).clone(),
            "build" => obj! {
                "version" => env!("CARGO_PKG_VERSION"),
                "profile" => if cfg!(debug_assertions) { "debug" } else { "release" },
                "target" => format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
            },
        }
    }

    /// Set a configuration key, returning the previous value.
    pub fn set_config(&mut self, key: &str, value: Value) -> Option<Value> {
        // The readers of these keys compare against a concrete type, so a
        // string smuggled in from a console form would silently do nothing
        // ("true" is not `true`). Coerce to the key's declared shape.
        let value = coerce_config(key, value);
        self.store.config.insert(key.to_string(), value)
    }
}

/// Config keys whose readers expect a boolean.
const BOOLEAN_CONFIG: [&str; 4] = [
    "maintenance",
    "registration_open",
    "chat_enabled",
    "owner_ghost_default",
];

/// The value a key really stores, given what a caller sent.
fn coerce_config(key: &str, value: Value) -> Value {
    if BOOLEAN_CONFIG.contains(&key) {
        if let Some(flag) = value.as_bool() {
            return Value::Bool(flag);
        }
        if let Some(text) = value.as_str() {
            return match text.trim().to_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => Value::Bool(true),
                "false" | "off" | "no" | "0" => Value::Bool(false),
                _ => Value::Bool(false),
            };
        }
        if let Some(number) = value.as_i64() {
            return Value::Bool(number != 0);
        }
        return Value::Bool(false);
    }
    if key == "rate_limit_per_minute" {
        if let Some(number) = value.as_i64() {
            return Value::from(number);
        }
        if let Some(text) = value.as_str() {
            if let Ok(number) = text.trim().parse::<i64>() {
                return Value::from(number);
            }
        }
        // An unparseable limit keeps the safe default rather than turning the
        // limiter off.
        return Value::from(240);
    }
    value
}

fn load_average() -> (f64, f64, f64) {
    // Linux exposes the values in /proc/loadavg; other platforms get zeros
    // rather than invented numbers.
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let mut parts = text.split_whitespace();
    let parse = |value: Option<&str>| {
        value
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    (
        parse(parts.next()),
        parse(parts.next()),
        parse(parts.next()),
    )
}

fn memory_usage() -> Value {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut rss_kb = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss_kb = rest
                .trim()
                .trim_end_matches(" kB")
                .trim()
                .parse::<u64>()
                .unwrap_or(0);
        }
    }
    obj! { "rss_kb" => rss_kb }
}

/// A pre-computed hash used to equalise timing for unknown accounts.
const DUMMY_HASH: &str =
    "pbkdf2-sha256$120000$00000000000000000000000000000000$0000000000000000000000000000000000000000000000000000000000000000";

/// An error with an HTTP status and a stable machine code.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    /// HTTP status.
    pub status: u16,
    /// Stable machine-readable code.
    pub code: &'static str,
    /// Message safe to show a user.
    pub message: String,
}

impl ApiError {
    /// 400.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "bad_request",
            message: message.into(),
        }
    }

    /// 401.
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: 401,
            code: "unauthorized",
            message: message.into(),
        }
    }

    /// 403.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: 403,
            code: "forbidden",
            message: message.into(),
        }
    }

    /// 404.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: 404,
            code: "not_found",
            message: message.into(),
        }
    }

    /// 409.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: 409,
            code: "conflict",
            message: message.into(),
        }
    }

    /// 422.
    pub fn unprocessable(message: impl Into<String>) -> Self {
        Self {
            status: 422,
            code: "unprocessable",
            message: message.into(),
        }
    }

    /// 429.
    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self {
            status: 429,
            code: "rate_limited",
            message: message.into(),
        }
    }

    /// 503.
    pub fn service_unavailable(message: impl Into<String>) -> Self {
        Self {
            status: 503,
            code: "maintenance",
            message: message.into(),
        }
    }

    /// 500.
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: 500,
            code: "internal",
            message: message.into(),
        }
    }

    /// Wire form: `{ "error": { "code", "message" } }`.
    pub fn to_value(&self) -> Value {
        obj! {
            "error" => obj! {
                "code" => self.code,
                "message" => self.message.clone(),
            },
        }
    }
}

impl From<forgebrain_permissions::PermissionError> for ApiError {
    fn from(error: forgebrain_permissions::PermissionError) -> Self {
        Self {
            status: 403,
            code: "forbidden",
            message: error.public_message().to_string(),
        }
    }
}

#[cfg(test)]
impl App {
    /// A deep-enough copy for tests that need two independent stores.
    fn clone_for_test(&self) -> App {
        App {
            store: Store::from_value(&self.store.to_value()),
            rooms: BTreeMap::new(),
            uno_rooms: BTreeMap::new(),
            approvals: ApprovalStore::new(),
            operator: Operator::new(),
            rng: Rng::seeded(9),
            started_at: self.started_at,
            counters: Counters::default(),
            rate: RateLimiter::default(),
            content_root: self.content_root.clone(),
            world_paused: false,
            base_url: self.base_url.clone(),
            trust_proxy: self.trust_proxy,
            owner_ready: false,
            role_codes: self.role_codes.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::in_memory(std::env::temp_dir())
    }

    /// An app whose role codes are set explicitly, so no test depends on the
    /// ambient environment.
    fn app_with(codes: Vec<crate::rolecodes::RoleCode>) -> App {
        let mut app = App::in_memory(std::env::temp_dir());
        app.store.users.clear();
        app.store.sessions.clear();
        app.owner_ready = false;
        app.role_codes = codes;
        app
    }

    #[test]
    fn the_owner_comes_from_the_configured_code() {
        let code = crate::rolecodes::RoleCode::new("owner-code-1234", Tier::Owner).unwrap();
        let mut app = app_with(vec![code]);
        assert_eq!(app.store.owner_count(), 0, "no code, no owner");
        app.bootstrap_owner();
        assert_eq!(app.store.owner_count(), 1);
        // A second bootstrap does nothing.
        app.bootstrap_owner();
        assert_eq!(app.store.owner_count(), 1);
        let owner = app
            .store
            .users
            .iter()
            .find(|user| user.tier == Tier::Owner)
            .expect("owner");
        assert_eq!(
            owner.username,
            std::env::var("FORGEBRAIN_OWNER_USERNAME").unwrap_or_else(|_| "owner".into())
        );
    }

    #[test]
    fn an_unconfigured_deployment_has_no_owner() {
        let mut app = app_with(Vec::new());
        app.bootstrap_owner();
        assert_eq!(app.store.owner_count(), 0);
        assert!(!app.owner_ready);
    }

    #[test]
    fn the_owner_code_is_never_stored_in_clear() {
        let code = crate::rolecodes::RoleCode::new("owner-code-1234", Tier::Owner).unwrap();
        let mut app = app_with(vec![code]);
        app.bootstrap_owner();
        let stored = app.store.users.first().expect("owner").password.clone();
        assert!(stored.starts_with("pbkdf2-sha256$"));
        // The stored bytes are a hash, not the code.
        assert!(!stored.contains("owner-code-1234"));
        assert!(!crypto::verify_password("x", &stored));
        // It still verifies the code it came from, so the owner can log in.
        assert!(crypto::verify_password("owner-code-1234", &stored));
        // Every stored hash is salted, so two apps never share one.
        let mut other = app.clone_for_test();
        other.store.users.clear();
        other.owner_ready = false;
        other.bootstrap_owner();
        assert_ne!(stored, other.store.users[0].password);
    }

    #[test]
    fn registering_with_a_code_earns_its_tier() {
        let codes = vec![
            crate::rolecodes::RoleCode::new("owner-code-1234", Tier::Owner).unwrap(),
            crate::rolecodes::RoleCode::new("admin-code-1234", Tier::Admin).unwrap(),
            crate::rolecodes::RoleCode::new("cheater-code-1234", Tier::Cheater).unwrap(),
        ];
        let mut app = app_with(codes);
        let plain = app
            .register("anna", "ordinary-password", "1.0.0.1")
            .expect("plain registration");
        assert_eq!(plain.tier, Tier::Player);

        let cheater = app
            .register("bob", "cheater-code-1234", "1.0.0.2")
            .expect("cheater registration");
        assert_eq!(cheater.tier, Tier::Cheater);

        let admin = app
            .register("carol", "admin-code-1234", "1.0.0.3")
            .expect("admin registration");
        assert_eq!(admin.tier, Tier::Admin);

        assert_eq!(app.store.owner_count(), 0, "the owner code was not used");
        let owner = app
            .register("dave", "owner-code-1234", "1.0.0.4")
            .expect("owner registration");
        assert_eq!(owner.tier, Tier::Owner);
        assert!(app.owner_ready);
    }

    #[test]
    fn the_owner_code_cannot_mint_a_second_owner() {
        let codes = vec![crate::rolecodes::RoleCode::new("owner-code-1234", Tier::Owner).unwrap()];
        let mut app = app_with(codes);
        app.bootstrap_owner();
        assert_eq!(app.store.owner_count(), 1);
        // Someone else registers with the same code: no second owner.
        let second = app
            .register("mallory", "owner-code-1234", "6.6.6.6")
            .expect("registration still succeeds");
        assert_eq!(second.tier, Tier::Player);
        assert_eq!(app.store.owner_count(), 1);
    }

    #[test]
    fn a_short_code_is_not_a_privilege() {
        // `RoleCode::new` refuses it, so a two-character "owner code" in the
        // environment cannot exist in the first place.
        assert!(crate::rolecodes::RoleCode::new("ab", Tier::Owner).is_none());
    }

    #[test]
    fn a_code_bypasses_the_password_floor_but_a_short_password_does_not() {
        let codes = vec![crate::rolecodes::RoleCode::new("admin-code-1234", Tier::Admin).unwrap()];
        let mut app = app_with(codes);
        // "short" is under eight characters and is not a code.
        assert!(app.register("eve", "short", "7.7.7.7").is_err());
        // The code itself is longer than eight, so this only proves it passes
        // the floor it never reaches; what matters is that it is accepted.
        assert!(app.register("frank", "admin-code-1234", "7.7.7.8").is_ok());
    }

    #[test]
    fn registration_validates_names_and_passwords() {
        let mut app = app();
        // A distinct address per attempt: the per-address limiter is tested
        // separately and must not mask a validation failure here.
        let mut ip = 0;
        let mut next_ip = || {
            ip += 1;
            format!("10.1.0.{ip}")
        };
        for bad in [
            "",
            "a",
            "a".repeat(40).as_str(),
            "bad name!",
            "two words",
            "<x>",
        ] {
            assert!(
                app.register(bad, "longenough", &next_ip()).is_err(),
                "{bad}"
            );
        }
        assert!(app.register("ann", "short", &next_ip()).is_err());
        assert!(app.register("owner", "longenough", &next_ip()).is_err());
        assert!(app.register("player", "longenough", &next_ip()).is_ok());
        assert!(matches!(
            app.register("player", "longenough", &next_ip()),
            Err(ApiError { status: 400, .. }) | Err(ApiError { status: 409, .. })
        ));
    }

    #[test]
    fn nobody_can_register_a_hidden_tier() {
        let mut app = app();
        // The only path to a hidden tier is the Owner's decision endpoint, so
        // registration has no tier parameter at all; a duplicate attempt with
        // a tier-like name is refused by the reserved-name list.
        for name in ["admin", "cheater", "moderator", "staff"] {
            let result = app.register(name, "longenough", "2.2.2.2");
            assert!(result.is_err(), "{name} was registrable");
        }
    }

    #[test]
    fn login_opens_a_session_that_resolves_and_expires_on_revocation() {
        let mut app = app();
        app.register("ann", "longenough", "3.3.3.3")
            .expect("register");
        let (auth, token) = app
            .login("ann", "longenough", "3.3.3.3", "test")
            .expect("login");
        assert_eq!(auth.tier, Tier::Player);
        assert!(app.authenticate(&token).is_some());
        app.logout(&auth);
        assert!(app.authenticate(&token).is_none());
        // Wrong password is a 401, not a leak of whether the account exists.
        let missing = app
            .login("nobody", "longenough", "3.3.3.3", "test")
            .unwrap_err();
        let wrong = app
            .login("ann", "wrongpassword", "3.3.3.3", "test")
            .unwrap_err();
        assert_eq!(missing.status, 401);
        assert_eq!(wrong.status, 401);
        assert_eq!(missing.message, wrong.message);
    }

    #[test]
    fn login_is_rate_limited_per_account() {
        let mut app = app();
        app.register("ann", "longenough", "4.4.4.4")
            .expect("register");
        let mut limited = false;
        for attempt in 0..25 {
            if app
                .login("ann", "wrongpassword", &format!("10.0.0.{attempt}"), "test")
                .is_err_and(|error| error.status == 429)
            {
                limited = true;
                break;
            }
        }
        assert!(limited, "credential stuffing must be throttled");
    }

    #[test]
    fn registration_is_throttled_per_address() {
        let mut app = app();
        let mut limited = false;
        for attempt in 0..10 {
            let name = format!("user{attempt}");
            if app
                .register(&name, "longenough", "9.9.9.9")
                .is_err_and(|error| error.status == 429)
            {
                limited = true;
                break;
            }
        }
        assert!(limited);
    }

    #[test]
    fn the_rate_limiter_forgets_old_hits() {
        let mut limiter = RateLimiter::default();
        for _ in 0..3 {
            assert!(limiter.hit("k", 3, 60));
        }
        assert!(!limiter.hit("k", 3, 60));
        assert_eq!(limiter.remaining("k", 3, 60), 0);
        // A different key is independent.
        assert!(limiter.hit("other", 3, 60));
    }

    #[test]
    fn metrics_report_real_counts_and_never_invent_load() {
        let mut app = app();
        app.register("ann", "longenough", "5.5.5.5")
            .expect("register");
        let metrics = app.metrics();
        assert_eq!(metrics.get("users").as_u64(), Some(2));
        assert_eq!(metrics.get("rooms").as_u64(), Some(0));
        let (load1, _, _) = load_average();
        assert!(load1 >= 0.0);
        assert_eq!(
            metrics.get("load").at(0).as_f64(),
            Some(load1),
            "load must be measured, not made up"
        );
        assert!(app.health().get("uptime_secs").as_i64().unwrap_or(-1) >= 0);
        let system = app.system_status();
        assert_eq!(
            system.get("pid").as_u64(),
            Some(u64::from(std::process::id()))
        );
        assert!(system.get("build").get("target").as_str().is_some());
    }

    #[test]
    fn a_denied_capability_is_counted_and_audited() {
        let mut app = app();
        app.register("ann", "longenough", "6.6.6.6")
            .expect("register");
        let (auth, _) = app
            .login("ann", "longenough", "6.6.6.6", "test")
            .expect("login");
        app.audit_denied(&auth, "admin.users.read", "users", Capability::UsersRead);
        assert_eq!(app.counters.denied.load(Ordering::Relaxed), 1);
        let row = app.store.audit.last().expect("row");
        assert_eq!(row.result, "denied");
        assert_eq!(row.diff.get("capability").as_str(), Some("users.read"));
    }

    #[test]
    fn config_is_written_and_read_back() {
        let mut app = app();
        let previous = app.set_config("chat_enabled", Value::Bool(false));
        assert_eq!(previous, Some(Value::Bool(true)));
        assert_eq!(app.set_config("new_flag", Value::Bool(false)), None);
        assert_eq!(
            app.store.config.get("chat_enabled"),
            Some(&Value::Bool(false))
        );
    }
}
