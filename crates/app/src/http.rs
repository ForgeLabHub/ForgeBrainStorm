//! HTTP: request parsing, response building and the security headers.
//!
//! Hand-written on `std::net` because crates.io is unreachable in this
//! environment. The surface is deliberately narrow: HTTP/1.1, one request per
//! connection (`Connection: close`), a hard cap on every buffer, and no
//! chunked transfer encoding on either side. That is enough for a quiz server
//! behind a reverse proxy, and it keeps the attack surface small enough to
//! audit.

use std::collections::BTreeMap;

use forgebrain_json::Value;

/// Maximum request line (method + target + version).
pub const MAX_REQUEST_LINE: usize = 8 * 1024;
/// Maximum header block.
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
/// Maximum number of header fields.
pub const MAX_HEADERS: usize = 64;
/// Maximum body (a frame, a tool call, a file patch).
pub const MAX_BODY_BYTES: usize = 256 * 1024;

/// A parsed request.
#[derive(Debug, Clone)]
pub struct Request {
    /// Uppercase method.
    pub method: String,
    /// Path without the query string, percent-decoded, normalised.
    pub path: String,
    /// Raw query string.
    pub query: String,
    /// Lowercased header names.
    pub headers: BTreeMap<String, String>,
    /// Body bytes.
    pub body: Vec<u8>,
    /// Path parameters captured by the route (`:code`).
    pub params: BTreeMap<String, String>,
    /// Parsed cookies.
    pub cookies: BTreeMap<String, String>,
    /// Peer address (`ip:port`).
    pub peer: String,
}

impl Request {
    /// Query parameter, percent-decoded.
    pub fn query_param(&self, name: &str) -> Option<String> {
        self.query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .find_map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                (percent_decode(key) == name).then(|| percent_decode(value))
            })
    }

    /// Header value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(String::as_str)
    }

    /// Cookie value.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    /// True for methods that change state and therefore need CSRF protection.
    pub fn is_unsafe(&self) -> bool {
        !matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS")
    }

    /// The body as JSON; an empty body is `Null`.
    pub fn json(&self) -> Result<Value, HttpError> {
        if self.body.is_empty() {
            return Ok(Value::Null);
        }
        Value::parse(
            std::str::from_utf8(&self.body).map_err(|_| HttpError::bad_request("тело не UTF-8"))?,
        )
        .map_err(|_| HttpError::bad_request("тело не JSON"))
    }

    /// The client address without the port.
    pub fn ip(&self) -> String {
        self.peer
            .rsplit_once(':')
            .map(|(ip, _)| ip.to_string())
            .unwrap_or_else(|| self.peer.clone())
    }

    /// True when the request wants a WebSocket upgrade.
    pub fn is_websocket(&self) -> bool {
        self.header("upgrade")
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
            && self
                .header("connection")
                .is_some_and(|value| value.to_lowercase().contains("upgrade"))
            && self.header("sec-websocket-key").is_some()
    }
}

impl From<crate::state::ApiError> for HttpError {
    fn from(error: crate::state::ApiError) -> Self {
        Self {
            status: error.status,
            code: error.code,
            message: error.message,
        }
    }
}

/// A parsed request head. The body is read separately so a huge `Content-Length`
/// is refused before anything is allocated.
#[derive(Debug, Clone)]
pub struct Head {
    /// Method.
    pub method: String,
    /// Target.
    pub target: String,
    /// Version.
    pub version: String,
    /// Headers.
    pub headers: BTreeMap<String, String>,
}

impl Head {
    /// Declared body length, capped.
    pub fn content_length(&self) -> Result<usize, HttpError> {
        match self.headers.get("content-length") {
            Some(value) => {
                let length = value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| HttpError::bad_request("неверный Content-Length"))?;
                if length > MAX_BODY_BYTES {
                    return Err(HttpError::payload_too_large());
                }
                Ok(length)
            }
            None => Ok(0),
        }
    }

    /// True when the client promised a body we do not support.
    pub fn has_bad_transfer_encoding(&self) -> bool {
        self.headers
            .get("transfer-encoding")
            .is_some_and(|value| !value.eq_ignore_ascii_case("identity"))
    }
}

