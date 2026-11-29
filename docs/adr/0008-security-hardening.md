# ADR-0008: Security Hardening

## Status

Accepted

## Context

ForgeBrainStorm requires comprehensive security measures to protect against common web vulnerabilities:

1. **XSS (Cross-Site Scripting)** - Attackers injecting malicious scripts
2. **CSRF (Cross-Site Request Forgery)** - Unauthorized actions on behalf of users
3. **Clickjacking** - Tricking users into clicking invisible elements
4. **MIME Sniffing** - Browsers misinterpreting content types
5. **Information Leakage** - Exposing server technology details
6. **Unauthorized Access** - Users accessing restricted features

Without proper security:
- Users could be vulnerable to XSS attacks
- State-changing operations could be forged
- Sensitive information could be leaked
- Unauthorized access to admin features

## Decision

Implement a comprehensive security module with four components:

### 1. Security Headers (`security/headers.rs`)

Adds protective HTTP headers to all responses:

- **Content-Security-Policy (CSP)** - Prevents XSS by restricting resource sources
- **X-Frame-Options** - Prevents clickjacking (DENY or SAMEORIGIN)
- **X-Content-Type-Options** - Prevents MIME sniffing (nosniff)
- **Strict-Transport-Security (HSTS)** - Enforces HTTPS
- **Referrer-Policy** - Controls referrer information
- **Permissions-Policy** - Restricts browser features
- **X-XSS-Protection** - Legacy XSS protection

Two configurations:
- **Production**: Strict CSP, DENY frame options, HSTS enabled
- **Development**: Permissive CSP, SAMEORIGIN frame options, HSTS disabled

### 2. CSRF Protection (`security/csrf.rs`)

Implements double-submit cookie pattern:

1. Server generates CSRF token and sends as cookie
2. Client includes token in `X-CSRF-Token` header
3. Server validates header matches cookie

Features:
- Token generation with cryptographic randomness
- Token expiration (configurable, default 24 hours)
- Automatic validation on state-changing requests (POST, PUT, DELETE)
- Safe methods (GET, HEAD, OPTIONS) bypass validation

### 3. Role-Based Access Control (`security/rbac.rs`)

Defines three roles with hierarchical permissions:

- **User**: Basic permissions (view profile, create/join rooms, play games)
- **Moderator**: User + moderation (moderate chat, kick/mute players)
- **Admin**: Full access (manage users, rooms, settings, analytics)

Features:
- Permission checking via middleware
- Role hierarchy (Admin > Moderator > User)
- Extensible permission system
- Integration with existing auth middleware

### 4. Input Validation (`security/validation.rs`)

Provides utilities for validating and sanitizing user input:

- **String validation**: Length, format, character restrictions
- **Email validation**: RFC-compliant email format checking
- **URL validation**: HTTP/HTTPS/WS/WSS URL format checking
- **HTML escaping**: Prevents XSS by escaping special characters
- **Input sanitization**: Removes control characters and escapes HTML
- **Username validation**: Alphanumeric + underscore, 3-30 chars
- **Room code validation**: 6 uppercase alphanumeric characters

Chainable validator API:
```rust
Validator::new(input)
    .required()
    .min_length(3)
    .max_length(30)
    .matches_pattern(r"^[a-zA-Z0-9_]+$")
    .into_result()
```

## Consequences

### Positive

✅ **XSS Protection** - CSP headers and HTML escaping prevent script injection
✅ **CSRF Protection** - Double-submit cookie pattern prevents forged requests
✅ **Clickjacking Protection** - X-Frame-Options prevents iframe embedding
✅ **MIME Sniffing Protection** - X-Content-Type-Options prevents type confusion
✅ **HTTPS Enforcement** - HSTS ensures secure connections
✅ **Access Control** - RBAC prevents unauthorized feature access
✅ **Input Validation** - Prevents malformed data and injection attacks
✅ **Development Mode** - Permissive settings for easier development

### Negative

⚠️ **Performance Overhead** - Header addition and CSRF validation add latency (~1-2ms)
⚠️ **Complexity** - Additional middleware layers increase code complexity
⚠️ **CSP Restrictions** - Strict CSP may break inline scripts/styles
⚠️ **CSRF Token Management** - Clients must manage tokens correctly

