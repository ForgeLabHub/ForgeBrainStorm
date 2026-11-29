//! Input validation and sanitization.
//!
//! Provides utilities for validating and sanitizing user input:
//! - String validation (length, format, characters)
//! - Email validation
//! - URL validation
//! - XSS prevention (HTML escaping)
//! - SQL injection prevention (parameterized queries)

use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use thiserror::Error;

/// Validation errors.
#[derive(Debug, Clone, Error)]
pub enum ValidationError {
    #[error("Value too short: minimum {min} characters")]
    TooShort { min: usize },
    #[error("Value too long: maximum {max} characters")]
    TooLong { max: usize },
    #[error("Invalid email format")]
    InvalidEmail,
    #[error("Invalid URL format")]
    InvalidUrl,
    #[error("Invalid IP address format")]
    InvalidIp,
    #[error("Contains forbidden characters: {chars}")]
    ForbiddenChars { chars: String },
    #[error("Value does not match pattern: {pattern}")]
    PatternMismatch { pattern: String },
    #[error("Value is required")]
    Required,
}

/// Input validator with chainable methods.
#[derive(Debug, Clone)]
pub struct Validator {
    value: String,
    errors: Vec<ValidationError>,
}

impl Validator {
    /// Create a new validator for a value.
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            errors: Vec::new(),
        }
    }

    /// Check if the value is not empty.
    pub fn required(mut self) -> Self {
        if self.value.trim().is_empty() {
            self.errors.push(ValidationError::Required);
        }
        self
    }

    /// Check minimum length.
    pub fn min_length(mut self, min: usize) -> Self {
        if self.value.len() < min {
            self.errors.push(ValidationError::TooShort { min });
        }
        self
    }

    /// Check maximum length.
    pub fn max_length(mut self, max: usize) -> Self {
        if self.value.len() > max {
            self.errors.push(ValidationError::TooLong { max });
        }
        self
    }

    /// Check if value is a valid email.
    pub fn email(mut self) -> Self {
        if !is_valid_email(&self.value) {
            self.errors.push(ValidationError::InvalidEmail);
        }
        self
    }

    /// Check if value is a valid URL.
    pub fn url(mut self) -> Self {
        if !is_valid_url(&self.value) {
            self.errors.push(ValidationError::InvalidUrl);
        }
        self
    }

    /// Check if value is a valid IP address.
    pub fn ip(mut self) -> Self {
        if self.value.parse::<IpAddr>().is_err() {
            self.errors.push(ValidationError::InvalidIp);
        }
        self
    }

    /// Check for forbidden characters.
    pub fn no_forbidden_chars(mut self, forbidden: &str) -> Self {
        let found: String = self
            .value
            .chars()
            .filter(|c| forbidden.contains(*c))
            .collect();

        if !found.is_empty() {
            self.errors.push(ValidationError::ForbiddenChars {
                chars: found.chars().take(10).collect(),
            });
        }
        self
    }

    /// Check if value matches a regex pattern.
    pub fn matches_pattern(mut self, pattern: &str) -> Self {
        if let Ok(regex) = regex::Regex::new(pattern) {
            if !regex.is_match(&self.value) {
                self.errors.push(ValidationError::PatternMismatch {
                    pattern: pattern.to_string(),
                });
            }
        }
        self
    }

    /// Get all validation errors.
    pub fn errors(&self) -> &[ValidationError] {
        &self.errors
    }

    /// Check if validation passed.
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// Get the validated value (if valid).
    pub fn into_result(self) -> Result<String, Vec<ValidationError>> {
        if self.is_valid() {
            Ok(self.value)
        } else {
            Err(self.errors)
        }
    }
}

/// Check if a string is a valid email address.
pub fn is_valid_email(email: &str) -> bool {
    // Simple email validation regex
    let email_regex = regex::Regex::new(
        r"^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$"
    ).unwrap();
    email_regex.is_match(email) && email.len() <= 254
}

/// Check if a string is a valid URL.
pub fn is_valid_url(url: &str) -> bool {
    url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("ws://")
        || url.starts_with("wss://")
}

/// Escape HTML to prevent XSS attacks.
pub fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
        .replace('/', "&#x2F;")
}

/// Sanitize user input by removing dangerous characters.
pub fn sanitize_input(input: &str) -> String {
    // Remove control characters
    let sanitized: String = input.chars().filter(|c| !c.is_control()).collect();

    // Escape HTML
    escape_html(&sanitized)
}

/// Validate username (alphanumeric + underscore, 3-30 chars).
pub fn validate_username(username: &str) -> Result<(), ValidationError> {
    Validator::new(username)
        .required()
        .min_length(3)
        .max_length(30)
        .matches_pattern(r"^[a-zA-Z0-9_]+$")
        .into_result()
        .map(|_| ())
        .map_err(|errors| errors.into_iter().next().unwrap())
}

/// Validate room code (6 alphanumeric characters).
pub fn validate_room_code(code: &str) -> Result<(), ValidationError> {
    Validator::new(code)
        .required()
        .min_length(6)
        .max_length(6)
        .matches_pattern(r"^[A-Z0-9]+$")
        .into_result()
        .map(|_| ())
        .map_err(|errors| errors.into_iter().next().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validator_required() {
        assert!(Validator::new("").required().is_valid() == false);
        assert!(Validator::new("value").required().is_valid());
    }

    #[test]
    fn test_validator_length() {
        assert!(Validator::new("ab").min_length(3).is_valid() == false);
        assert!(Validator::new("abc").min_length(3).is_valid());
        assert!(Validator::new("abcd").max_length(3).is_valid() == false);
        assert!(Validator::new("abc").max_length(3).is_valid());
    }

    #[test]
    fn test_email_validation() {
        assert!(is_valid_email("user@example.com"));
        assert!(is_valid_email("user.name+tag@example.co.uk"));
        assert!(!is_valid_email("invalid"));
        assert!(!is_valid_email("user@"));
        assert!(!is_valid_email("@example.com"));
    }

    #[test]
    fn test_url_validation() {
        assert!(is_valid_url("http://example.com"));
        assert!(is_valid_url("https://example.com"));
        assert!(is_valid_url("ws://localhost:3000"));
        assert!(is_valid_url("wss://example.com"));
        assert!(!is_valid_url("ftp://example.com"));
        assert!(!is_valid_url("example.com"));
    }

    #[test]
    fn test_html_escaping() {
        assert_eq!(escape_html("<script>"), "&lt;script&gt;");
        assert_eq!(escape_html("\"quote\""), "&quot;quote&quot;");
        assert_eq!(escape_html("'apostrophe'"), "&#x27;apostrophe&#x27;");
    }

    #[test]
    fn test_sanitize_input() {
        assert_eq!(
            sanitize_input("<script>alert('xss')</script>"),
            "&lt;script&gt;alert(&#x27;xss&#x27;)&lt;&#x2F;script&gt;"
        );
        assert_eq!(sanitize_input("normal text"), "normal text");
    }

    #[test]
    fn test_username_validation() {
        assert!(validate_username("valid_user123").is_ok());
        assert!(validate_username("ab").is_err()); // Too short
        assert!(validate_username("invalid-user").is_err()); // Contains hyphen
        assert!(validate_username("user name").is_err()); // Contains space
    }

    #[test]
    fn test_room_code_validation() {
        assert!(validate_room_code("ABC123").is_ok());
        assert!(validate_room_code("abc123").is_err()); // Lowercase
        assert!(validate_room_code("ABC12").is_err()); // Too short
        assert!(validate_room_code("ABC-123").is_err()); // Contains hyphen
    }
}
