//! Security headers middleware.
//!
//! Adds security headers to all HTTP responses to protect against:
//! - XSS attacks (Content-Security-Policy)
//! - Clickjacking (X-Frame-Options)
//! - MIME type sniffing (X-Content-Type-Options)
//! - Information leakage (X-Powered-By removal)
//! - HSTS (Strict-Transport-Security)
//! - Referrer policy (Referrer-Policy)
//! - Permissions policy (Permissions-Policy)

use axum::{
    http::{header, HeaderValue},
    middleware::Next,
    response::Response,
};

/// Security headers configuration.
#[derive(Debug, Clone)]
pub struct SecurityHeaders {
    /// Content Security Policy
    pub csp: String,
    /// X-Frame-Options (DENY, SAMEORIGIN)
    pub frame_options: String,
    /// Strict-Transport-Security
    pub hsts: String,
    /// Referrer-Policy
    pub referrer_policy: String,
    /// Permissions-Policy
    pub permissions_policy: String,
}

impl Default for SecurityHeaders {
    fn default() -> Self {
        Self {
            // Restrictive CSP: only allow resources from same origin
            csp: "default-src 'self'; \
                  script-src 'self'; \
                  style-src 'self' 'unsafe-inline'; \
                  img-src 'self' data: https:; \
                  font-src 'self'; \
                  connect-src 'self' ws: wss:; \
                  frame-ancestors 'none'; \
                  base-uri 'self'; \
                  form-action 'self'"
                .to_string(),
            // Prevent clickjacking
            frame_options: "DENY".to_string(),
            // Enforce HTTPS for 1 year, include subdomains
            hsts: "max-age=31536000; includeSubDomains; preload".to_string(),
            // Only send referrer for same-origin requests
            referrer_policy: "strict-origin-when-cross-origin".to_string(),
            // Restrict browser features
            permissions_policy: "camera=(), microphone=(), geolocation=(), interest-cohort=()"
                .to_string(),
        }
    }
}

impl SecurityHeaders {
    /// Create a new security headers configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create headers for development (more permissive).
    pub fn development() -> Self {
        Self {
            csp: "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; \
                  connect-src 'self' ws: wss: http: https:;"
                .to_string(),
            frame_options: "SAMEORIGIN".to_string(),
            hsts: "max-age=0".to_string(), // Disabled in dev
            referrer_policy: "no-referrer-when-downgrade".to_string(),
            permissions_policy: "camera=(), microphone=(), geolocation=()".to_string(),
        }
    }

    /// Apply security headers to a response.
    pub fn apply(&self, response: &mut Response) {
        let headers = response.headers_mut();

        // Content-Security-Policy
        if let Ok(value) = HeaderValue::from_str(&self.csp) {
            headers.insert(header::CONTENT_SECURITY_POLICY, value);
        }

        // X-Frame-Options
        if let Ok(value) = HeaderValue::from_str(&self.frame_options) {
            headers.insert("X-Frame-Options", value);
        }

        // X-Content-Type-Options (prevent MIME sniffing)
        headers.insert(
            "X-Content-Type-Options",
            HeaderValue::from_static("nosniff"),
        );

        // Strict-Transport-Security
        if let Ok(value) = HeaderValue::from_str(&self.hsts) {
            headers.insert("Strict-Transport-Security", value);
        }

        // Referrer-Policy
        if let Ok(value) = HeaderValue::from_str(&self.referrer_policy) {
            headers.insert("Referrer-Policy", value);
        }

        // Permissions-Policy
        if let Ok(value) = HeaderValue::from_str(&self.permissions_policy) {
            headers.insert("Permissions-Policy", value);
        }

        // X-XSS-Protection (legacy, but still useful for older browsers)
        headers.insert(
            "X-XSS-Protection",
            HeaderValue::from_static("1; mode=block"),
        );

        // Remove X-Powered-By if present (information leakage)
        headers.remove("X-Powered-By");
        headers.remove("Server");
    }
}

/// Middleware function to add security headers.
pub async fn security_headers_middleware(
    headers: axum::extract::Extension<SecurityHeaders>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    headers.apply(&mut response);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_headers() {
        let headers = SecurityHeaders::default();
        assert!(headers.csp.contains("default-src 'self'"));
        assert_eq!(headers.frame_options, "DENY");
        assert!(headers.hsts.contains("max-age=31536000"));
    }

    #[test]
    fn test_development_headers() {
        let headers = SecurityHeaders::development();
        assert!(headers.csp.contains("'unsafe-inline'"));
        assert_eq!(headers.frame_options, "SAMEORIGIN");
        assert!(headers.hsts.contains("max-age=0"));
    }
}
