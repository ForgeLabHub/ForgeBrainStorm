//! Persistence.
//!
//! The production target in the design is PostgreSQL (the `crates/storage`
//! crate holds the sqlx queries), but this sandbox has neither crates.io nor a
//! database server. The runtime therefore stores its relational state in a
//! single JSON document with a schema version, written atomically through a
//! temporary file and `rename(2)`.
//!
//! The document is a *table store*: every collection below corresponds one to
//! one with a migration in `migrations/`, and the accessors are shaped like the
//! rows a SQL backend would return. Nothing in the rest of the server knows how
//! rows are stored, so swapping this module for the sqlx implementation is a
//! contained change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forgebrain_json::{obj, Value};
use forgebrain_permissions::Tier;

/// Current schema version of the document on disk.
pub const SCHEMA_VERSION: i64 = 10;

/// A stored account.
#[derive(Debug, Clone, PartialEq)]
pub struct UserRow {
    /// Primary key.
    pub id: i64,
    /// Unique handle, lowercased for lookup.
    pub username: String,
    /// Password hash (`pbkdf2-sha256$…`).
    pub password: String,
    /// Absolute tier. Never rendered publicly.
    pub tier: Tier,
    /// XP total.
    pub xp: i64,
    /// ISO-8601 creation time.
    pub created_at: String,
    /// Banned flag.
    pub banned: bool,
    /// Muted-until, ISO-8601 or empty.
    pub muted_until: String,
    /// Last seen, ISO-8601.
    pub last_seen: String,
    /// Room code the account is currently in, empty when idle.
    pub room: String,
}

impl UserRow {
    /// The only representation a player may ever see.
    pub fn to_public_value(&self) -> Value {
        obj! {
            "id" => self.id,
            "username" => self.username.clone(),
            "xp" => self.xp,
            "banned" => self.banned,
            "muted" => !self.muted_until.is_empty(),
            "created_at" => self.created_at.clone(),
            "last_seen" => self.last_seen.clone(),
            "role" => forgebrain_permissions::public_role_name(self.tier),
        }
    }

    /// The staff representation (admin+ only, via a capability-checked route).
    pub fn to_admin_value(&self) -> Value {
        let mut value = self.to_public_value();
        value.set("tier", Value::from(self.tier.as_str()));
        value.set(
            "capabilities",
            Value::Array(
                self.tier
                    .capabilities()
                    .into_iter()
                    .map(|capability| Value::from(capability.as_str()))
                    .collect(),
            ),
        );
        value
    }
}

/// A runtime role code. The plaintext exists only in the response that created
/// it; the store keeps a PBKDF2 hash and the usage/revocation metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct RoleCodeRow {
    /// Primary key.
    pub id: i64,
    /// `admin` or `cheater` — never `owner`.
    pub tier: Tier,
    /// Operator-facing label.
    pub label: String,
    /// PBKDF2 hash of the code.
    pub hash: String,
    /// When it was created.
    pub created_at: String,
    /// Who created it.
    pub created_by: i64,
    /// Account that spent the code, `0` while unused.
    pub used_by: i64,
    /// When it was spent.
    pub used_at: String,
    /// Revoked by the owner?
    pub revoked: bool,
}

impl RoleCodeRow {
    /// Public metadata: never includes the hash.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.id,
            "tier" => self.tier.as_str(),
            "label" => self.label.clone(),
            "created_at" => self.created_at.clone(),
            "created_by" => self.created_by,
            "used_by" => self.used_by,
            "used_at" => self.used_at.clone(),
            "revoked" => self.revoked,
        }
    }

    /// Storage form, including the hash.
    pub fn storage_value(&self) -> Value {
        let mut value = self.to_value();
        value.set("hash", Value::from(self.hash.clone()));
        value
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            id: value.get("id").as_i64()?,
            tier: Tier::parse(value.get("tier").as_str()?).filter(|tier| *tier != Tier::Owner)?,
            label: value.get("label").as_str().unwrap_or_default().to_string(),
            hash: value.get("hash").as_str()?.to_string(),
            created_at: value
                .get("created_at")
                .as_str()
                .unwrap_or_default()
                .to_string(),
            created_by: value.get("created_by").as_i64().unwrap_or_default(),
            used_by: value.get("used_by").as_i64().unwrap_or_default(),
            used_at: value
                .get("used_at")
                .as_str()
                .unwrap_or_default()
                .to_string(),
            revoked: value.get("revoked").as_bool().unwrap_or(false),
        })
    }
}

/// A role application.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplicationRow {
    /// Primary key.
    pub id: i64,
    /// Applicant account id.
    pub user_id: i64,
    /// Applicant handle captured at submission time.
    pub username: String,
    /// Reason text.
    pub reason: String,
    /// Tier the applicant asked for: `cheater` or `admin`.
    pub requested_role: String,
    /// `pending` | `approved` | `rejected` | `revoked`.
    pub status: String,
    /// Owner's note.
    pub note: String,
    /// Reviewer account id, 0 while pending.
    pub reviewed_by: i64,
    /// Submitted at.
    pub created_at: String,
    /// Decided at.
    pub decided_at: String,
}

impl ApplicationRow {
    /// Wire form.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.id,
            "user_id" => self.user_id,
            "username" => self.username.clone(),
            "reason" => self.reason.clone(),
            "requested_role" => self.requested_role.clone(),
            "status" => self.status.clone(),
            "note" => self.note.clone(),
            "created_at" => self.created_at.clone(),
            "decided_at" => self.decided_at.clone(),
        }
    }
}

