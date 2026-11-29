//! Comprehensive tests for the cheat/cheater power system
//! Tests all 12 cheat powers, edge cases, and interactions

use brainstorm::domain::cheat::{CheatPower, CheatPowers, STEAL_POINTS, LEECH_POINTS, CHEAT_FREEZE_SECS, BLIND_SECS};
use brainstorm::domain::mode::GameMode;
use brainstorm::domain::player::Player;
use brainstorm::domain::room::{Room, RoomSettings, RoomState};

// ============================================================================
// CHEAT BUDGET TESTS
// ============================================================================

#[test]
fn cheat_budgets_are_correct() {
    let powers = CheatPowers::new();
    
    assert_eq!(powers.remaining(CheatPower::Peek), 3);
    assert_eq!(powers.remaining(CheatPower::Freeze), 2);
    assert_eq!(powers.remaining(CheatPower::Steal), 1);
    assert_eq!(powers.remaining(CheatPower::Double), 2);
    assert_eq!(powers.remaining(CheatPower::Hijack), 1);
    assert_eq!(powers.remaining(CheatPower::Rewrite), 2);
    assert_eq!(powers.remaining(CheatPower::Mute), 2);
    assert_eq!(powers.remaining(CheatPower::Jinx), 2);
    assert_eq!(powers.remaining(CheatPower::Leech), 1);
    assert_eq!(powers.remaining(CheatPower::Blind), 2);
    assert_eq!(powers.remaining(CheatPower::Swap), 1);
    assert_eq!(powers.remaining(CheatPower::Hint), 2);
}

#[test]
fn cheat_spending_decrements_budget() {
    let mut powers = CheatPowers::new();
    
    assert!(powers.spend(CheatPower::Peek));
    assert_eq!(powers.remaining(CheatPower::Peek), 2);
    
    assert!(powers.spend(CheatPower::Steal));
    assert_eq!(powers.remaining(CheatPower::Steal), 0);
    
    // Cannot spend when budget is 0
    assert!(!powers.spend(CheatPower::Steal));
    assert_eq!(powers.remaining(CheatPower::Steal), 0);
}

#[test]
fn cheat_refund_restores_budget() {
    let mut powers = CheatPowers::new();
    
    powers.spend(CheatPower::Peek);
    assert_eq!(powers.remaining(CheatPower::Peek), 2);
    
    powers.refund(CheatPower::Peek);
    assert_eq!(powers.remaining(CheatPower::Peek), 3);
}

#[test]
fn cheat_refund_does_not_exceed_budget() {
    let mut powers = CheatPowers::new();
    
    // Already at max budget
    powers.refund(CheatPower::Peek);
    assert_eq!(powers.remaining(CheatPower::Peek), 3); // Not 4
}

#[test]
fn cheat_reset_restores_all_budgets() {
    let mut powers = CheatPowers::new();
    
    // Spend everything
    for power in CheatPower::ALL {
        while powers.spend(power) {}
    }
    
    // All should be 0
    for power in CheatPower::ALL {
        assert_eq!(powers.remaining(power), 0);
    }
    
    // Reset
    powers.reset();
    
    // All should be restored
    let fresh = CheatPowers::new();
    for power in CheatPower::ALL {
        assert_eq!(powers.remaining(power), fresh.remaining(power));
    }
}

// ============================================================================
// PEEK POWER TESTS
// ============================================================================

#[test]
fn peek_requires_active_question() {
    assert!(CheatPower::Peek.needs_question());
}

#[test]
fn peek_does_not_require_target() {
    assert!(!CheatPower::Peek.needs_target());
}

// ============================================================================
// FREEZE POWER TESTS
// ============================================================================

#[test]
fn freeze_requires_active_question() {
    assert!(CheatPower::Freeze.needs_question());
}

#[test]
fn freeze_does_not_require_target() {
    assert!(!CheatPower::Freeze.needs_target());
}

