//! Protocol integration helpers for WebSocket handlers.
//!
//! This module provides helper functions to gradually migrate from string-based
//! message parsing to typed protocol messages from forgebrain-protocol crate.
//!
//! # Migration Strategy
//!
//! 1. Use `parse_client_message` to parse incoming messages into typed enums
//! 2. Use `format_server_message` to serialize outgoing messages
//! 3. Use validation functions from forgebrain_protocol for input validation
//!
//! # Example
//!
//! ```rust
//! use crate::ws::protocol_integration::parse_client_message;
//! use forgebrain_protocol::ClientMessage;
//!
//! let text = r#"{"type":"join_room","data":{"code":"ABC123"}}"#;
//! match parse_client_message(text) {
//!     Ok(ClientMessage::JoinRoom { code }) => {
//!         // code is a validated RoomCode
//!         println!("Joining room: {}", code);
//!     }
//!     Ok(_) => {}
//!     Err(e) => eprintln!("Parse error: {}", e),
//! }
//! ```

// Typed protocol helpers used by tests and by future message routing.
#![allow(dead_code)]

use forgebrain_protocol::{ClientMessage, ServerMessage, ValidationError};
use serde_json::Value;

/// Parse a JSON string into a typed ClientMessage.
///
/// This function attempts to parse the incoming JSON into a typed message enum.
/// If parsing fails, it returns the original JSON value for backward compatibility.
///
/// # Arguments
///
/// * `text` - JSON string from WebSocket
///
/// # Returns
///
/// * `Ok(ClientMessage)` - Successfully parsed message
/// * `Err(serde_json::Error)` - Parse failed
pub fn parse_client_message(text: &str) -> Result<ClientMessage, serde_json::Error> {
    serde_json::from_str(text)
}

/// Parse a JSON Value into a typed ClientMessage.
///
/// Similar to `parse_client_message` but accepts a pre-parsed JSON Value.
pub fn parse_client_message_from_value(value: Value) -> Result<ClientMessage, serde_json::Error> {
    serde_json::from_value(value)
}

/// Format a ServerMessage as a JSON string.
///
/// This function serializes a typed ServerMessage into the wire format.
pub fn format_server_message(msg: &ServerMessage) -> Result<String, serde_json::Error> {
    serde_json::to_string(msg)
}

/// Validate a room code using protocol validation.
///
/// # Arguments
///
/// * `code` - Room code string to validate
///
/// # Returns
///
/// * `Ok(())` - Valid room code
/// * `Err(ValidationError)` - Invalid room code
pub fn validate_room_code_str(code: &str) -> Result<(), ValidationError> {
    forgebrain_protocol::validate_room_code(code)
}

/// Validate an option index using protocol validation.
///
/// # Arguments
///
/// * `index` - Option index to validate
/// * `num_options` - Total number of options
///
/// # Returns
///
/// * `Ok(())` - Valid option index
/// * `Err(ValidationError)` - Invalid option index
pub fn validate_option_index_u8(index: u8, num_options: u8) -> Result<(), ValidationError> {
    forgebrain_protocol::validate_option_index(index, num_options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_join_room() {
        let text = r#"{"type":"join_room","data":{"code":"ABC123"}}"#;
        let msg = parse_client_message(text).unwrap();
        match msg {
            ClientMessage::JoinRoom { code } => {
                assert_eq!(code.as_str(), "ABC123");
            }
            _ => panic!("Expected JoinRoom message"),
        }
    }

    #[test]
    fn test_parse_submit_answer() {
        let text = r#"{"type":"submit_answer","data":{"question_id":0,"option_index":2}}"#;
        let msg = parse_client_message(text).unwrap();
        match msg {
            ClientMessage::SubmitAnswer {
                question_id,
                option_index,
            } => {
                assert_eq!(question_id.as_usize(), 0);
                assert_eq!(option_index, 2);
            }
            _ => panic!("Expected SubmitAnswer message"),
        }
    }

    #[test]
    fn test_format_server_message() {
        let msg = ServerMessage::Error {
            message: "Room not found".to_string(),
            code: Some("room_not_found".to_string()),
        };
        let json = format_server_message(&msg).unwrap();
        assert!(json.contains("error"));
        assert!(json.contains("Room not found"));
    }

    #[test]
    fn test_validate_room_code() {
        assert!(validate_room_code_str("ABC123").is_ok());
        assert!(validate_room_code_str("ABC12").is_err());
        assert!(validate_room_code_str("ABC-12").is_err());
    }

    #[test]
    fn test_validate_option_index() {
        assert!(validate_option_index_u8(0, 4).is_ok());
        assert!(validate_option_index_u8(3, 4).is_ok());
        assert!(validate_option_index_u8(4, 4).is_err());
    }
}
