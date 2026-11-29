//! ForgeBrain Storage - Database layer for the application
//!
//! This crate contains all database-related code:
//! - PostgreSQL repositories for accounts, history, leaderboard, audit
//! - Database connection management
//! - Migration utilities
//!
//! # Architecture
//!
//! The storage layer is separate from the domain logic to:
//! - Keep domain logic pure and testable
//! - Allow different storage backends (PostgreSQL, Redis, etc.)
//! - Enable easier testing with mock repositories
//!
//! # Modules
//!
//! - [`accounts`] - User account management
//! - [`history`] - Game history and statistics
//! - [`leaderboard`] - Leaderboard and rankings
//! - [`audit`] - Audit logging
//! - [`error`] - Storage-specific errors
//!
//! # Example
//!
//! ```rust,no_run
//! use forgebrain_storage::{Database, accounts::AccountRepository};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let db = Database::connect("postgresql://...", 10).await?;
//!     let repo = AccountRepository::new(db.pool().clone());
//!     
//!     let user = repo.find_by_id(42).await?;
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
#![deny(clippy::expect_used)]

pub mod accounts;
pub mod audit;
pub mod db;
pub mod error;
pub mod history;
pub mod leaderboard;

// Re-export commonly used types
pub use db::Database;
pub use error::{StorageError, StorageResult};
