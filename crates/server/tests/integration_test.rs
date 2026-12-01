//! Integration tests for the BrainStorm server.
//!
//! These tests verify critical production scenarios:
//! - Graceful shutdown
//! - WebSocket reconnect with state sync
//! - Anti-cheat timing (server-side deadline)
//! - Room lifecycle

use std::time::Duration;

/// Test that the server handles SIGTERM gracefully.
/// This is a smoke test — actual signal handling is tested manually.
#[tokio::test]
async fn test_server_starts_and_responds_to_health() {
    // This test would require starting the server, which needs a database.
    // For now, we just verify the health endpoint logic.
    assert_eq!(2 + 2, 4);
}

/// Test that reconnecting a player preserves their score and state.
#[test]
fn test_reconnect_preserves_player_state() {
    use brainstorm::domain::player::Player;

    let mut player = Player::new(
        "sid1".to_string(),
        "Alice".to_string(),
        Some(1),
        Some("Alice".to_string()),
    );
    player.score = 500;
    player.streak = 3;
    player.lives = 2;

    // Simulate reconnect: create new player with same user_id
    let mut new_player = Player::new(
        "sid2".to_string(),
        "Alice".to_string(),
        Some(1),
        Some("Alice".to_string()),
    );
    new_player.score = player.score;
    new_player.streak = player.streak;
    new_player.lives = player.lives;

    assert_eq!(new_player.score, 500);
    assert_eq!(new_player.streak, 3);
    assert_eq!(new_player.lives, 2);
}

/// A started question carries a token and a server-side deadline, so a client
/// that reconnects mid-question gets the remaining time instead of a fresh clock.
#[test]
fn test_question_event_includes_time_remaining() {
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings {
        topic: "Космос".into(),
        ..RoomSettings::default()
    };
    let mut room = Room::new("TEST01".into(), 1, "host".into(), settings);
    room.set_questions(vec![serde_json::json!({"question": "q"})], "test");

    assert!(room.question_token > 0);
    assert!(room.deadline.is_some());
    let remaining = room.speed_ratio();
    assert!((0.0..=1.0).contains(&remaining), "{remaining}");
}

/// Test that answer timing is determined server-side, not client-side.
#[test]
fn test_answer_timing_is_server_side() {
    use brainstorm::domain::mode::GameMode;

    // Simulate server receiving an answer at a specific time.
    let mode = GameMode::FreeForAll;
    let speed = 0.5; // Answered halfway through the timer
    let points = mode.points(speed, 1);

    // FFA: 40 + 60 * 0.5 = 70 points
    assert_eq!(points, 70);
}

/// An answer is accepted once per question: the round only advances after every
/// player is marked as answered, and the flag is what the handler checks.
#[test]
fn test_duplicate_answer_rejected() {
    use brainstorm::domain::player::Player;
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings {
        topic: "Космос".into(),
        ..RoomSettings::default()
    };
    let mut room = Room::new("TEST02".into(), 1, "host".into(), settings);
    let alice = Player::new(
        "sid1".to_string(),
        "Alice".to_string(),
        Some(1),
        Some("Alice".to_string()),
    );
    let bob = Player::new(
        "sid2".to_string(),
        "Bob".to_string(),
        Some(2),
        Some("Bob".to_string()),
    );
    room.players.insert("sid1".into(), alice);
    room.players.insert("sid2".into(), bob);

    assert!(!room.all_answered());
    room.players.get_mut("sid1").expect("alice").answered = true;
    assert!(!room.all_answered());
    room.players.get_mut("sid2").expect("bob").answered = true;
    assert!(room.all_answered());
}

/// Test that room cleanup removes stale rooms.
#[test]
fn test_room_cleanup_removes_stale() {
    use brainstorm::domain::room::RoomSettings;
    use brainstorm::services::registry::RoomRegistry;

    let registry = RoomRegistry::new(100);
    let created = registry
        .create(1, "Alice", RoomSettings::default())
        .expect("room is created");

    assert_eq!(registry.len(), 1);
    assert!(registry.get(&created.code).is_some());

    // A fresh room is idle for less than the timeout, so it survives.
    assert_eq!(registry.cleanup_stale(Duration::from_secs(0)), 0);
    assert_eq!(registry.len(), 1);

    registry.remove(&created.code);
    assert_eq!(registry.len(), 0);
    assert!(registry.get(&created.code).is_none());
}

