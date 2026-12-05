//! Client-side tests.
//!
//! These run on the host (`cargo test`) with no browser and no wasm: the update
//! function is pure, so every interaction — opening the palette, filtering it,
//! picking a target, rendering a frame the server sent — is asserted directly.
//! They also cover the rules that must hold in the DOM: hidden roles produce no
//! navigation, hostile text is escaped, and every interactive control is
//! reachable by `data-action`.

use forgebrain_json::{arr, obj, Value};
use forgebrain_permissions::Tier;
use forgebrain_powers::{Category, Power};
use forgebrain_proto::ClientMessage;

use crate::{filter_palette, quick_slots, Effect, Msg, Node, Route, Sound, Ui};

fn owner() -> Ui {
    let mut ui = Ui::new();
    ui.user_id = Some(1);
    ui.username = "root".into();
    ui.tier = Tier::Owner;
    ui.route = Route::Lobby;
    ui
}

fn player_in_room() -> Ui {
    let mut ui = Ui::new();
    ui.user_id = Some(7);
    ui.username = "ann".into();
    ui.tier = Tier::Player;
    ui.route = Route::Room("ABC123".into());
    ui.room = Some("ABC123".into());
    ui.sid = "s-ann".into();
    ui.phase = "playing".into();
    ui.is_host = true;
    ui.players = vec![crate::PlayerRow {
        id: "s-bob".into(),
        name: "bob".into(),
        score: 120,
        streak: 1,
        lives: 3,
        answered: false,
        eliminated: false,
        host: false,
        disconnected: false,
        shielded: false,
        bot: false,
        avatar: None,
        difficulty: None,
    }];
    ui.question = Some(crate::LiveQuestion {
        text: "Столица Франции?".into(),
        options: vec![
            "Париж".into(),
            "Лион".into(),
            "Ницца".into(),
            "Марсель".into(),
        ],
        index: 0,
        total: 10,
        limit: 20,
        remaining: 12,
        hidden: Vec::new(),
        answered: false,
        revealed: None,
    });
    ui
}

fn cheater_in_room() -> Ui {
    let mut ui = player_in_room();
    ui.tier = Tier::Cheater;
    ui.meter = Some(obj! {
        "budget" => 20,
        "budget_max" => 20,
        "powers" => Value::Array(vec![obj! {
            "id" => "peek",
            "uses_left" => 3,
            "cooldown" => 0,
            "cost" => 1,
            "available" => true,
        }]),
    });
    ui
}

// ── Routing ────────────────────────────────────────────────

#[test]
fn routes_parse_and_round_trip() {
    for (path, route) in [
        ("/", Route::Landing),
        ("/lobby", Route::Lobby),
        ("/room/abc123", Route::Room("ABC123".into())),
        ("/leaderboard", Route::Leaderboard),
        ("/profile", Route::Profile),
        ("/settings", Route::Settings),
        ("/admin", Route::Admin("overview".into())),
        ("/admin/users", Route::Admin("users".into())),
        ("/owner", Route::Owner("overview".into())),
        ("/owner/code", Route::Owner("code".into())),
        ("/nope", Route::NotFound),
    ] {
        assert_eq!(Route::parse(path), route, "{path}");
    }
    assert_eq!(Route::Room("ABC123".into()).path(), "/room/ABC123");
    assert_eq!(Route::Owner("ai".into()).path(), "/owner/ai");
}

// ── Navigation and hidden roles ────────────────────────────

#[test]
fn a_player_navigation_has_no_hidden_entries() {
    let ui = player_in_room();
    let html = ui.render_sidebar().to_html();
    for forbidden in ["Управление", "Owner", "/admin", "/owner"] {
        assert!(
            !html.contains(forbidden),
            "player navigation leaked {forbidden}"
        );
    }
    ui.view();
}

#[test]
fn an_admin_sees_admin_but_not_the_owner_console() {
    let mut ui = Ui::new();
    ui.user_id = Some(2);
    ui.tier = Tier::Admin;
    let html = ui.render_sidebar().to_html();
    assert!(html.contains("Управление"));
    assert!(
        !html.contains("/owner/overview"),
        "admin must not see Owner"
    );
}

#[test]
fn the_owner_sees_both_panels() {
    let html = owner().render_sidebar().to_html();
    assert!(html.contains("Управление"));
    assert!(html.contains("/owner/overview"));
}

#[test]
fn a_guest_never_holds_a_hidden_capability() {
    let ui = Ui::new();
    for capability in forgebrain_permissions::Capability::ALL {
        if capability.is_hidden() {
            assert!(!ui.can(capability), "{capability:?}");
        }
    }
    assert!(!ui.can(forgebrain_permissions::Capability::GamePlay));
}

#[test]
fn a_non_admin_cannot_render_the_admin_panel_even_by_typing_the_url() {
    let mut ui = player_in_room();
    ui.route = Route::Admin("users".into());
    let html = ui.render_main().to_html();
    assert!(html.contains("Раздел недоступен"));
    assert!(!html.contains("Пользователи"));
}

#[test]
fn a_non_owner_cannot_render_the_owner_console() {
    let mut ui = Ui::new();
    ui.user_id = Some(2);
    ui.tier = Tier::Admin;
    ui.route = Route::Owner("ai".into());
    let html = ui.render_main().to_html();
    assert!(html.contains("Раздел недоступен"));
    assert!(!html.contains("AI-оператор"));
}

#[test]
fn privileged_server_frames_are_ignored_by_a_player() {
    let mut ui = player_in_room();
    let toasts_before = ui.toasts.len();
    let effects = ui.update(Msg::Server(obj! {
        "type" => "staff_notice",
        "data" => obj! { "message" => "owner entered" }
    }));
    assert!(effects.is_empty());
    assert_eq!(ui.toasts.len(), toasts_before, "no leak through a toast");

    // An owner does see it.
    let mut owner = owner();
    owner.update(Msg::Server(obj! {
        "type" => "staff_notice",
        "data" => obj! { "message" => "owner entered" }
    }));
    assert_eq!(owner.toasts.len(), 1);
}

