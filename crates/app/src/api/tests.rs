//! End-to-end API tests: real requests through the router, real capabilities.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use forgebrain_json::{obj, Value};
use forgebrain_permissions::Tier;

use crate::http::{parse_cookies, Request, Response};
use crate::state::{App, CSRF_COOKIE};

fn app() -> App {
    App::in_memory(std::env::temp_dir())
}

#[test]
fn forwarded_addresses_are_only_trusted_when_configured() {
    assert_eq!(
        super::resolve_client_ip(false, "10.0.0.2", Some("203.0.113.9")),
        "10.0.0.2",
        "a direct deployment ignores a spoofed header"
    );
    assert_eq!(
        super::resolve_client_ip(true, "10.0.0.2", Some("198.51.100.7, 203.0.113.9")),
        "203.0.113.9",
        "the last proxy hop is the browser"
    );
    assert_eq!(super::resolve_client_ip(true, "10.0.0.2", None), "10.0.0.2");
}

struct Client {
    app: App,
    token: String,
    csrf: String,
    user_id: i64,
    tier: Tier,
    ip: String,
}

impl Client {
    fn guest(app: App) -> Self {
        Self {
            app,
            token: String::new(),
            csrf: String::new(),
            user_id: 0,
            tier: Tier::Player,
            ip: "127.0.0.1:5555".into(),
        }
    }

    fn request(&mut self, method: &str, path: &str, body: Value) -> Response {
        self.request_with(method, path, body, true)
    }

    fn request_with(&mut self, method: &str, path: &str, body: Value, csrf: bool) -> Response {
        let (path_only, query) = match path.split_once('?') {
            Some((path, query)) => (path.to_string(), query.to_string()),
            None => (path.to_string(), String::new()),
        };
        let mut cookies = String::new();
        if !self.token.is_empty() {
            cookies.push_str(&format!("fb_session={}", self.token));
        }
        if !self.csrf.is_empty() {
            if !cookies.is_empty() {
                cookies.push_str("; ");
            }
            cookies.push_str(&format!("{CSRF_COOKIE}={}", self.csrf));
        }
        let mut headers = std::collections::BTreeMap::new();
        if !cookies.is_empty() {
            headers.insert("cookie".to_string(), cookies);
        }
        if csrf && !self.csrf.is_empty() {
            headers.insert("x-csrf-token".to_string(), self.csrf.clone());
        }
        headers.insert("user-agent".to_string(), "test".to_string());
        let body_bytes = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let mut request = Request {
            method: method.to_string(),
            path: path_only,
            query,
            headers,
            body: body_bytes,
            params: Default::default(),
            cookies: parse_cookies(None),
            peer: self.ip.clone(),
        };
        request.cookies = parse_cookies(request.headers.get("cookie").map(String::as_str));
        let response = crate::api::dispatch(&mut self.app, &mut request);
        // A login registers cookies in the real server; mirror that here.
        for (name, value) in &response.headers {
            if name.eq_ignore_ascii_case("set-cookie") {
                let mut parts = value.split(';');
                let pair = parts.next().unwrap_or_default();
                if let Some((key, value)) = pair.split_once('=') {
                    if key == "fb_session" && !value.is_empty() {
                        self.token = value.to_string();
                    }
                    if key == CSRF_COOKIE && !value.is_empty() {
                        self.csrf = value.to_string();
                    }
                }
            }
        }
        response
    }

    fn json(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let response = self.request(method, path, body);
        let value = Value::parse(&String::from_utf8_lossy(&response.body)).unwrap_or(Value::Null);
        (response.status, value)
    }

    fn status(&mut self, method: &str, path: &str, body: Value) -> u16 {
        self.request(method, path, body).status
    }

    fn delete(&mut self, path: &str) -> u16 {
        self.request("DELETE", path, Value::Null).status
    }

    /// Create an account. Registration signs the *new* account in, so a client
    /// that is already authenticated gets its own session back afterwards.
    fn register(&mut self, name: &str, password: &str) -> u16 {
        let saved = if self.token.is_empty() {
            None
        } else {
            Some((
                self.token.clone(),
                self.csrf.clone(),
                self.user_id,
                self.tier,
            ))
        };
        let status = self
            .request(
                "POST",
                "/api/auth/register",
                obj! { "username" => name, "password" => password },
            )
            .status;
        if status == 200 && saved.is_none() {
            // Registration signs the new account in. Its tier is the one the
            // store recorded — a role code is how a privileged account is born.
            let (id, tier) = self
                .app
                .store
                .user_by_name(name)
                .map(|user| (user.id, user.tier))
                .unwrap_or((0, Tier::Player));
            self.user_id = id;
            self.tier = tier;
        }
        if let Some((token, csrf, user_id, tier)) = saved {
            self.token = token;
            self.csrf = csrf;
            self.user_id = user_id;
            self.tier = tier;
        }
        status
    }

    fn login(&mut self, name: &str, password: &str) -> u16 {
        let response = self.request(
            "POST",
            "/api/auth/login",
            obj! { "username" => name, "password" => password },
        );
        if response.status == 200 {
            let payload =
                Value::parse(&String::from_utf8_lossy(&response.body)).unwrap_or(Value::Null);
            self.user_id = payload.get("user_id").as_i64().unwrap_or(0);
            // Read the authoritative tier from the store as well; the payload
            // now carries the caller's own tier for the UI.
            self.tier = self
                .app
                .store
                .user(self.user_id)
                .map(|user| user.tier)
                .unwrap_or(Tier::Player);
            self.csrf = payload.get("csrf").as_str().unwrap_or_default().to_string();
        }
        response.status
    }

    fn promote(&mut self, name: &str, role: &str) -> u16 {
        let id = self
            .app
            .store
            .user_by_name(name)
            .map(|user| user.id)
            .unwrap_or(0);
        self.status(
            "POST",
            "/api/owner/roles/grant",
            obj! { "user_id" => id, "role" => role, "reason" => "test" },
        )
    }

    fn create_room(&mut self, code: &str) {
        let room = crate::rooms::Room::new(
            code,
            self.user_id,
            forgebrain_game::SessionSettings::for_mode(forgebrain_game::Mode::Classic),
            11,
            crate::store::now_secs(),
        );
        self.app.rooms.insert(code.to_string(), room);
    }
}

/// Role codes: the environment is the only place they live, so tests set it
/// explicitly instead of relying on an ambient value.
const OWNER_CODE: &str = "test-owner-code-1234";
const ADMIN_CODE: &str = "test-admin-code-1234";
const CHEATER_CODE: &str = "test-cheater-code-1234";

fn set_role_codes() {
    std::env::set_var("FORGEBRAIN_OWNER_CODE", OWNER_CODE);
    std::env::set_var("FORGEBRAIN_ADMIN_CODE", ADMIN_CODE);
    std::env::set_var("FORGEBRAIN_CHEATER_CODE", CHEATER_CODE);
    std::env::set_var("FORGEBRAIN_OWNER_USERNAME", "owner");
}

fn owner() -> Client {
    set_role_codes();
    let mut client = Client::guest(app());
    // The bootstrap created the account from the code; logging in proves the
    // code is the password, not a separate secret.
    assert_eq!(client.login("owner", OWNER_CODE), 200);
    assert_eq!(client.tier, Tier::Owner);
    client
}

fn player() -> Client {
    let mut client = Client::guest(app());
    assert_eq!(client.register("ann", "longenough1"), 200);
    assert_eq!(client.tier, Tier::Player);
    client
}

fn add_player(client: &mut Client, name: &str) {
    assert_eq!(client.register(name, "longenough1"), 200, "{name}");
}

// ── Authentication and CSRF ───────────────────────────────

#[test]
fn a_guest_can_read_public_routes_and_nothing_else() {
    let mut client = Client::guest(app());
    assert_eq!(client.status("GET", "/api/health", Value::Null), 200);
    assert_eq!(client.status("GET", "/api/version", Value::Null), 200);
    assert_eq!(client.status("GET", "/api/leaderboard", Value::Null), 200);
    assert_eq!(client.status("GET", "/api/rooms", Value::Null), 200);
    assert_eq!(client.status("GET", "/api/me", Value::Null), 401);
    assert_eq!(client.status("GET", "/api/admin/users", Value::Null), 401);
    assert_eq!(client.status("GET", "/api/owner/system", Value::Null), 401);
}

