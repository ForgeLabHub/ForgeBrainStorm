# ForgeBrainStorm — Phase 0: Baseline Audit Report

**Date**: 2026-11-25  
**Branch**: `arena/c0936364-forgebrainstorm`  
**Commit**: `e29d47cd` (base of branch)

---

## 1. Project Overview

ForgeBrainStorm is a real-time multiplayer quiz game with:
- **Frontend**: SvelteKit + TypeScript (13 pages)
- **Backend**: Rust (Axum) production server with WebSocket real-time gameplay
- **Database**: PostgreSQL (Supabase) + Redis (optional in dev)
- **AI**: 4 providers (OpenRouter, OpenAI, GigaChat, Ollama) with fallback chain

## 2. Codebase Inventory

### Source Files
| Category | Count | Lines |
|----------|-------|-------|
| Rust backend (crates/) | 79 files | ~18,000+ |
| Frontend Svelte/TS | 48 files | ~12,000+ |
| JS mock-server | 7 files | ~2,500 |
| Python Flask backend | 18 files | ~4,000 |
| **Total** | **155 source files** | **~36,500+** |

### Documentation
- 110 documentation files (.md)
- Key docs: `COMPLETE_PROJECT_GUIDE.md` (1500+ lines), `ADMIN_GUIDE.md` (400+ lines), `VERCEL_DEPLOYMENT.md` (490+ lines)

### Database
- 7 Rust migrations in `crates/server/migrations/`
- 1 SQL migration in `supabase/migrations/`
- Connection pooling: `db_pool_size = 20`

### Test Coverage
- **CRITICAL**: Only **9 tests** exist across the entire project
- Tests are in `tests/` directory only (no unit tests in `src/`)
- No integration tests, no E2E tests, no load tests
- **Gap**: Phase 11 requires 80%+ coverage — currently ~5%

## 3. Security Audit

### ✅ Secret Role Codes (SECURE)
- **NOT hardcoded** in source code
- Configured via `SECRET_ROLE_CODES` environment variable
- Format: `code:role` (e.g., `4321:cheater,87654321:admin`)
- Validation: `crates/server/src/config.rs:SecretRoleCode::parse_list()`
- Only accepts `admin` and `cheater` roles, rejects malformed entries
- Applied in `crates/server/src/routes/auth.rs:granted_role()`
- Password floor exemption in `password_floor_met()`

### ✅ Authentication
- Session-based auth with `session_ttl_secs = 86400` (24 hours)
- Rate limiting: `auth_rate_limit = 10` requests per 60 seconds
- CSRF protection via middleware
- Admin middleware: `crates/middleware::auth::admin_middleware` reads role from DB

### ⚠️ CORS Configuration
- Current: `["http://localhost:5173", "http://localhost:3000"]`
- **Issue**: Production origins not configured
- **Fix needed**: Add production domain to CORS allowlist

### ⚠️ Dev Secret Key
- `default.toml` contains: `dev-secret-change-me-in-production-please-use-a-long-random-string`
- **Risk**: If deployed with default config, all sessions can be forged
- **Mitigation**: Production config must override with ≥32 byte random key

### ❌ Missing Security Tests
- No IDOR (Insecure Direct Object Reference) tests
- No CSRF bypass tests
- No XSS payload sanitization tests
- No privilege escalation tests
- No SQL injection tests

## 4. Game Modes & Features

### ✅ 10 Game Modes Implemented
All in `crates/domain/src/mode.rs`:
1. **Classic** — 100 points per correct answer
2. **FreeForAll (FFA)** — Faster answer = more points
3. **Lives (Survival)** — 3 lives, elimination
4. **Blitz** — 10-second clock, streak multiplier
5. **Team** — Two teams, shared score
6. **Sandbox (Practice)** — No rating, no elimination
7. **Coop** — Shared score, no elimination
8. **Svoyaigra (Jeopardy)** — 15-second clock, escalating points
9. **Sudden Death** — One wrong answer = out, speed pays 2x
10. **Marathon** — 30 questions, streak bonus

### ✅ 12 Cheat Powers Implemented
All in `crates/domain/src/cheat.rs`:
1. **Peek** — See correct answer
2. **Freeze** — Freeze timer (8 seconds)
3. **Steal** — Steal 50 points from opponent
4. **Double** — Double next answer points
5. **Hijack** — Take control of question
6. **Rewrite** — Change question/options/answer
7. **Mute** — Block opponent's chat (15 seconds)
8. **Jinx** — Prevent opponent's cheats (20 seconds)
9. **Leech** — Gain 25% of opponent's score
10. **Blind** — Hide options from opponent (10 seconds)
11. **Swap** — Swap scores with opponent
12. **Hint** — Eliminate 2 wrong options