// ── Landing / auth ─────────────────────────────────────────

#[test]
fn the_landing_page_has_a_working_login_form() {
    let ui = Ui::new();
    let html = ui.view().to_html();
    assert!(html.contains("data-field=\"login.username\""));
    assert!(html.contains("data-field=\"login.password\""));
    assert!(html.contains("submit:login"));
    // No privileged navigation on the landing page.
    assert!(!html.contains("/owner"));
}

#[test]
fn submitting_the_login_form_issues_exactly_one_request() {
    let mut ui = Ui::new();
    ui.update(Msg::Input {
        field: "login.username".into(),
        value: "ann".into(),
    });
    ui.update(Msg::Input {
        field: "login.password".into(),
        value: "secret".into(),
    });
    let effects = ui.update(Msg::Submit("login".into()));
    assert_eq!(effects.len(), 2, "request + click");
    match &effects[0] {
        Effect::Http {
            method,
            path,
            body,
            tag,
        } => {
            assert_eq!(*method, "POST");
            assert_eq!(*path, "/api/auth/login");
            assert_eq!(*tag, "auth");
            assert_eq!(
                body.as_ref().map(|body| body.get("username").as_str()),
                Some(Some("ann"))
            );
        }
        other => panic!("expected an HTTP effect, got {other:?}"),
    }
    assert_eq!(effects[1], Effect::Sound(Sound::Click));
}

#[test]
fn a_successful_login_navigates_and_a_failed_one_reports() {
    let mut ui = Ui::new();
    let effects = ui.update(Msg::HttpResult {
        tag: "auth".into(),
        status: 200,
        body: obj! { "username" => "ann", "user_id" => 7i64, "tier" => "player" },
    });
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Navigate(path) if path == "/lobby")));
    assert_eq!(ui.username, "ann");
    assert_eq!(ui.user_id, Some(7));

    let effects = ui.update(Msg::HttpResult {
        tag: "auth".into(),
        status: 401,
        body: obj! { "error" => obj! { "message" => "Неверный пароль" } },
    });
    assert!(effects.contains(&Effect::Sound(Sound::Error)));
    assert_eq!(ui.last_error.as_deref(), Some("Неверный пароль"));
}

#[test]
fn a_boot_payload_restores_tier_route_and_preferences() {
    let mut ui = Ui::new();
    ui.update(Msg::Boot(obj! {
        "user" => obj! { "id" => 1i64, "username" => "root", "tier" => "owner" },
        "path" => "/owner/ai",
        "settings" => obj! { "sound" => false, "volume" => 30, "reduced_motion" => true },
        "favourites" => Value::Array(vec![Value::from("peek"), Value::from("nova")]),
    }));
    assert_eq!(ui.tier, Tier::Owner);
    assert_eq!(ui.route, Route::Owner("ai".into()));
    assert!(!ui.sound);
    assert_eq!(ui.volume, 30);
    assert!(ui.reduced_motion);
    assert_eq!(ui.favourites, vec![Power::Peek, Power::Nova]);
}

// ── Game view ──────────────────────────────────────────────

#[test]
fn the_game_screen_renders_the_question_and_reachable_answers() {
    let ui = player_in_room();
    let html = ui.view().to_html();
    assert!(html.contains("Столица Франции?"));
    for slot in 0..4 {
        assert!(html.contains(&format!("answer:{slot}")), "answer {slot}");
    }
    assert!(html.contains("Вопрос 1 из 10"));
    assert!(html.contains("player-row"));
}

#[test]
fn answering_sends_one_frame_and_locks_the_board_after_confirmation() {
    let mut ui = player_in_room();
    let effects = ui.update(Msg::Action("answer:2".into()));
    assert_eq!(
        effects[0],
        Effect::Ws(ClientMessage::SubmitAnswer { slot: 2 })
    );

    ui.update(Msg::Server(obj! {
        "type" => "player_answered",
        "data" => obj! { "player" => "s-ann", "correct" => true, "points" => 120i64 }
    }));
    let html = ui.view().to_html();
    assert!(html.contains("option--locked"));
    assert!(html.contains("disabled"));
}

#[test]
fn a_hint_hides_options_in_the_view() {
    let mut ui = player_in_room();
    ui.update(Msg::Server(obj! {
        "type" => "options_changed",
        "data" => obj! { "order" => Value::Array(Vec::new()), "hidden" => Value::Array(vec![Value::from(1), Value::from(3)]) }
    }));
    let html = ui.view().to_html();
    assert_eq!(html.matches("option--hidden").count(), 2);
}

#[test]
fn a_revealed_answer_is_marked_for_the_caster() {
    let mut ui = player_in_room();
    ui.update(Msg::Server(obj! {
        "type" => "power_reveal",
        "data" => obj! { "correct_index" => 2 }
    }));
    let html = ui.view().to_html();
    assert!(html.contains("option--correct"));
}

#[test]
fn the_round_and_game_end_update_the_phase() {
    let mut ui = player_in_room();
    ui.update(Msg::Server(
        obj! { "type" => "round_reveal", "data" => obj! { "correct_index" => 1 } },
    ));
    assert_eq!(ui.phase, "reveal");
    let effects = ui.update(Msg::Server(
        obj! { "type" => "game_over", "data" => obj! { "standings" => Value::Array(Vec::new()) } },
    ));
    assert_eq!(ui.phase, "finished");
    assert!(effects.contains(&Effect::Sound(Sound::Win)));
}