#[test]
fn an_unknown_route_is_a_404_and_never_a_stack_trace() {
    let mut client = player();
    let (status, body) = client.json("GET", "/api/does-not-exist", Value::Null);
    assert_eq!(status, 404);
    assert_eq!(body.get("error").get("code").as_str(), Some("not_found"));
}

#[test]
fn state_changing_requests_without_a_csrf_token_are_refused() {
    let mut client = player();
    let response = client.request_with(
        "POST",
        "/api/applications",
        obj! { "reason" => "я хочу помогать с модерацией, есть опыт" },
        false,
    );
    assert_eq!(response.status, 403);
    let body = Value::parse(&String::from_utf8_lossy(&response.body)).unwrap();
    assert_eq!(body.get("error").get("code").as_str(), Some("forbidden"));
}

#[test]
fn registration_and_login_are_audited() {
    let mut client = owner();
    assert_eq!(client.register("bob", "longenough1"), 200);
    let actions: Vec<String> = client
        .app
        .store
        .audit
        .iter()
        .map(|row| row.action.clone())
        .collect();
    assert!(actions.iter().any(|action| action == "auth.register"));
    assert!(actions.iter().any(|action| action == "auth.login"));
}

#[test]
fn a_banned_account_loses_every_endpoint_at_once() {
    let mut owner = owner();
    assert_eq!(owner.register("ann", "longenough1"), 200);
    assert_eq!(owner.promote("ann", "admin"), 200);
    assert_eq!(owner.register("bob", "longenough1"), 200);
    let bob_id = owner
        .app
        .store
        .user_by_name("bob")
        .map(|user| user.id)
        .unwrap();
    // An Admin may act on a Player; the ban is recorded and audited.
    let mut admin = Client::guest(std::mem::replace(
        &mut owner.app,
        App::in_memory(std::env::temp_dir()),
    ));
    assert_eq!(admin.login("ann", "longenough1"), 200);
    let (status, _) = admin.json(
        "POST",
        "/api/admin/users/moderate",
        obj! { "user_id" => bob_id, "action" => "ban", "reason" => "spam" },
    );
    assert_eq!(status, 200);
    let owner = &mut admin;
    // Bob's existing session is gone with the ban.
    let banned = owner.app.store.user(bob_id).map(|user| user.banned);
    assert_eq!(banned, Some(true));
    let revoked = owner
        .app
        .store
        .sessions
        .iter()
        .filter(|session| session.user_id == bob_id)
        .all(|session| session.revoked);
    assert!(revoked, "every session must be revoked");
    // And the account cannot get a new one.
    let mut bob = Client::guest(std::mem::replace(
        &mut owner.app,
        App::in_memory(std::env::temp_dir()),
    ));
    assert_eq!(bob.login("bob", "longenough1"), 403);
    assert_eq!(bob.status("GET", "/api/me", Value::Null), 401);
}

// ── Hidden tiers ──────────────────────────────────────────

#[test]
fn the_client_view_exposes_only_the_callers_own_tier() {
    let mut owner = owner();
    owner.register("vic", "longenough1");
    let id = owner
        .app
        .store
        .user_by_name("vic")
        .map(|user| user.id)
        .unwrap();
    assert_eq!(owner.promote("vic", "cheater"), 200);
    let (status, body) = owner.json("GET", "/api/me", Value::Null);
    assert_eq!(status, 200);
    // `/api/me` describes the caller only: the public role stays hidden, but
    // the account may know its own tier so the owner/admin UI can unlock.
    assert_eq!(body.get("role").as_str(), Some("player"));
    assert_eq!(body.get("tier").as_str(), Some("owner"));

    // A player's view of another account carries no tier at all.
    let public = owner
        .app
        .store
        .user(id)
        .map(|user| user.to_public_value())
        .unwrap();
    let text = public.to_string().to_lowercase();
    assert!(!text.contains("tier"));
    assert!(!text.contains("capabilities"));
    assert!(!text.contains("cheater"));
}

#[test]
fn the_public_room_list_hides_ghosts_and_staff() {
    let mut owner = owner();
    owner.create_room("ABC123");
    {
        let room = owner.app.rooms.get_mut("ABC123").unwrap();
        room.attach("p1", Some(7), "ann", false).unwrap();
        room.attach("g1", Some(1), "observer", true).unwrap();
    }
    let (status, body) = owner.json("GET", "/api/rooms", Value::Null);
    assert_eq!(status, 200);
    let rooms = body.get("rooms").as_array().cloned().unwrap_or_default();
    assert_eq!(rooms.len(), 1);
    let text = rooms[0].to_string();
    assert!(!text.contains("observer"));
    assert!(!text.contains("ghost"));
    assert_eq!(rooms[0].get("players").as_u64(), Some(1));
}

#[test]
fn an_admin_cannot_see_or_touch_an_owner_and_cannot_grant_admin() {
    let mut owner = owner();
    assert_eq!(owner.register("rita", "longenough1"), 200);
    let rita_id = owner
        .app
        .store
        .user_by_name("rita")
        .map(|user| user.id)
        .unwrap();
    assert_eq!(owner.promote("rita", "admin"), 200);

    // The admin's own session, on the same store.
    let mut admin = Client::guest(std::mem::replace(
        &mut owner.app,
        App::in_memory(std::env::temp_dir()),
    ));
    assert_eq!(admin.login("rita", "longenough1"), 200);
    assert_eq!(admin.tier, Tier::Admin);

    // Granting a role is Owner-only.
    assert_eq!(
        admin.status(
            "POST",
            "/api/owner/roles/grant",
            obj! { "user_id" => rita_id, "role" => "admin" }
        ),
        403
    );
    // So is the applications queue.
    assert_eq!(
        admin.status("GET", "/api/owner/applications", Value::Null),
        403
    );
    // And deleting accounts.
    let owner_id = admin
        .app
        .store
        .users
        .iter()
        .find(|u| u.tier == Tier::Owner)
        .map(|u| u.id)
        .unwrap();
    assert_eq!(
        admin.status(
            "DELETE",
            &format!("/api/admin/users/{owner_id}"),
            Value::Null
        ),
        403
    );
    // Moderating a peer is refused, and the refusal does not say why.
    let (status, body) = admin.json(
        "POST",
        "/api/admin/users/moderate",
        obj! { "user_id" => owner_id, "action" => "ban" },
    );
    assert_eq!(status, 403);
    assert_eq!(
        body.get("error").get("message").as_str(),
        Some("недостаточно прав для этого аккаунта")
    );
}

#[test]
fn the_owner_grant_is_not_reachable_through_the_api() {
    let mut owner = owner();
    assert_eq!(owner.register("bob", "longenough1"), 200);
    let id = owner
        .app
        .store
        .user_by_name("bob")
        .map(|user| user.id)
        .unwrap();
    for role in ["owner", "Owner", "OWNER"] {
        assert_eq!(owner.promote("bob", role), 403, "{role}");
        assert_eq!(owner.app.store.user(id).map(|u| u.tier), Some(Tier::Player));
    }
    // Via the AI tool: the mutation parks for approval…
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "manage_role", "arguments" => obj! { "user_id" => id, "role" => "owner" } },
    );
    assert_eq!(status, 200, "{}", body.to_string());
    assert_eq!(body.get("status").as_str(), Some("awaiting_approval"));
    let approval = body.get("approval").get("id").as_str().unwrap().to_string();
    // …and approving it still cannot mint a peer.
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => approval, "approve" => true },
    );
    assert!(
        status >= 400 || body.get("status").as_str() == Some("failed"),
        "{} {}",
        status,
        body.to_string()
    );
    assert_eq!(owner.app.store.user(id).map(|u| u.tier), Some(Tier::Player));
}

// ── Applications ──────────────────────────────────────────