impl std::fmt::Display for ApplicationRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "application#{} {} {}",
            self.id, self.username, self.status
        )
    }
}
/// One audit row to append. Built with struct-literal syntax so a caller
/// cannot swap two same-typed arguments by accident.
pub struct AuditEntry<'a> {
    /// Numeric id of the account that acted (`0` for system events).
    pub actor: i64,
    /// Display name of the actor at the time of the action.
    pub actor_name: &'a str,
    /// Dotted action code, e.g. `room.pause` or `auth.login`.
    pub action: &'a str,
    /// What kind of thing the action touched: `room`, `user`, `session`, …
    pub target_kind: &'a str,
    /// Identifier of the target.
    pub target: &'a str,
    /// `ok`, `denied`, `error`, …
    pub result: &'a str,
    /// Why it happened, in the actor's words. Truncated to 400 chars.
    pub reason: &'a str,
    /// Structured before/after payload.
    pub diff: Value,
}

/// An audit record. Append-only.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditRow {
    /// Primary key.
    pub id: i64,
    /// ISO-8601 timestamp.
    pub at: String,
    /// Acting account id (0 for anonymous/system).
    pub actor: i64,
    /// Acting handle.
    pub actor_name: String,
    /// Dotted action name, e.g. `room.pause`.
    pub action: String,
    /// Kind of the target, e.g. `user`, `room`, `application`.
    pub target_kind: String,
    /// Target identifier.
    pub target: String,
    /// `ok` | `denied` | `error`.
    pub result: String,
    /// Human-readable reason.
    pub reason: String,
    /// Structured diff of what changed.
    pub diff: Value,
}

impl AuditRow {
    /// Wire form.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.id,
            "at" => self.at.clone(),
            "actor" => self.actor,
            "actor_name" => self.actor_name.clone(),
            "action" => self.action.clone(),
            "target_kind" => self.target_kind.clone(),
            "target" => self.target.clone(),
            "result" => self.result.clone(),
            "reason" => self.reason.clone(),
            "diff" => self.diff.clone(),
        }
    }
}

/// A login session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    /// Hashed token; the raw token is only in the cookie.
    pub token_hash: String,
    /// Owning account.
    pub user_id: i64,
    /// Created at.
    pub created_at: String,
    /// Last used at.
    pub last_seen: String,
    /// Client label.
    pub user_agent: String,
    /// Set when revoked.
    pub revoked: bool,
}

/// One AI operator conversation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AiSessionRow {
    /// Primary key.
    pub id: String,
    /// Owner account that opened it.
    pub user_id: i64,
    /// Goal text.
    pub goal: String,
    /// Created at.
    pub created_at: String,
    /// Tool calls made in this session, in order.
    pub calls: Vec<AiCallRow>,
}

/// One tool call inside an AI session.
#[derive(Debug, Clone, PartialEq)]
pub struct AiCallRow {
    /// Tool name.
    pub tool: String,
    /// Arguments as sent.
    pub arguments: Value,
    /// `auto` | `pending` | `approved` | `rejected` | `executed` | `failed`.
    pub status: String,
    /// Result or error text.
    pub result: String,
    /// Approval id, when one was needed.
    pub approval_id: String,
    /// When it happened.
    pub at: String,
}

/// A code checkpoint recorded by the editor.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointRow {
    /// Primary key.
    pub id: i64,
    /// Account that made it.
    pub user_id: i64,
    /// Label.
    pub label: String,
    /// Files snapshot (path → content).
    pub files: BTreeMap<String, String>,
    /// Created at.
    pub created_at: String,
}

/// A pending or decided approval, mirrored so it survives a restart.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalRow {
    /// Approval id.
    pub id: String,
    /// Tool name.
    pub tool: String,
    /// Canonical digest of the arguments the owner approved.
    pub digest: String,
    /// Arguments.
    pub arguments: Value,
    /// Owner-visible summary.
    pub summary: String,
    /// `pending` | `approved` | `rejected` | `consumed` | `expired`.
    pub status: String,
    /// Created at (unix seconds).
    pub created_at: i64,
    /// Expiry (unix seconds).
    pub expires_at: i64,
    /// Owning AI session.
    pub ai_session: String,
}

impl ApprovalRow {
    /// Wire form.
    pub fn to_value(&self) -> Value {
        obj! {
            "id" => self.id.clone(),
            "tool" => self.tool.clone(),
            "digest" => self.digest.clone(),
            "arguments" => self.arguments.clone(),
            "summary" => self.summary.clone(),
            "status" => self.status.clone(),
            "created_at" => self.created_at,
            "expires_at" => self.expires_at,
        }
    }
}