#[test]
fn a_paused_room_shows_the_paused_phase() {
    let mut ui = player_in_room();
    ui.update(Msg::Server(obj! {
        "type" => "clock",
        "data" => obj! { "remaining" => 7, "paused" => true }
    }));
    assert_eq!(ui.phase, "paused");
    assert_eq!(ui.question.as_ref().map(|q| q.remaining), Some(7));
    ui.update(Msg::Server(obj! {
        "type" => "clock",
        "data" => obj! { "remaining" => 7, "paused" => false }
    }));
    assert_eq!(ui.phase, "playing");
}

#[test]
fn joining_a_room_navigates_and_stores_the_socket_id() {
    let mut ui = Ui::new();
    ui.user_id = Some(7);
    let effects = ui.update(Msg::Server(obj! {
        "type" => "room_joined",
        "data" => obj! {
            "code" => "ABC123",
            "sid" => "s-1",
            "is_host" => true,
            "is_spectator" => false,
            "topic" => "Космос",
            "mode" => "classic"
        }
    }));
    assert_eq!(ui.room.as_deref(), Some("ABC123"));
    assert_eq!(ui.sid, "s-1");
    assert!(ui.is_host);
    assert_eq!(ui.topic, "Космос");
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Navigate(path) if path == "/room/ABC123")));
}

// ── The power palette ──────────────────────────────────────

#[test]
fn a_player_without_the_capability_has_no_powers_affordance() {
    let mut ui = player_in_room();
    ui.meter = Some(Value::Null);
    let html = ui.view().to_html();
    assert!(!html.contains("powers.open"));
    assert!(!html.contains("power-card"));
    // And the overlay renders nothing useful even if forced open.
    ui.powers_open = true;
    let html = ui.view().to_html();
    assert!(!html.contains("power-card"));
}

#[test]
fn the_cheater_sees_one_compact_strip_not_twenty_four_cards() {
    let ui = cheater_in_room();
    let html = ui.view().to_html();
    assert!(html.contains("meter-strip"));
    assert!(html.contains("powers.open"));
    // Collapsed: no cards in the page.
    assert!(!html.contains("power-card"));
    // The strip shows at most four quick slots.
    assert!(html.matches("data-action=\"power:").count() <= 4);
}

#[test]
fn opening_the_palette_renders_all_twenty_four_powers_with_icons() {
    let mut ui = cheater_in_room();
    ui.update(Msg::OpenPowers);
    let html = ui.view().to_html();
    assert_eq!(html.matches("data-power=\"").count(), 24);
    for power in Power::ALL {
        assert!(
            html.contains(&format!("data-power=\"{}\"", power.as_str())),
            "{power:?}"
        );
    }
    // Every card has an inline icon and the palette is a dialog.
    assert!(html.contains("role=\"dialog\""));
    assert!(html.contains("viewBox=\"0 0 24 24\""));
}

#[test]
fn the_palette_filters_by_category_and_search() {
    let by_attack = filter_palette("", Some(Category::Attack), &[]);
    assert!(by_attack
        .iter()
        .all(|entry| entry.category == Category::Attack));
    assert!(!by_attack.is_empty());

    let by_search = filter_palette("корон", None, &[]);
    assert_eq!(by_search.len(), 1);
    assert_eq!(by_search[0].id, "crown");

    let by_id = filter_palette("nova", None, &[]);
    assert_eq!(by_id[0].id, "nova");

    assert!(filter_palette("definitely-not-a-power", None, &[]).is_empty());
}

#[test]
fn favourites_sort_first_in_the_palette() {
    let list = filter_palette("", None, &[Power::Nova]);
    assert_eq!(list[0].id, "nova");
}

#[test]
fn the_quick_bar_always_has_four_slots() {
    assert_eq!(quick_slots(&[]).len(), 4);
    let full = quick_slots(&[Power::Nova, Power::Curse, Power::Chaos, Power::Magnet]);
    assert_eq!(full[0], Power::Nova);
    assert_eq!(full.len(), 4);
}

#[test]
fn a_targeted_power_opens_a_picker_and_sends_nothing_yet() {
    let mut ui = cheater_in_room();
    ui.update(Msg::OpenPowers);
    let effects = ui.update(Msg::UsePower(Power::Blind));
    assert!(effects.is_empty(), "no frame before a target is picked");
    assert_eq!(ui.pending_power, Some(Power::Blind));

    let html = ui.view().to_html();
    assert!(html.contains("target-picker"));
    assert!(html.contains("target:s-bob"));
    assert!(!html.contains("target:s-ann"), "cannot target yourself");

    let effects = ui.update(Msg::PickTarget("s-bob".into()));
    assert_eq!(
        effects[0],
        Effect::Ws(ClientMessage::UsePower {
            power: Power::Blind,
            target: Some("s-bob".into()),
            question: None,
        })
    );
    assert_eq!(ui.pending_power, None);
}

#[test]
fn a_self_power_fires_immediately_and_closes_the_palette() {
    let mut ui = cheater_in_room();
    ui.update(Msg::OpenPowers);
    let effects = ui.update(Msg::UsePower(Power::Peek));
    assert!(matches!(effects[0], Effect::Ws(_)));
    assert!(!ui.powers_open);
    assert!(ui.effects.is_empty(), "Peek grants no timed effect chip");
}

#[test]
fn the_meter_strip_reflects_cooldowns_and_exhaustion() {
    let mut ui = cheater_in_room();
    ui.update(Msg::Server(obj! {
        "type" => "power_state",
        "data" => obj! {
            "budget" => 5,
            "budget_max" => 20,
            "powers" => Value::Array(vec![obj! {
                "id" => "peek",
                "uses_left" => 0,
                "cooldown" => 12,
                "cost" => 1,
                "available" => false,
            }])
        }
    }));
    let html = ui.view().to_html();
    assert!(html.contains("Способности · 25%"), "budget indicator");
    assert!(html.contains("quick-slot--off"));
    assert!(html.contains("закончилась") || html.contains("12 с"));
}

