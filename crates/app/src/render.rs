//! Server-side rendering of the Rust client.
//!
//! The browser receives a complete document: the Rust [`forgebrain_frontend`]
//! view tree rendered to HTML on the server, plus a JSON boot payload. The
//! same code then hydrates and drives the page from WebAssembly, so there is
//! exactly one renderer — Rust — and no template language in between.
//!
//! The boot payload is JSON in a `type="application/json"` element, not an
//! inline script, so the page keeps a strict `script-src 'self'` CSP plus
//! `'wasm-unsafe-eval'`, which Chromium requires to compile the client.

use forgebrain_frontend::{Route, Ui};
use forgebrain_json::{obj, Value};
use forgebrain_permissions::Tier;
use forgebrain_proto::ServerFrame;

use crate::state::{App, Auth};

/// Render the shell for a request.
///
/// `view` is `player` for the ordinary client or `admin`/`owner` for a page
/// rendered under a privileged route (the client still checks capabilities; the
/// string only affects the initial route and the body class).
pub fn render_shell(app: &App, auth: Option<&Auth>, path: &str, view: &str, csrf: &str) -> String {
    let mut ui = Ui::new();
    ui.apply_boot(&boot_payload(app, auth, path, csrf));
    ui.route = Route::parse(path);
    ui.booted = true;
    let body = ui.view().to_html();
    let route = Route::parse(path);
    let class = match (&route, view) {
        (Route::Owner(_), _) => "fb-body fb-body--owner",
        (Route::Admin(_), _) => "fb-body fb-body--admin",
        _ => "fb-body",
    };
    let boot_json = boot_payload(app, auth, path, csrf).to_string();
    let title = match &route {
        Route::Owner(_) => "Owner · ForgeBrainStorm",
        Route::Admin(_) => "Управление · ForgeBrainStorm",
        Route::Room(code) => return room_document(app, auth, code, csrf, &body),
        Route::Uno(_) => "UNO · ForgeBrainStorm",
        _ => "ForgeBrainStorm",
    };
    document(title, class, &boot_json, &body)
}

fn room_document(app: &App, auth: Option<&Auth>, code: &str, csrf: &str, body: &str) -> String {
    let title = format!("Комната {code} · ForgeBrainStorm");
    let json = boot_payload(app, auth, &format!("/room/{code}"), csrf).to_string();
    document(&title, "fb-body fb-body--room", &json, body)
}

fn document(title: &str, class: &str, boot_json: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"ru\" data-motion=\"auto\"><head>\
<meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
<meta name=\"color-scheme\" content=\"dark\">\
<meta name=\"theme-color\" content=\"#0b0d14\">\
<title>{title}</title>\
<link rel=\"stylesheet\" href=\"/app.css\">\
<link rel=\"icon\" href=\"/public/icons/owner/crown.svg\" type=\"image/svg+xml\">\
</head><body class=\"{class}\">\
<noscript><p class=\"noscript\">Для игры нужен JavaScript: клиент компилируется в WebAssembly.</p></noscript>\
<div id=\"app-root\">{body}</div>\
<script id=\"boot-data\" type=\"application/json\">{boot_json}</script>\
<script type=\"module\" src=\"/boot.js\"></script>\
</body></html>"
    )
}

/// The JSON the client boots from.
///
/// It contains what the page needs to render its first frame — never a tier
/// name, never a capability the account does not hold.
pub fn boot_payload(app: &App, auth: Option<&Auth>, path: &str, csrf: &str) -> Value {
    let mut payload = obj! {
        "path" => path,
        "csrf" => csrf.to_string(),
        "frames" => Value::Array(
            ServerFrame::ALL.iter().map(|frame| Value::from(frame.as_str())).collect()
        ),
        "settings" => obj! {
            "sound" => true,
            "volume" => 70,
            "reduced_motion" => false,
        },
    };
    match auth {
        Some(auth) => {
            payload.set(
                "user",
                obj! {
                    "id" => auth.user_id,
                    "username" => auth.username.clone(),
                    "role" => forgebrain_permissions::public_role_name(auth.tier),
                    "tier" => auth.tier.as_str(),
                },
            );
            payload.set(
                "capabilities",
                Value::Array(
                    auth.tier
                        .capabilities()
                        .into_iter()
                        .map(|capability| Value::from(capability.as_str()))
                        .collect(),
                ),
            );
            payload.set(
                "favourites",
                Value::Array(crate::api::favourites(app, auth.user_id)),
            );
            if let Some(user) = app.store.user(auth.user_id) {
                payload.set("room", Value::from(user.room.clone()));
            }
        }
        None => {
            payload.set("user", Value::Null);
            payload.set("capabilities", Value::Array(vec![]));
        }
    }
    payload
}

/// The standalone preview renderer used by `/api/owner/preview`.
pub fn render_new(app: &App, view: &str, path: &str, _code: &str) -> String {
    render_shell(app, None, path, view, "")
}

/// Render the admin panel for a staff member (used by tests).
pub fn render_admin(app: &App, auth: &Auth, section: &str) -> String {
    render_shell(app, Some(auth), &format!("/admin/{section}"), "admin", "")
}

/// Render the owner console for the Owner (used by tests).
pub fn render_owner(app: &App, auth: &Auth, tab: &str) -> String {
    render_shell(app, Some(auth), &format!("/owner/{tab}"), "owner", "")
}

/// The tier a rendered page was produced for, for diagnostics.
pub fn view_tier(auth: Option<&Auth>) -> Tier {
    auth.map(|auth| auth.tier).unwrap_or(Tier::Player)
}