### ✅ Admin Panel Features
Backend routes (24 endpoints) in `crates/server/src/routes/admin.rs`:
- **Stats**: Server stats, user counts, room counts
- **Users**: List, set role, reset, delete
- **Bans**: List, ban, unban
- **Rooms**: List, detail, close, kick, announce, chat lock, chat clear, apply ability
- **Sessions**: List, revoke
- **Broadcast**: Server-wide messages
- **Audit Log**: View all admin actions
- **AI**: Status, switch provider, clear cache

## 5. Critical Gaps Identified

### 🔴 CRITICAL: Admin Spectate Feature Missing
**Requirement**: "Admin must be able to use admin panel without leaving game"

**Current state**:
- Admin can close rooms, kick players, apply abilities via REST API
- Admin **CANNOT** spectate a room in real-time via WebSocket
- Admin **CANNOT** see live room state while using admin panel
- No `admin_spectate` WebSocket message type

**Impact**: Admin must leave their game to monitor/control other rooms

**Fix required**:
1. Add `admin_spectate` WebSocket message type
2. Implement admin spectator mode (read-only view of room state)
3. Add real-time room state broadcast to admin spectators
4. Frontend: admin spectate UI overlay (doesn't require leaving current game)

### 🔴 CRITICAL: Test Coverage at ~5%
**Requirement**: Phase 11 requires 80%+ test coverage

**Current state**: 9 tests total

**Fix required**:
- Unit tests for all domain logic (modes, cheats, roles, scoring)
- Integration tests for all 24 admin endpoints
- Integration tests for all player/room endpoints
- WebSocket protocol tests (join, answer, cheat, spectate)
- Security tests (IDOR, CSRF, XSS, privilege escalation)
- Property-based tests for scoring formulas
- Load tests (10→1000 concurrent users)

### 🟡 HIGH: Missing Admin Spectate in Frontend
**Current state**: Admin panel exists but has no spectate button/overlay

**Fix required**:
- Add "Spectate" button to room list in admin panel
- Add spectate overlay that shows live room state
- Allow admin to apply abilities from spectate view
- Allow admin to switch between spectate and admin panel without disconnecting

### 🟡 HIGH: No Admin WebSocket Connection
**Current state**: Admin uses REST API only, no real-time room monitoring

**Fix required**:
- Separate WebSocket connection for admin (or multiplex on existing)
- Subscribe to room events without joining as player
- Receive all room broadcasts (answers, cheats, chat) as observer

### 🟡 MEDIUM: CORS Not Configured for Production
**Current state**: Only localhost origins in CORS allowlist

**Fix required**:
- Add production domain to `default.toml` or environment variable
- Document in deployment guide

### 🟡 MEDIUM: No Database Index Audit
**Current state**: No index optimization analysis

**Fix required** (Phase 9):
- Analyze query patterns in `crates/storage/src/`
- Add indexes for frequent queries (user lookup, room lookup, leaderboard)
- Test query performance before/after

### 🟢 LOW: Python Flask Backend Redundancy
**Current state**: Both Rust and Python backends exist

**Recommendation**: Deprecate Python backend once Rust backend is fully validated. Document migration plan.

## 6. Phase 0 Recommendations

### Priority 1: Admin Spectate Feature (Blocks user requirement)
**Effort**: 2-3 days  
**Impact**: Enables admin to monitor/control rooms without leaving game

**Implementation plan**:
1. Backend: Add `admin_spectate` WebSocket message type
2. Backend: Implement spectator mode in room state (read-only, receives all broadcasts)
3. Backend: Add admin spectator count to room state
4. Frontend: Add spectate button to admin room list
5. Frontend: Add spectate overlay component
6. Test: Integration test for admin spectate flow

### Priority 2: Test Coverage Expansion (Blocks Phase 11)
**Effort**: 5-7 days  
**Impact**: Enables CI/CD, prevents regressions

**Implementation plan**:
1. Unit tests for domain logic (50+ tests)
2. Integration tests for REST endpoints (100+ tests)
3. WebSocket protocol tests (30+ tests)
4. Security tests (20+ tests)
5. Load tests (10+ scenarios)

### Priority 3: Security Hardening (Blocks Phase 8)
**Effort**: 3-4 days  
**Impact**: Prevents common web vulnerabilities

**Implementation plan**:
1. IDOR tests for all resource access
2. CSRF validation tests
3. XSS sanitization tests
4. Privilege escalation tests
5. SQL injection tests (parameterized queries audit)

### Priority 4: Performance Baseline (Blocks Phase 10)
**Effort**: 2-3 days  
**Impact**: Establishes P50/P95/P99 metrics

**Implementation plan**:
1. Load test with 10, 50, 100, 500, 1000 concurrent users
2. Measure response times, WebSocket message latency
3. Profile database queries
4. Profile bundle size
5. Document baseline metrics

## 7. Next Steps

**Phase 0 Status**: ✅ COMPLETE  
**Next**: Begin Phase 1 — Full player scenario modeling

**Immediate actions**:
1. ✅ Create Phase 0 audit report (this document)
2. ⏳ Start implementing admin spectate feature (Priority 1)
3. ⏳ Begin test coverage expansion (Priority 2)
4. ⏳ Security hardening (Priority 3)

---

## Appendix A: File Structure

```
ForgeBrainStorm/
├── crates/                          # Rust backend
│   ├── server/                      # Axum HTTP server
│   │   ├── src/
│   │   │   ├── routes/              # 8 route modules (auth, rooms, admin, etc.)
│   │   │   ├── ws/                  # WebSocket handler (2155 lines)
│   │   │   ├── services/            # Business logic services
│   │   │   ├── middleware/          # Auth, rate-limit, CSRF
│   │   │   └── domain/              # Re-exports from crates/domain
│   │   ├── config/
│   │   │   └── default.toml         # Server configuration
│   │   └── migrations/              # 7 SQL migrations
│   ├── domain/                      # Core business logic
│   │   └── src/
│   │       ├── mode.rs              # 10 game modes
│   │       ├── cheat.rs             # 12 cheat powers
│   │       ├── role.rs              # Player/Cheater/Admin roles
│   │       ├── room.rs              # Room state machine
│   │       ├── player.rs            # Player state
│   │       └── chat.rs              # Chat system
│   ├── protocol/                    # WebSocket message types
│   ├── ai/                          # Multi-provider AI client
│   └── storage/                     # Database access layer
├── frontend/                        # SvelteKit frontend
│   └── src/
│       ├── routes/                  # 13 pages
│       ├── lib/
│       │   ├── api/                 # REST + WebSocket clients
│       │   ├── components/          # UI components
│       │   └── stores/              # State management
│       └── tests/                   # 9 tests total
├── supabase/
│   └── migrations/                  # PostgreSQL schema
├── mock-server/                     # Node.js dev server (deprecated)
├── app/                             # Python Flask backend (deprecated)
└── docs/                            # Documentation (110 files)
```

## Appendix B: Configuration Reference

```toml
# crates/server/config/default.toml

[server]
host = "0.0.0.0"
port = 5000
secret_key = "dev-secret-change-me-in-production..."  # ⚠️ MUST override in prod

[database]
url = "postgresql://..."
pool_size = 20

[redis]
url = "redis://localhost:6379"  # Optional in dev

[session]
ttl_secs = 86400  # 24 hours

[security]
secret_role_codes = ""  # Format: "code:role,code:role" (e.g., "4321:cheater,87654321:admin")
auth_rate_limit = 10
auth_rate_window_secs = 60

[cors]
allow_origins = ["http://localhost:5173", "http://localhost:3000"]  # ⚠️ Add prod domain

[ai]
default_provider = "openrouter"
fallback_enabled = true

[ai.providers.openrouter]
api_key = ""  # Set via OPENROUTER_API_KEY env var
base_url = "https://openrouter.ai/api/v1"
model = "openai/gpt-4o-mini"
max_concurrent = 5
timeout_secs = 30
enabled = true

[ai.providers.openai]
# ... similar config

[ai.providers.gigachat]
# ... similar config

[ai.providers.ollama]
# ... similar config
```

## Appendix C: Test Coverage Summary

**Current**: 9 tests (~5% coverage)

| Test File | Tests | Coverage |
|-----------|-------|----------|
| `tests/api.test.ts` | 5 | REST endpoints only |
| `tests/websocket.test.ts` | 2 | Basic join/answer |
| `tests/admin.test.ts` | 2 | Basic admin operations |
| **Total** | **9** | **~5%** |

**Target (Phase 11)**: 500+ tests (80%+ coverage)

| Category | Tests Needed | Priority |
|----------|--------------|----------|
| Domain unit tests | 100+ | 🔴 High |
| REST integration tests | 150+ | 🔴 High |
| WebSocket protocol tests | 80+ | 🔴 High |
| Security tests | 50+ | 🔴 High |
| Property-based tests | 30+ | 🟡 Medium |
| Load tests | 20+ | 🟡 Medium |
| E2E tests | 70+ | 🟢 Low |