#[test]
fn a_power_frame_is_announced_and_played() {
    let mut ui = player_in_room();
    let effects = ui.update(Msg::Server(obj! {
        "type" => "power_used",
        "data" => obj! { "player" => "bob", "power" => "steal", "detail" => "50 очков" }
    }));
    assert!(effects.contains(&Effect::Sound(Sound::Power)));
    assert_eq!(ui.toasts.len(), 1);
    assert!(ui.toasts[0].text.contains("bob"));
}

#[test]
fn phantom_events_do_not_leak_a_notice_to_players() {
    let mut ui = player_in_room();
    let effects = ui.update(Msg::Server(obj! {
        "type" => "power_hidden",
        "data" => obj! {}
    }));
    assert!(effects.is_empty());
    assert!(ui.toasts.is_empty());
}

// ── Settings ───────────────────────────────────────────────

#[test]
fn sound_can_be_turned_off_and_the_preference_is_persisted() {
    let mut ui = cheater_in_room();
    let effects = ui.update(Msg::ToggleSound);
    assert!(!ui.sound);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Store { key, value } if key == "fb.sound" && value == "false"
    )));
    // With sound off no click effect is produced.
    let effects = ui.update(Msg::Navigate("/settings".into()));
    assert!(!effects.contains(&Effect::Sound(Sound::Click)));
}

#[test]
fn reduced_motion_is_persisted_and_reflected_in_the_dom() {
    let mut ui = player_in_room();
    ui.update(Msg::ToggleReducedMotion);
    assert!(ui.reduced_motion);
    let html = ui.view().to_html();
    assert!(html.contains("data-motion=\"reduced\""));
    assert!(html.contains("data-reduced-motion=\"true\""));
}

#[test]
fn volume_is_clamped_and_persisted() {
    let mut ui = Ui::new();
    let effects = ui.update(Msg::SetVolume(120));
    assert_eq!(ui.volume, 100);
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Store { key, .. } if key == "fb.volume")));
}

#[test]
fn the_settings_screen_exposes_every_sound_and_switch() {
    let mut ui = Ui::new();
    ui.route = Route::Settings;
    let html = ui.view().to_html();
    assert!(html.contains("sound.toggle"));
    assert!(html.contains("motion.toggle"));
    assert_eq!(crate::sound_manifest().len(), Sound::ALL.len());
}

// ── Admin / owner ──────────────────────────────────────────

#[test]
fn the_admin_panel_renders_only_sections_the_tier_holds() {
    let mut ui = Ui::new();
    ui.user_id = Some(2);
    ui.tier = Tier::Admin;
    ui.route = Route::Admin("overview".into());
    let html = ui.view().to_html();
    for section in ["admin:users", "admin:rooms", "admin:audit"] {
        assert!(html.contains(section), "{section}");
    }
    // Deleting accounts is Owner-only, so the admin settings view has no such control.
    assert!(!html.contains("users.delete"));
}

#[test]
fn the_admin_users_table_is_horizontally_scrollable_and_labelled() {
    let mut ui = Ui::new();
    ui.user_id = Some(2);
    ui.tier = Tier::Admin;
    ui.route = Route::Admin("users".into());
    ui.players = player_in_room().players;
    let html = ui.view().to_html();
    assert!(html.contains("table-wrap"), "wrapped for small screens");
    assert!(
        html.contains("data-label=\"Аккаунт\""),
        "stacked cells are labelled"
    );
}

#[test]
fn the_owner_console_has_ai_code_and_ghost_controls() {
    let mut ui = owner();
    ui.route = Route::Owner("ai".into());
    let html = ui.view().to_html();
    assert!(html.contains("AI-оператор"));
    assert!(html.contains("ghost.toggle"));
    assert!(html.contains("data-field=\"operator.draft\""));

    ui.route = Route::Owner("code".into());
    let html = ui.view().to_html();
    assert!(html.contains("Live Code Editor"));
    assert!(html.contains("code.patch"));
}

#[test]
fn the_owner_can_mint_and_revoke_role_codes_from_the_panel() {
    let mut ui = owner();
    ui.route = Route::Owner("rolecodes".into());
    ui.role_code_label = "ops".into();
    let html = ui.view().to_html();
    assert!(html.contains("Одноразовые коды ролей"));
    assert!(html.contains("rolecode:create:admin"));
    assert!(html.contains("data-field=\"rolecode.label\""));

    let effects = ui.update(Msg::Action("rolecode:create:admin".into()));
    match &effects[0] {
        Effect::Http {
            path, body, tag, ..
        } => {
            assert_eq!(*path, "/api/owner/rolecodes");
            assert_eq!(*tag, "rolecode.create");
            let body = body.as_ref().expect("body");
            assert_eq!(body.get("tier").as_str(), Some("admin"));
            assert_eq!(body.get("label").as_str(), Some("ops"));
        }
        other => panic!("expected HTTP, got {other:?}"),
    }

    let effects = ui.update(Msg::Action("rolecode:revoke:3".into()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { path, body, .. }
            if path == "/api/owner/rolecodes/revoke"
                && body.as_ref().and_then(|body| body.get("id").as_i64()) == Some(3)
    )));
}

#[test]
fn logging_out_drops_account_state_but_keeps_device_settings() {
    let mut ui = owner();
    ui.room = Some("ABC123".into());
    ui.sound = false;
    ui.volume = 30;
    ui.reset_after_logout();
    assert_eq!(ui.user_id, None);
    assert!(ui.username.is_empty());
    assert_eq!(ui.tier, Tier::Player);
    assert_eq!(ui.route, Route::Landing);
    assert_eq!(ui.room, None);
    assert!(!ui.sound);
    assert_eq!(ui.volume, 30);
}

