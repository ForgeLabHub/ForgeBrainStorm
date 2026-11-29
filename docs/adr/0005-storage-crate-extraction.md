# ADR-0005: Storage Crate Extraction

## Status

Accepted

## Context

The server crate (`crates/server`) contained all database-related code mixed with HTTP/WS handlers. This created several problems:

1. **Tight coupling** - Domain logic was coupled to database implementation
2. **Testing difficulty** - Hard to test database operations without full server
3. **Reusability** - Database operations couldn't be used in other contexts (CLI, background jobs)
4. **Clear boundaries** - No clear separation between storage and application logic

## Decision

Extract all database-related code into a separate crate: `crates/storage` (package name: `forgebrain-storage`).

### Structure

```
crates/storage/
├── Cargo.toml
└── src/
    ├── lib.rs              # Public API with strict lints
    ├── db.rs               # Database connection management
    ├── accounts.rs         # User account repository
    ├── history.rs          # Game history repository
    ├── leaderboard.rs      # Leaderboard repository
    ├── audit.rs            # Audit log repository
    └── error.rs            # Storage-specific errors
```

### Repository Pattern

Each repository provides:
- CRUD operations for its domain
- Business-specific queries
- Proper error handling with `StorageResult<T>`
- Type-safe models with serde serialization

### Strict Rules for Storage Crate

- **No HTTP/WS dependencies** - No axum, tower, or HTTP types
- **No domain logic** - Pure data access, no business rules
- **Proper error handling** - All operations return `StorageResult<T>`
- **Type safety** - All models are strongly typed with serde
- **Transaction support** - Repositories can be used in transactions

### Error Handling

The storage crate defines its own error types:

```rust
pub enum StorageError {
    ConnectionError(String),
    QueryError(String),
    NotFound(String),
    UniqueViolation(String),
    ForeignKeyViolation(String),
    // ...
}
```

These errors map from sqlx errors and provide clear semantics.

### Migration Strategy

The server crate now depends on `forgebrain-storage`:

```rust
// crates/server/Cargo.toml
forgebrain-storage = { path = "../storage" }
```

Existing code can continue using the same patterns, but new code should import from `forgebrain_storage`:

```rust
use forgebrain_storage::{Database, AccountRepository};
```

## Consequences

### Positive

- **Separation of concerns** - Database logic is separate from HTTP/WS logic
- **Testability** - Repositories can be tested independently
- **Reusability** - Storage can be used in CLI, background jobs, other services
- **Clear boundaries** - Compiler enforces separation
- **Better error handling** - Storage-specific errors with clear semantics
- **Type safety** - All models are strongly typed

### Negative

- **Refactoring overhead** - Need to migrate existing code gradually
- **Two-step compilation** - Changes to storage require recompiling both crates
- **Dependency management** - Need to keep domain and storage in sync

### Neutral

- **Backward compatibility** - Server can continue using existing patterns
- **Future work** - Redis cache, query optimization will follow same pattern

## Implementation

### Database Connection

```rust
use forgebrain_storage::Database;

let db = Database::connect(
    "postgresql://user:pass@localhost:5432/forgebrain",
    10  // max connections
).await?;
```

### Repository Usage

```rust
use forgebrain_storage::{AccountRepository, HistoryRepository};

let accounts = AccountRepository::new(db.pool().clone());
let history = HistoryRepository::new(db.pool().clone());

// Find user
let user = accounts.find_by_id(42).await?;

// Save game
history.save_game(&game_info, &outcomes).await?;
```

### Error Handling

```rust
use forgebrain_storage::{StorageError, StorageResult};

async fn get_user(id: i64) -> StorageResult<User> {
    accounts.find_by_id(id).await
}
```

## Verification

- [ ] Storage crate compiles: `cargo build -p forgebrain-storage`
- [ ] All tests pass: `cargo test -p forgebrain-storage`
- [ ] Server compiles with storage dependency
- [ ] No HTTP/WS dependencies in storage crate
- [ ] All repositories have proper error handling
- [ ] Documentation is complete

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) - Overall architecture plan
- [Storage Crate Source](../../crates/storage/) - Implementation