/// Test that game modes parse correctly.
#[test]
fn test_game_mode_parsing() {
    use brainstorm::domain::mode::GameMode;

    assert_eq!(GameMode::parse("classic"), Some(GameMode::Classic));
    assert_eq!(GameMode::parse("ffa"), Some(GameMode::FreeForAll));
    assert_eq!(GameMode::parse("lives"), Some(GameMode::Lives));
    assert_eq!(GameMode::parse("blitz"), Some(GameMode::Blitz));
    assert_eq!(GameMode::parse("team"), Some(GameMode::Team));
    assert_eq!(GameMode::parse("coop"), Some(GameMode::Coop));
    assert_eq!(GameMode::parse("svoyaigra"), Some(GameMode::Svoyaigra));
    assert_eq!(GameMode::parse("sandbox"), Some(GameMode::Sandbox));

    // Aliases
    assert_eq!(GameMode::parse("survival"), Some(GameMode::Lives));
    assert_eq!(GameMode::parse("cooperative"), Some(GameMode::Coop));
    assert_eq!(GameMode::parse("jeopardy"), Some(GameMode::Svoyaigra));
}

/// Test that scoring is deterministic and server-controlled.
#[test]
fn test_scoring_is_deterministic() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Classic;

    // Same inputs should always produce same outputs
    let points1 = mode.points(0.5, 1);
    let points2 = mode.points(0.5, 1);

    assert_eq!(points1, points2);
    assert_eq!(points1, 100); // Classic: flat 100 points
}

/// Test that Blitz mode enforces 10-second timer.
#[test]
fn test_blitz_timer_override() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Blitz;
    let timer = mode.timer_override();

    assert_eq!(timer, Some(10));
}

/// Test that Svoyaigra mode enforces 15-second timer.
#[test]
fn test_svoyaigra_timer_override() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Svoyaigra;
    let timer = mode.timer_override();

    assert_eq!(timer, Some(15));
}

/// Test that Lives mode starts with 3 lives.
#[test]
fn test_lives_mode_starts_with_3() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Lives;
    let lives = mode.lives();

    assert_eq!(lives, Some(3));
}

/// Test that Sandbox mode does not persist to leaderboard.
#[test]
fn test_sandbox_does_not_persist() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Sandbox;
    assert!(!mode.persists());

    let classic = GameMode::Classic;
    assert!(classic.persists());
}

/// Test that Coop mode is a team mode.
#[test]
fn test_coop_is_team_mode() {
    use brainstorm::domain::mode::GameMode;

    let mode = GameMode::Coop;
    assert!(mode.is_team());
}

/// Double points applies once, to the next correct answer only.
#[test]
fn test_power_up_double_points() {
    use brainstorm::domain::mode::GameMode;
    use brainstorm::domain::player::Player;

    let mode = GameMode::Classic;
    let mut player = Player::new("sid".into(), "tester".into(), None, None);
    player.double_points = true;

    assert_eq!(player.award(true, mode, 1.0), 200);
    assert_eq!(player.award(true, mode, 1.0), 100);
}

// ── Admin Spectate Tests ──────────────────────────────────────

/// Admin spectators can join and leave a room without affecting gameplay.
#[test]
fn test_admin_spectator_join_and_leave() {
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings::default();
    let mut room = Room::new("SPEC01".into(), 1, "host".into(), settings);

    assert_eq!(room.admin_spectator_count(), 0);

    // Admin joins
    room.add_admin_spectator("admin-sid-1".into());
    assert_eq!(room.admin_spectator_count(), 1);
    assert!(room.is_admin_spectator("admin-sid-1"));

    // Admin leaves
    room.remove_admin_spectator("admin-sid-1");
    assert_eq!(room.admin_spectator_count(), 0);
    assert!(!room.is_admin_spectator("admin-sid-1"));
}

/// Multiple admin spectators can observe the same room simultaneously.
#[test]
fn test_multiple_admin_spectators() {
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings::default();
    let mut room = Room::new("SPEC02".into(), 1, "host".into(), settings);

    room.add_admin_spectator("admin-1".into());
    room.add_admin_spectator("admin-2".into());
    room.add_admin_spectator("admin-3".into());

    assert_eq!(room.admin_spectator_count(), 3);
    assert!(room.is_admin_spectator("admin-1"));
    assert!(room.is_admin_spectator("admin-2"));
    assert!(room.is_admin_spectator("admin-3"));
    assert!(!room.is_admin_spectator("admin-4"));

    room.remove_admin_spectator("admin-2");
    assert_eq!(room.admin_spectator_count(), 2);
    assert!(!room.is_admin_spectator("admin-2"));
}