#[test]
fn the_settings_page_offers_logout() {
    let mut ui = owner();
    ui.route = Route::Settings;
    let html = ui.view().to_html();
    assert!(html.contains("auth.logout"));
    assert!(html.contains("Выйти из аккаунта"));
}

#[test]
fn a_decision_reloads_the_application_queue() {
    let mut ui = owner();
    let effects = ui.apply_http("application.decide", 200, &obj! { "ok" => true });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { method, path, tag, .. }
            if *method == "GET" && path == "/api/owner/applications" && *tag == "applications"
    )));
}

#[test]
fn an_owner_tab_loads_its_data_after_a_direct_navigation() {
    let mut ui = owner();
    ui.route = Route::Owner("applications".into());
    let effects = ui.initial_effects();
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { method, path, tag, .. }
            if *method == "GET" && path == "/api/owner/applications" && *tag == "applications"
    )));
}

#[test]
fn the_owner_can_approve_or_reject_an_application() {
    let mut ui = owner();
    let effects = ui.update(Msg::Action("application:approve:7".into()));
    match &effects[0] {
        Effect::Http {
            path, body, tag, ..
        } => {
            assert_eq!(*path, "/api/owner/applications/decide");
            assert_eq!(*tag, "application.decide");
            let body = body.as_ref().expect("body");
            assert_eq!(body.get("id").as_i64(), Some(7));
            assert_eq!(body.get("decision").as_str(), Some("approve"));
        }
        other => panic!("expected HTTP, got {other:?}"),
    }
    let effects = ui.update(Msg::Action("application:reject:7".into()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { body, .. }
            if body.as_ref().and_then(|body| body.get("decision").as_str()) == Some("reject")
    )));
}

#[test]
fn a_player_can_submit_a_role_application_from_the_profile() {
    let mut ui = Ui::new();
    ui.tier = Tier::Player;
    ui.route = Route::Profile;
    ui.application_reason = "нужен доступ к модерации комнат и аудиту".into();
    let html = ui.view().to_html();
    assert!(html.contains("application:submit:cheater"));
    assert!(html.contains("data-field=\"application.reason\""));

    let effects = ui.update(Msg::Action("application:submit:admin".into()));
    match &effects[0] {
        Effect::Http {
            path, body, tag, ..
        } => {
            assert_eq!(*path, "/api/applications");
            assert_eq!(*tag, "application.submit");
            let body = body.as_ref().expect("body");
            assert_eq!(body.get("role").as_str(), Some("admin"));
            assert!(body
                .get("reason")
                .as_str()
                .unwrap_or_default()
                .contains("модерации"));
        }
        other => panic!("expected HTTP, got {other:?}"),
    }
}

#[test]
fn an_approval_card_binds_the_exact_arguments() {
    let mut ui = owner();
    ui.update(Msg::HttpResult {
        tag: "plan".into(),
        status: 200,
        body: obj! {
            "steps" => Value::Array(vec![obj! { "description" => "Создать файл" }]),
            "message" => "Готов план",
            "approval" => obj! {
                "id" => "apr_1",
                "tool" => "create_file",
                "summary" => "create_file → docs/x.md",
                "arguments" => obj! { "path" => "docs/x.md", "content" => "hi" }
            }
        },
    });
    assert_eq!(ui.approvals.len(), 1);
    assert_eq!(ui.operator_plan.len(), 1);
    let html = ui.render_owner("ai").to_html();
    assert!(html.contains("approve:apr_1"));
    assert!(html.contains("reject:apr_1"));
    assert!(html.contains("docs/x.md"));

    let effects = ui.update(Msg::Approve("apr_1".into()));
    match &effects[0] {
        Effect::Http { path, body, .. } => {
            assert_eq!(*path, "/api/owner/ai/approve");
            assert_eq!(
                body.as_ref().map(|body| body.get("approve").as_bool()),
                Some(Some(true))
            );
            assert_eq!(
                body.as_ref().map(|body| body.get("approval_id").as_str()),
                Some(Some("apr_1"))
            );
        }
        other => panic!("expected HTTP, got {other:?}"),
    }
}

#[test]
fn operator_submission_requests_a_plan() {
    let mut ui = owner();
    ui.update(Msg::OperatorInput("покажи комнаты".into()));
    let effects = ui.update(Msg::OperatorSubmit);
    assert_eq!(ui.operator_log.len(), 1);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { path, tag: "plan", .. } if path == "/api/owner/ai/plan"
    )));
    assert!(ui.operator_draft.is_empty());
}

#[test]
fn ghost_toggle_calls_the_server_and_reflects_the_answer() {
    let mut ui = owner();
    ui.room = Some("ABC123".into());
    let effects = ui.update(Msg::ToggleGhost);
    assert!(ui.ghost);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { path, tag: "ghost", .. } if path == "/api/owner/ghost/enter"
    )));
    let effects = ui.update(Msg::ToggleGhost);
    assert!(!ui.ghost);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Http { path, .. } if path == "/api/owner/ghost/leave"
    )));
}

#[test]
fn a_rejected_approval_is_sent_as_a_rejection() {
    let mut ui = owner();
    ui.approvals.push(crate::ApprovalCard {
        id: "apr_9".into(),
        tool: "delete_file".into(),
        summary: "delete_file → a.txt".into(),
        arguments: "{}".into(),
        status: "pending".into(),
    });
    let effects = ui.update(Msg::Reject("apr_9".into()));
    match &effects[0] {
        Effect::Http { body, .. } => {
            assert_eq!(
                body.as_ref().map(|body| body.get("approve").as_bool()),
                Some(Some(false))
            );
        }
        other => panic!("expected HTTP, got {other:?}"),
    }
}