### Neutral

➡️ **Backward Compatibility** - Existing API remains compatible
➡️ **Configuration** - Security settings can be tuned per environment
➡️ **Extensibility** - Easy to add new permissions and validation rules

## Implementation Details

### Security Headers Configuration

```rust
// Production (default)
SecurityHeaders {
    csp: "default-src 'self'; script-src 'self'; ...",
    frame_options: "DENY",
    hsts: "max-age=31536000; includeSubDomains; preload",
    referrer_policy: "strict-origin-when-cross-origin",
    permissions_policy: "camera=(), microphone=(), geolocation=()",
}

// Development
SecurityHeaders::development()
```

### CSRF Protection Flow

```
Client Request (POST/PUT/DELETE)
    ↓
Extract CSRF token from cookie
    ↓
Extract CSRF token from header (X-CSRF-Token)
    ↓
Validate tokens match and not expired
    ↓
If valid: Continue to handler
If invalid: Return 403 Forbidden
```

### RBAC Middleware

```rust
// Check role
let checker = RoleChecker::new(Role::Moderator);
checker.check(user_role)?;

// Check permissions
let checker = PermissionChecker::new(vec![
    Permission::ModerateChat,
    Permission::KickPlayer,
]);
checker.check(user_role)?;
```

### Input Validation

```rust
// Validate username
validate_username("john_doe")?;

// Validate email
Validator::new("user@example.com")
    .required()
    .email()
    .into_result()?;

// Sanitize input
let safe = sanitize_html("<script>alert('xss')</script>");
// Returns: "&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt;"
```

## Testing

### Unit Tests
- Security headers generation
- CSRF token generation and validation
- Role permission checking
- Input validation rules
- HTML escaping correctness

### Integration Tests
- Middleware chain execution
- CSRF protection on state-changing requests
- RBAC enforcement on protected routes
- Input validation in API endpoints

### Security Testing
- XSS payload injection attempts
- CSRF attack simulation
- Clickjacking attempts
- SQL injection attempts (parameterized queries)
- Path traversal attempts

## Monitoring

### Security Metrics
- CSRF validation failures
- RBAC access denials
- Input validation errors
- Suspicious request patterns

### Alerts
- High rate of CSRF failures (potential attack)
- Repeated RBAC denials from same IP
- Unusual input validation patterns

## Compliance

### OWASP Top 10 Coverage
- ✅ A03:2021 - Injection (Input validation, parameterized queries)
- ✅ A05:2021 - Security Misconfiguration (Security headers)
- ✅ A07:2021 - Identification and Authentication Failures (CSRF protection)
- ✅ A01:2021 - Broken Access Control (RBAC)

### Security Standards
- ✅ HTTPS enforcement (HSTS)
- ✅ Secure cookie flags (HttpOnly, SameSite)
- ✅ Content Security Policy
- ✅ CSRF token validation
- ✅ Input sanitization

## Future Enhancements

### Phase 2
- [ ] Rate limiting per endpoint
- [ ] Request signature validation
- [ ] Two-factor authentication
- [ ] Audit logging for security events

### Phase 3
- [ ] Web Application Firewall (WAF) integration
- [ ] DDoS protection
- [ ] Security event correlation
- [ ] Automated security scanning in CI/CD

## Alternatives Considered

### Alternative 1: Use existing security libraries only

**Pros**: Less code to maintain, battle-tested
**Cons**: May not fit specific needs, less control

**Decision**: Custom implementation provides full control and fits our architecture

### Alternative 2: Rely on reverse proxy for security

**Pros**: Simpler application code
**Cons**: Less granular control, harder to test

**Decision**: Application-level security provides better control and testability

### Alternative 3: Implement only critical security features

**Pros**: Faster implementation
**Cons**: Incomplete security coverage

**Decision**: Comprehensive security from the start prevents future vulnerabilities

## References

- [OWASP Top 10](https://owasp.org/www-project-top-ten/)
- [Content Security Policy Reference](https://content-security-policy.com/)
- [CSRF Prevention Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)
- [RBAC Design Patterns](https://en.wikipedia.org/wiki/Role-based_access_control)
- [Input Validation Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Input_Validation_Cheat_Sheet.html)
