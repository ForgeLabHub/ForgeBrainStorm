//! The network server: accept loop, request dispatch, static files and the
//! WebSocket connection loop.
//!
//! Threading model: one thread per connection, and a single `Mutex<App>` around
//! the state. That is a deliberate trade-off — the game state is small and the
//! lock is held for microseconds per frame — and it keeps every mutation in one
//! place where the audit trail cannot be lost to a race. A background thread
//! advances room clocks once a second.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forgebrain_json::{obj, Value};

use crate::http::{self, parse_cookies, security_headers, Cookie, Request, Response};
use crate::pump;
use crate::state::{App, Auth, CSRF_COOKIE, SESSION_COOKIE, SESSION_TTL_SECS};
use crate::ws::{self, Conn};

/// How the process was configured.
#[derive(Debug, Clone)]
pub struct Config {
    /// Bind address, e.g. `0.0.0.0:8787`.
    pub address: String,
    /// Directory with `app.css`, `boot.js` and `public/`.
    pub web_root: std::path::PathBuf,
    /// Repository root; the only place the code editor may write.
    pub content_root: std::path::PathBuf,
    /// JSON document with the tables.
    pub data_file: std::path::PathBuf,
    /// Public base URL (for cookie flags and preview links).
    pub base_url: String,
    /// Trust the last `X-Forwarded-For` hop (behind Caddy or another proxy).
    pub trust_proxy: bool,
}

impl Config {
    /// Read the configuration from the environment, with sane defaults.
    pub fn from_env() -> Self {
        let port = std::env::var("FORGEBRAIN_PORT")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(8787);
        let root = std::env::var("FORGEBRAIN_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| ".".into()));
        let data_file = std::env::var("FORGEBRAIN_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| root.join("var/forgebrain.json"));
        let base_url = std::env::var("FORGEBRAIN_BASE_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}"));
        let trust_proxy = std::env::var("FORGEBRAIN_TRUST_PROXY")
            .ok()
            .is_some_and(|value| matches!(value.as_str(), "1" | "true" | "yes"));
        Self {
            address: format!("0.0.0.0:{port}"),
            web_root: root.join("web"),
            content_root: root,
            data_file,
            base_url,
            trust_proxy,
        }
    }
}

/// Start the server and block.
pub fn run(config: Config) -> std::io::Result<()> {
    let mut app = App::open(config.data_file.clone(), config.content_root.clone())?;
    app.base_url = config.base_url.clone();
    app.trust_proxy = config.trust_proxy;
    app.store.system_event(
        "system",
        "server.config",
        obj! {
            "address" => config.address.clone(),
            "web_root" => config.web_root.display().to_string(),
            "data" => config.data_file.display().to_string(),
        },
    );
    let app = Arc::new(Mutex::new(app));
    let listener = TcpListener::bind(&config.address)?;
    println!(
        "[forgebrain] listening on http://{} (data: {})",
        config.address,
        config.data_file.display()
    );

    // Room clocks.
    let ticker = Arc::clone(&app);
    std::thread::Builder::new()
        .name("pump".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let mut app = match ticker.lock() {
                Ok(app) => app,
                Err(poisoned) => poisoned.into_inner(),
            };
            pump::tick(&mut app);
        })?;

    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let app = Arc::clone(&app);
        let config = config.clone();
        std::thread::Builder::new()
            .name("conn".into())
            .spawn(move || {
                let _ = handle_connection(app, stream, config);
            })?;
    }
    Ok(())
}