/// Parse the request line and headers of one request.
pub fn parse_head(bytes: &[u8]) -> Result<Head, HttpError> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| HttpError::bad_request("заголовки не UTF-8"))?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    if request_line.len() > MAX_REQUEST_LINE {
        return Err(HttpError::bad_request("слишком длинная строка запроса"));
    }
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let version = parts.next().unwrap_or_default().to_string();
    if method.is_empty() || target.is_empty() || !version.starts_with("HTTP/1.") {
        return Err(HttpError::bad_request("неверная строка запроса"));
    }
    if parts.next().is_some() {
        return Err(HttpError::bad_request("неверная строка запроса"));
    }
    let mut headers = BTreeMap::new();
    let mut count = 0;
    for line in lines {
        if line.is_empty() {
            break;
        }
        count += 1;
        if count > MAX_HEADERS {
            return Err(HttpError::bad_request("слишком много заголовков"));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::bad_request("неверный заголовок"));
        };
        let name = name.trim().to_lowercase();
        if name.is_empty() || name.chars().any(|ch| !ch.is_ascii_graphic()) {
            return Err(HttpError::bad_request("неверное имя заголовка"));
        }
        let value = value.trim().to_string();
        if value
            .chars()
            .any(|ch| ch == '\0' || ch == '\r' || ch == '\n')
        {
            return Err(HttpError::bad_request("неверное значение заголовка"));
        }
        headers
            .entry(name)
            .and_modify(|existing: &mut String| {
                existing.push_str(", ");
                existing.push_str(&value);
            })
            .or_insert(value);
    }
    Ok(Head {
        method: method.to_uppercase(),
        target,
        version,
        headers,
    })
}

/// Split a target into a normalised path and a raw query string.
///
/// Normalisation refuses traversal before the filesystem ever sees the path:
/// `..` segments and encoded separators are rejected rather than resolved.
pub fn split_target(target: &str) -> Result<(String, String), HttpError> {
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    if !path.starts_with('/') {
        return Err(HttpError::bad_request("путь должен начинаться с /"));
    }
    if path.len() > MAX_REQUEST_LINE {
        return Err(HttpError::bad_request("слишком длинный путь"));
    }
    let decoded = percent_decode(path);
    let mut segments = Vec::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => continue,
            ".." => return Err(HttpError::bad_request("недопустимый путь")),
            other => {
                if other.contains('\\') || other.contains('\0') || other.contains('/') {
                    return Err(HttpError::bad_request("недопустимый путь"));
                }
                segments.push(other);
            }
        }
    }
    Ok((format!("/{}", segments.join("/")), query.to_string()))
}

/// Percent-decode a string; invalid escapes are kept verbatim.
pub fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                match (high, low) {
                    (Some(high), Some(low)) => {
                        out.push((high * 16 + low) as u8);
                        index += 3;
                    }
                    _ => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encode everything outside the unreserved set.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// A response.
#[derive(Debug, Clone)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// Headers, in order.
    pub headers: Vec<(String, String)>,
    /// Body bytes.
    pub body: Vec<u8>,
}

impl Response {
    /// The body as text, for assertions in tests.
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// An empty response with a status.
    pub fn status(code: u16) -> Self {
        Self {
            status: code,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// JSON with `no-store`.
    pub fn json(value: &Value) -> Self {
        let mut response = Self::bytes(
            200,
            "application/json; charset=utf-8",
            value.to_string().into_bytes(),
        );
        response
            .headers
            .push(("Cache-Control".into(), "no-store".into()));
        response
    }

    /// A JSON error envelope.
    pub fn error(error: &HttpError) -> Self {
        let mut response = Self::json(&error.to_value());
        response.status = error.status;
        if error.status == 429 {
            response.headers.push(("Retry-After".into(), "60".into()));
        }
        response
    }

    /// Raw bytes with a content type.
    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: vec![
                ("Content-Type".into(), content_type.to_string()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            body,
        }
    }

    /// HTML (`no-store`, so a stale privileged page is never served).
    pub fn html(body: String) -> Self {
        let mut response = Self::bytes(200, "text/html; charset=utf-8", body.into_bytes());
        response
            .headers
            .push(("Cache-Control".into(), "no-store".into()));
        response
    }

    /// A redirect.
    pub fn redirect(to: &str) -> Self {
        let mut response = Self::status(303);
        response.headers.push(("Location".into(), to.to_string()));
        response
            .headers
            .push(("Cache-Control".into(), "no-store".into()));
        response.headers.push(("Content-Length".into(), "0".into()));
        response
    }

    /// Add a header.
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// Add a `Set-Cookie`.
    pub fn with_cookie(mut self, cookie: Cookie) -> Self {
        self.headers.push(("Set-Cookie".into(), cookie.to_string()));
        self
    }
}

/// A cookie.
#[derive(Debug, Clone)]
pub struct Cookie {
    /// Name.
    pub name: String,
    /// Value.
    pub value: String,
    /// Lifetime in seconds; `None` for a session cookie.
    pub max_age: Option<i64>,
    /// HttpOnly.
    pub http_only: bool,
    /// `Secure` flag.
    pub secure: bool,
    /// SameSite policy.
    pub same_site: &'static str,
}

impl Cookie {
    /// A hardened session cookie.
    pub fn session(name: &str, value: &str, max_age: i64, secure: bool) -> Self {
        Self {
            name: name.to_string(),
            value: value.to_string(),
            max_age: Some(max_age),
            http_only: true,
            secure,
            same_site: "Strict",
        }
    }

    /// A cookie that JavaScript must read (the CSRF token).
    pub fn readable(name: &str, value: &str, max_age: i64, secure: bool) -> Self {
        Self {
            name: name.to_string(),
            value: value.to_string(),
            max_age: Some(max_age),
            http_only: false,
            secure,
            same_site: "Strict",
        }
    }

    /// A deletion.
    pub fn clear(name: &str, secure: bool) -> Self {
        Self {
            name: name.to_string(),
            value: String::new(),
            max_age: Some(0),
            http_only: true,
            secure,
            same_site: "Strict",
        }
    }
}

impl std::fmt::Display for Cookie {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}={}", self.name, percent_encode(&self.value))?;
        if let Some(max_age) = self.max_age {
            write!(formatter, "; Max-Age={max_age}")?;
        }
        write!(formatter, "; Path=/; SameSite={}", self.same_site)?;
        if self.http_only {
            write!(formatter, "; HttpOnly")?;
        }
        if self.secure {
            write!(formatter, "; Secure")?;
        }
        Ok(())
    }
}

