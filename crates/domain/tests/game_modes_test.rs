//! Comprehensive tests for all game modes
//! Tests scoring formulas, edge cases, and mode-specific behavior

use forgebrain_domain::mode::GameMode;
use forgebrain_domain::player::Player;
use forgebrain_domain::room::RoomSettings;

// ============================================================================
// CLASSIC MODE TESTS
// ============================================================================

#[test]
fn classic_mode_always_awards_100_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Test at different speeds
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100); // Instant
    assert_eq!(player.award(true, GameMode::Classic, 0.5), 100); // Mid
    assert_eq!(player.award(true, GameMode::Classic, 0.0), 100); // Buzzer

    // Speed should not affect points
    assert_eq!(player.score, 300);
}

#[test]
fn classic_mode_no_lives() {
    let mode = GameMode::Classic;
    assert_eq!(mode.lives(), None);

    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    player.award(false, GameMode::Classic, 1.0);
    assert_eq!(player.lives, 3); // Lives unchanged
}

#[test]
fn classic_mode_streak_does_not_affect_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Multiple correct answers - streak increases but points stay at 100
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100);
    assert_eq!(player.streak, 1);
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100);
    assert_eq!(player.streak, 2);
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100);
    assert_eq!(player.streak, 3);
}

// ============================================================================
// FREE-FOR-ALL MODE TESTS
// ============================================================================

#[test]
fn ffa_mode_speed_based_scoring() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Formula: 40 + 60 * speed, rounded to 5
    // Instant (speed=1.0): 40 + 60 = 100
    assert_eq!(player.award(true, GameMode::FreeForAll, 1.0), 100);

    player.score = 0;
    // Mid (speed=0.5): 40 + 30 = 70
    assert_eq!(player.award(true, GameMode::FreeForAll, 0.5), 70);

    player.score = 0;
    // Buzzer (speed=0.0): 40 + 0 = 40
    assert_eq!(player.award(true, GameMode::FreeForAll, 0.0), 40);
}

#[test]
fn ffa_mode_no_lives() {
    let mode = GameMode::FreeForAll;
    assert_eq!(mode.lives(), None);
}

#[test]
fn ffa_mode_streak_does_not_affect_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Streak doesn't affect FFA scoring
    assert_eq!(player.award(true, GameMode::FreeForAll, 1.0), 100);
    assert_eq!(player.award(true, GameMode::FreeForAll, 1.0), 100);
    assert_eq!(player.award(true, GameMode::FreeForAll, 1.0), 100);
}

// ============================================================================
// LIVES (SURVIVAL) MODE TESTS
// ============================================================================

#[test]
fn lives_mode_starts_with_3_lives() {
    let mode = GameMode::Lives;
    assert_eq!(mode.lives(), Some(3));
}

#[test]
fn lives_mode_lose_life_on_wrong_answer() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    assert_eq!(player.lives, 3);
    player.award(false, GameMode::Lives, 1.0);
    assert_eq!(player.lives, 2);

    player.award(false, GameMode::Lives, 1.0);
    player.award(false, GameMode::Lives, 1.0);
    assert_eq!(player.lives, 0);
}

#[test]
fn lives_mode_correct_answer_does_not_lose_life() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    assert_eq!(player.lives, 3);
    player.award(true, GameMode::Lives, 1.0);
    assert_eq!(player.lives, 3);
}

#[test]
fn lives_mode_fixed_100_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    assert_eq!(player.award(true, GameMode::Lives, 1.0), 100);
    assert_eq!(player.award(true, GameMode::Lives, 0.0), 100);
}

// ============================================================================
// BLITZ MODE TESTS
// ============================================================================

#[test]
fn blitz_mode_10_second_timer() {
    let mode = GameMode::Blitz;
    assert_eq!(mode.timer_override(), Some(10));
}

#[test]
fn blitz_mode_base_60_points_with_streak_multiplier() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Streak 1: 60 * 1.0 = 60
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 60);

    // Streak 2: 60 * 1.25 = 75
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 75);

    // Streak 3: 60 * 1.5 = 90
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 90);

    // Streak 4: 60 * 1.75 = 105
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 105);

    // Streak 5: 60 * 2.0 = 120 (capped)
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 120);

    // Streak 6+: still capped at 120
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 120);
}

#[test]
fn blitz_mode_wrong_answer_resets_streak() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Build streak
    player.award(true, GameMode::Blitz, 1.0);
    player.award(true, GameMode::Blitz, 1.0);
    assert_eq!(player.streak, 2);

    // Wrong answer resets streak
    player.award(false, GameMode::Blitz, 1.0);
    assert_eq!(player.streak, 0);

    // Streak starts over
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 60);
}

// ============================================================================
// TEAM MODE TESTS
// ============================================================================

#[test]
fn team_mode_is_team_based() {
    let mode = GameMode::Team;
    assert!(mode.is_team());
    assert!(!mode.is_coop());
}

#[test]
fn team_mode_fixed_100_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    assert_eq!(player.award(true, GameMode::Team, 1.0), 100);
    assert_eq!(player.award(true, GameMode::Team, 0.0), 100);
}

// ============================================================================
// SANDBOX MODE TESTS
// ============================================================================

#[test]
fn sandbox_mode_does_not_persist() {
    let mode = GameMode::Sandbox;
    assert!(!mode.persists());
}

#[test]
fn sandbox_mode_no_lives() {
    let mode = GameMode::Sandbox;
    assert_eq!(mode.lives(), None);
}

// ============================================================================
// COOP MODE TESTS
// ============================================================================