fn handle_connection(
    app: Arc<Mutex<App>>,
    mut stream: TcpStream,
    config: Config,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    stream.set_nodelay(true).ok();

    let peer = stream
        .peer_addr()
        .map(|address| address.to_string())
        .unwrap_or_else(|_| "unknown".into());

    // Read the head, bounded.
    let mut received = Vec::with_capacity(2048);
    let mut buffer = [0u8; 2048];
    let head_end = loop {
        if let Some(position) = find_head_end(&received) {
            break position;
        }
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        received.extend_from_slice(&buffer[..read]);
        if received.len() > http::MAX_HEADER_BYTES && find_head_end(&received).is_none() {
            let mut response =
                Response::error(&http::HttpError::bad_request("заголовки слишком длинные"));
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
    };
    // A POST usually arrives with its body in the same segment as the head, so
    // whatever followed the blank line is already in `received` and must be
    // kept — reading it again from the socket would block until timeout.
    let head_bytes = received[..head_end].to_vec();
    let mut body = received[head_end..].to_vec();

    let head = match http::parse_head(&head_bytes) {
        Ok(head) => head,
        Err(error) => {
            let mut response = Response::error(&error);
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
    };
    if head.has_bad_transfer_encoding() {
        let mut response = Response::error(&http::HttpError::bad_request(
            "chunked-запросы не поддерживаются",
        ));
        write_response(&mut stream, &mut response, false);
        return Ok(());
    }
    let length = match head.content_length() {
        Ok(length) => length,
        Err(error) => {
            let mut response = Response::error(&error);
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
    };
    if body.len() > length {
        body.truncate(length);
    } else if body.len() < length {
        // Only the bytes that were not already delivered with the head.
        let mut rest = vec![0u8; length - body.len()];
        stream.read_exact(&mut rest)?;
        body.extend_from_slice(&rest);
    }

    let (path, query) = match http::split_target(&head.target) {
        Ok(parts) => parts,
        Err(error) => {
            let mut response = Response::error(&error);
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
    };

    // WebSocket upgrade.
    if head
        .headers
        .get("upgrade")
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
    {
        let key = head
            .headers
            .get("sec-websocket-key")
            .cloned()
            .unwrap_or_default();
        if key.is_empty() {
            let mut response =
                Response::error(&http::HttpError::bad_request("нужен Sec-WebSocket-Key"));
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
        // Origin check: a browser may only upgrade from our own origin.
        let origin_ok = match head.headers.get("origin") {
            Some(origin) => same_origin(
                origin,
                &config.base_url,
                head.headers.get("host").map(String::as_str),
            ),
            None => true, // non-browser client
        };
        if !origin_ok {
            let mut response = Response::error(&http::HttpError::forbidden("чужой origin"));
            write_response(&mut stream, &mut response, false);
            return Ok(());
        }
        let cookies = parse_cookies(head.headers.get("cookie").map(String::as_str));
        let auth = {
            let mut app = lock(&app);
            let token = cookies.get(SESSION_COOKIE).cloned().unwrap_or_default();
            let auth = app.authenticate(&token);
            app.counters.ws_connections.fetch_add(1, Ordering::Relaxed);
            auth
        };
        ws::handshake(&mut stream, &key)?;
        return websocket_loop(app, stream, auth);
    }

    let mut request = Request {
        method: head.method.clone(),
        path: path.clone(),
        query,
        headers: head.headers,
        body,
        params: Default::default(),
        cookies: parse_cookies(None),
        peer,
    };
    request.cookies = parse_cookies(request.headers.get("cookie").map(String::as_str));

    let mut response = {
        let mut app = lock(&app);
        dispatch(&mut app, &mut request, &config)
    };
    write_response(
        &mut stream,
        &mut response,
        config.base_url.starts_with("https"),
    );
    Ok(())
}

fn lock(app: &Arc<Mutex<App>>) -> std::sync::MutexGuard<'_, App> {
    match app.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn find_head_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
}

/// Is a WebSocket `Origin` the same site as this server?
///
/// Two things count as the same site:
///
/// * a host equal to [`Config::base_url`], the canonical deployment address;
/// * a host equal to the request's own `Host` header.
///
/// The second case is what makes proxies work. A browser cannot forge the
/// `Host` of a request (it is derived from the URL it dialled) and cannot forge
/// `Origin` either (it is set by the browser), so a page on another site can
/// never present a matching pair. Without it, any deployment behind a proxy —
/// a preview URL, a tunnel, a load balancer on another name — would refuse
/// every socket, because `base_url` would name a host the browser never used.
fn same_origin(origin: &str, base_url: &str, host_header: Option<&str>) -> bool {
    let host = |value: &str| -> String {
        value
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("wss://")
            .trim_start_matches("ws://")
            .split('/')
            .next()
            .unwrap_or_default()
            .to_lowercase()
    };
    if host(origin).is_empty() {
        return false;
    }
    let origin_host = host(origin);
    if origin_host == host(base_url) {
        return true;
    }
    host_header.is_some_and(|forwarded| host(forwarded) == origin_host)
}

fn write_response(stream: &mut TcpStream, response: &mut Response, secure: bool) {
    for (name, value) in security_headers(secure) {
        if !response
            .headers
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(&name))
        {
            response.headers.push((name, value));
        }
    }
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        status_text(response.status)
    );
    if !response
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
    {
        response
            .headers
            .push(("Content-Length".into(), response.body.len().to_string()));
    }
    for (name, value) in &response.headers {
        if !name.is_empty() && !value.contains(['\r', '\n']) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

/// The application router for non-WebSocket requests.
fn dispatch(app: &mut App, request: &mut Request, config: &Config) -> Response {
    // API.
    if request.path.starts_with("/api/") {
        return crate::api::dispatch(app, request);
    }
    // Static assets.
    if let Some(response) = static_file(request, config) {
        return response;
    }
    if request.method != "GET" && request.method != "HEAD" {
        return Response::error(&http::HttpError::bad_request("метод не поддерживается"));
    }
    // Pages.
    let csrf = request
        .cookie(CSRF_COOKIE)
        .map(str::to_string)
        .filter(|value| value.len() >= 16);
    let token = request.cookie(SESSION_COOKIE).unwrap_or_default();
    let auth: Option<Auth> = app.authenticate(token);
    let (csrf_value, must_set) = match (&csrf, &auth) {
        (Some(value), _) => (value.clone(), false),
        (None, Some(_)) => (app.rng.token(24), true),
        (None, None) => (String::new(), false),
    };
    if let Some(auth) = &auth {
        if let Some(user) = app.store.user_mut(auth.user_id) {
            user.last_seen = crate::store::now_iso();
        }
    }
    let page = page_for(&request.path, auth.as_ref());
    let mut response = match page {
        Page::Html { path, view } => {
            let body = crate::render::render_shell(app, auth.as_ref(), &path, view, &csrf_value);
            Response::html(body)
        }
        Page::Redirect(to) => Response::redirect(&to),
        Page::NotFound => {
            let body =
                crate::render::render_shell(app, auth.as_ref(), "/404", "player", &csrf_value);
            let mut response = Response::html(body);
            response.status = 404;
            response
        }
    };
    if must_set && !csrf_value.is_empty() {
        response = response.with_cookie(Cookie::readable(
            CSRF_COOKIE,
            &csrf_value,
            SESSION_TTL_SECS,
            config.base_url.starts_with("https"),
        ));
    }
    response
}

enum Page {
    Html { path: String, view: &'static str },
    Redirect(String),
    NotFound,
}

fn page_for(path: &str, auth: Option<&Auth>) -> Page {
    let tier = auth.map(|auth| auth.tier);
    let is_staff = tier.is_some_and(|tier| tier.at_least(forgebrain_permissions::Tier::Admin));
    let is_owner = tier.is_some_and(|tier| tier.at_least(forgebrain_permissions::Tier::Owner));
    let path_only = path.trim_end_matches('/');
    match path_only {
        "" => Page::Html {
            path: "/".into(),
            view: "player",
        },
        "/lobby" | "/leaderboard" | "/profile" | "/settings" | "/uno" => Page::Html {
            path: path_only.to_string(),
            view: "player",
        },
        "/login" | "/register" => Page::Html {
            path: "/".into(),
            view: "player",
        },
        "/admin" => match is_staff {
            true => Page::Redirect("/admin/overview".into()),
            false => Page::NotFound,
        },
        "/owner" => match is_owner {
            true => Page::Redirect("/owner/overview".into()),
            false => Page::NotFound,
        },
        other if other.starts_with("/admin/") => match is_staff {
            true => Page::Html {
                path: other.to_string(),
                view: "admin",
            },
            false => Page::NotFound,
        },
        other if other.starts_with("/owner/") => match is_owner {
            true => Page::Html {
                path: other.to_string(),
                view: "owner",
            },
            false => Page::NotFound,
        },
        other if other.starts_with("/room/") && other.len() <= 16 => Page::Html {
            path: other.to_string(),
            view: "player",
        },
        other if other.starts_with("/uno/") && other.len() <= 16 => Page::Html {
            path: other.to_string(),
            view: "player",
        },
        _ => Page::NotFound,
    }
}

fn static_file(request: &Request, config: &Config) -> Option<Response> {
    let path = request.path.trim_start_matches('/');
    let (relative, content_type) = match path {
        "app.css" => ("app.css", "text/css; charset=utf-8"),
        "boot.js" => ("boot.js", "text/javascript; charset=utf-8"),
        "wasm/forgebrain_frontend.wasm" => ("wasm/forgebrain_frontend.wasm", "application/wasm"),
        other if other.starts_with("public/") => {
            let lower = other.to_lowercase();
            let content_type = if lower.ends_with(".svg") {
                "image/svg+xml"
            } else if lower.ends_with(".css") {
                "text/css; charset=utf-8"
            } else if lower.ends_with(".ogg") || lower.ends_with(".mp3") {
                "audio/ogg"
            } else if lower.ends_with(".woff2") {
                "font/woff2"
            } else {
                return None;
            };
            (other, content_type)
        }
        _ => return None,
    };
    // Containment: no traversal, no hidden files.
    if relative.contains("..") || relative.starts_with('.') {
        return None;
    }
    let full = config.web_root.join(relative);
    let canonical_root = config.web_root.canonicalize().ok()?;
    let canonical = full.canonicalize().ok()?;
    if !canonical.starts_with(&canonical_root) {
        return None;
    }
    let bytes = std::fs::read(&canonical).ok()?;
    let mut response = Response::bytes(200, content_type, bytes);
    // Assets are versioned by content, so they can be cached hard; the HTML
    // and the API are always `no-store`.
    response.headers.push((
        "Cache-Control".into(),
        if relative == "app.css" || relative == "boot.js" {
            "no-cache".into()
        } else {
            "public, max-age=86400".into()
        },
    ));
    Some(response)
}

fn websocket_loop(
    app: Arc<Mutex<App>>,
    mut stream: TcpStream,
    auth: Option<Auth>,
) -> std::io::Result<()> {
    // One socket id per connection, generated under the lock and recorded so a
    // reconnect can be matched in the diagnostic log.
    let mut conn = {
        let mut app = lock(&app);
        let token = app.rng.token(9);
        let conn = Conn::new(token, auth, &mut app.rng);
        app.store.system_event(
            "ws",
            "socket.open",
            obj! { "sid" => conn.sid.clone(), "account" => conn.auth.as_ref().map(|a| a.user_id).unwrap_or(0) },
        );
        conn
    };
    let mut pending: Vec<Value> = vec![obj! {
        "type" => "hello",
        "data" => obj! {
            "sid" => conn.sid.clone(),
            "authenticated" => conn.auth.is_some(),
        },
    }];

    stream.set_read_timeout(Some(Duration::from_millis(800)))?;
    loop {
        // 1. Send anything queued by other players/threads. Revalidate first:
        // a ban or revocation must close an idle socket too, not only the next
        // command it tries to send.
        let mut revoked = false;
        {
            let mut app = lock(&app);
            if !ws::refresh_auth(&mut app, &mut conn) {
                revoked = true;
            } else if !conn.room.is_empty() {
                let _ = conn.flush(&mut app, &mut stream);
            }
        }
        if revoked {
            let _ = stream.write_all(&ws::encode_close(
                ws::close_code::UNAUTHORIZED,
                "session expired",
            ));
            break;
        }
        for frame in pending.drain(..) {
            if stream
                .write_all(&ws::encode_text(&frame.to_string()))
                .is_err()
            {
                break;
            }
            let app = lock(&app);
            app.counters.ws_frames.fetch_add(1, Ordering::Relaxed);
        }
        let _ = stream.flush();

        // 2. Read one frame (with a short timeout so step 1 keeps running).
        match ws::read_frame(&mut stream, forgebrain_proto::MAX_FRAME_BYTES) {
            // Nothing arrived within the timeout: loop again and flush.
            Ok(None) => continue,
            Ok(Some(ws::Frame::Close(code, reason))) => {
                let _ = stream.write_all(&ws::encode_close(code, &reason));
                break;
            }
            Ok(Some(ws::Frame::Ping(payload))) => {
                let frame = encode_pong(&payload);
                let _ = stream.write_all(&frame);
            }
            Ok(Some(ws::Frame::Pong(_))) => {}
            Ok(Some(ws::Frame::Binary(_))) => {
                let _ = stream.write_all(&ws::encode_close(
                    ws::close_code::UNSUPPORTED,
                    "binary not supported",
                ));
                break;
            }
            Ok(Some(ws::Frame::Text(text))) => {
                let (frames, close) = {
                    let mut app = lock(&app);
                    if !ws::refresh_auth(&mut app, &mut conn) {
                        let _ = stream.write_all(&ws::encode_close(
                            ws::close_code::UNAUTHORIZED,
                            "session expired",
                        ));
                        break;
                    }
                    ws::handle_text(&mut app, &mut conn, &text)
                };
                pending.extend(frames);
                if close {
                    let _ = stream.write_all(&ws::encode_close(ws::close_code::NORMAL, "bye"));
                    break;
                }
            }
            Err((code, reason)) => {
                if code == ws::close_code::GOING_AWAY {
                    break;
                }
                let _ = stream.write_all(&ws::encode_close(code, &reason));
                break;
            }
        }
    }

    // Departure: leave the room so no phantom seat is left behind.
    {
        let mut app = lock(&app);
        if !conn.room.is_empty() {
            let code = conn.room.clone();
            let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
            let events = match app.rooms.get_mut(&code) {
                Some(room) => {
                    if let Some(id) = user_id {
                        if room.session.is_ghost(id) {
                            room.session.ghost_leave(id, &conn.name);
                        }
                    }
                    let events = room.session.leave(&conn.sid);
                    room.members.remove(&conn.sid);
                    room.outboxes.remove(&conn.sid);
                    events
                }
                None => Vec::new(),
            };
            crate::transport::deliver(&mut app, &code, &events, user_id);
            if let Some(id) = user_id {
                if let Some(user) = app.store.user_mut(id) {
                    user.room.clear();
                }
            }
        }
        app.store
            .system_event("ws", "socket.close", obj! { "sid" => conn.sid.clone() });
    }
    Ok(())
}

fn encode_pong(payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x8a];
    if payload.len() < 126 {
        out.push(payload.len() as u8);
    } else {
        out.push(126);
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// Everything the process needs for `Value` diagnostics.
pub fn describe(app: &App) -> Value {
    obj! {
        "rooms" => app.rooms.len(),
        "users" => app.store.users.len(),
        "data" => app.store.path().map(|path| path.display().to_string()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_boundaries_are_found() {
        assert_eq!(find_head_end(b"GET / HTTP/1.1\r\n\r\nbody"), Some(18));
        assert_eq!(find_head_end(b"GET / HTTP/1.1\r\n"), None);
        assert_eq!(find_head_end(b""), None);
    }

    #[test]
    fn origins_are_compared_by_host() {
        assert!(same_origin(
            "http://localhost:8787",
            "http://localhost:8787",
            None
        ));
        assert!(same_origin(
            "https://example.com",
            "https://example.com/app",
            None
        ));
        assert!(!same_origin(
            "https://evil.example",
            "https://example.com",
            None
        ));
        assert!(!same_origin("", "https://example.com", None));
    }

    #[test]
    fn a_proxied_host_is_accepted_through_the_host_header() {
        // The deployment's canonical name is `localhost`, but the browser used
        // the preview host: the forwarded `Host` makes them the same site.
        let base = "http://localhost:8787";
        assert!(same_origin(
            "https://8787-abcd.e2b.app",
            base,
            Some("8787-abcd.e2b.app")
        ));
        // A foreign origin still fails, whatever `Host` says.
        assert!(!same_origin(
            "https://evil.example",
            base,
            Some("8787-abcd.e2b.app")
        ));
        // A missing `Host` never widens the check.
        assert!(!same_origin("https://8787-abcd.e2b.app", base, None));
    }

    #[test]
    fn status_text_covers_what_the_server_emits() {
        for status in [200u16, 303, 400, 401, 403, 404, 409, 413, 422, 429, 500] {
            assert!(!status_text(status).is_empty());
        }
    }

    #[test]
    fn a_pong_echoes_its_payload() {
        let frame = encode_pong(b"hi");
        assert_eq!(frame[0], 0x8a);
        assert_eq!(&frame[2..], b"hi");
        let big = encode_pong(&[7u8; 300]);
        assert_eq!(big[1], 126);
        assert_eq!(big.len(), 4 + 300);
    }
}

#[cfg(test)]
mod framing_tests {
    //! Regression tests for HTTP request framing.
    //!
    //! The first version of the connection loop discarded any bytes that arrived
    //! after the head, then blocked on `read_exact` for the whole body. A POST
    //! whose head and body share one segment therefore hung until the read
    //! timeout and the client saw a bare connection reset. These tests drive the
    //! real loop over a real socket.
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn serve_once() -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let app = Arc::new(Mutex::new(App::in_memory(std::env::temp_dir())));
        let config = Config {
            address: format!("127.0.0.1:{port}"),
            web_root: std::env::temp_dir().join("no-web"),
            content_root: std::env::temp_dir(),
            data_file: std::env::temp_dir().join("fb-framing.json"),
            base_url: format!("http://127.0.0.1:{port}"),
            trust_proxy: false,
        };
        let handle = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let _ = handle_connection(app, stream, config);
            }
        });
        (port, handle)
    }

    fn round_trip(raw: &str) -> String {
        let (port, handle) = serve_once();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        stream.write_all(raw.as_bytes()).expect("write");
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        handle.join().ok();
        out
    }

    #[test]
    fn a_post_whose_body_shares_the_head_segment_is_read_in_full() {
        let body = r#"{"username":"framed","password":"longenough1"}"#;
        let raw = format!(
            "POST /api/auth/register HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let response = round_trip(&raw);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains("fb_session"), "a session cookie is set");
    }

    #[test]
    fn a_body_with_a_trailing_newline_is_not_treated_as_payload_beyond_content_length() {
        // More bytes than `Content-Length` announces (a client that pads): the
        // extra is dropped, never parsed as a second request.
        let body = r#"{"username":"padded","password":"longenough1"}"#;
        let raw = format!(
            "POST /api/auth/register HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}\r\n\r\nGET /api/me HTTP/1.1\r\n\r\n",
            body.len(),
            body
        );
        let response = round_trip(&raw);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    #[test]
    fn an_empty_body_post_still_routes() {
        let raw = "POST /api/auth/logout HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let response = round_trip(raw);
        // Not authenticated: a structured 401, not a hang or a reset.
        assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    }
}