#[test]
fn the_code_editor_loads_a_file_and_prepares_a_patch() {
    let mut ui = owner();
    ui.update(Msg::OpenFile("crates/powers/src/lib.rs".into()));
    ui.update(Msg::HttpResult {
        tag: "file".into(),
        status: 200,
        body: obj! { "path" => "crates/powers/src/lib.rs", "content" => "fn main() {}" },
    });
    assert_eq!(ui.code_buffer, "fn main() {}");

    let effects = ui.update(Msg::PreparePatch);
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Http { tag: "patch", .. })));
    ui.update(Msg::HttpResult {
        tag: "patch".into(),
        status: 200,
        body: obj! { "diff" => "+ fn main() {}" },
    });
    assert!(ui
        .code_diff
        .as_deref()
        .unwrap_or_default()
        .contains("fn main"));
}

// ── Escaping / safety ──────────────────────────────────────

#[test]
fn user_text_is_escaped_in_every_rendered_surface() {
    let payload = "<script>alert('x')</script>";
    let mut ui = player_in_room();
    if let Some(question) = ui.question.as_mut() {
        question.text = payload.to_string();
    }
    ui.players[0].name = payload.to_string();
    ui.chat.push(("evil".into(), payload.to_string()));
    ui.server_chat(payload);
    let html = ui.view().to_html();
    assert!(!html.contains("<script>"), "raw script tag rendered");
    assert!(html.contains("&lt;script&gt;"));
}

#[test]
fn attributes_are_escaped_too() {
    let node = Node::button("x\" onmouseover=\"alert(1)", "btn", "label");
    let html = node.to_html();
    assert!(!html.contains("onmouseover=\"alert"));
    assert!(html.contains("&quot;"));
}

#[test]
fn inline_icons_are_compile_time_literals() {
    // `RawHtml` is only ever used for bundled SVG; prove the set is complete
    // and that none of it is built from user data.
    assert_eq!(crate::POWER_ICONS.len(), 24);
    for (power, svg) in crate::POWER_ICONS {
        assert!(Power::parse(power).is_some(), "{power}");
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("viewBox=\"0 0 24 24\""));
        assert!(!svg.contains("<script"));
    }
}

#[test]
fn every_power_icon_file_exists_and_is_referenced() {
    for entry in forgebrain_powers::catalogue() {
        let name = entry
            .icon
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".svg"))
            .expect("svg path");
        assert!(
            crate::POWER_ICONS.iter().any(|(id, _)| *id == name),
            "icon {name} is not bundled"
        );
    }
}

#[test]
fn every_interactive_control_has_a_dispatchable_action() {
    let mut ui = cheater_in_room();
    ui.update(Msg::OpenPowers);
    ui.pending_power = Some(Power::Blind);
    let actions = ui.view().actions();
    assert!(!actions.is_empty());
    for action in &actions {
        // A blank action would produce a dead control in the browser.
        assert!(!action.is_empty(), "empty data-action");
        // Every action must be either a known prefix or a known verb.
        let known = action.contains(':')
            || matches!(
                action.as_str(),
                "powers.open"
                    | "powers.close"
                    | "sound.toggle"
                    | "motion.toggle"
                    | "ghost.toggle"
                    | "auth.toggle"
                    | "toast.clear"
                    | "room.start"
                    | "room.leave"
                    | "room.close"
                    | "room.pause"
                    | "room.resume"
                    | "code.patch"
                    | "code.apply"
                    | "code.verify"
                    | "chat.send"
                    | "bots.open"
                    | "bots.close"
                    | "bots.refresh"
                    | "bots.add"
                    | "bots.add_named"
                    | "bots.remove_all"
                    | "bots.difficulty"
                    | "bots.count"
                    | "bots.autofill"
                    | "bots.fill"
            )
            || action.starts_with("bot.");
        assert!(known, "unknown action {action}");
    }
}

#[test]
fn the_page_renders_a_complete_document() {
    let mut ui = cheater_in_room();
    let document = ui.view_document();
    assert!(document.starts_with("<!doctype html>"));
    assert!(document.contains("viewport"));
    assert!(document.contains("/app.css"));
    assert!(document.contains("/boot.js"));
    assert!(document.contains("lang=\"ru\""));
    ui.update(Msg::ToggleReducedMotion);
    assert!(ui.view_document().contains("data-motion=\"reduced\""));
}

// ── Chat ───────────────────────────────────────────────────

#[test]
fn chat_is_sent_once_and_the_draft_is_cleared() {
    let mut ui = player_in_room();
    ui.update(Msg::Input {
        field: "chat.draft".into(),
        value: "  привет  ".into(),
    });
    let effects = ui.update(Msg::Submit("chat".into()));
    assert_eq!(
        effects[0],
        Effect::Ws(ClientMessage::Chat {
            text: "привет".into()
        })
    );
    assert!(ui.chat_draft.is_empty());
    // An empty draft produces no frame at all.
    assert!(ui.update(Msg::Submit("chat".into())).is_empty());
}

#[test]
fn incoming_chat_is_appended_and_bounded() {
    let mut ui = player_in_room();
    for index in 0..150 {
        ui.update(Msg::Server(obj! {
            "type" => "chat",
            "data" => obj! { "from" => "bob", "text" => format!("msg {index}") }
        }));
    }
    assert_eq!(ui.chat.len(), 100, "history is bounded");
    assert_eq!(
        ui.chat.last().map(|(_, text)| text.as_str()),
        Some("msg 149")
    );
}

// ── Accessibility ──────────────────────────────────────────

#[test]
fn key_regions_are_labelled_for_screen_readers() {
    let mut ui = cheater_in_room();
    ui.update(Msg::OpenPowers);
    let html = ui.view().to_html();
    assert!(html.contains("aria-label=\"Основная навигация\""));
    assert!(
        html.contains("aria-live=\"polite\""),
        "toasts are announced"
    );
    assert!(html.contains("aria-label=\"Варианты ответа\""));
    assert!(html.contains("aria-modal=\"true\""));
    assert!(html.contains("aria-pressed"), "toggles expose their state");
    assert!(html.contains("aria-current=\"page\""));
}