#[test]
fn freeze_adds_10_seconds() {
    assert_eq!(CHEAT_FREEZE_SECS, 10);
}

// ============================================================================
// STEAL POWER TESTS
// ============================================================================

#[test]
fn steal_does_not_require_question() {
    assert!(!CheatPower::Steal.needs_question());
}

#[test]
fn steal_does_not_require_target() {
    // Steal automatically targets the leader
    assert!(!CheatPower::Steal.needs_target());
}

#[test]
fn steal_takes_50_points() {
    assert_eq!(STEAL_POINTS, 50);
}

// ============================================================================
// DOUBLE POWER TESTS
// ============================================================================

#[test]
fn double_requires_active_question() {
    assert!(CheatPower::Double.needs_question());
}

#[test]
fn double_does_not_require_target() {
    assert!(!CheatPower::Double.needs_target());
}

#[test]
fn double_doubles_next_correct_answer() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    // Arm double
    player.double_points = true;
    
    // Next correct answer should be doubled
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 200); // 100 * 2
    
    // Double is consumed
    assert!(!player.double_points);
    
    // Next answer is normal
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100);
}

#[test]
fn double_is_consumed_on_wrong_answer() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    player.double_points = true;
    
    // Wrong answer consumes double but gives 0 points
    assert_eq!(player.award(false, GameMode::Classic, 1.0), 0);
    assert!(!player.double_points);
}

// ============================================================================
// HIJACK POWER TESTS
// ============================================================================

#[test]
fn hijack_does_not_require_question() {
    assert!(!CheatPower::Hijack.needs_question());
}

#[test]
fn hijack_requires_target() {
    assert!(CheatPower::Hijack.needs_target());
}

// ============================================================================
// REWRITE POWER TESTS
// ============================================================================

#[test]
fn rewrite_requires_active_question() {
    assert!(CheatPower::Rewrite.needs_question());
}

#[test]
fn rewrite_does_not_require_target() {
    assert!(!CheatPower::Rewrite.needs_target());
}

// ============================================================================
// MUTE POWER TESTS
// ============================================================================

#[test]
fn mute_does_not_require_question() {
    assert!(!CheatPower::Mute.needs_question());
}

#[test]
fn mute_requires_target() {
    assert!(CheatPower::Mute.needs_target());
}

#[test]
fn mute_silences_player_for_rest_of_game() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    assert!(!player.muted);
    player.muted = true;
    assert!(player.muted);
    
    // Mute persists across answers
    player.award(true, GameMode::Classic, 1.0);
    assert!(player.muted);
}

#[test]
fn mute_is_cleared_on_new_game() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    player.muted = true;
    player.reset_for_new_game();
    assert!(!player.muted);
}

// ============================================================================
// JINX POWER TESTS
// ============================================================================

#[test]
fn jinx_does_not_require_question() {
    assert!(!CheatPower::Jinx.needs_question());
}

#[test]
fn jinx_requires_target() {
    assert!(CheatPower::Jinx.needs_target());
}

#[test]
fn jinx_curses_next_answer() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    player.jinxed = true;
    
    // Next correct answer gives 0 points
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 0);
    
    // Jinx is consumed
    assert!(!player.jinxed);
    
    // Next answer is normal
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 100);
}

#[test]
fn jinx_resets_streak() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    // Build streak
    player.award(true, GameMode::Classic, 1.0);
    player.award(true, GameMode::Classic, 1.0);
    assert_eq!(player.streak, 2);
    
    // Jinx resets streak
    player.jinxed = true;
    player.award(true, GameMode::Classic, 1.0);
    assert_eq!(player.streak, 0);
}

#[test]
fn jinx_takes_life_in_survival_modes() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    player.jinxed = true;
    player.award(true, GameMode::Lives, 1.0);
    assert_eq!(player.lives, 2); // Lost a life even though answer was correct
}

// ============================================================================
// LEECH POWER TESTS
// ============================================================================

#[test]
fn leech_does_not_require_question() {
    assert!(!CheatPower::Leech.needs_question());
}