/// The whole document.
#[derive(Debug, Clone)]
pub struct Store {
    /// Schema version on disk.
    pub version: i64,
    /// Accounts.
    pub users: Vec<UserRow>,
    /// Login sessions.
    pub sessions: Vec<SessionRow>,
    /// Applications.
    pub applications: Vec<ApplicationRow>,
    /// One-time role codes.
    pub role_codes: Vec<RoleCodeRow>,
    /// Audit log.
    pub audit: Vec<AuditRow>,
    /// AI sessions.
    pub ai_sessions: Vec<AiSessionRow>,
    /// Approvals.
    pub approvals: Vec<ApprovalRow>,
    /// Code checkpoints.
    pub checkpoints: Vec<CheckpointRow>,
    /// Runtime configuration (feature flags, AI provider, limits).
    pub config: BTreeMap<String, Value>,
    /// The last chat messages seen, for moderation history.
    pub chat_log: Vec<Value>,
    /// System events (startup, shutdown, migrations, errors).
    pub system_events: Vec<Value>,
    /// Finished UNO matches, newest last.
    pub uno_matches: Vec<Value>,
    /// Live UNO rooms, mirrored so a restart can resume them.
    pub uno_rooms: Vec<Value>,
    /// Next id per collection.
    next_ids: BTreeMap<String, i64>,
    /// Where this document was loaded from, empty for an in-memory store.
    path: Option<PathBuf>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    /// An empty in-memory store.
    pub fn new() -> Self {
        Self {
            version: SCHEMA_VERSION,
            users: Vec::new(),
            sessions: Vec::new(),
            applications: Vec::new(),
            role_codes: Vec::new(),
            audit: Vec::new(),
            ai_sessions: Vec::new(),
            approvals: Vec::new(),
            checkpoints: Vec::new(),
            config: BTreeMap::new(),
            chat_log: Vec::new(),
            system_events: Vec::new(),
            uno_matches: Vec::new(),
            uno_rooms: Vec::new(),
            next_ids: BTreeMap::new(),
            path: None,
        }
    }