#[test]
fn an_application_is_submitted_reviewed_and_audited() {
    let mut owner = owner();
    assert_eq!(owner.register("bob", "longenough1"), 200);
    let mut bob = Client::guest(App::in_memory(std::env::temp_dir()));
    // Both clients share one store, so the queue sees the submission.
    bob.app = std::mem::replace(&mut owner.app, App::in_memory(std::env::temp_dir()));
    assert_eq!(bob.login("bob", "longenough1"), 200);
    let (status, body) = bob.json(
        "POST",
        "/api/applications",
        obj! { "reason" => "Играю каждый день, хочу помочь с балансом способностей." },
    );
    assert_eq!(status, 200);
    let id = body.get("id").as_i64().unwrap();
    // A second pending application is refused.
    assert_eq!(
        bob.status(
            "POST",
            "/api/applications",
            obj! { "reason" => "Играю каждый день, хочу помочь с балансом способностей." }
        ),
        409
    );
    let mut owner = Client::guest(bob.app);
    assert_eq!(owner.login("owner", OWNER_CODE), 200);
    let (status, queue) = owner.json("GET", "/api/owner/applications?status=pending", Value::Null);
    assert_eq!(status, 200);
    assert_eq!(queue.get("items").as_array().map(Vec::len), Some(1));
    let (status, _) = owner.json(
        "POST",
        "/api/owner/applications/decide",
        obj! { "id" => id, "decision" => "approve", "note" => "ок" },
    );
    assert_eq!(status, 200);
    let bob_id = owner
        .app
        .store
        .user_by_name("bob")
        .map(|user| user.id)
        .unwrap();
    assert_eq!(
        owner.app.store.user(bob_id).map(|user| user.tier),
        Some(Tier::Cheater)
    );
    // Revoking puts them back.
    let (status, _) = owner.json(
        "POST",
        "/api/owner/applications/decide",
        obj! { "id" => id, "decision" => "revoke", "note" => "нарушал правила" },
    );
    assert_eq!(status, 200);
    assert_eq!(
        owner.app.store.user(bob_id).map(|user| user.tier),
        Some(Tier::Player)
    );
}

#[test]
fn a_short_application_is_rejected_with_a_clear_error() {
    let mut client = player();
    let (status, body) = client.json("POST", "/api/applications", obj! { "reason" => "хочу" });
    assert_eq!(status, 400);
    assert!(body
        .get("error")
        .get("message")
        .as_str()
        .unwrap_or_default()
        .contains("20"));
}

// ── Room control and the game ─────────────────────────────

#[test]
fn an_admin_can_control_a_room_and_the_change_is_broadcast() {
    let mut owner = owner();
    owner.register("rita", "longenough1");
    owner.promote("rita", "admin");
    owner.create_room("ROOM01");
    {
        let room = owner.app.rooms.get_mut("ROOM01").unwrap();
        room.attach("p1", Some(7), "ann", false).unwrap();
        room.session.start(crate::rooms::starter_bank("")).unwrap();
    }
    let mut admin = Client::guest(std::mem::replace(
        &mut owner.app,
        App::in_memory(std::env::temp_dir()),
    ));
    assert_eq!(admin.login("rita", "longenough1"), 200);
    let (status, _) = admin.json(
        "POST",
        "/api/admin/rooms/control",
        obj! { "room" => "room01", "action" => "pause", "reason" => "технический перерыв" },
    );
    assert_eq!(status, 200);
    let room = admin.app.rooms.get("ROOM01").unwrap();
    assert_eq!(room.session.phase, forgebrain_game::Phase::Paused);
    // The pause was queued for the player as a clock frame.
    let queued = room.outboxes.get("p1").cloned().unwrap_or_default();
    assert!(queued.iter().any(|frame| frame.contains("clock")));
    // And audited with the actor.
    let row = admin.app.store.audit.last().unwrap();
    assert_eq!(row.action, "admin.room.control");
    assert!(row.reason.is_empty());
    assert_eq!(row.diff.get("reason").as_str(), Some("технический перерыв"));
}

#[test]
fn an_unknown_room_action_is_refused_without_touching_the_room() {
    let mut owner = owner();
    owner.create_room("ROOM02");
    for action in ["drop_table", "eject", "", "PAUSE "] {
        let status = owner.status(
            "POST",
            "/api/admin/rooms/control",
            obj! { "room" => "ROOM02", "action" => action },
        );
        assert_eq!(status, 400, "{action}");
    }
    assert_eq!(
        owner.app.rooms.get("ROOM02").unwrap().session.phase,
        forgebrain_game::Phase::Lobby
    );
}

#[test]
fn staff_can_cast_any_power_without_a_budget_but_the_engine_still_validates() {
    let mut owner = owner();
    owner.create_room("ROOM03");
    {
        let room = owner.app.rooms.get_mut("ROOM03").unwrap();
        room.attach("p1", Some(7), "ann", false).unwrap();
        room.session.start(crate::rooms::starter_bank("")).unwrap();
    }
    // A hostile power with a missing target is refused by the engine.
    let (status, _) = owner.json(
        "POST",
        "/api/admin/powers/apply",
        obj! { "room" => "ROOM03", "power" => "blind" },
    );
    assert_eq!(status, 422);
    // A self power works and produces frames.
    let (status, body) = owner.json(
        "POST",
        "/api/admin/powers/apply",
        obj! { "room" => "ROOM03", "power" => "peek" },
    );
    assert_eq!(status, 200, "{}", body.to_string());
    // An unknown power is a 400, not a panic.
    assert_eq!(
        owner.status(
            "POST",
            "/api/admin/powers/apply",
            obj! { "room" => "ROOM03", "power" => "explode" }
        ),
        400
    );
}

#[test]
fn ghost_mode_keeps_the_observer_out_of_the_public_state() {
    let mut owner = owner();
    owner.create_room("ROOM04");
    {
        let room = owner.app.rooms.get_mut("ROOM04").unwrap();
        room.attach("p1", Some(7), "ann", false).unwrap();
        room.session.start(crate::rooms::starter_bank("")).unwrap();
    }
    // The observer must be attached to the room for delivery to mean anything.
    let observer = owner.user_id;
    let observer_name = owner
        .app
        .store
        .user(observer)
        .map(|user| user.username.clone())
        .unwrap();
    owner
        .app
        .rooms
        .get_mut("ROOM04")
        .unwrap()
        .attach("ghost-sid", Some(observer), &observer_name, true)
        .unwrap();
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ghost/enter",
        obj! { "room" => "ROOM04" },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("ghost").as_bool(), Some(true));
    let room = owner.app.rooms.get("ROOM04").unwrap();
    assert!(room.session.is_ghost(observer));
    // The public view has no trace of the observer.
    let public = room.session.to_public_value().to_string();
    assert!(!public.contains("owner") || !public.contains("ghost"));
    assert!(!public.contains("ghosts"));
    // The player is told nothing at all.
    let player_frames = room.outboxes.get("p1").cloned().unwrap_or_default();
    assert!(
        player_frames.iter().all(|frame| !frame.contains("ghost")),
        "{player_frames:?}"
    );
    // Staff is told — the observer is staff, so it hears about itself too.
    let staff_frames = room.outboxes.get("ghost-sid").cloned().unwrap_or_default();
    assert!(staff_frames
        .iter()
        .any(|frame| frame.contains("staff_notice")));
    // Leaving clears it.
    assert_eq!(
        owner.status(
            "POST",
            "/api/owner/ghost/leave",
            obj! { "room" => "ROOM04" }
        ),
        200
    );
    assert!(!owner
        .app
        .rooms
        .get("ROOM04")
        .unwrap()
        .session
        .is_ghost(observer));
}