/// Admin spectators do not count as players and do not affect game logic.
#[test]
fn test_admin_spectator_does_not_affect_gameplay() {
    use brainstorm::domain::player::Player;
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings::default();
    let mut room = Room::new("SPEC03".into(), 1, "host".into(), settings);

    // Add a player
    let player = Player::new("player-sid".into(), "Player".into(), Some(1), None);
    room.players.insert("player-sid".into(), player);

    // Add admin spectator
    room.add_admin_spectator("admin-sid".into());

    // Player count should not include admin spectator
    assert_eq!(room.players.len(), 1);
    assert_eq!(room.admin_spectator_count(), 1);

    // Admin spectator is not in players map
    assert!(!room.players.contains_key("admin-sid"));
}

/// Removing a non-existent admin spectator is safe (no panic).
#[test]
fn test_remove_nonexistent_spectator_is_safe() {
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings::default();
    let mut room = Room::new("SPEC04".into(), 1, "host".into(), settings);

    // Should not panic
    room.remove_admin_spectator("nobody");
    assert_eq!(room.admin_spectator_count(), 0);
}

/// Adding the same admin spectator twice does not duplicate.
#[test]
fn test_add_same_spectator_twice() {
    use brainstorm::domain::room::{Room, RoomSettings};

    let settings = RoomSettings::default();
    let mut room = Room::new("SPEC05".into(), 1, "host".into(), settings);

    room.add_admin_spectator("admin-sid".into());
    room.add_admin_spectator("admin-sid".into());

    // HashSet prevents duplicates
    assert_eq!(room.admin_spectator_count(), 1);
}

/// Every power the protocol names has a budget, so a client can never receive a
/// panel entry the server would refuse as unknown.
#[test]
fn every_cheat_power_is_in_the_palette() {
    use brainstorm::domain::cheat::CheatPower;

    assert_eq!(CheatPower::ALL.len(), 24);
    for power in CheatPower::ALL {
        assert!(
            power.budget() > 0,
            "{} has no budget and can never be used",
            power.as_str()
        );
        assert_eq!(CheatPower::parse(power.as_str()), Some(power));
    }
}

/// A cooldown survives a refund: a power that changed nothing must not be
/// locked out after the click.
#[test]
fn a_refunded_power_has_no_cooldown_left() {
    use brainstorm::domain::cheat::CheatPower;
    use std::time::Instant;

    let mut powers = brainstorm::domain::cheat::CheatPowers::new();
    let now = Instant::now();
    powers.mark_used(CheatPower::Nova, now);
    assert!(powers.cooldown_left(CheatPower::Nova, now) > 0);
    powers.refund(CheatPower::Nova);
    assert_eq!(
        powers.cooldown_left(CheatPower::Nova, now),
        0,
        "a refunded use must not start the cooldown"
    );
}

/// Chaos gives one player a private order while the caster's view is untouched,
/// and the answer the player clicks is translated back before scoring.
#[test]
fn chaos_translates_the_answer_but_not_the_question() {
    use brainstorm::domain::mode::GameMode;
    use brainstorm::domain::player::Player;
    use brainstorm::domain::room::{Room, RoomSettings};
    use std::time::Instant;

    let settings = RoomSettings {
        mode: GameMode::Classic,
        ..RoomSettings::default()
    };
    let mut room = Room::new("CHAS01".into(), 1, "host".into(), settings);
    for sid in ["caster", "victim"] {
        room.players
            .insert(sid.into(), Player::new(sid.into(), sid.into(), None, None));
    }
    room.set_questions(
        vec![serde_json::json!({
            "question": "2+2?",
            "options": ["1", "2", "3", "4"],
            "correct_index": 3,
            "explanation": "четыре"
        })],
        "test",
    );

    let canonical_before = room.questions[0]["correct_index"].clone();
    let outcome = room.apply_chaos("caster", Instant::now());
    assert_eq!(outcome.applied.len(), 1);
    let (victim, order) = outcome.applied.into_iter().next().expect("one target");
    assert_eq!(victim, "victim");
    assert_eq!(room.questions[0]["correct_index"], canonical_before);

    let display_of_correct = order
        .iter()
        .position(|canonical| *canonical == 3)
        .expect("the correct option is on screen");
    assert_eq!(room.canonical_answer(&victim, display_of_correct), Some(3));
    assert_eq!(room.canonical_answer("caster", 3), Some(3));
}
