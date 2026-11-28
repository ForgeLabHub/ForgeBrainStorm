# ForgeBrainStorm 2.0 Transformation Plan

## Baseline Information

**Initial commit SHA**: `397945e7042cdb48554a4a327737538d53460ca2`  
**Branch**: `arena/e1cd9925-forgebrainstorm`  
**Date**: 2026-01-28

## Current Architecture

### Backend (Rust)
- **42 Rust files** in `crates/server/src/`
- Modules: config, db, domain, error, lib, main, metrics, middleware, routes, services, ws
- WebSocket handler: ~1,100 lines in `ws/mod.rs`
- Database: PostgreSQL 16+ with sqlx
- AI providers: OpenRouter (default), offline fallback

### Frontend (SvelteKit)
- **24 Svelte/TypeScript files**
- Routes: main, admin, auth, leaderboard, lobby, profile, room, rules, settings
- Styling: Tailwind CSS
- Svelte 5 runes

### Existing Features (from PR #38 - ALREADY MERGED)
- ✅ Proposal system for room settings voting
- ✅ AI provider selection per room
- ✅ Role system (player, cheater, admin)
- ✅ 10 game modes
- ✅ Power-ups system
- ✅ Real-time WebSocket gameplay
- ✅ Admin panel
- ✅ User accounts and progress tracking

## Phase 0 - Baseline and Reconciliation ✅

### Status
- [x] Checked main branch state
- [x] Verified PR #38 status (CLOSED, changes already in main)
- [x] Mapped existing architecture
- [x] Identified existing features

### Key Findings
1. All features from PR #38 are already in main (commit 397945e)
2. Workspace structure is established (PR-1.1 completed)
3. Protocol crate exists (PR-1.2 completed)
4. Next steps per ARCHITECTURE.md:
   - PR-1.3: Extract domain crate
   - PR-2.x: Extract storage crate
   - PR-4.x: Extract AI crate

## Phase 1 - Architecture and Engineering Foundation

### Goals
1. **Complete workspace migration** according to ARCHITECTURE.md
2. **Improve code quality** with strict linting
3. **Enhance type safety** across the codebase
4. **Better error handling** patterns
5. **Performance baselines** and monitoring

### Priority Tasks

#### 1.1 Extract Domain Crate (PR-1.3)
**Priority**: HIGH  
**Impact**: Architecture clarity, testability

**Tasks**:
- [ ] Create `crates/domain/` structure
- [ ] Move pure domain logic from `crates/server/src/domain/`
- [ ] Remove I/O dependencies (tokio, sqlx, redis)
- [ ] Add `#![deny(clippy::unwrap_used)]`
- [ ] Write property-based tests for scoring
- [ ] Add snapshot tests for game scenarios