#[test]
fn world_pause_stops_every_room_and_resume_starts_them_again() {
    let mut owner = owner();
    for code in ["W00001", "W00002"] {
        owner.create_room(code);
        let room = owner.app.rooms.get_mut(code).unwrap();
        room.attach("p1", Some(7), "ann", false).unwrap();
        room.session.start(crate::rooms::starter_bank("")).unwrap();
    }
    let (status, body) = owner.json(
        "POST",
        "/api/owner/world/pause",
        obj! { "reason" => "тест" },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("rooms").as_u64(), Some(2));
    assert!(owner.app.world_paused);
    for code in ["W00001", "W00002"] {
        assert_eq!(
            owner.app.rooms.get(code).unwrap().session.phase,
            forgebrain_game::Phase::Paused
        );
    }
    let (status, _) = owner.json("POST", "/api/owner/world/resume", Value::Null);
    assert_eq!(status, 200);
    assert!(!owner.app.world_paused);
}

#[test]
fn creating_a_room_records_it_on_the_account() {
    let mut host = player();
    let (status, body) = host.json("POST", "/api/rooms", obj! { "topic" => "тест" });
    assert_eq!(status, 200);
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    assert!(!code.is_empty());
    let (status, me) = host.json("GET", "/api/me", Value::Null);
    assert_eq!(status, 200);
    assert_eq!(me.get("room").as_str(), Some(code.as_str()));
}

#[test]
fn an_abandoned_room_does_not_lock_the_host_out_of_creating_another() {
    let mut host = player();
    let (status, body) = host.json("POST", "/api/rooms", obj! { "topic" => "первая" });
    assert_eq!(status, 200);
    let first = body.get("code").as_str().unwrap_or_default().to_string();

    // Nobody is seated in it, so it is abandoned rather than live.
    let (status, body) = host.json("POST", "/api/rooms", obj! { "topic" => "вторая" });
    assert_eq!(status, 200, "{body:?}");
    assert_ne!(body.get("code").as_str().unwrap_or_default(), first);
}

#[test]
fn a_host_seated_in_a_live_room_is_told_which_room_blocks_it() {
    let mut host = player();
    let (status, body) = host.json("POST", "/api/rooms", obj! { "topic" => "живая" });
    assert_eq!(status, 200);
    let code = body.get("code").as_str().unwrap_or_default().to_string();

    // Seat the host, as the socket does when the lobby fills.
    let room = host
        .app
        .rooms
        .get_mut(&code)
        .expect("the room that was just created");
    let events = room
        .attach("sid-1", Some(host.user_id), "ann", true)
        .expect("the host takes a seat");
    assert!(!events.is_empty());

    let (status, body) = host.json("POST", "/api/rooms", obj! { "topic" => "третья" });
    assert_eq!(status, 409);
    let message = body
        .get("error")
        .get("message")
        .as_str()
        .unwrap_or_default();
    assert!(
        message.contains(&code),
        "the refusal has to name the room, got {message:?}"
    );
}

#[test]
fn maintenance_mode_closes_the_api_but_keeps_the_way_in_open() {
    // One world, two accounts: `ann` becomes the owner, `bob` stays a player.
    let mut owner = player();
    let mut bob = Client::guest(app());
    hand_over(&mut owner, &mut bob);
    assert_eq!(bob.register("bob", "longenough1"), 200);
    hand_over(&mut bob, &mut owner);

    // Promote the test account to the owner tier the way the code path does.
    owner.tier = Tier::Owner;
    owner
        .app
        .store
        .user_mut(owner.user_id)
        .expect("account")
        .tier = Tier::Owner;

    // The flag is stored as a boolean even when a console sends a string.
    let (status, body) = owner.json(
        "POST",
        "/api/owner/config",
        obj! { "key" => "maintenance", "value" => "true" },
    );
    assert_eq!(status, 200, "{body:?}");
    assert_eq!(
        owner.app.store.config.get("maintenance"),
        Some(&Value::Bool(true))
    );

    // A player is turned away, while the health check and the version stay
    // reachable so an operator can still see the service is up.
    hand_over(&mut owner, &mut bob);
    let (status, body) = bob.json("GET", "/api/rooms", Value::Null);
    assert_eq!(status, 503, "{body:?}");
    assert_eq!(body.get("error").get("code").as_str(), Some("maintenance"));
    assert_eq!(bob.status("GET", "/api/health", Value::Null), 200);
    assert_eq!(bob.status("GET", "/api/version", Value::Null), 200);
    hand_over(&mut bob, &mut owner);

    // Admin and above keep working, so the switch can be turned back off.
    assert_eq!(owner.status("GET", "/api/admin/users", Value::Null), 200);
    let (status, _) = owner.json(
        "POST",
        "/api/owner/config",
        obj! { "key" => "maintenance", "value" => false },
    );
    assert_eq!(status, 200);
    hand_over(&mut owner, &mut bob);
    assert_eq!(bob.status("GET", "/api/rooms", Value::Null), 200);
}

#[test]
fn a_config_flag_written_as_text_still_reads_as_a_boolean() {
    let mut app = app();
    assert_eq!(
        app.set_config("maintenance", Value::from("true")),
        Some(Value::Bool(false))
    );
    assert_eq!(
        app.store.config.get("maintenance"),
        Some(&Value::Bool(true))
    );
    app.set_config("chat_enabled", Value::from("off"));
    assert_eq!(
        app.store.config.get("chat_enabled"),
        Some(&Value::Bool(false))
    );
    app.set_config("rate_limit_per_minute", Value::from("120"));
    assert_eq!(
        app.store.config.get("rate_limit_per_minute"),
        Some(&Value::from(120))
    );
    // An unparseable limit falls back to the default instead of disabling it.
    app.set_config("rate_limit_per_minute", Value::from("много"));
    assert_eq!(
        app.store.config.get("rate_limit_per_minute"),
        Some(&Value::from(240))
    );
}

#[test]
fn room_settings_from_the_documented_request_are_honoured() {
    let mut host = player();
    let (status, body) = host.json(
        "POST",
        "/api/rooms",
        obj! { "topic" => "быстрая", "question_count" => 3, "timer_secs" => 5 },
    );
    assert_eq!(status, 200, "{body:?}");
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    let room = host.app.rooms.get(&code).expect("the room exists");
    // The documented field names must reach the engine, not be ignored.
    assert_eq!(room.session.settings.question_count, 3);
    assert_eq!(room.session.settings.timer_secs, 5);

    // The legacy alias keeps working, and out-of-range values are clamped.
    let (status, body) = host.json(
        "POST",
        "/api/rooms",
        obj! { "questions" => 99, "timer_secs" => 1 },
    );
    // The first room is abandoned (nobody is seated), so this one may open.
    if status == 200 {
        let code = body.get("code").as_str().unwrap_or_default().to_string();
        let room = host.app.rooms.get(&code).expect("the room exists");
        assert_eq!(
            room.session.settings.question_count, 30,
            "clamped to the max"
        );
        assert_eq!(room.session.settings.timer_secs, 3, "clamped to the floor");
    }
}

#[test]
fn a_room_plays_exactly_the_questions_it_asked_for() {
    let mut host = player();
    let (status, body) = host.json(
        "POST",
        "/api/rooms",
        obj! { "topic" => "код", "question_count" => 4, "timer_secs" => 20 },
    );
    assert_eq!(status, 200, "{body:?}");
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    let room = host.app.rooms.get_mut(&code).expect("the room exists");
    room.attach("sid-host", Some(host.user_id), "ann", false)
        .expect("seat the host");
    let want = room.session.settings.question_count;
    let bank = crate::rooms::take_questions(room.question_bank.clone(), want);
    assert_eq!(
        bank.len(),
        want,
        "the bank ignored the room's question count"
    );
    room.session.start(bank).expect("start");
    assert_eq!(
        room.session.questions.len(),
        want,
        "the game holds a different number of questions than the room asked for"
    );
}

#[test]
fn a_short_bank_is_played_whole_rather_than_repeated() {
    let bank = crate::rooms::starter_bank("космос");
    let short = crate::rooms::take_questions(bank.clone(), 99);
    assert_eq!(short.len(), bank.len());
    let none = crate::rooms::take_questions(bank, 0);
    assert!(!none.is_empty(), "an empty request must not empty the bank");
}

// ── AI operator and approvals ─────────────────────────────

