//! Security module: headers, CSRF, validation, RBAC.
//!
//! This module provides comprehensive security features:
//! - Security headers (XSS, clickjacking, MIME sniffing protection)
//! - CSRF protection with tokens
//! - Input validation and sanitization
//! - Role-based access control (RBAC)

pub mod csrf;
pub mod headers;
pub mod rbac;
pub mod validation;

pub use csrf::{CsrfError, CsrfProtection, CsrfToken};
pub use headers::SecurityHeaders;
pub use rbac::{Permission, Role, RbacError};
pub use validation::{ValidationError, Validator};
