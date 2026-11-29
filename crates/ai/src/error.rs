//! AI error types.
//!
//! All AI operations return [`AiResult`] which is an alias for `Result<T, AiError>`.

use thiserror::Error;

/// AI error types.
#[derive(Debug, Error)]
pub enum AiError {
    /// Provider is unavailable or not responding.
    #[error("Provider unavailable: {0}")]
    Unavailable(String),

    /// Rate limit exceeded for provider.
    #[error("Rate limit exceeded for provider: {0}")]
    RateLimited(String),

    /// Invalid response from provider.
    #[error("Invalid response from provider: {0}")]
    InvalidResponse(String),

    /// No providers available for the requested capability.
    #[error("No providers available")]
    NoProvidersAvailable,

    /// Request timeout.
    #[error("Timeout")]
    Timeout,

    /// HTTP request error.
    #[error("HTTP error: {0}")]
    HttpError(String),

    /// JSON serialization/deserialization error.
    #[error("Serialization error: {0}")]
    SerializationError(String),

    /// Internal error.
    #[error("Internal error: {0}")]
    Internal(String),
}

/// Result type for AI operations.
pub type AiResult<T> = Result<T, AiError>;

impl From<reqwest::Error> for AiError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_timeout() {
            AiError::Timeout
        } else if err.is_connect() {
            AiError::Unavailable(err.to_string())
        } else {
            AiError::HttpError(err.to_string())
        }
    }
}

impl From<serde_json::Error> for AiError {
    fn from(err: serde_json::Error) -> Self {
        AiError::SerializationError(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = AiError::Unavailable("openai".to_string());
        assert_eq!(err.to_string(), "Provider unavailable: openai");
    }

    #[test]
    fn test_error_variants() {
        assert!(matches!(AiError::Timeout, AiError::Timeout));
        assert!(matches!(
            AiError::NoProvidersAvailable,
            AiError::NoProvidersAvailable
        ));
    }
}