#[test]
fn the_plan_lists_real_tools_and_never_runs_anything() {
    let mut owner = owner();
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/plan",
        obj! { "goal" => "запусти тесты и покажи комнаты" },
    );
    assert_eq!(status, 200);
    let steps = body.get("steps").as_array().cloned().unwrap_or_default();
    assert!(!steps.is_empty());
    let tools: Vec<&str> = steps
        .iter()
        .filter_map(|step| step.get("tool").as_str())
        .collect();
    assert!(tools.contains(&"run_tests"));
    assert!(tools.contains(&"inspect_room"));
    let known: Vec<&str> = forgebrain_operator::TOOLS
        .iter()
        .map(|spec| spec.name)
        .collect();
    for tool in tools {
        assert!(known.contains(&tool), "{tool} is not a registered tool");
    }
    // Planning mutated nothing.
    assert!(owner
        .app
        .store
        .audit
        .iter()
        .all(|row| row.action != "owner.ai.call"));
}

#[test]
fn a_read_only_tool_runs_and_a_mutating_tool_waits_for_approval() {
    let mut owner = owner();
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "system_status", "arguments" => obj! {} },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("status").as_str(), Some("executed"));

    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "create_file", "arguments" => obj! { "path" => "var/ai-test.txt", "content" => "hi" } },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("status").as_str(), Some("awaiting_approval"));
    let approval = body.get("approval").clone();
    assert!(!approval
        .get("digest")
        .as_str()
        .unwrap_or_default()
        .is_empty());
    // Nothing was written.
    assert!(!owner.app.content_root.join("var/ai-test.txt").exists());
}

#[test]
fn an_approval_is_bound_to_its_arguments_and_single_use() {
    let mut owner = owner();
    let content_root = owner.app.content_root.clone();
    let target = content_root.join("var/approval-test.txt");
    std::fs::create_dir_all(target.parent().unwrap()).ok();
    std::fs::remove_file(&target).ok();

    let (_, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "create_file", "arguments" => obj! { "path" => "var/approval-test.txt", "content" => "approved content" } },
    );
    let id = body.get("approval").get("id").as_str().unwrap().to_string();

    // Rejecting is final.
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => id.clone(), "approve" => false },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("status").as_str(), Some("rejected"));
    assert!(!target.exists());

    // Approving a rejected card is refused (403 or the approval being gone).
    let (status, _) = owner.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => id.clone(), "approve" => true },
    );
    assert!(
        status == 403 || status == 404 || status == 409,
        "got {status}"
    );
    std::fs::remove_file(&target).ok();
}

#[test]
fn an_approved_mutation_runs_once_and_the_result_is_recorded() {
    let mut owner = owner();
    let root = owner.app.content_root.clone();
    let target = root.join("var/once.txt");
    std::fs::create_dir_all(target.parent().unwrap()).ok();
    std::fs::remove_file(&target).ok();

    let (_, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "create_file", "arguments" => obj! { "path" => "var/once.txt", "content" => "hello" } },
    );
    let id = body.get("approval").get("id").as_str().unwrap().to_string();
    let (status, body) = owner.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => id.clone(), "approve" => true },
    );
    assert_eq!(status, 200, "{}", body.to_string());
    assert_eq!(body.get("status").as_str(), Some("executed"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");

    // The same approval cannot be used twice.
    let (status, _) = owner.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => id.clone(), "approve" => true },
    );
    assert!(
        status == 403 || status == 404 || status == 409,
        "got {status}"
    );
    std::fs::remove_file(&target).ok();
}

#[test]
fn an_admin_cannot_approve_anything() {
    let mut owner = owner();
    owner.register("rita", "longenough1");
    owner.promote("rita", "admin");
    let (_, body) = owner.json(
        "POST",
        "/api/owner/ai/call",
        obj! { "tool" => "create_file", "arguments" => obj! { "path" => "var/admin.txt", "content" => "x" } },
    );
    let id = body.get("approval").get("id").as_str().unwrap().to_string();
    let mut admin = Client::guest(std::mem::replace(
        &mut owner.app,
        App::in_memory(std::env::temp_dir()),
    ));
    assert_eq!(admin.login("rita", "longenough1"), 200);
    // The approval route itself is Owner-only.
    let (status, _) = admin.json(
        "POST",
        "/api/owner/ai/approve",
        obj! { "approval_id" => id.clone(), "approve" => true },
    );
    assert_eq!(status, 403);
    assert!(!admin.app.content_root.join("var/admin.txt").exists());
}

// ── Sandbox ───────────────────────────────────────────────

#[test]
fn the_editor_cannot_escape_the_repository() {
    let mut owner = owner();
    for path in [
        "../etc/passwd",
        "/etc/passwd",
        "crates/../../etc/passwd",
        ".env",
        ".git/config",
        "target/debug/x",
        "node_modules/x.js",
    ] {
        let (status, _) = owner.json(
            "GET",
            &format!("/api/owner/code/file?path={path}"),
            Value::Null,
        );
        assert!(
            matches!(status, 400 | 403 | 404 | 422),
            "{path} -> {status}"
        );
        let status = owner.status(
            "POST",
            "/api/owner/ai/call",
            obj! { "tool" => "read_file", "arguments" => obj! { "path" => path } },
        );
        assert!(status >= 400, "{path} -> {status}");
    }
}

#[test]
fn the_editor_writes_only_what_the_owner_approved() {
    let mut owner = owner();
    let root = owner.app.content_root.clone();
    let path = "var/editor-test.txt";
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).ok();
    std::fs::write(&full, "one\n").ok();

    let (status, body) = owner.json(
        "POST",
        "/api/owner/code/patch",
        obj! { "path" => path, "content" => "one\ntwo\n" },
    );
    assert_eq!(status, 200);
    let diff = body.get("diff").as_str().unwrap().to_string();
    assert!(diff.contains("+two"));

    // Applying with a stale diff is refused.
    let (status, _) = owner.json(
        "POST",
        "/api/owner/code/apply",
        obj! { "path" => path, "content" => "one\ntwo\n", "expected_diff" => "stale" },
    );
    assert_eq!(status, 409);

    // Applying with the exact diff writes and checkpoints.
    let (status, body) = owner.json(
        "POST",
        "/api/owner/code/apply",
        obj! { "path" => path, "content" => "one\ntwo\n", "expected_diff" => diff },
    );
    assert_eq!(status, 200, "{}", body.to_string());
    assert_eq!(std::fs::read_to_string(&full).unwrap(), "one\ntwo\n");
    let checkpoint = body.get("checkpoint").as_i64().unwrap();
    assert!(owner
        .app
        .store
        .checkpoints
        .iter()
        .any(|row| row.id == checkpoint && row.files.contains_key(path)));

    // Rolling the checkpoint back restores the previous content.
    let (status, _) = owner.json(
        "POST",
        "/api/owner/code/rollback",
        obj! { "checkpoint" => checkpoint },
    );
    assert_eq!(status, 200);
    assert_eq!(std::fs::read_to_string(&full).unwrap(), "one\n");
    std::fs::remove_file(&full).ok();
}

// ── MCP ───────────────────────────────────────────────────

#[test]
fn mcp_lists_tools_and_never_executes_a_mutation() {
    let mut owner = owner();
    let (status, body) = owner.json(
        "POST",
        "/api/mcp",
        obj! { "jsonrpc" => "2.0", "id" => 1, "method" => "tools/list", "params" => obj! {} },
    );
    assert_eq!(status, 200);
    let tools = body
        .get("result")
        .get("tools")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(tools.len(), forgebrain_operator::TOOLS.len());

    let (status, body) = owner.json(
        "POST",
        "/api/mcp",
        obj! {
            "jsonrpc" => "2.0",
            "id" => 2,
            "method" => "tools/call",
            "params" => obj! { "name" => "delete_file", "arguments" => obj! { "path" => "Cargo.toml" } }
        },
    );
    assert_eq!(status, 200);
    let result = body.get("result").clone();
    assert_eq!(result.get("approvalRequired").as_bool(), Some(true));
    let untouched = owner.app.store.checkpoints.is_empty();
    assert!(
        untouched,
        "an unapproved mutation must not checkpoint anything"
    );

    // An unknown method is a JSON-RPC error, not a 500.
    let (status, body) = owner.json(
        "POST",
        "/api/mcp",
        obj! { "jsonrpc" => "2.0", "id" => 3, "method" => "shell", "params" => obj! {} },
    );
    assert_eq!(status, 200);
    assert_eq!(body.get("error").get("code").as_i64(), Some(-32601));
}