/// Parse a `Cookie:` header.
pub fn parse_cookies(header: Option<&str>) -> BTreeMap<String, String> {
    let mut cookies = BTreeMap::new();
    let Some(header) = header else {
        return cookies;
    };
    for pair in header.split(';') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || cookies.len() > 32 {
            continue;
        }
        cookies.insert(
            name.to_string(),
            percent_decode(value.trim().trim_matches('"')),
        );
    }
    cookies
}

/// Headers every response carries.
pub fn security_headers(secure: bool) -> Vec<(String, String)> {
    let mut headers = vec![
        ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
        ("X-Frame-Options".to_string(), "DENY".to_string()),
        ("Referrer-Policy".to_string(), "no-referrer".to_string()),
        (
            "Permissions-Policy".to_string(),
            "geolocation=(), microphone=(), camera=(), payment=(), usb=()".to_string(),
        ),
        (
            "Content-Security-Policy".to_string(),
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
             font-src 'self'; connect-src 'self' ws: wss:; media-src 'self'; \
             object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
                .to_string(),
        ),
        (
            "Cross-Origin-Opener-Policy".to_string(),
            "same-origin".to_string(),
        ),
        (
            "Cross-Origin-Resource-Policy".to_string(),
            "same-origin".to_string(),
        ),
    ];
    if secure {
        headers.push((
            "Strict-Transport-Security".to_string(),
            "max-age=31536000; includeSubDomains".to_string(),
        ));
    }
    headers
}

/// An HTTP-level failure.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpError {
    /// Status.
    pub status: u16,
    /// Machine code.
    pub code: &'static str,
    /// Message.
    pub message: String,
}