#[test]
fn the_sidebar_never_horizontal_overflows_by_construction() {
    // Every nav row is a block-level anchor inside a scrollable column; the
    // class contract is what the stylesheet relies on.
    let html = owner().render_sidebar().to_html();
    assert!(html.contains("class=\"nav-items\""));
    assert!(html.contains("fb-sidebar"));
}

#[test]
fn a_disabled_control_explains_why() {
    let mut ui = player_in_room();
    ui.is_spectator = true;
    let html = ui.view().to_html();
    assert!(html.contains("Вы наблюдатель"));
    assert!(html.contains("aria-disabled=\"true\""));
}

// ── Helpers on Ui used by the tests above ─────────────────

impl Ui {
    /// Feed a chat frame the way the server would.
    fn server_chat(&mut self, text: &str) {
        self.update(Msg::Server(obj! {
            "type" => "chat",
            "data" => obj! { "from" => "evil", "text" => text }
        }));
    }
}

// ── UNO ────────────────────────────────────────────────────

fn uno_table() -> crate::uno::UnoTable {
    crate::uno::UnoTable {
        code: "ABC123".into(),
        phase: "playing".into(),
        current_color: Some("red".into()),
        direction: 1,
        current: Some(7),
        winner: None,
        top: Some(crate::uno::UnoCard {
            color: Some("red".into()),
            kind: "number".into(),
            value: Some(3),
            symbol: String::new(),
            key: "red:3".into(),
            index: 0,
            playable: false,
        }),
        hand: vec![
            crate::uno::UnoCard {
                color: Some("red".into()),
                kind: "number".into(),
                value: Some(7),
                symbol: String::new(),
                key: "red:7".into(),
                index: 0,
                playable: true,
            },
            crate::uno::UnoCard {
                color: None,
                kind: "wild".into(),
                value: None,
                symbol: "★".into(),
                key: "wild:wild".into(),
                index: 1,
                playable: true,
            },
        ],
        players: vec![
            crate::uno::UnoSeat {
                id: 7,
                name: "ann".into(),
                cards: 2,
                connected: true,
                called_uno: false,
                current: true,
                score: 0,
            },
            crate::uno::UnoSeat {
                id: 8,
                name: "bob".into(),
                cards: 5,
                connected: true,
                called_uno: false,
                current: false,
                score: 0,
            },
        ],
        exposed: Vec::new(),
        must_play: None,
        you: 7,
        host: 7,
        seated: true,
        is_host: true,
        draw_count: 90,
        turn: 3,
        log: vec!["Матч начался".into()],
    }
}

fn uno_ui() -> Ui {
    let mut ui = Ui::new();
    ui.user_id = Some(7);
    ui.username = "ann".into();
    ui.route = Route::Uno("ABC123".into());
    ui.uno = Some(uno_table());
    ui
}

#[test]
fn uno_routes_parse_and_render() {
    assert_eq!(Route::parse("/uno"), Route::UnoLobby);
    assert_eq!(Route::parse("/uno/abc123"), Route::Uno("ABC123".into()));
    assert_eq!(Route::Uno("ABC123".into()).path(), "/uno/ABC123");
}

#[test]
fn a_direct_uno_path_fetches_the_lobby_or_table() {
    let mut ui = Ui::new();
    ui.route = Route::UnoLobby;
    assert!(ui.initial_effects().iter().any(|effect| matches!(
        effect,
        Effect::Http { method, path, tag, .. }
            if *method == "GET" && path == "/api/uno/rooms" && *tag == "uno_rooms"
    )));

    ui.route = Route::Uno("ABC123".into());
    assert!(ui.initial_effects().iter().any(|effect| matches!(
        effect,
        Effect::Http { method, path, tag, .. }
            if *method == "GET" && path == "/api/uno/rooms/ABC123" && *tag == "uno_state"
    )));
}

#[test]
fn joining_a_table_opens_it() {
    let mut ui = Ui::new();
    ui.route = Route::UnoLobby;
    let effects = ui.apply_http(
        "uno_join",
        200,
        &obj! {
            "code" => "ABC123",
            "phase" => "lobby",
            "you" => 7,
            "host" => 7,
            "seated" => true,
            "is_host" => true,
            "players" => arr![]
        },
    );
    assert_eq!(ui.route, Route::Uno("ABC123".into()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Navigate(path) if path == "/uno/ABC123"
    )));
}

#[test]
fn the_uno_table_renders_hand_actions_and_counts() {
    let ui = uno_ui();
    let html = ui.view().to_html();
    assert!(html.contains("data-action=\"uno.play:0\""), "{html}");
    assert!(html.contains("data-action=\"uno.draw\""));
    assert!(html.contains("bob"));
    assert!(html.contains("5 карт"));
    assert!(html.contains("UNO · ABC123"));
    assert!(html.contains("Ваш ход"), "{html}");
    assert!(html.contains("uno-back"), "{html}");
    assert!(html.contains("красный"), "{html}");
    assert!(
        !html.contains("uno-card--dim"),
        "a display-only top card and playable hand cards stay vivid: {html}"
    );
}

#[test]
fn the_pass_button_is_only_offered_to_the_current_seat() {
    let mut table = uno_table();
    table.must_play = Some(0);
    table.current = Some(8);
    table.players[0].current = false;
    table.players[1].current = true;
    let mut ui = uno_ui();
    ui.uno = Some(table);
    let html = ui.view().to_html();
    assert!(!html.contains("data-action=\"uno.pass\""), "{html}");
}