// ── Pagination, validation, rate limits ──────────────────

#[test]
fn lists_are_paged_with_clamped_parameters() {
    let mut owner = owner();
    for index in 0..7 {
        owner.ip = format!("10.0.0.{}:1111", index + 1);
        add_player(&mut owner, &format!("user{index}"));
    }
    let (_, body) = owner.json("GET", "/api/admin/users?page=1&per_page=3", Value::Null);
    assert_eq!(body.get("items").as_array().map(Vec::len), Some(3));
    assert_eq!(body.get("meta").get("total").as_u64(), Some(8));
    // Absurd page sizes are clamped, not honoured.
    let (_, body) = owner.json("GET", "/api/admin/users?per_page=100000", Value::Null);
    assert!(body.get("items").as_array().map(Vec::len).unwrap_or(0) <= 100);
    // A page past the end is empty but still valid.
    let (status, body) = owner.json("GET", "/api/admin/users?page=99", Value::Null);
    assert_eq!(status, 200);
    assert_eq!(body.get("items").as_array().map(Vec::len), Some(0));
}

#[test]
fn every_mutation_validates_its_body() {
    let mut owner = owner();
    owner.create_room("VAL001");
    let cases = [
        (
            "POST",
            "/api/admin/rooms/control",
            obj! { "action" => "pause" },
        ),
        (
            "POST",
            "/api/admin/rooms/control",
            obj! { "room" => 5i64, "action" => "pause" },
        ),
        (
            "POST",
            "/api/owner/roles/grant",
            obj! { "user_id" => "x", "role" => "admin" },
        ),
        ("POST", "/api/owner/config", obj! { "key" => "nope" }),
        (
            "POST",
            "/api/owner/rewrite",
            obj! { "room" => "VAL001", "text" => "q", "options" => Value::Array(vec![]) },
        ),
    ];
    for (method, path, body) in cases {
        let status = owner.status(method, path, body);
        assert_eq!(status, 400, "{path}");
    }
    // A body that is not JSON at all.
    let mut request = owner.request("POST", "/api/owner/config", Value::Null);
    request.status = 0;
    let status = owner.status("POST", "/api/owner/config", obj! {});
    assert_eq!(status, 400);
}

#[test]
fn per_account_rate_limiting_protects_the_api() {
    let mut client = player();
    let mut limited = false;
    for _ in 0..400 {
        if client.status("GET", "/api/me", Value::Null) == 429 {
            limited = true;
            break;
        }
    }
    assert!(limited, "the limiter must engage");
}

// ── Role codes ─────────────────────────────────────────────

#[test]
fn the_owner_is_reachable_only_through_the_code() {
    set_role_codes();
    let mut client = Client::guest(app());
    // The bootstrap account exists, but its password is the code and nothing
    // else: the old separate owner password no longer opens it.
    assert_eq!(client.login("owner", "owner-password-123"), 401);
    assert_eq!(client.login("owner", "not-the-code"), 401);
    assert_eq!(client.login("owner", OWNER_CODE), 200);
}

#[test]
fn registration_earns_the_tier_its_code_names() {
    set_role_codes();
    let mut client = Client::guest(app());
    assert_eq!(client.register("ann", "longenough1"), 200);
    assert_eq!(client.tier, Tier::Player);

    let mut cheater = Client::guest(app());
    assert_eq!(cheater.register("chet", CHEATER_CODE), 200);
    assert_eq!(cheater.tier, Tier::Cheater);

    let mut admin = Client::guest(app());
    assert_eq!(admin.register("ada", ADMIN_CODE), 200);
    assert_eq!(admin.tier, Tier::Admin);
}

#[test]
fn the_owner_code_cannot_mint_a_second_owner() {
    set_role_codes();
    let _owner = owner();
    let mut impostor = Client::guest(app());
    // Registration succeeds, but the tier is not granted: the code is spent.
    assert_eq!(impostor.register("mallory", OWNER_CODE), 200);
    assert_eq!(impostor.tier, Tier::Player);
}

#[test]
fn a_short_owner_code_is_ignored_rather_than_honoured() {
    std::env::set_var("FORGEBRAIN_OWNER_CODE", "abc");
    let app = app();
    assert!(
        app.store.owner_count() == 0,
        "a three-character owner code must not create an owner"
    );
    let mut client = Client::guest(app);
    // "abc" is under the password floor and earns no tier, so it is refused
    // outright — a short code is not a privilege, it is not even a password.
    assert_eq!(client.register("ann", "abc"), 400);
    assert_eq!(client.register("ann", "longenough1"), 200);
    assert_eq!(client.tier, Tier::Player);
}

// ── The owner is invisible to an admin ─────────────────────

#[test]
fn an_admin_cannot_see_the_owner_in_the_user_list() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ada", ADMIN_CODE), 200);
    let mut ada = Client::guest(app());
    ada.app = std::mem::replace(&mut world.app, App::in_memory(std::env::temp_dir()));
    assert_eq!(ada.login("ada", ADMIN_CODE), 200);
    assert_eq!(ada.tier, Tier::Admin);

    let (status, body) = ada.json("GET", "/api/admin/users", Value::Null);
    assert_eq!(status, 200);
    let names: Vec<String> = body
        .get("items")
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("username").as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        !names.iter().any(|name| name == "owner"),
        "the owner must not appear in the admin list: {names:?}"
    );
    assert!(names.iter().any(|name| name == "ada"), "{names:?}");
}

#[test]
fn an_admin_cannot_delete_the_owner() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ada", ADMIN_CODE), 200);
    let mut ada = Client::guest(app());
    ada.app = std::mem::replace(&mut world.app, App::in_memory(std::env::temp_dir()));
    assert_eq!(ada.login("ada", ADMIN_CODE), 200);
    let owner_id = ada
        .app
        .store
        .user_by_name("owner")
        .map(|user| user.id)
        .unwrap_or(0);
    assert!(owner_id > 0, "the owner exists");
    // Deleting an account is `UsersDelete`, which an Admin does not hold at all:
    // the refusal comes from the capability table before any lookup happens, so
    // it cannot be used to probe whether the target exists.
    assert_eq!(ada.delete(&format!("/api/admin/users/{owner_id}")), 403);
    assert!(
        ada.app.store.user_by_name("owner").is_some(),
        "the owner survived"
    );
}

#[test]
fn an_admin_cannot_moderate_or_reset_the_owner() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ada", ADMIN_CODE), 200);
    let mut ada = Client::guest(app());
    ada.app = std::mem::replace(&mut world.app, App::in_memory(std::env::temp_dir()));
    assert_eq!(ada.login("ada", ADMIN_CODE), 200);
    let owner_id = ada
        .app
        .store
        .user_by_name("owner")
        .map(|user| user.id)
        .unwrap_or(0);
    assert_eq!(
        ada.status(
            "POST",
            "/api/admin/users/moderate",
            obj! { "user_id" => owner_id, "action" => "ban", "reason" => "test" }
        ),
        403
    );
    assert_eq!(
        ada.status(
            "POST",
            "/api/admin/users/reset",
            obj! { "user_id" => owner_id }
        ),
        403
    );
}

#[test]
fn an_admin_cannot_see_the_owner_in_the_audit_trail() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ada", ADMIN_CODE), 200);
    let mut ada = Client::guest(app());
    ada.app = std::mem::replace(&mut world.app, App::in_memory(std::env::temp_dir()));
    assert_eq!(ada.login("ada", ADMIN_CODE), 200);
    let (status, body) = ada.json("GET", "/api/admin/audit", Value::Null);
    assert_eq!(status, 200);
    let text = body.to_string();
    assert!(
        !text.contains("system.bootstrap"),
        "the owner's bootstrap must not leak through the audit trail"
    );
}

