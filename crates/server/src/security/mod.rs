//! Security module: headers, CSRF, validation, RBAC.
//!
//! This module provides comprehensive security features:
//! - Security headers (XSS, clickjacking, MIME sniffing protection)
//! - CSRF protection with tokens
//! - Input validation and sanitization
//! - Role-based access control (RBAC)

// Validators, RBAC helpers and header presets kept as a toolkit; not every
// helper has a route calling it yet.
#![allow(dead_code)]

pub mod csrf;
pub mod headers;
pub mod rbac;
pub mod validation;

pub use csrf::CsrfProtection;
pub use headers::SecurityHeaders;
