# Security Module

Комплексная система безопасности для ForgeBrainStorm.

## Обзор

Security модуль обеспечивает защиту от распространенных веб-уязвимостей:

- **Security Headers** - Защита от XSS, clickjacking, MIME sniffing
- **CSRF Protection** - Защита от подделки межсайтовых запросов
- **RBAC** - Ролевая модель доступа (User, Moderator, Admin)
- **Input Validation** - Валидация и санитизация входных данных

## Компоненты

### 1. Security Headers (`security/headers.rs`)

Добавляет защитные HTTP заголовки ко всем ответам:

```rust
use crate::security::SecurityHeaders;

// Production configuration (default)
let headers = SecurityHeaders::default();

// Development configuration (more permissive)
let headers = SecurityHeaders::development();
```

**Заголовки:**
- `Content-Security-Policy` - Предотвращает XSS
- `X-Frame-Options` - Предотвращает clickjacking
- `X-Content-Type-Options` - Предотвращает MIME sniffing
- `Strict-Transport-Security` - Принудительный HTTPS
- `Referrer-Policy` - Контроль referrer информации
- `Permissions-Policy` - Ограничение браузерных функций
- `X-XSS-Protection` - Legacy XSS защита

**Применение:**
```rust
// В middleware
.layer(axum::middleware::from_fn(
    security::headers::security_headers_middleware,
))
.layer(axum::Extension(SecurityHeaders::default()))
```

### 2. CSRF Protection (`security/csrf.rs`)

Реализует double-submit cookie pattern:

```rust
use crate::security::{CsrfProtection, CsrfToken};

// Создать защиту
let csrf = CsrfProtection::new();

// Генерировать токен
let (token, cookie) = csrf.generate_token();

// Валидировать токен
csrf.validate(cookie_token, header_token)?;
```

**Flow:**
1. Сервер генерирует CSRF токен и отправляет как cookie
2. Клиент включает токен в header `X-CSRF-Token`
3. Сервер валидирует совпадение header и cookie

**Безопасные методы** (GET, HEAD, OPTIONS) не требуют CSRF токена.

**Применение:**
```rust
// В middleware
.layer(axum::middleware::from_fn(
    security::csrf::csrf_middleware,
))
.layer(axum::Extension(CsrfProtection::new()))
```

### 3. Role-Based Access Control (`security/rbac.rs`)

Определяет три роли с иерархическими правами:

```rust
use crate::security::{Role, Permission, RoleChecker, PermissionChecker};

// Проверить роль
let checker = RoleChecker::new(Role::Moderator);
checker.check(user_role)?;

// Проверить permissions
let checker = PermissionChecker::new(vec![
    Permission::ModerateChat,
    Permission::KickPlayer,
]);
checker.check(user_role)?;
```

**Роли:**

| Role | Permissions |
|------|-------------|
| **User** | ViewProfile, EditProfile, CreateRoom, JoinRoom, PlayGame, ViewLeaderboard |
| **Moderator** | User + ModerateChat, KickPlayer, MutePlayer, ViewReports |
| **Admin** | All permissions (ManageUsers, ManageRooms, ManageSettings, ViewAnalytics, SystemAdmin) |

**Иерархия:** Admin > Moderator > User

**Применение в middleware:**
```rust
pub async fn require_moderator(
    Extension(user): Extension<AuthUser>,
    request: Request,
    next: Next,
) -> Result<Response, RbacError> {
    let checker = RoleChecker::new(Role::Moderator);
    checker.check(user.role)?;
    Ok(next.run(request).await)
}
```

### 4. Input Validation (`security/validation.rs`)

Утилиты для валидации и санитизации входных данных:

```rust
use crate::security::{Validator, ValidationError};
use crate::security::validation::{validate_username, validate_room_code, sanitize_html};

// Валидация username
validate_username("john_doe")?;

// Валидация room code
validate_room_code("ABC123")?;

// Chainable validator
Validator::new(input)
    .required()
    .min_length(3)
    .max_length(30)
    .matches_pattern(r"^[a-zA-Z0-9_]+$")
    .into_result()?;

// Санитизация HTML
let safe = sanitize_html("<script>alert('xss')</script>");
// Returns: "&lt;script&gt;alert(&#x27;xss&#x27;)&lt;/script&gt;"
```