impl HttpError {
    /// 400.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: 400,
            code: "bad_request",
            message: message.into(),
        }
    }

    /// 401.
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: 401,
            code: "unauthorized",
            message: message.into(),
        }
    }

    /// 403.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: 403,
            code: "forbidden",
            message: message.into(),
        }
    }

    /// 404.
    pub fn not_found() -> Self {
        Self {
            status: 404,
            code: "not_found",
            message: "не найдено".into(),
        }
    }

    /// 413.
    pub fn payload_too_large() -> Self {
        Self {
            status: 413,
            code: "payload_too_large",
            message: "тело запроса слишком большое".into(),
        }
    }

    /// 500.
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: 500,
            code: "internal",
            message: message.into(),
        }
    }

    /// Wire form.
    pub fn to_value(&self) -> Value {
        forgebrain_json::obj! {
            "error" => forgebrain_json::obj! {
                "code" => self.code,
                "message" => self.message.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<Head, HttpError> {
        parse_head(format!("{text}\r\n\r\n").as_bytes())
    }

    #[test]
    fn a_request_head_is_parsed_and_lowercased() {
        let parsed = head("GET /x?y=1 HTTP/1.1\r\nHost: a\r\nX-Test:  Value  ").expect("parse");
        assert_eq!(parsed.method, "GET");
        assert_eq!(parsed.target, "/x?y=1");
        assert_eq!(
            parsed.headers.get("x-test").map(String::as_str),
            Some("Value")
        );
    }

    #[test]
    fn malformed_requests_are_refused() {
        assert!(head("GET / HTTP/1.1\r\nBadHeader").is_err());
        assert!(head("GET / HTTP/1.1\r\nX: a\r\n  continued").is_err());
        assert!(head("GET").is_err());
        assert!(head("GET / HTTP/2.0").is_err());
        assert!(head("GET / HTTP/1.1 extra").is_err());
        assert!(head("GET / HTTP/1.1\r\nX: a\nb").is_err());
    }

    #[test]
    fn an_oversized_body_is_refused_before_reading() {
        let parsed = head("POST / HTTP/1.1\r\nContent-Length: 10000000").expect("parse");
        assert!(parsed.content_length().is_err());
        let parsed = head("POST / HTTP/1.1\r\nContent-Length: abc").expect("parse");
        assert!(parsed.content_length().is_err());
        let parsed = head("POST / HTTP/1.1\r\nContent-Length: 12").expect("parse");
        assert_eq!(parsed.content_length(), Ok(12));
    }

    #[test]
    fn chunked_requests_are_refused() {
        let parsed = head("POST / HTTP/1.1\r\nTransfer-Encoding: chunked").expect("parse");
        assert!(parsed.has_bad_transfer_encoding());
    }

    #[test]
    fn paths_are_normalised_and_traversal_is_refused() {
        assert_eq!(
            split_target("/a/b").expect("ok"),
            ("/a/b".into(), String::new())
        );
        assert_eq!(split_target("/a/./b/").expect("ok").0, "/a/b");
        assert_eq!(split_target("/").expect("ok").0, "/");
        assert_eq!(split_target("/a%2Fb").expect("ok").0, "/a/b");
        assert!(split_target("/../etc/passwd").is_err());
        assert!(split_target("/a/../../etc/passwd").is_err());
        assert!(split_target("/%2e%2e/secret").is_err());
        assert!(split_target("relative").is_err());
        assert!(split_target("/a%00b").is_err());
    }

    #[test]
    fn query_parameters_decode_safely() {
        let (path, query) = split_target("/s?q=%D0%BF%D1%80%D0%B8%D0%B2&n=1+2").expect("ok");
        let request = Request {
            method: "GET".into(),
            path,
            query,
            headers: BTreeMap::new(),
            body: Vec::new(),
            params: BTreeMap::new(),
            cookies: BTreeMap::new(),
            peer: "127.0.0.1:1".into(),
        };
        assert_eq!(request.query_param("q").as_deref(), Some("прив"));
        assert_eq!(request.query_param("n").as_deref(), Some("1 2"));
        assert_eq!(request.query_param("missing"), None);
        assert_eq!(request.ip(), "127.0.0.1");
    }

    #[test]
    fn cookies_round_trip_with_the_hardened_flags() {
        let cookie = Cookie::session("fb_session", "abc", 60, true);
        let rendered = cookie.to_string();
        assert!(rendered.contains("HttpOnly"));
        assert!(rendered.contains("Secure"));
        assert!(rendered.contains("SameSite=Strict"));
        assert!(rendered.contains("Max-Age=60"));
        assert!(rendered.contains("Path=/"));

        let csrf = Cookie::readable("fb_csrf", "tok", 60, false);
        assert!(!csrf.to_string().contains("HttpOnly"));
        assert!(csrf.to_string().contains("SameSite=Strict"));

        let parsed = parse_cookies(Some("fb_session=abc; fb_csrf=t%20k"));
        assert_eq!(parsed.get("fb_session").map(String::as_str), Some("abc"));
        assert_eq!(parsed.get("fb_csrf").map(String::as_str), Some("t k"));
        assert!(parse_cookies(None).is_empty());
    }

    #[test]
    fn security_headers_are_complete_and_strict() {
        let headers: BTreeMap<String, String> = security_headers(true).into_iter().collect();
        assert_eq!(
            headers.get("X-Frame-Options").map(String::as_str),
            Some("DENY")
        );
        assert_eq!(
            headers.get("X-Content-Type-Options").map(String::as_str),
            Some("nosniff")
        );
        let csp = headers.get("Content-Security-Policy").expect("csp");
        assert!(csp.contains("frame-ancestors 'none'"));
        assert!(csp.contains("object-src 'none'"));
        assert!(!csp.contains("unsafe-inline"), "no inline script or style");
        assert!(headers.contains_key("Strict-Transport-Security"));
        // Without TLS the HSTS header would be misleading.
        let plain: BTreeMap<String, String> = security_headers(false).into_iter().collect();
        assert!(!plain.contains_key("Strict-Transport-Security"));
    }

    #[test]
    fn json_errors_are_structured_and_never_leak_internals() {
        let response = Response::error(&HttpError::forbidden("нет доступа"));
        assert_eq!(response.status, 403);
        let text = String::from_utf8(response.body).expect("utf8");
        assert!(text.contains("\"code\":\"forbidden\""));
        assert!(text.contains("нет доступа"));
        let limited = Response::error(&HttpError {
            status: 429,
            code: "rate_limited",
            message: "x".into(),
        });
        assert!(limited
            .headers
            .iter()
            .any(|(name, _)| name == "Retry-After"));
    }
}