**Files to move**:
- `domain/room.rs` - room state machine
- `domain/player.rs` - player logic
- `domain/mode.rs` - game modes
- `domain/power_up.rs` - power-up logic
- `domain/cheat.rs` - cheat mechanics
- `domain/role.rs` - role system
- `domain/proposal.rs` - voting system (from PR #38)

**Extract to separate modules**:
- `domain/scoring/` - scoring formulas by mode

**Dependencies**:
```toml
# crates/domain/Cargo.toml
[dependencies]
serde = { workspace = true }
thiserror = { workspace = true }
chrono = { workspace = true }

[dev-dependencies]
proptest = "1.4"
insta = "1.34"
```

**No allowed**:
- tokio
- axum
- sqlx
- redis
- Any I/O operations

#### 1.2 Improve Error Handling
**Priority**: HIGH  
**Impact**: Debugging, user experience

**Tasks**:
- [ ] Create unified error types in `crates/server/src/error.rs`
- [ ] Implement proper error conversion with `thiserror`
- [ ] Add error context with tracing
- [ ] Create error response format for API
- [ ] Improve WebSocket error messages

#### 1.3 Type Safety Improvements
**Priority**: MEDIUM  
**Impact**: Bug prevention, code clarity

**Tasks**:
- [ ] Create newtype wrappers for IDs (RoomCode, UserId, QuestionId)
- [ ] Move to `crates/protocol` (already planned in PR-1.2)
- [ ] Add compile-time validation for enums
- [ ] Use `#[must_use]` for fallible operations

#### 1.4 Quality Checks
**Priority**: HIGH  
**Impact**: Code quality, maintainability

**Tasks**:
- [ ] Add `cargo xtask ci` command (already exists)
- [ ] Enable strict clippy lints workspace-wide
- [ ] Add `cargo fmt --check` to CI
- [ ] Configure `#![deny(clippy::unwrap_used)]` gradually
- [ ] Add code coverage reporting

**Strict lints to add**:
```rust
// crates/server/src/lib.rs
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::unreachable
)]
#![allow(clippy::module_name_repetitions)]
```

**Gradual rollout**:
1. Start with `domain` crate (pure logic)
2. Extend to `protocol` crate
3. Then `storage` and `ai`
4. Finally `server` (most complex)

#### 1.5 Performance Baselines
**Priority**: MEDIUM  
**Impact**: Future optimization

**Tasks**:
- [ ] Add criterion benchmarks for:
  - Question generation
  - Answer processing
  - Score calculation
  - WebSocket message handling
- [ ] Set up continuous benchmarking
- [ ] Document performance targets:
  - WS echo: p99 < 5ms
  - SubmitAnswer: p99 < 500µs
  - 20k concurrent WS connections on 8 vCPU
  - RAM per room: < 20KB
  - Cold start: < 150ms

#### 1.6 Testing Strategy
**Priority**: HIGH  
**Impact**: Reliability, confidence

**Current state**:
- Unit tests: exist in most modules
- Integration tests: `tests/health.rs`, `tests/integration_test.rs`
- E2E tests: `tests/` directory (Python)

**Tasks**:
- [ ] Add property-based tests for domain logic
- [ ] Increase unit test coverage to 85%+ for domain
- [ ] Add integration tests for API endpoints
- [ ] Add WebSocket integration tests
- [ ] Load testing with k6 or similar

**Coverage targets**:
- `domain` crate: ≥ 85%
- `protocol` crate: ≥ 90%
- `server` routes: ≥ 70%
- Overall: ≥ 75%

## Phase 2 - Design System and Redesign (Future)

### Goals
1. Create unified design system
2. Modernize UI/UX
3. Improve mobile experience
4. Add accessibility features

### Tasks (High-level)
- [ ] Audit current UI components
- [ ] Create design tokens (colors, spacing, typography)
- [ ] Build component library
- [ ] Redesign key pages:
  - Landing page
  - Lobby
  - Room/Game interface
  - Profile
  - Leaderboard
- [ ] Improve mobile responsiveness
- [ ] Add dark/light mode toggle
- [ ] Enhance accessibility (WCAG 2.1 AA)

## Phase 3 - Performance and Multiplayer (Future)

### Goals
1. Optimize WebSocket handling
2. Improve reconnection logic
3. Scale to more concurrent users
4. Reduce latency

### Tasks (High-level)
- [ ] Profile WebSocket performance
- [ ] Implement connection pooling
- [ ] Add Redis for room snapshots
- [ ] Improve state recovery on reconnect
- [ ] Add sequence numbers for events
- [ ] Implement idempotency keys

## Phase 4 - OpenHands Sandbox Lifecycle (Future)

### Goals
1. Create sandbox lifecycle manager
2. Implement health monitoring
3. Add automatic recovery
4. Document limitations

### Tasks (High-level)
- [ ] Research OpenHands sandbox constraints
- [ ] Implement health check endpoints (`/healthz`, `/readyz`)
- [ ] Create watchdog process
- [ ] Add automatic restart logic
- [ ] Document sandbox lifecycle
- [ ] Create status dashboard (admin-only)

## Phase 5 - AI and Security (Future)

### Goals
1. Improve AI infrastructure
2. Enhance security posture
3. Add rate limiting
4. Improve authentication

### Tasks (High-level)
- [ ] Extract AI crate (PR-4.x)
- [ ] Add provider fallback chain
- [ ] Implement request rate limiting
- [ ] Add CSRF protection
- [ ] Improve session management
- [ ] Add security headers
- [ ] Conduct security audit

## Phase 6 - Documentation and Final QA (Future)

### Goals
1. Complete documentation
2. Final quality assurance
3. Production readiness

### Tasks (High-level)
- [ ] Update all documentation
- [ ] Create ADRs for key decisions
- [ ] Write deployment guide
- [ ] Create API documentation
- [ ] Final E2E testing
- [ ] Performance testing
- [ ] Security testing

## Implementation Strategy

### Iteration 1 (Current Focus)
**Duration**: 2-3 days  
**Goal**: Complete Phase 1 architecture foundation

**Deliverables**:
1. ✅ Extract domain crate
2. ✅ Add strict linting
3. ✅ Improve error handling
4. ✅ Add type safety wrappers
5. ✅ Set up performance baselines
6. ✅ Increase test coverage

**Success Criteria**:
- All workspace crates compile
- `cargo xtask ci` passes
- Domain crate has 85%+ test coverage
- No I/O dependencies in domain
- Strict lints enabled for domain and protocol

### Iteration 2 (Next)
**Duration**: 3-4 days  
**Goal**: Phase 2 design system foundation

**Deliverables**:
1. Design tokens and component library
2. Redesigned landing page
3. Improved lobby interface
4. Mobile responsiveness audit

### Iteration 3+
**Duration**: Ongoing  
**Goal**: Complete remaining phases

## Risk Mitigation

### Risk 1: Breaking existing functionality
**Mitigation**: 
- Keep legacy Flask app running in parallel
- Extensive E2E testing before each merge
- Feature flags for gradual rollout

### Risk 2: Performance regression
**Mitigation**:
- Benchmark before and after changes
- Load testing with k6
- Monitor key metrics in production

### Risk 3: Security vulnerabilities
**Mitigation**:
- Regular security audits
- Dependency scanning (cargo audit)
- Rate limiting and input validation
- Security headers

### Risk 4: Scope creep
**Mitigation**:
- Strict phase boundaries
- Clear acceptance criteria
- Regular progress reviews
- Time-boxed iterations

## Success Metrics

### Technical Metrics
- Test coverage ≥ 75%
- Domain crate coverage ≥ 85%
- API response time p95 < 200ms
- WebSocket latency p99 < 50ms
- Zero critical security vulnerabilities
- 100% CI pass rate

### Product Metrics
- Successful game sessions: 99%+
- Reconnection success rate: 95%+
- User satisfaction (qualitative feedback)
- Mobile usability score

### Process Metrics
- PR review time < 24h
- CI build time < 10min
- Documentation coverage: 100% for public APIs
- ADR for every major decision

## Next Steps

1. **Start with domain crate extraction** (PR-1.3)
   - Create crate structure
   - Move domain logic
   - Remove I/O dependencies
   - Add tests
   - Update imports in server

2. **Add strict linting gradually**
   - Start with domain crate
   - Fix all warnings
   - Extend to protocol
   - Then to other crates

3. **Improve error handling**
   - Create unified error types
   - Add context to errors
   - Improve error messages

4. **Add type safety**
   - Create ID newtypes
   - Move to protocol crate
   - Update all references

5. **Set up performance monitoring**
   - Add criterion benchmarks
   - Document baselines
   - Set up CI benchmarks

## Conclusion

ForgeBrainStorm already has a solid foundation with all core features implemented (PR #38 merged). The focus now is on **architectural maturity** and **engineering excellence**.

Phase 1 will establish a clean, testable, maintainable codebase that can support future growth and improvements. Subsequent phases will focus on UX, performance, and operational excellence.

**Key principle**: Work iteratively, maintain quality, document decisions, and deliver value incrementally.
