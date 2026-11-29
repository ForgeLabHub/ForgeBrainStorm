//! CSRF (Cross-Site Request Forgery) protection.
//!
//! Implements the double-submit cookie pattern:
//! 1. Server generates a CSRF token and sends it as a cookie
//! 2. Client must include the token in request header (X-CSRF-Token)
//! 3. Server validates that header matches the cookie
//!
//! This prevents CSRF attacks because:
//! - Attacker cannot read cookies from other origins
//! - Attacker cannot forge the correct header value

use axum::{
    http::{header, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use time::OffsetDateTime;

/// CSRF protection errors.
#[derive(Debug, Error)]
pub enum CsrfError {
    #[error("Missing CSRF token in request")]
    MissingToken,
    #[error("Invalid CSRF token format")]
    InvalidToken,
    #[error("CSRF token mismatch")]
    TokenMismatch,
    #[error("CSRF token expired")]
    TokenExpired,
}

impl IntoResponse for CsrfError {
    fn into_response(self) -> Response {
        let status = StatusCode::FORBIDDEN;
        let body = serde_json::json!({
            "error": "csrf_error",
            "message": self.to_string()
        });
        (status, axum::Json(body)).into_response()
    }
}

/// CSRF token with metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsrfToken {
    /// The token value (base64 encoded)
    pub token: String,
    /// When the token was created (Unix timestamp)
    pub created_at: i64,
    /// Token expiration time (Unix timestamp)
    pub expires_at: i64,
}

impl CsrfToken {
    /// Generate a new CSRF token.
    pub fn generate(validity_hours: i64) -> Self {
        let mut rng = rand::thread_rng();
        let token_bytes: [u8; 32] = rng.gen();
        let token = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, token_bytes);

        let now = OffsetDateTime::now_utc().unix_timestamp();
        let expires_at = now + (validity_hours * 3600);

        Self {
            token,
            created_at: now,
            expires_at,
        }
    }

    /// Check if the token is expired.
    pub fn is_expired(&self) -> bool {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        now > self.expires_at
    }

    /// Validate the token format.
    pub fn is_valid(&self) -> bool {
        // Token should be base64 encoded 32 bytes = 44 characters
        self.token.len() == 44 && !self.is_expired()
    }
}

/// CSRF protection configuration.
#[derive(Debug, Clone)]
pub struct CsrfProtection {
    /// Cookie name for CSRF token
    pub cookie_name: String,
    /// Header name for CSRF token
    pub header_name: String,
    /// Token validity in hours
    pub validity_hours: i64,
    /// Whether CSRF protection is enabled
    pub enabled: bool,
}

impl Default for CsrfProtection {
    fn default() -> Self {
        Self {
            cookie_name: "csrf_token".to_string(),
            header_name: "X-CSRF-Token".to_string(),
            validity_hours: 24,
            enabled: true,
        }
    }
}

impl CsrfProtection {
    /// Create a new CSRF protection configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Generate a new CSRF token and set it as a cookie.
    pub fn generate_token(&self) -> (CsrfToken, String) {
        let token = CsrfToken::generate(self.validity_hours);
        let cookie = format!(
            "{}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
            self.cookie_name,
            token.token,
            self.validity_hours * 3600
        );
        (token, cookie)
    }

    /// Validate CSRF token from request.
    pub fn validate(&self, cookie_token: Option<&str>, header_token: Option<&str>) -> Result<(), CsrfError> {
        if !self.enabled {
            return Ok(());
        }

        let cookie_token = cookie_token.ok_or(CsrfError::MissingToken)?;
        let header_token = header_token.ok_or(CsrfError::MissingToken)?;

        // Parse the cookie token
        let cookie_csrf: CsrfToken = serde_json::from_str(cookie_token)
            .map_err(|_| CsrfError::InvalidToken)?;

        // Check expiration
        if cookie_csrf.is_expired() {
            return Err(CsrfError::TokenExpired);
        }

        // Compare tokens
        if cookie_csrf.token != header_token {
            return Err(CsrfError::TokenMismatch);
        }

        Ok(())
    }
}

/// Middleware to validate CSRF tokens on state-changing requests.
pub async fn csrf_middleware(
    config: axum::extract::Extension<CsrfProtection>,
    request: axum::extract::Request,
    next: Next,
) -> Result<Response, CsrfError> {
    // Only validate state-changing methods
    let method = request.method().clone();
    if method == axum::http::Method::GET
        || method == axum::http::Method::HEAD
        || method == axum::http::Method::OPTIONS
    {
        return Ok(next.run(request).await);
    }

    // Extract CSRF token from cookie
    let cookie_header = request
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok());

    let cookie_token = cookie_header.and_then(|cookies| {
        cookies
            .split(';')
            .find(|c| c.trim().starts_with(&format!("{}=", config.cookie_name)))
            .map(|c| c.trim().split('=').nth(1).unwrap_or(""))
    });

    // Extract CSRF token from header
    let header_token = request
        .headers()
        .get(&config.header_name)
        .and_then(|v| v.to_str().ok());

    // Validate
    config.validate(cookie_token, header_token)?;

    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_token() {
        let token = CsrfToken::generate(24);
        assert!(token.is_valid());
        assert!(!token.is_expired());
        assert_eq!(token.token.len(), 44);
    }

    #[test]
    fn test_expired_token() {
        let mut token = CsrfToken::generate(24);
        token.expires_at = 0; // Expired in the past
        assert!(token.is_expired());
    }

    #[test]
    fn test_csrf_protection() {
        let protection = CsrfProtection::new();
        let (token, cookie) = protection.generate_token();

        assert!(token.is_valid());
        assert!(cookie.contains("csrf_token="));
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
    }
}
