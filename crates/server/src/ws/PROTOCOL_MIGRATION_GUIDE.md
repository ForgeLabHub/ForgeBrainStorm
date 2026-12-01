# WebSocket Protocol Migration Guide

This guide explains how to migrate from string-based WebSocket message handling to typed protocol messages.

## Overview

The ForgeBrain WebSocket protocol is migrating from string-based message parsing to typed messages using the `forgebrain-protocol` crate. This provides:

- **Type safety** - Compile-time guarantees that message types are used correctly
- **Validation** - Automatic validation of message payloads
- **Documentation** - Types serve as living documentation
- **WASM compatibility** - Same types can be used in frontend

## Current State

The migration is in progress. The old string-based code still works, but new code should use typed messages.

### What's Done

- ✅ Protocol crate created (`crates/protocol`)
- ✅ ID newtypes defined (RoomCode, UserId, QuestionId, SessionId)
- ✅ Message enums defined (ClientMessage, ServerMessage)
- ✅ Validation functions implemented
- ✅ Integration helpers created (`ws::protocol_integration`)

### What's In Progress

- ⏳ Gradual migration of ws/mod.rs to use typed messages
- ⏳ Replace string literals with typed enums
- ⏳ Add integration tests

### What's Next

- ⏳ Compile protocol crate to WASM
- ⏳ Generate TypeScript bindings
- ⏳ Use typed messages in frontend

## Migration Examples

### Before (String-Based)

```rust
let msg_type = message["type"].as_str().unwrap_or("");
match msg_type {
    "join_room" => {
        let code = message["data"]["code"].as_str().ok_or("missing code")?;
        if code.len() != 6 {
            return Err("invalid room code");
        }
        // ... handle join room
    }
    "submit_answer" => {
        let answer_index = message["data"]["answer_index"].as_u64().ok_or("missing answer")?;
        // ... handle submit answer
    }
    _ => {
        return Err("unknown message type");
    }
}
```

### After (Typed)

```rust
use forgebrain_protocol::{ClientMessage, validate_room_code};

let msg: ClientMessage = serde_json::from_str(&text)?;
match msg {
    ClientMessage::JoinRoom { code } => {
        // code is already validated as RoomCode
        // No need to check length or format
        let room_code = code.as_str();
        // ... handle join room
    }
    ClientMessage::SubmitAnswer { question_id, option_index } => {
        // question_id is QuestionId, option_index is u8
        let qid = question_id.as_usize();
        // ... handle submit answer
    }
    _ => {
        // Handle other message types
    }
}
```

## Step-by-Step Migration

### Step 1: Import Protocol Types

Add imports at the top of your file:

```rust
use forgebrain_protocol::{ClientMessage, ServerMessage, RoomCode, UserId, QuestionId};
use forgebrain_protocol::{validate_room_code, validate_option_index};
```

### Step 2: Use Integration Helpers

Use the helpers in `ws::protocol_integration`:

```rust
use crate::ws::protocol_integration::{
    parse_client_message,
    format_server_message,
    validate_room_code_str,
};

// Parse incoming message
let msg = parse_client_message(&text)?;

// Format outgoing message
let response = format_server_message(&ServerMessage::Error {
    message: "Something went wrong".to_string(),
    code: None,
})?;
```

### Step 3: Replace String Literals Gradually

Replace one message type at a time:

```rust
// Before
if msg_type == "join_room" {
    // ...
}

// After
match msg {
    ClientMessage::JoinRoom { code } => {
        // ...
    }
    _ => {}
}
```

### Step 4: Use Validation Functions

Replace manual validation with protocol validation:

```rust
// Before
if code.len() != 6 || !code.chars().all(|c| c.is_alphanumeric()) {
    return Err("invalid room code");
}

// After
validate_room_code_str(code)?;
```

## Testing

Add tests for the new typed message handling:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use forgebrain_protocol::ClientMessage;

    #[test]
    fn test_join_room_parsing() {
        let text = r#"{"type":"join_room","data":{"code":"ABC123"}}"#;
        let msg = parse_client_message(text).unwrap();
        match msg {
            ClientMessage::JoinRoom { code } => {
                assert_eq!(code.as_str(), "ABC123");
            }
            _ => panic!("Expected JoinRoom"),
        }
    }
}
```

## Common Patterns

### Pattern 1: Message Dispatch

```rust
let msg = parse_client_message(&text)?;
match msg {
    ClientMessage::JoinRoom { code } => handle_join_room(code, &state).await?,
    ClientMessage::StartGame => handle_start_game(&room).await?,
    ClientMessage::SubmitAnswer { question_id, option_index } => {
        handle_submit_answer(question_id, option_index, &room).await?
    }
    _ => {}
}
```

### Pattern 2: Error Handling

```rust
let result = handle_message(&text).await;
if let Err(e) = result {
    let error_msg = ServerMessage::Error {
        message: e.to_string(),
        code: Some("handler_error".to_string()),
    };
    let error_json = format_server_message(&error_msg)?;
    out_tx.send(error_json)?;
}
```

### Pattern 3: Response Formatting

```rust
let response = ServerMessage::PlayersUpdated {
    players: room.players.values().map(|p| PlayerInfo {
        sid: p.sid.clone(),
        name: p.username.clone(),
        user_id: p.user_id.map(UserId::new),
        score: p.score,
        streak: p.streak,
        lives: Some(p.lives),
        team: p.team,
        is_host: p.sid == room.host_sid,
        is_spectator: false,
    }).collect(),
};
let json = format_server_message(&response)?;
broadcast_tx.send(json)?;
```

## Troubleshooting

### Error: "unknown variant `join_room`, expected `JoinRoom`"

This happens when the JSON doesn't match the expected format. Make sure you're using the correct tag format:

```json
{ "type": "join_room", "data": { "code": "ABC123" } }
```

Not:

```json
{ "JoinRoom": { "code": "ABC123" } }
```

### Error: "missing field `code`"

The RoomCode newtype expects a string. Make sure you're sending a string, not an object:

```json
{ "type": "join_room", "data": { "code": "ABC123" } }
```

Not:

```json
{ "type": "join_room", "data": { "code": { "value": "ABC123" } } }
```

## Resources

- [Protocol Crate Documentation](../../../protocol/README.md)
- [ADR-0003: Protocol Crate](../../../../docs/adr/0003-protocol-crate.md)
- [WebSocket Handler](./mod.rs)
- [Integration Helpers](./protocol_integration.rs)