    /// Load from disk, or create a new document (a missing file is not an
    /// error: it means a fresh install).
    pub fn open(path: impl Into<PathBuf>) -> std::io::Result<Self> {
        let path = path.into();
        if !path.exists() {
            let mut store = Self::new();
            store.path = Some(path);
            store.seed_defaults();
            return Ok(store);
        }
        let text = std::fs::read_to_string(&path)?;
        let value = Value::parse(&text).map_err(|error| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{}: {}", path.display(), error),
            )
        })?;
        let mut store = Self::from_value(&value);
        store.path = Some(path);
        store.migrate();
        Ok(store)
    }

    /// Persist atomically.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let text = self.to_value().to_pretty();
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, text.as_bytes())?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    }

    /// The file this store writes to.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Initial content for a fresh install: the owner account and the flags.
    fn seed_defaults(&mut self) {
        self.config
            .insert("registration_open".into(), Value::Bool(true));
        self.config
            .insert("owner_ghost_default".into(), Value::Bool(false));
        self.config
            .insert("ai_provider".into(), Value::from("local-heuristic"));
        self.config
            .insert("rate_limit_per_minute".into(), Value::from(240));
        self.config.insert("chat_enabled".into(), Value::Bool(true));
        self.config.insert("maintenance".into(), Value::Bool(false));
        self.system_event(
            "system",
            "store.created",
            obj! { "schema" => SCHEMA_VERSION },
        );
    }

    /// Bring an older document forward. Migrations are additive: nothing is
    /// dropped, so an older file keeps every row it had.
    pub fn migrate(&mut self) {
        let from = self.version;
        if self.version < 8 {
            if !self.config.contains_key("chat_enabled") {
                self.config.insert("chat_enabled".into(), Value::Bool(true));
            }
            if !self.config.contains_key("maintenance") {
                self.config.insert("maintenance".into(), Value::Bool(false));
            }
        }
        // Schema 9 adds the UNO match history and the live-room mirror. Both
        // start empty on an older document, so nothing is lost.
        if self.version < 9 && self.uno_matches.is_empty() {
            self.uno_matches.clear();
        }
        // Schema 10 adds runtime role codes; an older document starts empty.
        // Tier values written before `owner` existed are upgraded by name.
        for user in &mut self.users {
            if user.tier == Tier::Player && user.username.eq_ignore_ascii_case("owner") {
                user.tier = Tier::Owner;
            }
        }
        self.version = SCHEMA_VERSION;
        if from != SCHEMA_VERSION {
            self.system_event(
                "system",
                "store.migrated",
                obj! { "from" => from, "to" => SCHEMA_VERSION },
            );
        }
    }

    /// Append a finished UNO match to the history and persist the document.
    pub fn record_uno_match(
        &mut self,
        room: &str,
        winner: Option<i64>,
        players: &[(i64, String)],
        turns: u64,
    ) {
        let row = obj! {
            "room" => room,
            "winner" => winner.map(Value::from).unwrap_or(Value::Null),
            "players" => Value::Array(players.iter().map(|(id, name)| obj! {
                "id" => *id,
                "name" => name.clone(),
            }).collect()),
            "turns" => turns,
            "finished_at" => now_iso(),
        };
        self.uno_matches.push(row);
        // Keep the tail bounded; the history is for operators, not analytics.
        if self.uno_matches.len() > 500 {
            let excess = self.uno_matches.len() - 500;
            self.uno_matches.drain(0..excess);
        }
        let _ = self.save();
    }

    // ── Ids ─────────────────────────────────────────────────

    fn next_id(&mut self, table: &str) -> i64 {
        let entry = self.next_ids.entry(table.to_string()).or_insert(1);
        let id = *entry;
        *entry += 1;
        id
    }

    // ── Users ───────────────────────────────────────────────

    /// Insert an account.
    pub fn create_user(&mut self, username: &str, password_hash: &str, tier: Tier) -> &UserRow {
        let now = now_iso();
        let id = self.next_id("users");
        self.users.push(UserRow {
            id,
            username: username.to_string(),
            password: password_hash.to_string(),
            tier,
            xp: 0,
            created_at: now.clone(),
            banned: false,
            muted_until: String::new(),
            last_seen: now,
            room: String::new(),
        });
        self.users.last().expect("just pushed")
    }

    /// Find by handle (case-insensitive).
    pub fn user_by_name(&self, username: &str) -> Option<&UserRow> {
        self.users
            .iter()
            .find(|user| user.username.eq_ignore_ascii_case(username))
    }

    /// Find by id.
    pub fn user(&self, id: i64) -> Option<&UserRow> {
        self.users.iter().find(|user| user.id == id)
    }

    /// Mutable find by id.
    pub fn user_mut(&mut self, id: i64) -> Option<&mut UserRow> {
        self.users.iter_mut().find(|user| user.id == id)
    }

    /// How many owners exist (the last one cannot be demoted).
    pub fn owner_count(&self) -> usize {
        self.users
            .iter()
            .filter(|user| user.tier == Tier::Owner)
            .count()
    }

    // ── Role codes ──────────────────────────────────────────

    /// Create a one-time code row. The caller hashes the plaintext and keeps
    /// it only long enough to show it once.
    pub fn create_role_code(
        &mut self,
        tier: Tier,
        label: &str,
        hash: &str,
        created_by: i64,
    ) -> &RoleCodeRow {
        let id = self.next_id("role_codes");
        self.role_codes.push(RoleCodeRow {
            id,
            tier,
            label: label.chars().take(80).collect(),
            hash: hash.to_string(),
            created_at: now_iso(),
            created_by,
            used_by: 0,
            used_at: String::new(),
            revoked: false,
        });
        self.role_codes.last().expect("just pushed")
    }

    /// Find an unused, unrevoked code that matches `candidate`. Codes are
    /// compared by hash, so the store never holds the plaintext.
    pub fn match_role_code(&self, candidate: &str) -> Option<&RoleCodeRow> {
        self.role_codes.iter().find(|row| {
            !row.revoked
                && row.used_by == 0
                && row.tier != Tier::Owner
                && crate::crypto::verify_password(candidate, &row.hash)
        })
    }

    /// Whether `candidate` matches any stored code, including spent or
    /// revoked ones. Registration uses this to refuse reuse explicitly instead
    /// of silently creating an unprivileged account.
    pub fn has_role_code(&self, candidate: &str) -> bool {
        self.role_codes
            .iter()
            .any(|row| crate::crypto::verify_password(candidate, &row.hash))
    }

    /// Mark a code as spent. Returns false when it was already spent/revoked.
    pub fn consume_role_code(&mut self, id: i64, user_id: i64) -> bool {
        let Some(row) = self.role_codes.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        if row.revoked || row.used_by != 0 {
            return false;
        }
        row.used_by = user_id;
        row.used_at = now_iso();
        true
    }

    /// Revoke a code. A spent code cannot be un-spent, only marked revoked.
    pub fn revoke_role_code(&mut self, id: i64) -> bool {
        let Some(row) = self.role_codes.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        row.revoked = true;
        true
    }

    /// Rename a code. Returns false when the id is unknown.
    pub fn update_role_code(&mut self, id: i64, label: &str) -> bool {
        let Some(row) = self.role_codes.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        row.label = label.chars().take(80).collect();
        true
    }

    // ── Sessions ────────────────────────────────────────────

    /// Store a login session (the token is hashed by the caller).
    pub fn add_session(&mut self, token_hash: &str, user_id: i64, user_agent: &str) {
        let now = now_iso();
        self.sessions.push(SessionRow {
            token_hash: token_hash.to_string(),
            user_id,
            created_at: now.clone(),
            last_seen: now,
            user_agent: user_agent.chars().take(120).collect(),
            revoked: false,
        });
        // Keep the table bounded: drop the oldest non-revoked session per user
        // beyond 20.
        let mut seen = BTreeMap::new();
        let mut keep = Vec::with_capacity(self.sessions.len());
        for row in self.sessions.drain(..).rev() {
            let count = seen.entry(row.user_id).or_insert(0usize);
            *count += 1;
            if *count <= 20 || row.revoked {
                keep.push(row);
            }
        }
        keep.reverse();
        self.sessions = keep;
    }

    /// Resolve a session token hash to an account.
    pub fn session_user(&self, token_hash: &str) -> Option<&UserRow> {
        let row = self
            .sessions
            .iter()
            .find(|row| !row.revoked && row.token_hash == token_hash)?;
        self.user(row.user_id)
    }

    /// Revoke every session of an account (optionally keeping one token).
    pub fn revoke_sessions(&mut self, user_id: i64, keep: Option<&str>) -> usize {
        let mut revoked = 0;
        for row in &mut self.sessions {
            if row.user_id == user_id && !row.revoked {
                if let Some(keep) = keep {
                    if row.token_hash == keep {
                        continue;
                    }
                }
                row.revoked = true;
                revoked += 1;
            }
        }
        revoked
    }

    // ── Audit ───────────────────────────────────────────────

    /// Append an audit row.
    ///
    /// Takes a struct rather than eight positional strings: two of the fields
    /// are free-form text and three are short codes, which is exactly the shape
    /// where a transposed argument compiles and silently corrupts the log.
    pub fn audit(&mut self, entry: AuditEntry<'_>) {
        let id = self.next_id("audit");
        self.audit.push(AuditRow {
            id,
            at: now_iso(),
            actor: entry.actor,
            actor_name: entry.actor_name.chars().take(64).collect(),
            action: entry.action.to_string(),
            target_kind: entry.target_kind.to_string(),
            target: entry.target.to_string(),
            result: entry.result.to_string(),
            reason: entry.reason.chars().take(400).collect(),
            diff: entry.diff,
        });
        // The log is unbounded on purpose, but cap a single run at 50k rows so
        // a runaway client cannot exhaust the heap.
        if self.audit.len() > 50_000 {
            self.audit.drain(..1_000);
        }
    }

    /// Newest-first page of the audit log, optionally filtered.
    pub fn audit_page(
        &self,
        action: Option<&str>,
        actor: Option<i64>,
        limit: usize,
    ) -> Vec<&AuditRow> {
        self.audit
            .iter()
            .rev()
            .filter(|row| action.is_none_or(|needle| row.action.starts_with(needle)))
            .filter(|row| actor.is_none_or(|id| row.actor == id))
            .take(limit.min(500))
            .collect()
    }

    /// Record a system event.
    pub fn system_event(&mut self, kind: &str, name: &str, detail: Value) {
        let event = obj! {
            "at" => now_iso(),
            "kind" => kind,
            "name" => name,
            "detail" => detail,
        };
        self.system_events.push(event);
        if self.system_events.len() > 2_000 {
            self.system_events.drain(..200);
        }
    }

    // ── Serialisation ───────────────────────────────────────

    /// Serialise the whole document.
    pub fn to_value(&self) -> Value {
        let mut root = obj! {
            "version" => self.version,
            "users" => Value::Array(self.users.iter().map(user_to_value).collect()),
            "sessions" => Value::Array(self.sessions.iter().map(session_to_value).collect()),
            "applications" => Value::Array(self.applications.iter().map(|row| row.to_value()).collect()),
            "role_codes" => Value::Array(self.role_codes.iter().map(RoleCodeRow::storage_value).collect()),
            "audit" => Value::Array(self.audit.iter().map(|row| row.to_value()).collect()),
            "approvals" => Value::Array(self.approvals.iter().map(|row| row.to_value()).collect()),
            "chat_log" => Value::Array(self.chat_log.clone()),
            "system_events" => Value::Array(self.system_events.clone()),
            "uno_matches" => Value::Array(self.uno_matches.clone()),
            "uno_rooms" => Value::Array(self.uno_rooms.clone()),
        };
        root.set(
            "ai_sessions",
            Value::Array(
                self.ai_sessions
                    .iter()
                    .map(|row| {
                        obj! {
                            "id" => row.id.clone(),
                            "user_id" => row.user_id,
                            "goal" => row.goal.clone(),
                            "created_at" => row.created_at.clone(),
                            "calls" => Value::Array(row.calls.iter().map(|call| obj! {
                                "tool" => call.tool.clone(),
                                "arguments" => call.arguments.clone(),
                                "status" => call.status.clone(),
                                "result" => call.result.clone(),
                                "approval_id" => call.approval_id.clone(),
                                "at" => call.at.clone(),
                            }).collect()),
                        }
                    })
                    .collect(),
            ),
        );
        root.set(
            "checkpoints",
            Value::Array(
                self.checkpoints
                    .iter()
                    .map(|row| {
                        obj! {
                            "id" => row.id,
                            "user_id" => row.user_id,
                            "label" => row.label.clone(),
                            "created_at" => row.created_at.clone(),
                            "files" => Value::Object(
                                row.files
                                    .iter()
                                    .map(|(path, content)| (path.clone(), Value::String(content.clone())))
                                    .collect(),
                            ),
                        }
                    })
                    .collect(),
            ),
        );
        root.set(
            "config",
            Value::Object(
                self.config
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            ),
        );
        root.set(
            "next_ids",
            Value::Object(
                self.next_ids
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from(*value)))
                    .collect(),
            ),
        );
        root
    }

    /// Rebuild from a document; unknown tables are ignored and missing ones are
    /// empty, so a document from any past version loads.
    pub fn from_value(value: &Value) -> Self {
        let mut store = Store::new();
        store.version = value.get("version").as_i64().unwrap_or(1);
        store.uno_rooms = value
            .get("uno_rooms")
            .as_array()
            .cloned()
            .unwrap_or_default();
        for row in value
            .get("users")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.users.push(UserRow {
                id: row.get("id").as_i64().unwrap_or_default(),
                username: row.get("username").as_str().unwrap_or_default().to_string(),
                password: row.get("password").as_str().unwrap_or_default().to_string(),
                tier: row
                    .get("tier")
                    .as_str()
                    .and_then(Tier::parse)
                    .unwrap_or(Tier::Player),
                xp: row.get("xp").as_i64().unwrap_or_default(),
                created_at: row
                    .get("created_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                banned: row.get("banned").as_bool().unwrap_or(false),
                muted_until: row
                    .get("muted_until")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                last_seen: row
                    .get("last_seen")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                room: row.get("room").as_str().unwrap_or_default().to_string(),
            });
        }
        for row in value
            .get("sessions")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.sessions.push(SessionRow {
                token_hash: row
                    .get("token_hash")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                user_id: row.get("user_id").as_i64().unwrap_or_default(),
                created_at: row
                    .get("created_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                last_seen: row
                    .get("last_seen")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                user_agent: row
                    .get("user_agent")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                revoked: row.get("revoked").as_bool().unwrap_or(false),
            });
        }
        for row in value
            .get("applications")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.applications.push(ApplicationRow {
                id: row.get("id").as_i64().unwrap_or_default(),
                user_id: row.get("user_id").as_i64().unwrap_or_default(),
                username: row.get("username").as_str().unwrap_or_default().to_string(),
                reason: row.get("reason").as_str().unwrap_or_default().to_string(),
                requested_role: row
                    .get("requested_role")
                    .as_str()
                    .unwrap_or("cheater")
                    .to_string(),
                status: row.get("status").as_str().unwrap_or_default().to_string(),
                note: row.get("note").as_str().unwrap_or_default().to_string(),
                reviewed_by: row.get("reviewed_by").as_i64().unwrap_or_default(),
                created_at: row
                    .get("created_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                decided_at: row
                    .get("decided_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        for row in value
            .get("audit")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.audit.push(AuditRow {
                id: row.get("id").as_i64().unwrap_or_default(),
                at: row.get("at").as_str().unwrap_or_default().to_string(),
                actor: row.get("actor").as_i64().unwrap_or_default(),
                actor_name: row
                    .get("actor_name")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                action: row.get("action").as_str().unwrap_or_default().to_string(),
                target_kind: row
                    .get("target_kind")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                target: row.get("target").as_str().unwrap_or_default().to_string(),
                result: row.get("result").as_str().unwrap_or_default().to_string(),
                reason: row.get("reason").as_str().unwrap_or_default().to_string(),
                diff: row.get("diff").clone(),
            });
        }
        for row in value
            .get("approvals")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.approvals.push(ApprovalRow {
                id: row.get("id").as_str().unwrap_or_default().to_string(),
                tool: row.get("tool").as_str().unwrap_or_default().to_string(),
                digest: row.get("digest").as_str().unwrap_or_default().to_string(),
                arguments: row.get("arguments").clone(),
                summary: row.get("summary").as_str().unwrap_or_default().to_string(),
                status: row.get("status").as_str().unwrap_or_default().to_string(),
                created_at: row.get("created_at").as_i64().unwrap_or_default(),
                expires_at: row.get("expires_at").as_i64().unwrap_or_default(),
                ai_session: row
                    .get("ai_session")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        for row in value
            .get("checkpoints")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let mut files = BTreeMap::new();
            for (path, content) in row
                .get("files")
                .as_object()
                .map(|map| map.iter())
                .into_iter()
                .flatten()
            {
                if let Some(content) = content.as_str() {
                    files.insert(path.clone(), content.to_string());
                }
            }
            store.checkpoints.push(CheckpointRow {
                id: row.get("id").as_i64().unwrap_or_default(),
                user_id: row.get("user_id").as_i64().unwrap_or_default(),
                label: row.get("label").as_str().unwrap_or_default().to_string(),
                files,
                created_at: row
                    .get("created_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        for row in value
            .get("ai_sessions")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            store.ai_sessions.push(AiSessionRow {
                id: row.get("id").as_str().unwrap_or_default().to_string(),
                user_id: row.get("user_id").as_i64().unwrap_or_default(),
                goal: row.get("goal").as_str().unwrap_or_default().to_string(),
                created_at: row
                    .get("created_at")
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                calls: row
                    .get("calls")
                    .as_array()
                    .map(|calls| {
                        calls
                            .iter()
                            .map(|call| AiCallRow {
                                tool: call.get("tool").as_str().unwrap_or_default().to_string(),
                                arguments: call.get("arguments").clone(),
                                status: call.get("status").as_str().unwrap_or_default().to_string(),
                                result: call.get("result").as_str().unwrap_or_default().to_string(),
                                approval_id: call
                                    .get("approval_id")
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_string(),
                                at: call.get("at").as_str().unwrap_or_default().to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
        for row in value
            .get("role_codes")
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if let Some(code) = RoleCodeRow::from_value(row) {
                store.role_codes.push(code);
            }
        }
        if let Some(config) = value.get("config").as_object() {
            store.config = config.clone();
        }
        if let Some(chat) = value.get("chat_log").as_array() {
            store.chat_log = chat.clone();
        }
        if let Some(events) = value.get("system_events").as_array() {
            store.system_events = events.clone();
        }
        if let Some(matches) = value.get("uno_matches").as_array() {
            store.uno_matches = matches.clone();
        }
        if let Some(ids) = value.get("next_ids").as_object() {
            for (key, value) in ids {
                if let Some(id) = value.as_i64() {
                    store.next_ids.insert(key.clone(), id);
                }
            }
        }
        // Make sure ids never collide after a hand-edited file.
        let user_max = store.users.iter().map(|row| row.id).max().unwrap_or(0) + 1;
        let audit_max = store.audit.iter().map(|row| row.id).max().unwrap_or(0) + 1;
        let application_max = store
            .applications
            .iter()
            .map(|row| row.id)
            .max()
            .unwrap_or(0)
            + 1;
        let checkpoint_max = store
            .checkpoints
            .iter()
            .map(|row| row.id)
            .max()
            .unwrap_or(0)
            + 1;
        let role_code_max = store.role_codes.iter().map(|row| row.id).max().unwrap_or(0) + 1;
        for (table, floor) in [
            ("users", user_max),
            ("audit", audit_max),
            ("applications", application_max),
            ("checkpoints", checkpoint_max),
            ("role_codes", role_code_max),
        ] {
            let entry = store.next_ids.entry(table.to_string()).or_insert(1);
            if *entry < floor {
                *entry = floor;
            }
        }
        store
    }
}

fn user_to_value(user: &UserRow) -> Value {
    obj! {
        "id" => user.id,
        "username" => user.username.clone(),
        "password" => user.password.clone(),
        "tier" => user.tier.as_str(),
        "xp" => user.xp,
        "created_at" => user.created_at.clone(),
        "banned" => user.banned,
        "muted_until" => user.muted_until.clone(),
        "last_seen" => user.last_seen.clone(),
        "room" => user.room.clone(),
    }
}

fn session_to_value(row: &SessionRow) -> Value {
    obj! {
        "token_hash" => row.token_hash.clone(),
        "user_id" => row.user_id,
        "created_at" => row.created_at.clone(),
        "last_seen" => row.last_seen.clone(),
        "user_agent" => row.user_agent.clone(),
        "revoked" => row.revoked,
    }
}

// ── Time ───────────────────────────────────────────────────

/// Unix seconds.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

/// ISO-8601 UTC, second precision (`1970-01-01T00:00:00Z`).
pub fn iso(at: i64) -> String {
    let days = at.div_euclid(86_400);
    let secs = at.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// Current time, ISO-8601.
pub fn now_iso() -> String {
    iso(now_secs())
}

/// Parse `YYYY-MM-DDTHH:MM:SSZ` back to unix seconds.
pub fn parse_iso(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Store {
        let mut store = Store::new();
        store.seed_defaults();
        store
    }

    #[test]
    fn iso_round_trips_and_matches_known_dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(iso(1_767_225_600), "2026-01-01T00:00:00Z");
        for stamp in [0i64, 1, 951_782_400, 1_700_000_000, 2_000_000_000] {
            assert_eq!(parse_iso(&iso(stamp)), Some(stamp), "{stamp}");
        }
        assert_eq!(parse_iso("nonsense"), None);
        assert_eq!(parse_iso("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn users_can_be_created_and_found_case_insensitively() {
        let mut store = memory();
        let id = store.create_user("Ann", "hash", Tier::Player).id;
        assert!(id > 0);
        assert!(store.user_by_name("ann").is_some());
        assert!(store.user_by_name("ANN").is_some());
        assert!(store.user_by_name("bob").is_none());
        assert_eq!(
            store.user(id).map(|user| user.username.as_str()),
            Some("Ann")
        );
    }

    #[test]
    fn ids_are_unique_across_a_reload() {
        let mut store = memory();
        store.create_user("a", "h", Tier::Player);
        store.create_user("b", "h", Tier::Player);
        let reloaded = Store::from_value(&store.to_value());
        let mut reloaded = reloaded;
        let fresh = reloaded.create_user("c", "h", Tier::Player);
        assert_eq!(fresh.id, 3);
    }

    #[test]
    fn sessions_resolve_and_revoke() {
        let mut store = memory();
        let id = store.create_user("ann", "h", Tier::Player).id;
        store.add_session("t1", id, "firefox");
        store.add_session("t2", id, "safari");
        assert_eq!(store.session_user("t1").map(|user| user.id), Some(id));
        assert_eq!(store.revoke_sessions(id, Some("t2")), 1);
        assert!(store.session_user("t1").is_none());
        assert!(store.session_user("t2").is_some());
    }

    #[test]
    fn the_public_view_of_a_user_never_contains_the_tier() {
        let mut store = memory();
        let id = store.create_user("ann", "h", Tier::Cheater).id;
        let public = store.user(id).expect("user").to_public_value();
        let encoded = public.to_string();
        for forbidden in ["cheater", "tier", "capabilities", "\"owner\"", "\"admin\""] {
            assert!(
                !encoded.to_lowercase().contains(forbidden),
                "{forbidden} in {encoded}"
            );
        }
        // The admin view does, and is only reachable behind a capability.
        let admin = store.user(id).expect("user").to_admin_value();
        assert_eq!(admin.get("tier").as_str(), Some("cheater"));
    }

    #[test]
    fn the_audit_log_is_newest_first_and_filterable() {
        let mut store = memory();
        for index in 0..5 {
            store.audit(AuditEntry {
                actor: 1,
                actor_name: "root",
                action: if index % 2 == 0 {
                    "room.pause"
                } else {
                    "user.ban"
                },
                target_kind: "room",
                target: "ABC123",
                result: "ok",
                reason: "test",
                diff: obj! { "index" => index },
            });
        }
        let page = store.audit_page(None, None, 10);
        assert_eq!(page.len(), 5);
        assert_eq!(page[0].diff.get("index").as_i64(), Some(4));
        let paused = store.audit_page(Some("room."), None, 10);
        assert_eq!(paused.len(), 3);
        assert!(store.audit_page(None, Some(2), 10).is_empty());
    }

    #[test]
    fn a_document_survives_a_save_and_load_cycle() {
        let unique = format!(
            "/tmp/fb-store-test-{}-{}.json",
            std::process::id(),
            now_secs()
        );
        let mut store = Store::open(&unique).expect("open");
        assert_eq!(store.version, SCHEMA_VERSION);
        let id = store.create_user("owner", "hash", Tier::Owner).id;
        store.audit(AuditEntry {
            actor: id,
            actor_name: "owner",
            action: "system.boot",
            target_kind: "system",
            target: "-",
            result: "ok",
            reason: "",
            diff: Value::Null,
        });
        store.save().expect("save");

        let reloaded = Store::open(&unique).expect("reload");
        assert_eq!(reloaded.users.len(), 1);
        assert_eq!(reloaded.user(id).map(|user| user.tier), Some(Tier::Owner));
        assert_eq!(reloaded.audit.len(), 1);
        assert!(reloaded.config.contains_key("ai_provider"));
        std::fs::remove_file(&unique).ok();
    }

    #[test]
    fn an_old_document_is_migrated_without_losing_rows() {
        let mut old = obj! {
            "version" => 3,
            "users" => Value::Array(vec![obj! {
                "id" => 1i64,
                "username" => "owner",
                "password" => "legacy",
                "tier" => "player"
            }]),
        };
        old.set("applications", Value::Array(vec![]));
        let migrated = Store::from_value(&old);
        assert_eq!(migrated.version, 3);
        let mut migrated = migrated;
        migrated.migrate();
        assert_eq!(migrated.version, SCHEMA_VERSION);
        assert_eq!(migrated.users.len(), 1);
        // The bootstrap account is promoted, everything else is untouched.
        assert_eq!(migrated.users[0].tier, Tier::Owner);
        assert!(migrated.config.contains_key("chat_enabled"));
        assert!(migrated
            .system_events
            .iter()
            .any(|event| event.get("name").as_str() == Some("store.migrated")));
    }

    #[test]
    fn uno_history_round_trips_and_is_bounded() {
        let mut store = memory();
        store.record_uno_match(
            "ABC123",
            Some(1),
            &[(1, "ann".to_string()), (2, "bob".to_string())],
            42,
        );
        assert_eq!(store.uno_matches.len(), 1);
        let reloaded = Store::from_value(&store.to_value());
        assert_eq!(reloaded.uno_matches.len(), 1);
        assert_eq!(reloaded.uno_matches[0].get("room").as_str(), Some("ABC123"));
        assert_eq!(reloaded.uno_matches[0].get("winner").as_i64(), Some(1));
        for turn in 0..600 {
            store.record_uno_match("ROOM01", None, &[], turn);
        }
        assert!(store.uno_matches.len() <= 500);
    }

    #[test]
    fn a_v8_document_migrates_to_the_uno_schema_without_losing_rows() {
        let mut old = memory().to_value();
        old.set("version", Value::from(8));
        // A v8 file has no `uno_matches` key at all.
        let mut without = obj! {};
        if let Value::Object(fields) = old {
            for (key, value) in fields {
                if key != "uno_matches" && key != "uno_rooms" {
                    without.set(&key, value);
                }
            }
        }
        let mut migrated = Store::from_value(&without);
        assert_eq!(migrated.version, 8);
        migrated.migrate();
        assert_eq!(migrated.version, SCHEMA_VERSION);
        assert!(migrated.uno_matches.is_empty());
        assert!(migrated.uno_rooms.is_empty());
        assert!(migrated.role_codes.is_empty());
        assert_eq!(migrated.users.len(), 0);
    }

    #[test]
    fn a_role_code_is_hashed_consumed_and_survives_a_reload() {
        let mut store = memory();
        let code = "fb-runtime-code-1234";
        let id = store
            .create_role_code(Tier::Admin, "ops", &crate::crypto::hash_password(code), 1)
            .id;
        assert!(store.match_role_code(code).is_some());
        assert!(store.match_role_code("wrong-code-1234").is_none());
        assert!(store.consume_role_code(id, 7));
        assert!(store.match_role_code(code).is_none());
        assert!(!store.consume_role_code(id, 8), "spent once");
        let reloaded = Store::from_value(&store.to_value());
        assert_eq!(reloaded.role_codes.len(), 1);
        assert_eq!(reloaded.role_codes[0].used_by, 7);
        assert!(reloaded.has_role_code(code));
        assert!(!reloaded.to_value().to_string().contains(code));
    }

    #[test]
    fn a_revoked_role_code_stops_matching() {
        let mut store = memory();
        let code = "fb-revoke-code-1234";
        let id = store
            .create_role_code(Tier::Cheater, "", &crate::crypto::hash_password(code), 1)
            .id;
        assert!(store.revoke_role_code(id));
        assert!(store.match_role_code(code).is_none());
        assert!(store.has_role_code(code));
    }

    #[test]
    fn live_uno_rooms_survive_a_document_round_trip() {
        let mut store = memory();
        store
            .uno_rooms
            .push(obj! { "code" => "ABCDEF", "state" => obj! {} });
        let reloaded = Store::from_value(&store.to_value());
        assert_eq!(reloaded.uno_rooms.len(), 1);
        assert_eq!(reloaded.uno_rooms[0].get("code").as_str(), Some("ABCDEF"));
    }

    #[test]
    fn a_corrupt_document_is_reported_rather_than_silently_reset() {
        let unique = format!("/tmp/fb-store-corrupt-{}.json", std::process::id());
        std::fs::write(&unique, b"{not json").expect("write");
        let error = Store::open(&unique).expect_err("must fail");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        std::fs::remove_file(&unique).ok();
    }
}
