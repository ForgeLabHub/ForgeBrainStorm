# ADR-0003: Protocol Crate

## Status

Accepted

## Context

ForgeBrain needs a shared protocol definition between backend (Rust) and frontend (Svelte/WASM). Currently, message types are defined ad-hoc in WebSocket handlers using string literals, which:
- Makes it easy to introduce typos and inconsistencies
- Prevents compile-time validation of message formats
- Makes it impossible to share types between backend and frontend
- Complicates testing and documentation

## Decision

Create a dedicated `forgebrain-protocol` crate that defines:

1. **ID Newtypes** - Type-safe wrappers for different ID types:
   - `RoomCode` - 6-character alphanumeric room identifier
   - `UserId` - i64 user ID from database
   - `QuestionId` - usize question index
   - `SessionId` - UUID session identifier

2. **Message Types** - Enums for client and server messages:
   - `ClientMessage` - messages from client to server (JoinRoom, StartGame, SubmitAnswer, UsePowerUp, UseCheatPower)
   - `ServerMessage` - messages from server to client (RoomJoined, PlayersUpdated, QuestionEmitted, AnswerResult, etc.)

3. **Validation Functions** - Shared validation logic:
   - `validate_room_code` - validates 6-char alphanumeric codes
   - `validate_option_index` - validates answer indices
   - `validate_question` - validates question structure

4. **Wire Format** - JSON serialization with tagged enums:
   ```json
   { "type": "join_room", "data": { "code": "ABC123" } }
   ```

## Consequences

### Positive

- **Type Safety** - Compile-time guarantees that message types are used correctly
- **Shared Code** - Same types can be used in backend and frontend (via WASM)
- **Validation** - Centralized validation logic prevents invalid data
- **Documentation** - Types serve as living documentation of the protocol
- **Testing** - Easy to test serialization/deserialization
- **Refactoring** - Changes to message format are caught at compile time

### Negative

- **Migration Effort** - Need to gradually replace string literals with typed messages
- **Learning Curve** - Developers need to learn the new type system
- **Serialization Overhead** - Tagged enums add a small performance cost (negligible for this use case)

### Neutral

- **Backward Compatibility** - Can migrate gradually, old and new code can coexist
- **WASM Support** - Protocol crate is designed to compile to wasm32-unknown-unknown

## Implementation Plan

### Phase 1: Foundation (Current)
- ✅ Create protocol crate structure
- ✅ Define ID newtypes (RoomCode, UserId, QuestionId, SessionId)
- ✅ Define message enums (ClientMessage, ServerMessage)
- ✅ Implement validation functions
- ✅ Add comprehensive tests
- ✅ Add to server dependencies

### Phase 2: Integration (Next)
- ⏳ Replace string literals in ws/mod.rs with typed messages
- ⏳ Use validation functions in request handlers
- ⏳ Update WebSocket message parsing to use protocol types
- ⏳ Add integration tests

### Phase 3: Frontend (Future)
- ⏳ Compile protocol crate to WASM
- ⏳ Generate TypeScript bindings (via wasm-bindgen)
- ⏳ Use typed messages in Svelte frontend

## Migration Strategy

Gradual migration without breaking existing functionality:

1. **Add dependency** - Add forgebrain-protocol to server Cargo.toml
2. **Import types** - Use protocol types alongside existing string-based code
3. **Replace incrementally** - Replace one message type at a time
4. **Test thoroughly** - Ensure no regressions in WebSocket communication
5. **Remove old code** - Delete string literals once fully migrated

Example migration:
```rust
// Before
if msg_type == "join_room" {
    let code = msg["code"].as_str().ok_or("missing code")?;
    // ...
}

// After
use forgebrain_protocol::{ClientMessage, RoomCode};
match serde_json::from_str::<ClientMessage>(&text)? {
    ClientMessage::JoinRoom { code } => {
        // code is already validated RoomCode
    }
}
```

## Verification

- ✅ Protocol crate compiles: `cargo build -p forgebrain-protocol`
- ✅ All tests pass: `cargo test -p forgebrain-protocol`
- ✅ Documentation generated: `cargo doc -p forgebrain-protocol`
- ✅ Types serialize correctly: serde round-trip tests
- ⏳ Integration with server: ws/mod.rs uses protocol types
- ⏳ No string literals remain for message types

## Alternatives Considered

### Alternative 1: Code Generation
Generate types from OpenAPI/Protobuf schema.

**Pros**: Single source of truth, automatic client generation
**Cons**: Added complexity, build-time dependency, overkill for this project size

### Alternative 2: String Constants
Use constants for message type strings.

**Pros**: Simple, no new dependencies
**Cons**: No type safety, easy to misuse, doesn't solve payload validation

### Alternative 3: JSON Schema
Define protocol in JSON Schema, validate at runtime.

**Pros**: Language-agnostic, flexible
**Cons**: Runtime validation only, no compile-time safety

**Decision**: Protocol crate provides the best balance of type safety, simplicity, and maintainability for this project.

## References

- [Protocol Crate Source](../../crates/protocol/)
- [WebSocket Implementation](../../crates/server/src/ws/mod.rs)
- [RFC: Typed WebSocket Protocol](https://github.com/ForgeLabHub/ForgeBrainStorm/issues/XX)
