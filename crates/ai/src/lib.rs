//! ForgeBrain AI - Multi-provider AI backend with fallback and load balancing.
//!
//! This crate provides:
//! - Multi-provider support (GigaChat, OpenAI, Ollama, etc.)
//! - Automatic failover between providers
//! - Circuit breaker pattern for failing providers
//! - Response caching to reduce API calls
//! - Dynamic provider selection based on availability and cost
//!
//! # Architecture
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────┐
//! │                      AiRouter                            │
//! │  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐  │
//! │  │  GigaChat    │  │   OpenAI     │  │   Ollama     │  │
//! │  │  Provider    │  │  Provider    │  │  Provider    │  │
//! │  └──────────────┘  └──────────────┘  └──────────────┘  │
//! └─────────────────────────────────────────────────────────┘
//!                            │
//!                            ▼
//!                    ┌──────────────┐
//!                    │  AiCache     │
//!                    │  (in-memory) │
//!                    └──────────────┘
//! ```
//!
//! # Example
//!
//! ```rust,no_run
//! use forgebrain_ai::{AiRouter, ProviderConfig, ProviderType, AiCapability};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let config = ProviderConfig {
//!         name: "openai".to_string(),
//!         provider_type: ProviderType::OpenAI,
//!         api_key: Some("sk-...".to_string()),
//!         api_endpoint: None,
//!         model: "gpt-4".to_string(),
//!         max_concurrent: 10,
//!         timeout_secs: 30,
//!         capabilities: vec![AiCapability::QuestionGeneration],
//!         cost_per_1k_tokens: 0.03,
//!         enabled: true,
//!     };
//!
//!     let router = AiRouter::new(vec![config]);
//!     // Use router to generate questions
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
#![deny(clippy::expect_used)]

pub mod cache;
pub mod error;
pub mod provider;
pub mod providers;
pub mod router;
pub mod types;

// Re-export commonly used types
pub use cache::AiCache;
pub use error::{AiError, AiResult};
pub use provider::AiProvider;
pub use router::AiRouter;
pub use types::{
    AiCapability, AiQuestion, GenerationRequest, GenerationResponse, ProviderConfig, ProviderType,
};
