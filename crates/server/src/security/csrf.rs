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
    /// `SameSite` attribute of the cookie; mirrors the session cookie so a
    /// cross-site SPA keeps both halves of the double-submit pair.
    pub same_site: String,
    /// Add the `Secure` attribute (mandatory for `SameSite=None`).
    pub secure: bool,
}

impl Default for CsrfProtection {
    fn default() -> Self {
        Self {
            cookie_name: "csrf_token".to_string(),
            header_name: "X-CSRF-Token".to_string(),
            validity_hours: 24,
            enabled: true,
            same_site: "Lax".into(),
            secure: false,
        }
    }
}

impl CsrfProtection {
    /// Create a new CSRF protection configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Generate a new CSRF token and the cookie that carries it.
    ///
    /// The cookie is deliberately not `HttpOnly`: the double-submit pattern
    /// requires the SPA to echo the value back in a header.
    pub fn generate_token(&self) -> (CsrfToken, String) {
        let token = CsrfToken::generate(self.validity_hours);
        let secure = if self.secure { "; Secure" } else { "" };
        let cookie = format!(
            "{}={}; Path=/; SameSite={}{secure}; Max-Age={}",
            self.cookie_name,
            token.token,
            self.same_site,
            self.validity_hours * 3600
        );
        (token, cookie)
    }

    /// Validate CSRF token from request.
    pub fn validate(
        &self,
        cookie_token: Option<&str>,
        header_token: Option<&str>,
    ) -> Result<(), CsrfError> {
        if !self.enabled {
            return Ok(());
        }

        let cookie_token = cookie_token.ok_or(CsrfError::MissingToken)?;
        let header_token = header_token.ok_or(CsrfError::MissingToken)?;

        if cookie_token.len() != 44 {
            return Err(CsrfError::InvalidToken);
        }
        if cookie_token.as_bytes() != header_token.as_bytes() {
            return Err(CsrfError::TokenMismatch);
        }

        Ok(())
    }
}

/// Issue a CSRF cookie when the caller has none, and hand the token back.
pub async fn csrf_token_handler(config: axum::extract::Extension<CsrfProtection>) -> Response {
    let (token, cookie) = config.generate_token();
    let mut response = axum::Json(serde_json::json!({ "token": token.token })).into_response();
    if let Ok(value) = header::HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

/// Middleware to validate CSRF tokens on state-changing requests.
///
/// Unauthenticated calls (register, login) carry no ambient authority, so a
/// forged request cannot do anything a direct call could not. Everything else
/// must echo the cookie in the header.
pub async fn csrf_middleware(
    config: axum::extract::Extension<CsrfProtection>,
    request: axum::extract::Request,
    next: Next,
) -> Result<Response, CsrfError> {
    let method = request.method().clone();
    let cookie_header = request
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let authenticated =
        cookie_header.contains(&format!("{}=", crate::middleware::auth::SESSION_COOKIE));

    if method == axum::http::Method::GET
        || method == axum::http::Method::HEAD
        || method == axum::http::Method::OPTIONS
    {
        let mut response = next.run(request).await;
        if !cookie_header.contains(&format!("{}=", config.cookie_name)) {
            let (_, cookie) = config.generate_token();
            if let Ok(value) = header::HeaderValue::from_str(&cookie) {
                response.headers_mut().append(header::SET_COOKIE, value);
            }
        }
        return Ok(response);
    }

    if authenticated {
        let cookie_token = cookie_header
            .split(';')
            .find_map(|c| c.trim().strip_prefix(&format!("{}=", config.cookie_name)));
        let header_token = request
            .headers()
            .get(&config.header_name)
            .and_then(|v| v.to_str().ok());
        config.validate(cookie_token, header_token)?;
    }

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
        // Double-submit: the SPA must read the cookie, so it cannot be HttpOnly,
        // and the cookie value is the raw token the client echoes back.
        assert!(!cookie.contains("HttpOnly"));
        assert!(cookie.contains(&token.token));
        assert!(cookie.contains("SameSite=Lax"));
    }
}