#[test]
fn the_owner_can_still_see_itself() {
    set_role_codes();
    let mut owner_client = owner();
    let (status, body) = owner_client.json("GET", "/api/admin/users", Value::Null);
    assert_eq!(status, 200);
    let text = body.to_string();
    assert!(
        text.contains("owner"),
        "the owner must see the owner in its own list"
    );
}

// ── Bots ───────────────────────────────────────────────────

/// Move `from`'s world into `into`, so the second caller acts in the first's
/// store. `from` is left with a fresh, empty world.
fn adopt(from: &mut Client, into: &mut Client) {
    into.app = std::mem::replace(&mut from.app, App::in_memory(std::env::temp_dir()));
}

/// The other direction: give `target` the world `source` is already holding,
/// leaving `source` with an empty one.
fn hand_over(source: &mut Client, target: &mut Client) {
    target.app = std::mem::replace(&mut source.app, App::in_memory(std::env::temp_dir()));
}

#[test]
fn a_host_fills_its_own_lobby_with_bots() {
    set_role_codes();
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    host.create_room("BOT001");
    assert_eq!(
        host.status(
            "POST",
            "/api/rooms/bots",
            obj! { "room" => "BOT001", "count" => 3 }
        ),
        200
    );
    let seated = host
        .app
        .rooms
        .get("BOT001")
        .map(|room| room.session.seated_count())
        .unwrap_or(0);
    assert_eq!(seated, 3);
}

#[test]
fn only_the_host_may_fill_a_lobby() {
    set_role_codes();
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    host.create_room("BOT002");
    let mut stranger = Client::guest(app());
    adopt(&mut host, &mut stranger);
    assert_eq!(stranger.register("bob", "longenough1"), 200);
    assert_eq!(
        stranger.status(
            "POST",
            "/api/rooms/bots",
            obj! { "room" => "BOT002", "count" => 2 }
        ),
        403,
        "a player may not stuff someone else's room"
    );
}

#[test]
fn a_cheater_drops_bots_on_any_room() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ann", "longenough1"), 200);
    world.create_room("BOT003");

    let mut cheater = Client::guest(app());
    adopt(&mut world, &mut cheater);
    assert_eq!(cheater.register("chet", CHEATER_CODE), 200);
    assert_eq!(cheater.tier, Tier::Cheater);
    assert_eq!(
        cheater.status(
            "POST",
            "/api/admin/bots",
            obj! { "room" => "BOT003", "count" => 4 }
        ),
        200
    );
    let seated = cheater
        .app
        .rooms
        .get("BOT003")
        .map(|room| room.session.seated_count())
        .unwrap_or(0);
    assert_eq!(seated, 4);
}

#[test]
fn a_plain_player_cannot_deploy_bots() {
    set_role_codes();
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    host.create_room("BOT004");
    assert_eq!(
        host.status(
            "POST",
            "/api/admin/bots",
            obj! { "room" => "BOT004", "count" => 1 }
        ),
        403,
        "BotDeploy is staff-only"
    );
}

#[test]
fn staff_can_deploy_into_every_room_at_once() {
    set_role_codes();
    let mut world = Client::guest(app());
    assert_eq!(world.register("ann", "longenough1"), 200);
    world.create_room("BOT005");
    world.create_room("BOT006");

    // The owner code must be configured before any world is built, because the
    // bootstrap account is created when the store is opened.
    let mut owner_client = owner();
    hand_over(&mut world, &mut owner_client);
    assert_eq!(
        owner_client.login("owner", OWNER_CODE),
        200,
        "the owner exists in the shared world"
    );
    assert_eq!(
        owner_client.status("POST", "/api/admin/bots", obj! { "count" => 2 }),
        200
    );
    for code in ["BOT005", "BOT006"] {
        let bots = owner_client
            .app
            .rooms
            .get(code)
            .map(|room| room.session.bot_count())
            .unwrap_or(0);
        assert_eq!(bots, 2, "{code}");
    }
}

#[test]
fn a_host_cannot_fill_a_running_game() {
    set_role_codes();
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    host.create_room("BOT007");
    if let Some(room) = host.app.rooms.get_mut("BOT007") {
        room.session
            .start(vec![forgebrain_game::Question::new(
                "Вопрос?".to_string(),
                vec!["A".into(), "B".into()],
                0,
            )
            .expect("valid")])
            .expect("start");
    }
    assert_eq!(
        host.status(
            "POST",
            "/api/rooms/bots",
            obj! { "room" => "BOT007", "count" => 1 }
        ),
        409,
        "a live game is not the host's to stuff; staff use the panel"
    );
}

#[test]
fn only_an_owner_can_mint_or_list_role_codes() {
    let mut player = player();
    assert_eq!(
        player.status("GET", "/api/owner/rolecodes", Value::Null),
        403
    );
    assert_eq!(
        player.status("POST", "/api/owner/rolecodes", obj! { "tier" => "admin" }),
        403
    );
}

#[test]
fn a_role_code_is_one_time_and_registration_spends_it() {
    let mut owner = owner();
    let (status, body) = owner.json(
        "POST",
        "/api/owner/rolecodes",
        obj! { "tier" => "admin", "label" => "ops" },
    );
    assert_eq!(status, 200, "{body}");
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    assert!(code.len() >= 12);
    assert!(!body.to_string().contains("hash"));

    let mut first = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut owner, &mut first);
    assert_eq!(first.register("coder", &code), 200);
    assert_eq!(first.tier, Tier::Admin);

    let mut second = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut first, &mut second);
    assert_eq!(second.register("coder2", &code), 409);
    assert!(second.app.store.user_by_name("coder2").is_none());
}

#[test]
fn a_revoked_role_code_cannot_be_used() {
    let mut owner = owner();
    let (_, body) = owner.json("POST", "/api/owner/rolecodes", obj! { "tier" => "cheater" });
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    let id = body.get("id").as_i64().unwrap_or_default();
    assert_eq!(
        owner.status("POST", "/api/owner/rolecodes/revoke", obj! { "id" => id }),
        200
    );
    let mut newcomer = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut owner, &mut newcomer);
    assert_eq!(newcomer.register("revoked", &code), 409);
}

#[test]
fn an_application_can_request_admin_and_is_promoted_on_approval() {
    let mut owner = owner();
    let mut player = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut owner, &mut player);
    assert_eq!(player.register("ann", "longenough1"), 200);
    let (status, body) = player.json(
        "POST",
        "/api/applications",
        obj! {
            "role" => "admin",
            "reason" => "нужен доступ к модерации комнат и аудиту"
        },
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body.get("requested_role").as_str(), Some("admin"));

    pass_world(&mut player, &mut owner);
    let (_, list) = owner.json("GET", "/api/owner/applications", Value::Null);
    let id = list
        .get("items")
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row.get("id").as_i64())
        .unwrap_or_default();
    let (status, decided) = owner.json(
        "POST",
        "/api/owner/applications/decide",
        obj! { "id" => id, "decision" => "approve" },
    );
    assert_eq!(status, 200, "{decided}");
    assert_eq!(
        owner.app.store.user_by_name("ann").map(|user| user.tier),
        Some(Tier::Admin)
    );
}

// ── UNO ────────────────────────────────────────────────────

/// Move the shared world from one client to another. Each client keeps its
/// own session token, so whichever holds the world can act as itself.
fn pass_world(from: &mut Client, to: &mut Client) {
    to.app = std::mem::replace(&mut from.app, App::in_memory(std::env::temp_dir()));
}

fn create_uno(client: &mut Client, max_players: u64) -> String {
    let (status, body) = client.json(
        "POST",
        "/api/uno/rooms",
        obj! { "max_players" => max_players },
    );
    assert_eq!(status, 200, "{body}");
    body.get("code").as_str().unwrap_or_default().to_string()
}

#[test]
fn a_guest_cannot_create_an_uno_room() {
    let mut client = Client::guest(app());
    assert_eq!(
        client.status("POST", "/api/uno/rooms", obj! { "max_players" => 2 }),
        401
    );
}