#[test]
fn leech_does_not_require_target() {
    // Leech automatically targets all other players
    assert!(!CheatPower::Leech.needs_target());
}

#[test]
fn leech_takes_25_points_per_player() {
    assert_eq!(LEECH_POINTS, 25);
}

// ============================================================================
// BLIND POWER TESTS
// ============================================================================

#[test]
fn blind_requires_active_question() {
    assert!(CheatPower::Blind.needs_question());
}

#[test]
fn blind_requires_target() {
    assert!(CheatPower::Blind.needs_target());
}

#[test]
fn blind_duration_is_10_seconds() {
    assert_eq!(BLIND_SECS, 10);
}

// ============================================================================
// SWAP POWER TESTS
// ============================================================================

#[test]
fn swap_does_not_require_question() {
    assert!(!CheatPower::Swap.needs_question());
}

#[test]
fn swap_does_not_require_target() {
    // Swap automatically targets the leader
    assert!(!CheatPower::Swap.needs_target());
}

// ============================================================================
// HINT POWER TESTS
// ============================================================================

#[test]
fn hint_requires_active_question() {
    assert!(CheatPower::Hint.needs_question());
}

#[test]
fn hint_does_not_require_target() {
    assert!(!CheatPower::Hint.needs_target());
}

// ============================================================================
// POWER INTERACTION TESTS
// ============================================================================

#[test]
fn jinx_and_double_interaction() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    // Player is both jinxed and has double armed
    player.jinxed = true;
    player.double_points = true;
    
    // Jinx consumes the answer, but double survives
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 0);
    assert!(!player.jinxed);
    assert!(player.double_points); // Double still armed
    
    // Next correct answer uses the double
    assert_eq!(player.award(true, GameMode::Classic, 1.0), 200);
    assert!(!player.double_points);
}

#[test]
fn multiple_jinxes_stack() {
    let mut player = Player::new("sid1".into(), "Alice".into(), Some(1), Some("alice".into()));
    
    // First jinx
    player.jinxed = true;
    player.award(true, GameMode::Classic, 1.0);
    assert!(!player.jinxed);
    
    // Second jinx
    player.jinxed = true;
    player.award(true, GameMode::Classic, 1.0);
    assert!(!player.jinxed);
}

// ============================================================================
// WIRE FORMAT TESTS
// ============================================================================

#[test]
fn cheat_power_wire_names_are_unique() {
    let mut names = std::collections::HashSet::new();
    for power in CheatPower::ALL {
        assert!(names.insert(power.as_str()), "Duplicate wire name: {}", power.as_str());
    }
}

#[test]
fn cheat_power_parse_round_trips() {
    for power in CheatPower::ALL {
        let wire = power.as_str();
        let parsed = CheatPower::parse(wire);
        assert_eq!(parsed, Some(power), "Failed to parse: {}", wire);
    }
}

#[test]
fn cheat_power_parse_rejects_unknown() {
    assert_eq!(CheatPower::parse("unknown"), None);
    assert_eq!(CheatPower::parse(""), None);
    assert_eq!(CheatPower::parse("PEEK"), None); // Case sensitive
}

// ============================================================================
// JSON SERIALIZATION TESTS
// ============================================================================

#[test]
fn cheat_powers_to_json_includes_all_powers() {
    let powers = CheatPowers::new();
    let json = powers.to_json();
    
    for power in CheatPower::ALL {
        assert!(json.get(power.as_str()).is_some(), "Missing power in JSON: {}", power.as_str());
    }
}

#[test]
fn cheat_powers_to_json_has_correct_values() {
    let mut powers = CheatPowers::new();
    powers.spend(CheatPower::Peek);
    powers.spend(CheatPower::Peek);
    
    let json = powers.to_json();
    assert_eq!(json["peek"].as_u64(), Some(1)); // 3 - 2 = 1
    assert_eq!(json["freeze"].as_u64(), Some(2)); // Unchanged
}
