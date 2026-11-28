# ForgeBrain Protocol

Shared protocol types for ForgeBrain backend and frontend (WASM).

## Overview

This crate defines the communication protocol between ForgeBrain clients and servers:

- **ID Newtypes** - Type-safe wrappers for identifiers (RoomCode, UserId, QuestionId, SessionId)
- **Message Types** - WebSocket message enums (ClientMessage, ServerMessage)
- **Validation** - Shared validation logic for protocol data

## Usage

### Backend (Rust)

```rust
use forgebrain_protocol::{ClientMessage, RoomCode, validate_room_code};

// Parse incoming message
let msg: ClientMessage = serde_json::from_str(&text)?;
match msg {
    ClientMessage::JoinRoom { code } => {
        // code is a validated RoomCode
        println!("Joining room: {}", code);
    }
    _ => {}
}

// Validate room code
validate_room_code("ABC123")?;
```

### Frontend (WASM)

```rust
// Compile to wasm32-unknown-unknown
// Use wasm-bindgen to generate TypeScript bindings
```

## Message Format

All messages follow the format:

```json
{
  "type": "message_type",
  "data": { ... }
}
```

### Client Messages

- `join_room` - Join a room by code
- `start_game` - Start the game (host only)
- `submit_answer` - Submit an answer to the current question
- `use_power_up` - Use a power-up
- `use_cheat_power` - Use a cheat power (cheater role only)

### Server Messages

- `room_joined` - Confirmation of joining a room
- `players_updated` - Player list changed
- `player_joined` - A player joined the room
- `player_left` - A player left the room
- `question_emitted` - New question available
- `answer_result` - Result of submitted answer
- `power_ups` - Player's power-up hand
- `cheat_state` - Cheat power budget
- `cheat_reveal` - Cheat power revealed correct answer
- `options_hidden` - Options hidden by power-up
- `error` - Error message
- `game_over` - Game over with final scores

## ID Types

### RoomCode

6-character alphanumeric room identifier.

```rust
let code = RoomCode::new("ABC123");
assert_eq!(code.as_str(), "ABC123");
```

### UserId

i64 user ID from database.

```rust
let id = UserId::new(42);
assert_eq!(id.as_i64(), 42);
```

### QuestionId

usize question index in the question list.

```rust
let id = QuestionId::new(5);
assert_eq!(id.as_usize(), 5);
```

### SessionId

UUID session identifier.

```rust
let id = SessionId::new("uuid-string");
assert_eq!(id.as_str(), "uuid-string");
```

## Validation

### Room Code

Must be exactly 6 alphanumeric characters.

```rust
validate_room_code("ABC123")?; // OK
validate_room_code("ABC12")?;  // Error: too short
validate_room_code("ABC-12")?; // Error: non-alphanumeric
```

### Option Index

Must be within [0, num_options).

```rust
validate_option_index(0, 4)?; // OK
validate_option_index(4, 4)?; // Error: out of bounds
```

### Question

Must have non-empty text and at least 2 non-empty options.

```rust
validate_question(&("What is 2+2?", vec!["3", "4", "5"]))?; // OK
validate_question(&("", vec!["3", "4"]))?; // Error: empty text
```

## Testing

```bash
cargo test -p forgebrain-protocol
```

## Documentation

```bash
cargo doc -p forgebrain-protocol --open
```

## License

MIT