**Функции:**
- `is_valid_email(email)` - Валидация email
- `is_valid_url(url)` - Валидация URL
- `escape_html(input)` - HTML escaping
- `sanitize_input(input)` - Удаление опасных символов
- `validate_username(username)` - Валидация username (3-30 chars, alphanumeric + underscore)
- `validate_room_code(code)` - Валидация room code (6 uppercase alphanumeric)

## Интеграция

### Добавление в main.rs

```rust
// Initialize security components
use crate::security::{CsrfProtection, SecurityHeaders};

let security_headers = if settings.env == "development" {
    SecurityHeaders::development()
} else {
    SecurityHeaders::default()
};
let csrf_protection = CsrfProtection::new();

// Add middleware
let app = Router::new()
    // ... routes
    .layer(axum::middleware::from_fn(
        security::headers::security_headers_middleware,
    ))
    .layer(axum::middleware::from_fn(
        security::csrf::csrf_middleware,
    ))
    .layer(axum::Extension(security_headers))
    .layer(axum::Extension(csrf_protection))
```

### Использование в handlers

```rust
use crate::security::{Validator, Role, Permission, RoleChecker};

// Валидация входных данных
pub async fn create_user(
    Json(input): Json<CreateUserRequest>,
) -> Result<Json<User>, ValidationError> {
    // Validate input
    Validator::new(&input.username)
        .required()
        .min_length(3)
        .max_length(30)
        .matches_pattern(r"^[a-zA-Z0-9_]+$")
        .into_result()?;
    
    Validator::new(&input.email)
        .required()
        .email()
        .into_result()?;
    
    // Create user
    // ...
}

// Проверка роли
pub async fn moderate_chat(
    Extension(user): Extension<AuthUser>,
    // ...
) -> Result<Response, RbacError> {
    let checker = RoleChecker::new(Role::Moderator);
    checker.check(user.role)?;
    
    // Moderate chat
    // ...
}
```

## Тестирование

### Unit Tests

```bash
cargo test -p brainstorm security
```

### Security Testing

```bash
# XSS attempt
curl -X POST http://localhost:3000/api/chat \
  -H "Content-Type: application/json" \
  -d '{"message": "<script>alert(1)</script>"}'

# CSRF attempt (without token)
curl -X POST http://localhost:3000/api/rooms \
  -H "Content-Type: application/json" \
  -d '{"name": "Test Room"}'
# Should return 403 Forbidden

# RBAC violation (user trying admin endpoint)
curl http://localhost:3000/api/admin/users \
  -H "Authorization: Bearer user_token"
# Should return 403 Forbidden
```

## Мониторинг

### Security Metrics

- CSRF validation failures
- RBAC access denials
- Input validation errors
- Suspicious request patterns

### Alerts

- Высокий rate CSRF failures (potential attack)
- Повторяющиеся RBAC denials с одного IP
- Необычные input validation patterns

## Compliance

### OWASP Top 10 Coverage

- ✅ A03:2021 - Injection (Input validation)
- ✅ A05:2021 - Security Misconfiguration (Security headers)
- ✅ A07:2021 - Identification and Authentication Failures (CSRF protection)
- ✅ A01:2021 - Broken Access Control (RBAC)

## Configuration

### Security Headers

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

### CSRF Protection

```rust
CsrfProtection {
    cookie_name: "csrf_token",
    header_name: "X-CSRF-Token",
    validity_hours: 24,
    enabled: true,
}
```

## Best Practices

1. **Всегда валидируйте входные данные** - Используйте `Validator` для всех user inputs
2. **Санитизируйте HTML** - Используйте `sanitize_html()` перед сохранением
3. **Используйте CSRF токены** - Для всех state-changing операций
4. **Проверяйте роли** - Используйте `RoleChecker` для protected endpoints
5. **Логируйте security events** - Для аудита и обнаружения атак
6. **Используйте HTTPS** - Всегда в production
7. **Обновляйте зависимости** - Регулярно проверяйте security vulnerabilities

## References

- [ADR-0008: Security Hardening](../../../../docs/adr/0008-security-hardening.md)
- [OWASP Top 10](https://owasp.org/www-project-top-ten/)
- [CSRF Prevention Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)
- [Input Validation Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Input_Validation_Cheat_Sheet.html)