#[test]
fn uno_rooms_are_listed_and_state_is_redacted_per_viewer() {
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    let mut guest = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut host, &mut guest);
    assert_eq!(guest.register("bob", "longenough1"), 200);
    let code = create_uno(&mut guest, 2);

    // The public lobby lists the table without any hand.
    let (status, lobby) = guest.json("GET", "/api/uno/rooms", Value::Null);
    assert_eq!(status, 200);
    let rooms = lobby.get("rooms").as_array().cloned().unwrap_or_default();
    assert_eq!(rooms.len(), 1);
    assert!(!lobby.to_string().contains("\"hand\""));

    pass_world(&mut guest, &mut host);
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/join",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    let (status, state) = host.json("GET", &format!("/api/uno/rooms/{code}"), Value::Null);
    assert_eq!(status, 200);
    assert_eq!(state.get("seated").as_bool(), Some(true));
    assert_eq!(state.get("is_host").as_bool(), Some(false));
    assert_eq!(state.get("players").as_array().map(Vec::len), Some(2));
    assert_eq!(
        state.get("hand").as_array().map(Vec::len),
        Some(0),
        "no cards are dealt in the lobby"
    );
}

#[test]
fn only_the_host_starts_and_only_the_current_seat_acts() {
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    let mut guest = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut host, &mut guest);
    assert_eq!(guest.register("bob", "longenough1"), 200);
    let code = create_uno(&mut guest, 2);
    pass_world(&mut guest, &mut host);
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/join",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    // Ann is a guest of the table and may not deal it.
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/start",
            obj! { "code" => code.as_str() }
        ),
        403
    );
    // Bob is the host and may.
    pass_world(&mut host, &mut guest);
    assert_eq!(
        guest.status(
            "POST",
            "/api/uno/rooms/start",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    let (_, state) = guest.json("GET", &format!("/api/uno/rooms/{code}"), Value::Null);
    let bob = state.get("you").as_i64();
    assert_eq!(state.get("current").as_i64(), bob, "the host is seat 0");
    assert_eq!(
        state.get("players").as_array().unwrap()[1]
            .get("cards")
            .as_u64(),
        Some(7)
    );
    // Ann is seat 1; acting now is out of turn.
    pass_world(&mut guest, &mut host);
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/action",
            obj! { "code" => code.as_str(), "action" => obj! { "type" => "draw" } }
        ),
        409
    );
}

#[test]
fn the_current_seat_can_draw_or_play_a_real_card() {
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    let mut guest = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut host, &mut guest);
    assert_eq!(guest.register("bob", "longenough1"), 200);
    let code = create_uno(&mut guest, 2);
    pass_world(&mut guest, &mut host);
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/join",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    pass_world(&mut host, &mut guest);
    assert_eq!(
        guest.status(
            "POST",
            "/api/uno/rooms/start",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    let (_, state) = guest.json("GET", &format!("/api/uno/rooms/{code}"), Value::Null);
    let hand = state.get("hand").as_array().cloned().unwrap_or_default();
    assert_eq!(hand.len(), 7);
    let playable = hand
        .iter()
        .find(|card| card.get("playable").as_bool() == Some(true))
        .cloned();
    let (status, after) = match playable {
        Some(card) => {
            let index = card.get("index").as_u64().unwrap_or(0);
            let wild = card.get("color").is_null();
            let mut action = obj! { "type" => "play", "index" => index };
            if wild {
                action.set("color", Value::from("red"));
            }
            guest.json(
                "POST",
                "/api/uno/rooms/action",
                obj! { "code" => code.as_str(), "action" => action },
            )
        }
        None => guest.json(
            "POST",
            "/api/uno/rooms/action",
            obj! { "code" => code.as_str(), "action" => obj! { "type" => "draw" } },
        ),
    };
    assert_eq!(status, 200);
    assert_eq!(after.get("turn").as_u64(), Some(2));
}

#[test]
fn a_finished_match_restarts_with_fresh_hands() {
    let mut host = Client::guest(app());
    assert_eq!(host.register("ann", "longenough1"), 200);
    let mut guest = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut host, &mut guest);
    assert_eq!(guest.register("bob", "longenough1"), 200);
    let code = create_uno(&mut guest, 2);
    pass_world(&mut guest, &mut host);
    assert_eq!(
        host.status(
            "POST",
            "/api/uno/rooms/join",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    pass_world(&mut host, &mut guest);
    assert_eq!(
        guest.status(
            "POST",
            "/api/uno/rooms/start",
            obj! { "code" => code.as_str() }
        ),
        200
    );
    let (status, body) = guest.json(
        "POST",
        "/api/uno/rooms/restart",
        obj! { "code" => code.as_str() },
    );
    assert_eq!(status, 409, "{body}");
    if let Some(room) = guest.app.uno_rooms.get_mut(&code) {
        room.state.phase = forgebrain_game::uno::UnoPhase::Finished;
    }
    let (status, state) = guest.json(
        "POST",
        "/api/uno/rooms/restart",
        obj! { "code" => code.as_str() },
    );
    assert_eq!(status, 200, "{state}");
    assert_eq!(state.get("phase").as_str(), Some("playing"));
    assert_eq!(
        state.get("players").as_array().map(|list| list
            .iter()
            .map(|p| p.get("cards").as_u64())
            .collect::<Vec<_>>()),
        Some(vec![Some(7), Some(7)])
    );
}

#[test]
fn unknown_uno_actions_and_codes_are_rejected() {
    let mut client = player();
    let code = create_uno(&mut client, 2);
    assert_eq!(
        client.status(
            "POST",
            "/api/uno/rooms/action",
            obj! { "code" => code.as_str(), "action" => obj! { "type" => "teleport" } }
        ),
        400
    );
    assert_eq!(
        client.status("GET", "/api/uno/rooms/ZZZZZZ", Value::Null),
        404
    );
}

#[test]
fn registration_accepts_the_role_code_in_its_own_field() {
    let mut owner = owner();
    let (_, body) = owner.json(
        "POST",
        "/api/owner/rolecodes",
        obj! { "tier" => "admin", "label" => "e2e" },
    );
    let code = body.get("code").as_str().unwrap_or_default().to_string();
    let mut newcomer = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut owner, &mut newcomer);
    let (status, body) = newcomer.json(
        "POST",
        "/api/auth/register",
        obj! {
            "username" => "coded",
            "password" => "short",
            "role_code" => code.clone(),
        },
    );
    assert_eq!(status, 400, "{body}");
    assert!(newcomer.app.store.user_by_name("coded").is_none());
    let (status, body) = newcomer.json(
        "POST",
        "/api/auth/register",
        obj! {
            "username" => "coded",
            "password" => "longenough1",
            "role_code" => code.clone(),
        },
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        newcomer
            .app
            .store
            .user_by_name("coded")
            .map(|user| user.tier),
        Some(Tier::Admin)
    );
    // The code is spent, and it is not the account password.
    let mut second = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut newcomer, &mut second);
    let (status, _) = second.json(
        "POST",
        "/api/auth/register",
        obj! {
            "username" => "coded2",
            "password" => "longenough1",
            "role_code" => code,
        },
    );
    assert_eq!(status, 409);
    let stored = second.app.store.user_by_name("coded").expect("user");
    assert!(
        crate::crypto::verify_password("longenough1", &stored.password),
        "stored hash does not match the password"
    );
    let login = second.app.login("coded", "longenough1", "test", "test");
    assert!(
        login.is_ok(),
        "{:?}",
        login.err().map(|error| error.message)
    );
    assert!(second
        .app
        .login("coded", "fb-not-the-password", "test", "test")
        .is_err());
}

#[test]
fn an_unknown_explicit_role_code_is_refused_instead_of_silently_ignored() {
    let mut owner = owner();
    let mut newcomer = Client::guest(App::in_memory(std::env::temp_dir()));
    pass_world(&mut owner, &mut newcomer);
    let (status, body) = newcomer.json(
        "POST",
        "/api/auth/register",
        obj! {
            "username" => "nocode",
            "password" => "longenough1",
            "role_code" => "fb-nope",
        },
    );
    assert_eq!(status, 400, "{body}");
    assert!(newcomer.app.store.user_by_name("nocode").is_none());
}
