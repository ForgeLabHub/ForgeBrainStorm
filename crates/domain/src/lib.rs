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

pub mod chat;
pub mod cheat;
pub mod mode;
pub mod player;
pub mod power_up;
pub mod proposal;
pub mod role;
pub mod room;
pub mod permissions;
pub mod application;
pub mod owner;

// Re-export commonly used types
pub use mode::GameMode;
pub use player::Player;
pub use proposal::{Proposal, ProposalType};
pub use role::Role;
pub use room::{Room, RoomSettings, RoomState};
pub use permissions::{Permission, PermissionChecker, PermissionError};
pub use application::{Application, ApplicationType, ApplicationStatus};
pub use owner::{OwnerPower, GhostSession, OwnerAction};