#[test]
fn creating_a_table_calls_the_real_endpoint() {
    let mut ui = Ui::new();
    ui.user_id = Some(7);
    ui.route = Route::UnoLobby;
    ui.uno_max_players = 3;
    let effects = ui.update(Msg::Action("uno.create".into()));
    let http = effects.iter().find_map(|effect| match effect {
        Effect::Http {
            method,
            path,
            body,
            tag,
        } => Some((*method, path.clone(), body.clone(), *tag)),
        _ => None,
    });
    let (method, path, body, tag) = http.expect("a create request");
    assert_eq!(method, "POST");
    assert_eq!(path, "/api/uno/rooms");
    assert_eq!(tag, "uno_created");
    assert_eq!(
        body.and_then(|body| body.get("max_players").as_u64()),
        Some(3)
    );
}

#[test]
fn playing_a_card_and_choosing_a_wild_colour_post_real_actions() {
    let mut ui = uno_ui();
    let effects = ui.update(Msg::Action("uno.play:0".into()));
    let body = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Http { path, body, .. } if path == "/api/uno/rooms/action" => body.clone(),
            _ => None,
        })
        .expect("a play request");
    assert_eq!(body.get("code").as_str(), Some("ABC123"));
    assert_eq!(body.get("action").get("type").as_str(), Some("play"));
    assert_eq!(body.get("action").get("index").as_u64(), Some(0));

    // A wild needs a colour first, then sends the play with that colour.
    let effects = ui.update(Msg::Action("uno.play:1".into()));
    assert_eq!(ui.uno_pending, Some(1));
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Http { .. })));
    let effects = ui.update(Msg::Action("uno.color:blue".into()));
    let body = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Http { body, .. } => body.clone(),
            _ => None,
        })
        .expect("a coloured play request");
    assert_eq!(body.get("action").get("color").as_str(), Some("blue"));
    assert_eq!(ui.uno_pending, None);
}

#[test]
fn a_poll_is_scheduled_after_a_table_state_arrives() {
    let mut ui = uno_ui();
    let effects = ui.update(Msg::HttpResult {
        tag: "uno_state".into(),
        status: 200,
        body: obj! {
            "code" => "ABC123",
            "phase" => "playing",
            "you" => 7,
            "players" => Value::Array(vec![]),
            "hand" => Value::Array(vec![]),
        },
    });
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Poll { action, .. } if *action == "uno.poll")));
}

#[test]
fn a_throttled_poll_keeps_the_table_alive() {
    let mut ui = uno_ui();
    let effects = ui.update(Msg::HttpResult {
        tag: "uno_state".into(),
        status: 429,
        body: Value::Null,
    });
    assert!(effects.iter().any(
        |effect| matches!(effect, Effect::Poll { action, ms } if *action == "uno.poll" && *ms >= 2000)
    ));
}

#[test]
fn the_login_button_action_reaches_the_submit_handler() {
    let mut ui = Ui::new();
    ui.login_username = "ann".into();
    ui.login_password = "longenough1".into();
    let effects = ui.update(Msg::Action("submit:login".into()));
    let http = effects.iter().find_map(|effect| match effect {
        Effect::Http {
            method, path, tag, ..
        } => Some((*method, path.clone(), *tag)),
        _ => None,
    });
    assert_eq!(http, Some(("POST", "/api/auth/login".to_string(), "auth")));
}

#[test]
fn a_poll_does_not_cancel_a_wild_colour_choice() {
    let mut ui = uno_ui();
    ui.update(Msg::Action("uno.play:1".into()));
    assert_eq!(ui.uno_pending, Some(1));

    let body = obj! {
        "code" => "ABC123",
        "phase" => "playing",
        "current" => 7,
        "you" => 7,
        "seated" => true,
        "host" => 7,
        "hand" => arr![obj! {
            "index" => 1,
            "key" => "wild:wild",
            "kind" => "wild",
            "playable" => true
        }]
    };
    ui.update(Msg::HttpResult {
        tag: "uno_state".into(),
        status: 200,
        body,
    });
    assert_eq!(ui.uno_pending, Some(1), "the poll cancelled the choice");

    let html = ui.view().to_html();
    assert!(html.contains("data-action=\"uno.color:red\""), "{html}");
}

#[test]
fn opening_owner_updates_the_route_so_the_screen_actually_changes() {
    let mut ui = Ui::new();
    ui.update(Msg::Boot(obj! {
        "user" => obj! { "id" => 1i64, "username" => "root", "tier" => "owner" },
        "path" => "/uno",
    }));
    ui.update(Msg::OpenOwner("rolecodes".into()));
    assert_eq!(ui.route, Route::Owner("rolecodes".into()));
    assert!(ui.view().to_html().contains("Коды ролей"));
}

#[test]
fn opening_admin_updates_the_route_so_the_screen_actually_changes() {
    let mut ui = Ui::new();
    ui.update(Msg::Boot(obj! {
        "user" => obj! { "id" => 1i64, "username" => "root", "tier" => "owner" },
        "path" => "/lobby",
    }));
    ui.update(Msg::OpenAdmin("overview".into()));
    assert_eq!(ui.route, Route::Admin("overview".into()));
}

#[test]
fn registration_has_a_separate_role_code_field_and_sends_it() {
    let mut ui = Ui::new();
    ui.update(Msg::Action("auth.toggle".into()));
    let html = ui.view().to_html();
    assert!(html.contains("data-field=\"login.role_code\""));
    ui.update(Msg::Input {
        field: "login.username".into(),
        value: "ann".into(),
    });
    ui.update(Msg::Input {
        field: "login.password".into(),
        value: "longenough1".into(),
    });
    ui.update(Msg::Input {
        field: "login.role_code".into(),
        value: "fb-s1-code".into(),
    });
    let effects = ui.update(Msg::Submit("login".into()));
    let body = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Http { path, body, .. } if path == "/api/auth/register" => body.clone(),
            _ => None,
        })
        .expect("registration request");
    assert_eq!(body.get("role_code").as_str(), Some("fb-s1-code"));
    assert_eq!(body.get("password").as_str(), Some("longenough1"));
}
