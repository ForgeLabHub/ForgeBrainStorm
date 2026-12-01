//! Pure domain logic for ForgeBrain
//!
//! This crate contains pure business logic with NO I/O dependencies.
//! It can be used in:
//! - Backend server (crates/server)
//! - Frontend WASM (future)
//! - CLI tools (xtask)
//!
//! # Strict Rules
//!
//! - NO tokio, axum, sqlx, redis, or any I/O
//! - NO unwrap() or expect() in production code
//! - All public APIs must be documented
//! - All logic must be testable without mocks

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![deny(clippy::unimplemented)]
#![deny(clippy::unreachable)]
#![allow(clippy::module_name_repetitions)]
// Tests assert with `expect`: a panic there is the failure report, not a bug.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used, clippy::panic))]

pub mod application;
pub mod chat;
pub mod cheat;
pub mod cheat_rules;
pub mod client;
pub mod effects;
pub mod mode;
pub mod owner;
pub mod permissions;
pub mod player;
pub mod power_up;
pub mod proposal;
pub mod role;
pub mod room;

// Re-export commonly used types
pub use application::{Application, ApplicationStatus, ApplicationType};
pub use client::ClientInfo;
pub use mode::GameMode;
pub use owner::{GhostSession, OwnerAction, OwnerPower};
pub use permissions::{Permission, PermissionChecker, PermissionError};
pub use player::Player;
pub use proposal::{Proposal, ProposalType};
pub use role::Role;
pub use room::{Room, RoomSettings, RoomState};