#[test]
fn coop_mode_is_cooperative() {
    let mode = GameMode::Coop;
    assert!(mode.is_team());
    assert!(mode.is_coop());
}

#[test]
fn coop_mode_base_50_points_with_streak_bonus() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Streak 1: 50 * 1.0 = 50
    assert_eq!(player.award(true, GameMode::Coop, 1.0), 50);

    // Streak 2: 50 * 1.1 = 55
    assert_eq!(player.award(true, GameMode::Coop, 1.0), 55);

    // Streak 3: 50 * 1.2 = 60
    assert_eq!(player.award(true, GameMode::Coop, 1.0), 60);
}

// ============================================================================
// SVOYA IGRA MODE TESTS
// ============================================================================

#[test]
fn svoyaigra_mode_15_second_timer() {
    let mode = GameMode::Svoyaigra;
    assert_eq!(mode.timer_override(), Some(15));
}

#[test]
fn svoyaigra_mode_speed_based_scoring() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Formula: 60 + 40 * speed, rounded to 10
    // Instant (speed=1.0): 60 + 40 = 100
    assert_eq!(player.award(true, GameMode::Svoyaigra, 1.0), 100);

    player.score = 0;
    // Mid (speed=0.5): 60 + 20 = 80
    assert_eq!(player.award(true, GameMode::Svoyaigra, 0.5), 80);

    player.score = 0;
    // Buzzer (speed=0.0): 60 + 0 = 60
    assert_eq!(player.award(true, GameMode::Svoyaigra, 0.0), 60);
}

// ============================================================================
// SUDDEN DEATH MODE TESTS
// ============================================================================

#[test]
fn sudden_mode_one_life() {
    let mode = GameMode::Sudden;
    assert_eq!(mode.lives(), Some(1));
}

#[test]
fn sudden_mode_20_second_timer() {
    let mode = GameMode::Sudden;
    assert_eq!(mode.timer_override(), Some(20));
}

#[test]
fn sudden_mode_high_speed_scoring() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Formula: 120 + 80 * speed, rounded to 5
    // Instant (speed=1.0): 120 + 80 = 200
    assert_eq!(player.award(true, GameMode::Sudden, 1.0), 200);

    player.score = 0;
    // Buzzer (speed=0.0): 120 + 0 = 120
    assert_eq!(player.award(true, GameMode::Sudden, 0.0), 120);
}

#[test]
fn sudden_mode_elimination_on_wrong_answer() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // The room deals the mode's lives when the game starts; `Player::new`
    // only knows the survival default.
    player.lives = GameMode::Sudden.lives().expect("sudden has lives");
    player.award(false, GameMode::Sudden, 1.0);
    assert_eq!(player.lives, 0);
}

// ============================================================================
// MARATHON MODE TESTS
// ============================================================================

#[test]
fn marathon_mode_30_questions() {
    let mode = GameMode::Marathon;
    assert_eq!(mode.question_override(), Some(30));
}

#[test]
fn marathon_mode_20_second_timer() {
    let mode = GameMode::Marathon;
    assert_eq!(mode.timer_override(), Some(20));
}

#[test]
fn marathon_mode_base_50_points_with_streak_bonus() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Formula: 50 + min(50, 10 * (streak - 1))
    // Streak 1: 50 + 0 = 50
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 50);

    // Streak 2: 50 + 10 = 60
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 60);

    // Streak 3: 50 + 20 = 70
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 70);

    // Streak 4: 50 + 30 = 80
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 80);

    // Streak 5: 50 + 40 = 90
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 90);

    // Streak 6: 50 + 50 = 100 (capped)
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 100);

    // Streak 7+: still capped at 100
    assert_eq!(player.award(true, GameMode::Marathon, 1.0), 100);
}

// ============================================================================
// EDGE CASE TESTS
// ============================================================================

#[test]
fn all_modes_handle_speed_clamping() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    // Speed > 1.0 should be clamped
    player.score = 0;
    player.award(true, GameMode::FreeForAll, 1.5);
    assert_eq!(player.score, 100); // Same as speed=1.0

    // Speed < 0.0 should be clamped
    player.score = 0;
    player.award(true, GameMode::FreeForAll, -0.5);
    assert_eq!(player.score, 40); // Same as speed=0.0
}

#[test]
fn all_modes_handle_zero_streak() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    player.streak = 0;

    // All modes should handle streak=0 gracefully
    assert_eq!(player.award(true, GameMode::Blitz, 1.0), 60);
    assert_eq!(player.streak, 1);
}

#[test]
fn wrong_answer_always_returns_zero_points() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));

    for mode in GameMode::ALL {
        player.score = 0;
        assert_eq!(
            player.award(false, mode, 1.0),
            0,
            "Mode {:?} should give 0 for wrong answer",
            mode
        );
    }
}

// ============================================================================
// ROOM INTEGRATION TESTS
// ============================================================================

#[test]
fn room_applies_mode_timer_override() {
    let settings = RoomSettings {
        mode: GameMode::Blitz,
        ..Default::default()
    };

    // RoomSettings::clamp should apply mode-specific timer
    let mut clamped = settings.clone();
    clamped.clamp();
    assert_eq!(clamped.timer_secs, 10);
}

#[test]
fn room_applies_mode_question_override() {
    let settings = RoomSettings {
        mode: GameMode::Marathon,
        ..Default::default()
    };

    let mut clamped = settings.clone();
    clamped.clamp();
    assert_eq!(clamped.question_count, 30);
}
