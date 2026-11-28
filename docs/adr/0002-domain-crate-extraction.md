# ADR-0002: Domain Crate Extraction

## Status
Accepted

## Context
The server crate (`crates/server`) contained all domain logic mixed with I/O dependencies (tokio, axum, sqlx). This made it impossible to:
- Test domain logic without mocking infrastructure
- Reuse domain types in other contexts (frontend WASM, CLI tools)
- Enforce strict separation between pure logic and I/O

## Decision
Extract pure domain logic into a separate crate: `crates/domain` (package name: `forgebrain-domain`).

### Structure
```
crates/domain/
├── Cargo.toml
└── src/
    ├── lib.rs          # Public API with strict lints
    ├── room.rs         # Room state machine, settings
    ├── player.rs       # Player model, reconnect state
    ├── mode.rs         # Game modes (Classic, Survival, Teams, etc.)
    ├── proposal.rs     # Proposal system for collaborative settings
    ├── chat.rs         # Chat message sanitization, flood control
    ├── cheat.rs        # Cheater powers and budget management
    ├── power_up.rs     # Power-ups (DoublePoints, FreezeTime, etc.)
    └── role.rs         # Account roles (Admin, Cheater)
```

### Strict Rules for Domain Crate
- **NO I/O dependencies**: No tokio, axum, sqlx, redis, or any network/database code
- **NO unwrap() or expect()**: Use proper error handling throughout
- **NO panic**: All code paths must handle errors gracefully
- **100% documented**: `#![deny(missing_docs)]`
- **Pure logic only**: All types must be testable without mocks

### Infrastructure Concerns
Infrastructure concerns remain in `crates/server`:
- WebSocket broadcasting (`tokio::sync::broadcast`)
- Player outbox channels (`tokio::sync::mpsc`)
- Database operations (sqlx)
- HTTP handlers (axum)
- Timers and deadlines (managed by server, not domain)

### Migration Strategy
The server's `domain` module now re-exports from `forgebrain_domain`:
```rust
// crates/server/src/domain/mod.rs
pub use forgebrain_domain::*;
```

This allows existing code to continue working without changes while new code can import directly from `forgebrain_domain`.

## Consequences

### Positive
- **Testability**: Domain logic can be tested without mocks or infrastructure
- **Reusability**: Domain types can be used in frontend WASM, CLI tools, other services
- **Strict lints**: `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`
- **Clear boundaries**: Pure logic vs. I/O is now enforced by the compiler
- **Documentation**: All public APIs must be documented

### Negative
- **Refactoring overhead**: Some types (Room, Player) needed to be stripped of I/O fields
- **Two-step compilation**: Changes to domain types require recompiling both crates
- **Import path confusion**: Need to document whether to use `forgebrain_domain` or `crate::domain`

### Neutral
- **Backward compatibility**: Re-exports maintain existing import paths
- **Future work**: Protocol crate (PR-1.2), storage crate (PR-2.1) will follow same pattern

## Verification
- [ ] Domain crate compiles with `cargo build -p forgebrain-domain`
- [ ] Domain crate passes `cargo test -p forgebrain-domain`
- [ ] Server crate compiles with domain dependency
- [ ] No `unwrap()`, `expect()`, or `panic` in domain code
- [ ] 100% documentation coverage (`cargo doc -p forgebrain-domain`)

## References
- [ARCHITECTURE.md](../ARCHITECTURE.md) - Overall architecture plan
- [PR-1.3 Domain Crate](../ARCHITECTURE.md#pr-13-domain-crate) - Original plan
