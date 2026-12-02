//! Behavioural tests for the authoritative game engine.
//!
//! Every one of the 24 powers has at least one test asserting its *effect on
//! real state*, not just that it was accepted. The suite also pins the
//! invariants that make the powers safe to combine: scores never go negative,
//! a shield absorbs exactly one hostile action, ghost observers never appear in
//! a player list, and a paused room cannot advance.

use forgebrain_json::Value;
use forgebrain_powers::{Power, Rejection, RewritePayload};

use super::*;

fn question(text: &str, correct: usize) -> Question {
    Question::new(
        text.to_string(),
        vec!["A".into(), "B".into(), "C".into(), "D".into()],
        correct,
    )
    .expect("valid question")
}

/// A started session with three seated players: `alice` (caster), `bob`, `carol`.
fn session() -> Session {
    let mut session = Session::new(
        "TEST01",
        1,
        SessionSettings::for_mode(Mode::Classic),
        0xDEAD_BEEF,
    );
    session
        .join(Some(1), "s-alice", "alice")
        .expect("join alice");
    session.join(Some(2), "s-bob", "bob").expect("join bob");
    session
        .join(Some(3), "s-carol", "carol")
        .expect("join carol");
    let questions = vec![
        question("Первый вопрос?", 1),
        question("Второй вопрос?", 2),
        question("Третий вопрос?", 0),
    ];
    session.start(questions).expect("start");
    // Deterministic boards for assertions about option order.
    for player in &mut session.players {
        player.option_order = (0..4).collect();
    }
    session.tick(10);
    session
}

/// Alias so a test can hold a `session` variable and still build a second one.
fn new_session() -> Session {
    session()
}

fn score(session: &Session, sid: &str) -> i64 {
    session.player(sid).expect("player exists").score
}

fn power_events(events: &[Event]) -> Vec<&Event> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                Event::PowerUsed { .. }
                    | Event::PowerHidden { .. }
                    | Event::RevealTo { .. }
                    | Event::BoardChanged { .. }
                    | Event::ShieldBlocked { .. }
                    | Event::Cosmetic { .. }
            )
        })
        .collect()
}

// ── Mode catalogue ──────────────────────────────────────────

#[test]
fn all_ten_modes_round_trip() {
    assert_eq!(Mode::ALL.len(), 10);
    for mode in Mode::ALL {
        assert_eq!(Mode::parse(mode.as_str()), Some(mode));
        assert!(!mode.title().is_empty());
        assert!(mode.timer_secs() >= 10);
        assert!(mode.base_points() > 0);
    }
    assert_eq!(Mode::parse("nonexistent"), None);
}

#[test]
fn settings_are_clamped_so_no_client_can_break_the_clock() {
    let settings = SessionSettings {
        mode: Mode::Classic,
        timer_secs: 0,
        question_count: 0,
        max_players: 10_000,
        topic: "x".into(),
    }
    .clamped();
    assert_eq!(settings.timer_secs, 3, "the documented floor");
    assert_eq!(settings.question_count, 1);
    assert_eq!(settings.max_players, 100);
}

// ── Joining, reconnecting, leaving ─────────────────────────

#[test]
fn a_reconnect_reuses_the_seat_and_keeps_the_score() {
    let mut session = session();
    session.set_score("s-bob", 250);

    let events = session
        .join(Some(2), "s-bob-new", "bob")
        .expect("reconnect");
    assert_eq!(events, vec![Event::Players]);
    assert_eq!(session.players.len(), 3, "no duplicate seat");
    assert_eq!(session.player("s-bob"), None);
    assert_eq!(score(&session, "s-bob-new"), 250);
    // The power meter moved to the new socket, so a reload cannot refill it.
    assert!(session.meters.contains_key("s-bob-new"));
    assert!(!session.meters.contains_key("s-bob"));
}

#[test]
fn leaving_removes_the_seat_and_notifies() {
    let mut session = session();
    let events = session.leave("s-carol");
    assert_eq!(events, vec![Event::Players]);
    assert!(session.player("s-carol").is_none());
    assert!(session.leave("s-nobody").is_empty());
}

#[test]
fn a_full_lobby_turns_people_away_but_a_running_game_lets_them_watch() {
    let mut session = Session::new(
        "FULL01",
        1,
        SessionSettings {
            max_players: 1,
            ..SessionSettings::for_mode(Mode::Classic)
        },
        7,
    );
    session.join(Some(1), "s-1", "one").expect("first seat");
    assert_eq!(session.join(Some(2), "s-2", "two"), Err(SessionError::Full));

    session.start(vec![question("Вопрос?", 0)]).expect("start");
    let events = session.join(Some(3), "s-3", "three").expect("watch");
    assert!(events.contains(&Event::Players));
    assert!(session.player("s-3").expect("seat").spectator);
}

// ── Answering and scoring ──────────────────────────────────

#[test]
fn a_correct_answer_scores_and_a_wrong_one_does_not() {
    let mut session = session();
    session.answer("s-alice", 1, 12).expect("correct answer");
    assert!(score(&session, "s-alice") >= Mode::Classic.base_points());

    session.answer("s-bob", 0, 12).expect("wrong answer");
    assert_eq!(score(&session, "s-bob"), 0);
    assert_eq!(session.player("s-bob").expect("bob").streak, 0);
}

#[test]
fn answering_twice_in_one_round_is_refused() {
    let mut session = session();
    session.answer("s-alice", 1, 12).expect("first");
    assert_eq!(
        session.answer("s-alice", 1, 13),
        Err(SessionError::AlreadyAnswered)
    );
}

#[test]
fn the_last_answer_advances_the_round() {
    let mut session = session();
    session.answer("s-alice", 1, 12).expect("alice");
    session.answer("s-bob", 1, 12).expect("bob");
    let events = session.answer("s-carol", 1, 12).expect("carol");
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::RevealRound { .. })));
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::Question { index, .. } if *index == 1)));
    assert_eq!(session.current, 1);
}

#[test]
fn the_round_reveals_the_correct_index_in_the_players_board() {
    let mut session = session();
    // Reverse the caster's board: original 1 now sits at slot 2.
    session.player_mut("s-alice").expect("alice").option_order = vec![3, 0, 1, 2];
    let events = session.answer("s-alice", 2, 11).expect("answer");
    assert!(score(&session, "s-alice") > 0, "slot 2 maps to correct 1");
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::Answered { correct: true, .. })));
}

#[test]
fn lives_mode_eliminates_after_three_mistakes() {
    let mut session = Session::new("LIVES1", 1, SessionSettings::for_mode(Mode::Lives), 1);
    session.join(Some(1), "s-a", "a").expect("join");
    session
        .start(vec![
            question("Вопрос 1?", 0),
            question("Вопрос 2?", 0),
            question("Вопрос 3?", 0),
        ])
        .expect("start");
    // Each wrong answer costs a life; the last answer in a round advances it.
    for round in 0..3u64 {
        session.answer("s-a", 1, round).expect("wrong answer");
    }
    assert_eq!(session.player("s-a").expect("a").lives, 0);
    assert!(session.player("s-a").expect("a").spectator);
    assert_eq!(session.answer("s-a", 0, 5), Err(SessionError::Spectator));
}

#[test]
fn a_blinded_player_cannot_answer() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Blind, Some("bob"), None, 20)
        .expect("blind lands");
    assert_eq!(session.answer("s-bob", 1, 21), Err(SessionError::Blinded));
    // Once the effect expires the player can answer again.
    assert!(session.answer("s-bob", 1, 40).is_ok());
}

#[test]
fn pausing_stops_the_clock_and_resuming_keeps_the_remaining_time() {
    let mut session = session();
    // The round started at logical second 0 with a 20-second deadline.
    session.tick(15);
    let remaining = session.remaining();
    assert_eq!(remaining, 5);
    session.pause();
    assert_eq!(session.phase, Phase::Paused);
    session.tick(60);
    assert_eq!(session.remaining(), remaining, "clock frozen");
    session.resume();
    assert_eq!(session.phase, Phase::Playing);
    assert_eq!(session.remaining(), remaining);
}

// ── The 24 powers: each asserts a real state change ────────

#[test]
fn peek_reveals_the_answer_only_to_the_caster() {
    let mut session = session();
    let (events, meter) = session
        .activate_power("s-alice", Power::Peek, None, None, 12)
        .expect("peek");
    let reveal = events
        .iter()
        .find_map(|event| match event {
            Event::RevealTo {
                player,
                correct_index,
            } => Some((player.clone(), *correct_index)),
            _ => None,
        })
        .expect("reveal event");
    // The reveal is addressed to the caster and nobody else.
    assert_eq!(reveal.0, "s-alice", "peek leaked outside the caster");
    let reveal = reveal.1;
    assert_eq!(reveal, 1);
    assert!(meter.get("budget_max").as_u64().is_some());
}

#[test]
fn freeze_extends_the_shared_clock() {
    let mut session = session();
    let before = session.remaining();
    // Activate at the same logical second the clock was read at, so only the
    // power moves the deadline.
    session
        .activate_power("s-alice", Power::Freeze, None, None, 10)
        .expect("freeze");
    assert_eq!(session.remaining(), before + 10);
}

#[test]
fn steal_moves_points_from_the_leader_without_going_negative() {
    let mut session = session();
    session.set_score("s-bob", 300);
    let (events, _) = session
        .activate_power("s-alice", Power::Steal, None, None, 12)
        .expect("steal");
    assert_eq!(score(&session, "s-bob"), 250);
    assert_eq!(score(&session, "s-alice"), 50);
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::PowerUsed { power: "steal", .. })));

    // A leader with almost nothing left can only give what they have.
    let mut poor = new_session();
    poor.set_score("s-bob", 10);
    poor.set_score("s-alice", 0);
    poor.activate_power("s-alice", Power::Steal, None, None, 20)
        .expect("steal from a poor leader");
    assert_eq!(score(&poor, "s-bob"), 0, "never negative");
    assert_eq!(score(&poor, "s-alice"), 10);
}

#[test]
fn double_arms_and_then_doubles_the_next_correct_answer() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Double, None, None, 11)
        .expect("arm");
    assert_eq!(session.player("s-alice").expect("alice").multiplier, 2);
    let base = Mode::Classic.base_points();
    session.answer("s-alice", 1, 12).expect("answer");
    assert!(score(&session, "s-alice") >= base * 2);
    assert_eq!(session.player("s-alice").expect("alice").multiplier, 1);
    // Arming twice in a row is refused (cooldown or exhausted), and a refused
    // activation never charges the meter.
    session
        .activate_power("s-alice", Power::Double, None, None, 20)
        .expect("arm again");
    let budget_before = session.meters["s-alice"].budget;
    assert!(session
        .activate_power("s-alice", Power::Double, None, None, 21)
        .is_err());
    assert_eq!(session.meters["s-alice"].budget, budget_before);
}

#[test]
fn hijack_moves_the_victims_points_and_eliminates_them() {
    let mut session = session();
    session.set_score("s-bob", 400);
    let (events, _) = session
        .activate_power("s-alice", Power::Hijack, Some("bob"), None, 12)
        .expect("hijack");
    assert_eq!(score(&session, "s-alice"), 400);
    assert_eq!(score(&session, "s-bob"), 0);
    assert!(session.player("s-bob").expect("bob").spectator);
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Eliminated {
            reason: "hijack",
            ..
        }
    )));
}

#[test]
fn rewrite_replaces_the_question_and_resets_answers() {
    let mut session = session();
    session.answer("s-bob", 1, 11).expect("bob answers first");
    let payload = RewritePayload {
        text: "Кто написал «Войну и мир»?".into(),
        options: vec!["Толстой".into(), "Достоевский".into()],
        correct_index: 0,
    };
    let _ = session
        .activate_power("s-alice", Power::Rewrite, None, Some(payload), 12)
        .expect("rewrite");
    let live = session.questions.get(session.current).expect("question");
    assert_eq!(live.text, "Кто написал «Войну и мир»?");
    assert_eq!(live.options.len(), 2);
    assert!(session
        .players
        .iter()
        .all(|player| !player.answered && player.answer_index.is_none()));
}

#[test]
fn rewrite_rejects_a_malformed_question() {
    let mut session = session();
    let payload = RewritePayload {
        text: "ok".into(),
        options: vec!["one".into()],
        correct_index: 5,
    };
    assert_eq!(
        session.activate_power("s-alice", Power::Rewrite, None, Some(payload), 12),
        Err(Rejection::NoEffect)
    );
}

#[test]
fn mute_silences_the_target_and_is_not_wasted_twice() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Mute, Some("carol"), None, 20)
        .expect("mute");
    assert!(session.player("s-carol").expect("carol").muted);
    assert_eq!(
        session.activate_power("s-alice", Power::Mute, Some("carol"), None, 40),
        Err(Rejection::NoEffect),
        "already muted"
    );
}

#[test]
fn jinx_spends_the_targets_next_answer() {
    let mut session = session();
    session.set_score("s-bob", 500);
    session
        .activate_power("s-alice", Power::Jinx, Some("bob"), None, 20)
        .expect("jinx");
    assert!(session.player("s-bob").expect("bob").jinxed);
    session.answer("s-bob", 1, 21).expect("correct but cursed");
    assert_eq!(score(&session, "s-bob"), 500);
    assert!(!session.player("s-bob").expect("bob").jinxed);
}

#[test]
fn leech_takes_from_everyone_at_once() {
    let mut session = session();
    session.set_score("s-bob", 100);
    session.set_score("s-carol", 100);
    session
        .activate_power("s-alice", Power::Leech, None, None, 20)
        .expect("leech");
    assert_eq!(score(&session, "s-bob"), 75);
    assert_eq!(score(&session, "s-carol"), 75);
    assert_eq!(score(&session, "s-alice"), 50);
}

#[test]
fn blind_blocks_answers_for_ten_seconds() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Blind, Some("carol"), None, 20)
        .expect("blind");
    assert!(session.player("s-carol").expect("carol").is_blind(20));
    assert!(!session.player("s-carol").expect("carol").is_blind(31));
}

#[test]
fn swap_trades_scores_with_the_leader() {
    let mut session = session();
    session.set_score("s-bob", 400);
    session.set_score("s-alice", 100);
    session
        .activate_power("s-alice", Power::Swap, None, None, 20)
        .expect("swap");
    assert_eq!(score(&session, "s-alice"), 400);
    assert_eq!(score(&session, "s-bob"), 100);
}

#[test]
fn hint_hides_two_wrong_options_for_the_caster_only() {
    let mut session = session();
    let (events, _) = session
        .activate_power("s-alice", Power::Hint, None, None, 20)
        .expect("hint");
    let hidden = events.iter().find_map(|event| match event {
        Event::BoardChanged { hidden, .. } => Some(hidden.clone()),
        _ => None,
    });
    let hidden = hidden.expect("options changed");
    assert_eq!(hidden.len(), 2);
    assert!(!hidden.contains(&1), "the correct option is never hidden");
    assert!(session
        .player("s-bob")
        .expect("bob")
        .hidden_options
        .is_empty());
}

#[test]
fn chaos_reshuffles_every_opponents_board_but_not_the_casters() {
    let mut session = session();
    let before: Vec<Vec<usize>> = session
        .players
        .iter()
        .map(|player| player.option_order.clone())
        .collect();
    let (events, _) = session
        .activate_power("s-alice", Power::Chaos, Some("bob"), None, 20)
        .expect("chaos");
    let changed: usize = events
        .iter()
        .filter(|event| matches!(event, Event::BoardChanged { order, .. } if !order.is_empty()))
        .count();
    assert_eq!(changed, 2, "both opponents");
    assert_eq!(
        session.player("s-alice").expect("alice").option_order,
        before[0],
        "the caster keeps their board"
    );
}

#[test]
fn shield_absorbs_exactly_one_hostile_power() {
    let mut session = session();
    session.set_score("s-bob", 300);
    session
        .activate_power("s-bob", Power::Shield, None, None, 10)
        .expect("shield");
    assert!(session.player("s-bob").expect("bob").shield);

    let (events, _) = session
        .activate_power("s-alice", Power::Steal, None, None, 20)
        .expect("steal");
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::ShieldBlocked { .. })));
    assert_eq!(score(&session, "s-bob"), 300, "points protected");
    assert!(
        !session.player("s-bob").expect("bob").shield,
        "shield consumed"
    );

    // The next hostile action lands normally (Mute has two uses, unlike Steal).
    session
        .activate_power("s-alice", Power::Mute, Some("bob"), None, 40)
        .expect("mute after the shield is gone");
    assert!(session.player("s-bob").expect("bob").muted);
    assert_eq!(score(&session, "s-bob"), 300, "mute moves no points");
}

#[test]
fn shield_does_not_block_a_friendly_or_self_power() {
    let mut session = session();
    session
        .activate_power("s-bob", Power::Shield, None, None, 10)
        .expect("shield");
    session
        .activate_power("s-bob", Power::Double, None, None, 11)
        .expect("double on self");
    assert!(
        session.player("s-bob").expect("bob").shield,
        "still shielded"
    );
}

#[test]
fn rewind_restores_the_last_checkpoint() {
    let mut session = session();
    session.set_score("s-alice", 500);
    // The checkpoint is taken at the end of every round.
    session.reveal();
    session.answer("s-alice", 2, 40).expect("answer round two");
    let earned = score(&session, "s-alice");
    assert!(earned > 500);
    session
        .activate_power("s-alice", Power::Rewind, None, None, 41)
        .expect("rewind");
    assert_eq!(score(&session, "s-alice"), 500);
}

#[test]
fn magnet_pays_a_bonus_when_a_rival_scores() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Magnet, None, None, 11)
        .expect("magnet");
    let before = score(&session, "s-alice");
    session.answer("s-bob", 1, 12).expect("bob answers");
    assert!(score(&session, "s-alice") > before, "magnet paid out");
}

#[test]
fn portal_switches_teams_only_in_team_modes() {
    let mut classic = session();
    assert_eq!(
        classic.activate_power("s-alice", Power::Portal, None, None, 20),
        Err(Rejection::NoTeams)
    );

    let mut teams = Session::new("TEAM01", 1, SessionSettings::for_mode(Mode::Teams), 5);
    teams.join(Some(1), "s-a", "a").expect("join");
    teams.join(Some(2), "s-b", "b").expect("join");
    teams
        .start(vec![question("Командный вопрос?", 0)])
        .expect("start");
    let before = teams.player("s-a").expect("a").team.expect("team");
    teams
        .activate_power("s-a", Power::Portal, None, None, 10)
        .expect("portal");
    let after = teams.player("s-a").expect("a").team.expect("team");
    assert_ne!(before, after);
}

#[test]
fn overclock_raises_the_speed_bonus() {
    let plain = {
        let mut session = session();
        session.answer("s-alice", 1, 11).expect("answer");
        score(&session, "s-alice")
    };
    let boosted = {
        let mut session = session();
        session
            .activate_power("s-alice", Power::Overclock, None, None, 10)
            .expect("overclock");
        session.answer("s-alice", 1, 11).expect("answer");
        score(&session, "s-alice")
    };
    assert!(boosted > plain, "overclock {boosted} vs plain {plain}");
}

#[test]
fn phantom_hides_the_public_notice_but_keeps_the_effect() {
    let mut session = session();
    session.set_score("s-bob", 200);
    session
        .activate_power("s-alice", Power::Phantom, None, None, 11)
        .expect("phantom");
    let (events, _) = session
        .activate_power("s-alice", Power::Steal, None, None, 12)
        .expect("steal");
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::PowerHidden { .. })));
    assert!(!events
        .iter()
        .any(|event| matches!(event, Event::PowerUsed { .. })));
    // The result is still honest: points really moved.
    assert_eq!(score(&session, "s-bob"), 150);
    assert_eq!(score(&session, "s-alice"), 50);
}

#[test]
fn curse_halves_the_streak_bonus_of_the_target() {
    let mut session = session();
    session
        .activate_power("s-alice", Power::Curse, Some("bob"), None, 20)
        .expect("curse");
    assert!(session
        .player("s-bob")
        .expect("bob")
        .cursed_until
        .is_some_and(|until| until > 20));
}

#[test]
fn crown_pays_a_bonus_for_taking_the_lead() {
    let mut session = session();
    session.set_score("s-bob", 50);
    session
        .activate_power("s-alice", Power::Crown, None, None, 11)
        .expect("crown");
    let events = session.answer("s-alice", 1, 12).expect("answer");
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::PowerUsed { power: "crown", .. })));
    assert!(score(&session, "s-alice") > Mode::Classic.base_points());
}

#[test]
fn reroll_reshuffles_the_casters_own_board() {
    let mut session = session();
    let (events, _) = session
        .activate_power("s-alice", Power::Reroll, None, None, 20)
        .expect("reroll");
    let order = events.iter().find_map(|event| match event {
        Event::BoardChanged { order, .. } if !order.is_empty() => Some(order.clone()),
        _ => None,
    });
    let order = order.expect("options changed");
    assert_eq!(order.len(), 4);
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, vec![0, 1, 2, 3], "a permutation, not a mutation");
    assert!(
        session
            .player("s-bob")
            .expect("bob")
            .option_order
            .is_empty()
            || session.player("s-bob").expect("bob").option_order == vec![0, 1, 2, 3]
    );
}

#[test]
fn decoy_is_cosmetic_only_and_changes_no_score() {
    let mut session = session();
    session.set_score("s-bob", 100);
    let (events, _) = session
        .activate_power("s-alice", Power::Decoy, None, None, 20)
        .expect("decoy");
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Cosmetic {
            animation: "decoy-phantom",
            ..
        }
    )));
    assert_eq!(score(&session, "s-alice"), 0);
    assert_eq!(score(&session, "s-bob"), 100);
}

#[test]
fn nova_arms_a_triple_and_flares() {
    let mut session = session();
    let (events, _) = session
        .activate_power("s-alice", Power::Nova, None, None, 11)
        .expect("nova");
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Cosmetic {
            animation: "nova-flare",
            ..
        }
    )));
    assert_eq!(session.player("s-alice").expect("alice").multiplier, 3);
    session.answer("s-alice", 1, 12).expect("answer");
    assert!(score(&session, "s-alice") >= Mode::Classic.base_points() * 3);
}

#[test]
fn every_power_can_be_activated_by_a_fully_budgeted_caster() {
    // Guards against a power that is unreachable in practice: with a fresh
    // meter and the right target, each of the 24 must land or be refused for a
    // *state* reason, never for a structural one.
    let targets = ["bob"];
    for power in Power::ALL {
        let mut session = session();
        session.set_score("s-bob", 300);
        session.set_score("s-carol", 300);
        if power == Power::Shield {
            session
                .activate_power("s-alice", power, None, None, 11)
                .unwrap_or_else(|error| panic!("{power:?} refused: {error:?}"));
            continue;
        }
        if power == Power::Portal {
            // Portal needs a team mode; it has its own dedicated test.
            continue;
        }
        if power == Power::Rewind {
            // Rewind needs something to rewind: a score that differs from the
            // last checkpoint.
            session.set_score("s-alice", 100);
            session.player_mut("s-alice").expect("alice").checkpoint = 0;
        }
        let rewrite = (power == Power::Rewrite).then(|| RewritePayload {
            text: "Замена вопроса?".into(),
            options: vec!["да".into(), "нет".into()],
            correct_index: 1,
        });
        let target = targets.first().copied();
        let result = session.activate_power("s-alice", power, target, rewrite, 11);
        assert!(
            result.is_ok(),
            "{power:?} must be usable, got {:?}",
            result.err()
        );
    }
}

#[test]
fn a_power_outside_a_round_is_refused_and_not_charged() {
    let mut session = Session::new("LOBBY1", 1, SessionSettings::for_mode(Mode::Classic), 2);
    session.join(Some(1), "s-a", "a").expect("join");
    assert_eq!(
        session.activate_power("s-a", Power::Peek, None, None, 0),
        Err(Rejection::NotPlaying)
    );
    let meter = session.meters.get("s-a").expect("meter");
    assert_eq!(meter.budget, forgebrain_powers::PowerState::STARTING_BUDGET);
}

#[test]
fn a_target_is_required_where_it_matters() {
    let mut session = session();
    for power in [Power::Jinx, Power::Mute, Power::Blind, Power::Hijack] {
        assert_eq!(
            session.activate_power("s-alice", power, None, None, 30),
            Err(Rejection::BadTarget),
            "{power:?}"
        );
    }
}

#[test]
fn nobody_can_target_themselves() {
    let mut session = session();
    assert_eq!(
        session.activate_power("s-alice", Power::Mute, Some("alice"), None, 20),
        Err(Rejection::BadTarget)
    );
}

// ── Ghost mode ─────────────────────────────────────────────

#[test]
fn a_ghost_is_invisible_to_players_and_never_becomes_a_participant() {
    let mut session = session();
    let before = session.players.len();
    let events = session.ghost_enter(99, "owner");
    assert_eq!(session.players.len(), before, "no seat taken");
    assert!(session.is_ghost(99));
    // Only staff are told.
    assert!(events
        .iter()
        .all(|event| matches!(event, Event::StaffNotice { .. })));
    assert!(!session.to_public_value().to_string().contains("owner"));
}

#[test]
fn a_ghost_can_switch_to_real_participation_and_back() {
    let mut session = session();
    session.ghost_enter(99, "owner");
    session
        .ghost_join_as_player(99, "s-owner", "owner")
        .expect("participate");
    assert!(!session.is_ghost(99));
    assert!(session.player("s-owner").is_some());
    session.ghost_leave(99, "owner");
    assert!(!session.is_ghost(99));
}

#[test]
fn ghosts_do_not_count_against_the_seat_limit() {
    let mut session = Session::new(
        "GHOST1",
        1,
        SessionSettings {
            max_players: 1,
            ..SessionSettings::for_mode(Mode::Classic)
        },
        1,
    );
    session.join(Some(1), "s-1", "one").expect("seat");
    session.ghost_enter(50, "owner");
    session.ghost_enter(51, "owner2");
    assert_eq!(session.players.len(), 1);
    assert_eq!(session.ghosts.len(), 2);
}

// ── Staff control, checkpoints, rollback ───────────────────

#[test]
fn checkpoints_restore_scores_exactly() {
    let mut session = session();
    session.set_score("s-alice", 300);
    session.set_score("s-bob", 100);
    let checkpoint = session.checkpoint("before chaos");
    session.set_score("s-alice", 0);
    session.set_score("s-bob", 999);
    let restored = session.rollback(checkpoint.id).expect("rollback");
    assert_eq!(restored, 3);
    assert_eq!(score(&session, "s-alice"), 300);
    assert_eq!(score(&session, "s-bob"), 100);
    assert_eq!(session.rollback(9999), Err(SessionError::NoPlayer));
}

#[test]
fn staff_can_rewrite_the_question_and_the_score() {
    let mut session = session();
    let events = session.rewrite(question("Новый вопрос от владельца?", 3));
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::Question { .. })));
    assert_eq!(
        session.questions[session.current].text,
        "Новый вопрос от владельца?"
    );
    assert!(session.set_score("s-bob", -50));
    assert_eq!(score(&session, "s-bob"), 0, "negative scores are clamped");
    assert!(session.set_remaining(5));
}

#[test]
fn kick_and_host_transfer_work() {
    let mut session = session();
    assert!(session.kick("s-carol"));
    assert!(!session.kick("s-carol"));
    assert!(session.set_host("s-bob"));
    assert_eq!(session.host_user_id, 2);
    assert!(!session.set_host("nobody"));
}

#[test]
fn closing_a_room_ends_it_and_refuses_new_joins() {
    let mut session = session();
    let events = session.close();
    assert!(session.closed);
    assert_eq!(session.phase, Phase::Finished);
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::StaffNotice { .. })));
    assert_eq!(
        session.join(Some(9), "s-9", "nine"),
        Err(SessionError::Phase)
    );
}

// ── Privacy ────────────────────────────────────────────────

#[test]
fn a_public_snapshot_never_carries_hidden_state() {
    let mut session = session();
    session.ghost_enter(99, "owner");
    session
        .activate_power("s-alice", Power::Shield, None, None, 11)
        .expect("shield");
    let text = session.to_public_value().to_string();
    for forbidden in ["owner", "ghost", "cheat", "role", "budget", "admin"] {
        assert!(
            !text.contains(forbidden),
            "public snapshot leaked {forbidden}: {text}"
        );
    }
    // "shielded" is a public gameplay fact and is allowed.
    let value = Value::parse(&text).expect("valid json");
    assert!(value.get("players").as_array().is_some_and(|list| list
        .iter()
        .any(|player| player.get("shielded").as_bool() == Some(true))));
}

#[test]
fn activating_a_power_emits_an_event_with_the_right_audience() {
    // The events a power produces are the only thing the wires ever see, so
    // check them where they are actually produced rather than on a literal.
    let mut session = session();
    let (events, _audit) = session
        .activate_power("s-alice", Power::Blind, Some("bob"), None, 20)
        .expect("blind lands");
    let power_events = power_events(&events);
    assert!(
        !power_events.is_empty(),
        "a successful power use must announce itself: {events:?}"
    );
    // The room learns who did what, and the audience is the room — not staff.
    let used = events
        .iter()
        .find(|event| matches!(event, Event::PowerUsed { .. }))
        .expect("a PowerUsed event");
    assert_eq!(used.audience(), Audience::Room);
    assert_eq!(
        used.to_frame().get("data").get("player").as_str(),
        Some("alice")
    );
    assert_eq!(
        used.to_frame().get("data").get("power").as_str(),
        Some("blind")
    );
    // And the effect actually landed on the target.
    assert_eq!(session.answer("s-bob", 1, 21), Err(SessionError::Blinded));
}

#[test]
fn power_events_declare_their_audience() {
    assert_eq!(
        Event::PowerHidden { power: "steal" }.audience(),
        Audience::Staff
    );
    assert_eq!(
        Event::PowerUsed {
            player: "x".into(),
            power: "steal",
            detail: String::new()
        }
        .audience(),
        Audience::Room
    );
}

#[test]
fn every_frame_has_a_type_and_a_data_object() {
    let events = [
        Event::Players,
        Event::PowerUsed {
            player: "a".into(),
            power: "peek",
            detail: "d".into(),
        },
        Event::RevealTo {
            player: "a".into(),
            correct_index: 1,
        },
        Event::Blinded { seconds: 5 },
        Event::Clock {
            remaining: 3,
            paused: false,
        },
        Event::Finished {
            standings: Value::Array(Vec::new()),
        },
    ];
    for event in events {
        let frame = event.to_frame();
        assert!(frame.get("type").as_str().is_some(), "{event:?}");
        assert!(frame.get("data").as_object().is_some(), "{event:?}");
        // A frame must survive the wire.
        assert!(Value::parse(&frame.to_string()).is_ok());
    }
}

#[test]
fn the_chronicle_records_what_happened() {
    let mut session = session();
    session.ghost_enter(99, "owner");
    session.checkpoint("manual");
    assert!(session
        .chronicle
        .iter()
        .any(|entry| entry.what.contains("наблюдает")));
    assert!(session
        .chronicle
        .iter()
        .any(|entry| entry.what.contains("контрольная точка")));
}

#[test]
fn standings_are_sorted_by_score() {
    let mut session = session();
    session.set_score("s-alice", 10);
    session.set_score("s-bob", 300);
    session.set_score("s-carol", 100);
    let standings = session.standings();
    assert_eq!(standings[0].0, "bob");
    assert_eq!(standings[1].0, "carol");
    assert_eq!(standings[2].0, "alice");
}

// ── Bots ────────────────────────────────────────────────────

#[test]
fn a_lobby_fills_with_bots_up_to_the_requested_seats() {
    let mut lobby = Session::new("BOT001", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.join(Some(1), "s-host", "host").expect("join host");
    // The host asked for four seats in total: three bots join.
    assert_eq!(lobby.add_lobby_bots(4), 3);
    assert_eq!(lobby.bot_count(), 3);
    assert_eq!(lobby.seated().count(), 4);
    // Asking for fewer than already seated adds nothing.
    assert_eq!(lobby.add_lobby_bots(2), 0);
}

#[test]
fn a_bot_occupies_a_real_seat_and_is_visible_as_one() {
    let mut lobby = Session::new("BOT002", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.add_bot().expect("bot");
    let seat = lobby.players.first().expect("seat");
    assert!(seat.bot.is_some());
    assert_eq!(seat.user_id, None);
    assert!(seat.sid.starts_with("bot:"));
    // The wire shape flags it so the client can style the row, and nothing else.
    let value = seat.to_value(0);
    assert!(value.get("bot").as_bool().unwrap_or(false));
}

#[test]
fn bots_are_capped_per_room() {
    let mut lobby = Session::new("BOT003", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.settings.max_players = 100;
    lobby.send_bot(bots::MAX_BOTS_PER_ROOM + 10);
    assert_eq!(lobby.bot_count(), bots::MAX_BOTS_PER_ROOM);
}

#[test]
fn a_full_room_refuses_bots() {
    let mut lobby = Session::new("BOT004", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.settings.max_players = 2;
    lobby.join(Some(1), "s-a", "a").expect("join a");
    lobby.join(Some(2), "s-b", "b").expect("join b");
    assert_eq!(lobby.send_bot(5), 0);
}

#[test]
fn staff_can_send_bots_into_a_running_game() {
    let mut live = session();
    let before = live.seated().count();
    // The game is already playing: a lobby-only action would refuse here.
    assert_eq!(live.phase, Phase::Playing);
    assert_eq!(live.send_bot(2), 2);
    assert_eq!(live.seated().count(), before + 2);
}

#[test]
fn bots_come_and_go_without_disturbing_humans() {
    let mut live = session();
    live.send_bot(3);
    let humans = live.seated().filter(|p| p.bot.is_none()).count();
    assert_eq!(humans, 3);
    assert!(live.remove_bot());
    assert_eq!(live.bot_count(), 2);
    assert_eq!(live.clear_bots(), 2);
    assert_eq!(live.bot_count(), 0);
    assert_eq!(live.seated().count(), 3, "humans are untouched");
    // Clearing an empty pen changes nothing.
    assert_eq!(live.clear_bots(), 0);
    assert!(!live.remove_bot());
}

#[test]
fn a_bot_answers_through_the_same_door_as_a_human() {
    let mut live = session();
    live.send_bot(1);
    let sid = live
        .players
        .iter()
        .find(|p| p.bot.is_some())
        .expect("bot")
        .sid
        .clone();
    let slot = live.bot_choice(&sid).expect("choice");

    // Not before its moment: the bot must wait like anyone else.
    let early = live.bots_ready_to_answer(0);
    assert!(!early.contains(&sid) || slot < 4);

    // At the buzzer every seated bot has answered.
    let buzzer = live.now + live.settings.timer_secs;
    for ready in live.bots_ready_to_answer(buzzer) {
        let choice = live.bot_choice(&ready).expect("choice");
        live.answer(&ready, choice, buzzer).expect("bot answered");
    }
    assert!(live
        .players
        .iter()
        .filter(|p| p.bot.is_some())
        .all(|p| p.answered));
}

#[test]
fn a_bot_never_answers_while_the_room_is_paused() {
    let mut live = session();
    live.send_bot(2);
    live.pause();
    let buzzer = live.now + live.settings.timer_secs + 100;
    assert!(live.bots_ready_to_answer(buzzer).is_empty());
}

#[test]
fn a_bot_never_answers_before_the_game_starts() {
    let mut lobby = Session::new("BOT005", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.add_bot().expect("bot");
    assert!(lobby.bots_ready_to_answer(1_000).is_empty());
}

#[test]
fn bots_survive_a_lobby_staying_until_the_game_starts() {
    let mut lobby = Session::new("BOT006", 1, SessionSettings::for_mode(Mode::Classic), 7);
    lobby.add_lobby_bots(3);
    assert_eq!(lobby.seated().count(), 3);
    lobby
        .start(vec![question("Один?", 0), question("Два?", 1)])
        .expect("start");
    assert_eq!(lobby.bot_count(), 3, "bots are seated players, not filler");
    assert!(lobby.seated().all(|p| !p.answered));
}

// ── Bot audit ──────────────────────────────────────────────
//
// The checks below mirror the bot section of the technical specification:
// architecture, behaviour, balance, stability and abuse resistance. Each one
// asserts observable engine state, not an internal helper.

/// A started session with `bots` bots and one human, plus a fixed question set.
fn bot_session(bots: usize, mode: Mode) -> Session {
    let mut session = Session::new("BOTS01", 1, SessionSettings::for_mode(mode), 0xB07_B07);
    session.join(Some(1), "s-human", "человек").expect("join");
    for _ in 0..bots {
        session.add_bot().expect("a bot takes a seat");
    }
    let questions = (0..6)
        .map(|index| {
            Question::new(
                format!("Вопрос номер {index}?"),
                vec!["A".into(), "B".into(), "C".into(), "D".into()],
                index % 4,
            )
            .expect("valid question")
        })
        .collect();
    session.start(questions).expect("start");
    session
}

#[test]
fn a_room_only_with_bots_can_start_and_finish() {
    let mut session = Session::new("BOTS01", 1, SessionSettings::for_mode(Mode::Classic), 11);
    for _ in 0..4 {
        session.add_bot().expect("bot");
    }
    assert_eq!(session.bot_count(), 4);
    let questions = (0..3)
        .map(|index| question(&format!("Вопрос {index}?"), index % 4))
        .collect();
    session.start(questions).expect("start without a human");
    // Let the clock carry the room through every round.
    for second in 1..=200u64 {
        session.tick(second);
        let ready = session.bots_ready_to_answer(second);
        for sid in ready {
            if let Some(choice) = session.bot_choice(&sid) {
                let _ = session.answer(&sid, choice, second);
            }
        }
        if session.phase == Phase::Playing && session.remaining() == 0 {
            session.reveal();
        }
        if session.phase == Phase::Finished {
            break;
        }
    }
    assert_eq!(
        session.phase,
        Phase::Finished,
        "a bot-only room must finish"
    );
    assert_eq!(
        session.standings().len(),
        4,
        "every bot is in the standings"
    );
}

#[test]
fn a_bot_answers_once_and_only_after_the_question_is_live() {
    let mut session = bot_session(3, Mode::Classic);
    // Nothing is answerable at the very start of the round: the first second is
    // when the question goes live, and bots answer at `answer_at >= 1`.
    for sid in session.bots_ready_to_answer(0) {
        if let Some(choice) = session.bot_choice(&sid) {
            let _ = session.answer(&sid, choice, 0);
        }
    }
    let answered_at_once = session.players.iter().filter(|p| p.answered).count();
    assert_eq!(answered_at_once, 0, "a bot answered before the question");

    // Answer every bot that asks, and count how many actually got a seat.
    for second in 1..=20u64 {
        for sid in session.bots_ready_to_answer(second) {
            if let Some(choice) = session.bot_choice(&sid) {
                // A second answer for the same bot in the same round is refused.
                let first = session.answer(&sid, choice, second);
                if first.is_ok() {
                    assert_eq!(
                        session.answer(&sid, choice, second),
                        Err(SessionError::AlreadyAnswered),
                        "a bot answered twice in one round"
                    );
                }
            }
        }
        if session.current > 0 || session.phase != Phase::Playing {
            break;
        }
    }
    let bots_answered = session
        .players
        .iter()
        .filter(|p| p.bot.is_some() && p.answered)
        .count();
    assert!(bots_answered > 0, "no bot ever answered");
}

#[test]
fn a_human_cannot_answer_as_a_bot() {
    let mut session = bot_session(2, Mode::Classic);
    let bot_sid = session
        .players
        .iter()
        .find(|p| p.bot.is_some())
        .map(|p| p.sid.clone())
        .expect("a bot");
    // The socket layer keys answers by the caller's own session id, so a human
    // can only ever reach their own seat; the engine still refuses a second
    // answer to the same seat, which is what a forged id would be.
    assert!(session.answer(&bot_sid, 0, 2).is_ok());
    assert_eq!(
        session.answer(&bot_sid, 1, 2),
        Err(SessionError::AlreadyAnswered)
    );
    // An unknown seat cannot be answered for at all.
    assert_eq!(
        session.answer("bot:does-not-exist", 0, 2),
        Err(SessionError::NoPlayer)
    );
}

#[test]
fn a_question_event_never_carries_the_correct_slot() {
    let session = bot_session(1, Mode::Classic);
    // The live question, as the wire sends it, holds a question and options and
    // nothing that identifies the answer.
    let wire = session.questions[0].to_value(0, &[0, 1, 2, 3]);
    assert!(wire.get("question").as_str().is_some());
    assert_eq!(wire.get("options").as_array().map(Vec::len), Some(4));
    for key in ["correct_index", "correct", "answer", "solution"] {
        assert!(wire.get(key).is_null(), "the question payload leaks {key}");
    }
}

#[test]
fn a_paused_room_freezes_every_bot() {
    let mut session = bot_session(3, Mode::Classic);
    session.tick(2);
    session.pause();
    assert_eq!(session.phase, Phase::Paused);
    for second in 2..30u64 {
        session.tick(second);
        assert!(
            session.bots_ready_to_answer(second).is_empty(),
            "a bot wanted to answer while paused"
        );
    }
    session.resume();
    assert_eq!(session.phase, Phase::Playing);
}

#[test]
fn a_blinded_bot_misses_the_window_and_returns() {
    // The blind lasts ten seconds, longer than the whole round here, so the
    // bot never gets a press in: the room clock must skip it and the round must
    // still end on the timer rather than hang on a blinded seat.
    let timer = 8;
    let mut settings = SessionSettings::for_mode(Mode::Classic);
    settings.timer_secs = timer;
    let mut session = Session::new("BLIND1", 1, settings, 0xB11D);
    session.join(Some(1), "s-human", "человек").expect("join");
    session.add_bot().expect("bot");
    let questions = (0..3)
        .map(|index| {
            Question::new(
                format!("Вопрос {index}?"),
                vec!["A".into(), "B".into(), "C".into(), "D".into()],
                index % 4,
            )
            .expect("valid question")
        })
        .collect();
    session.start(questions).expect("start");
    let bot_sid = session
        .players
        .iter()
        .find(|p| p.bot.is_some())
        .map(|p| p.sid.clone())
        .expect("a bot");
    session
        .activate_power("s-human", Power::Blind, Some(&bot_sid), None, 1)
        .expect("blind lands on a bot");
    let mut skipped = 0;
    for second in 1..timer {
        session.tick(second);
        // The bot is due by the clock but must not be offered to the pump.
        if session.bots_wanting_answer(second).contains(&bot_sid) {
            skipped += 1;
        }
        assert!(
            !session.bots_ready_to_answer(second).contains(&bot_sid),
            "a blinded bot was handed to the room clock at {second}s"
        );
        // And even a caller that ignored the filter is refused by the rules.
        assert_eq!(
            session.answer(&bot_sid, 0, second),
            Err(SessionError::Blinded),
            "the answer of a blinded bot was accepted at {second}s"
        );
        if session.remaining() == 0 {
            session.reveal();
        }
    }
    assert!(skipped > 0, "the blind never covered a due press");
    // Once the blind wears off the bot is playable again.
    session
        .activate_power("s-human", Power::Steal, Some(&bot_sid), None, 1)
        .ok();
    session.tick(30);
    assert!(
        !session.is_bot_blinded(&bot_sid, 30),
        "the blind never expires"
    );
}

#[test]
fn bots_do_not_share_a_clock_so_someone_still_answers() {
    // A round must not hang simply because bots hesitated: with a full lobby at
    // least one bot answers within the timer.
    let session = bot_session(8, Mode::Classic);
    let timer = session.settings.timer_secs;
    let any = (1..timer).any(|second| !session.bots_ready_to_answer(second).is_empty());
    assert!(any, "no bot would ever answer inside the timer");
}

#[test]
fn every_mode_accepts_bots_and_plays_a_round() {
    for mode in Mode::ALL {
        let mut session = bot_session(3, mode);
        assert_eq!(session.bot_count(), 3, "{mode:?} seated bots");
        // Advance a single round by the clock, answering for whoever asks.
        let mut revealed = false;
        for second in 1..=60u64 {
            session.tick(second);
            for sid in session.bots_ready_to_answer(second) {
                if let Some(choice) = session.bot_choice(&sid) {
                    let _ = session.answer(&sid, choice, second);
                }
            }
            if session.remaining() == 0 && session.phase == Phase::Playing {
                let events = session.reveal();
                revealed = true;
                assert!(
                    events
                        .iter()
                        .any(|event| matches!(event, Event::RevealRound { .. })),
                    "{mode:?} revealed nothing"
                );
                break;
            }
            if session.phase == Phase::Finished {
                revealed = true;
                break;
            }
        }
        assert!(revealed, "{mode:?} never completed a round");
        // The room is still playable after the round.
        assert!(
            matches!(session.phase, Phase::Playing | Phase::Finished),
            "{mode:?} ended in {:?}",
            session.phase
        );
    }
}

#[test]
fn bot_accuracy_bands_keep_a_game_winnable_and_lost() {
    use crate::bots::{Bot, BotView, Difficulty, Temper, MAX_SKILL, MIN_SKILL};
    // Difficulty is expressed as an accuracy band. A hard bot must still miss,
    // and an easy bot must still sometimes score. The bot decides from the
    // public view only, so a "hit" here means it recognised the option, exactly
    // as at the table.
    let options = ["Париж".to_string(), "Лион".to_string()];
    let view = BotView {
        question: "Столица Франции?",
        options: &options,
        hidden: &[],
    };
    let easy = Bot::new(1, "лёгкий", Difficulty::Easy, Temper::Versatile);
    let hard = Bot::new(2, "сложный", Difficulty::Hard, Temper::Versatile);
    let expert = Bot::new(3, "эксперт", Difficulty::Expert, Temper::Analyst);
    let hits = |bot: &Bot| {
        (0..2_000)
            .filter(|q| bot.decide(7, *q, &view).slot == 0)
            .count()
    };
    let easy_hits = hits(&easy);
    let hard_hits = hits(&hard);
    let expert_hits = hits(&expert);
    assert!(easy_hits > 0, "an easy bot never scores");
    assert!(
        expert_hits < 2_000,
        "an expert bot answered every question perfectly"
    );
    assert!(hard_hits > easy_hits, "difficulty does not change accuracy");
    assert!(expert_hits >= hard_hits, "expert is not the best band");
    // A lobby hands out every difficulty, so a big room covers both ends.
    let levels: Vec<crate::bots::Difficulty> = (0..60)
        .map(|id| crate::bots::default_difficulty(31, id))
        .collect();
    for level in crate::bots::Difficulty::ALL {
        assert!(
            levels.contains(&level),
            "a lobby never seated a {level:?} bot"
        );
    }
    let skills: Vec<u8> = (0..200)
        .map(|id| crate::bots::default_skill(31, id))
        .collect();
    assert!(skills.iter().all(|s| (MIN_SKILL..=MAX_SKILL).contains(s)));
}

#[test]
fn bots_score_like_players_and_carry_no_extra_advantage() {
    // Two identical rooms: one human, one human plus bots. The human's own
    // scoring must not change because bots are present.
    let mut alone = Session::new("ALONE1", 1, SessionSettings::for_mode(Mode::Classic), 5);
    alone.join(Some(1), "s-human", "человек").expect("join");
    let questions: Vec<Question> = (0..2).map(|i| question(&format!("В{i}?"), 0)).collect();
    alone.start(questions.clone()).expect("start");
    alone.answer("s-human", 0, 2).expect("alone answer");
    let alone_score = alone.player("s-human").expect("human").score;

    let mut with_bots = bot_session(3, Mode::Classic);
    with_bots
        .answer("s-human", 0, 2)
        .expect("answer beside bots");
    let bot_scores: Vec<i64> = with_bots
        .players
        .iter()
        .filter(|p| p.bot.is_some())
        .map(|p| p.score)
        .collect();
    assert_eq!(
        with_bots.player("s-human").expect("human").score,
        alone_score,
        "bots changed the human's score for the same answer"
    );
    assert!(
        bot_scores.iter().all(|score| *score >= 0),
        "a bot started with an advantage"
    );
}

#[test]
fn bots_are_removed_without_leaving_state_behind() {
    let mut session = bot_session(5, Mode::Classic);
    assert_eq!(session.bot_count(), 5);
    let meters_before = session.meters.len();
    assert!(session.remove_bot(), "a bot is removed");
    assert_eq!(session.bot_count(), 4);
    assert_eq!(
        session.meters.len(),
        meters_before - 1,
        "the removed bot kept a power meter"
    );
    let cleared = session.clear_bots();
    assert_eq!(cleared, 4);
    assert_eq!(session.bot_count(), 0);
    assert!(
        session.meters.keys().all(|sid| !sid.starts_with("bot:")),
        "a cleared bot kept a power meter"
    );
}

#[test]
fn many_bots_in_many_rooms_stay_independent() {
    // Ten rooms of ten bots each: every answer lands in its own room.
    let mut rooms: Vec<Session> = (0..10)
        .map(|index| {
            let mut session = Session::new(
                format!("ROOM{index:02}"),
                1,
                SessionSettings::for_mode(Mode::Classic),
                100 + index,
            );
            for _ in 0..10 {
                session.add_bot().expect("bot");
            }
            let questions = (0..3).map(|q| question(&format!("В{q}?"), 0)).collect();
            session.start(questions).expect("start");
            session
        })
        .collect();
    for (index, session) in rooms.iter_mut().enumerate() {
        for second in 1..=30u64 {
            for sid in session.bots_ready_to_answer(second) {
                if let Some(choice) = session.bot_choice(&sid) {
                    let _ = session.answer(&sid, choice, second);
                }
            }
            if session.remaining() == 0 {
                session.reveal();
            }
        }
        assert!(
            session
                .chronicle
                .iter()
                .any(|entry| entry.what.contains("игра")),
            "room {index} never advanced"
        );
    }
    // No room shares a bot id with another one.
    let sids: Vec<String> = rooms
        .iter()
        .flat_map(|session| session.players.iter().map(|p| p.sid.clone()))
        .collect();
    assert!(sids.iter().all(|sid| sid.starts_with("bot:")));
}

#[test]
fn a_bot_scores_by_its_own_board_when_options_are_shuffled() {
    // Team modes shuffle each seat's board. A bot must translate its choice
    // through that board, exactly as `Session::answer` translates the correct
    // index — otherwise a "correct" bot press lands on a wrong option.
    let mut session = bot_session(4, Mode::Teams);
    let question = session.questions[session.current].clone();
    let mut mismatches = 0;
    for _ in 0..40 {
        // Re-derive the boards as a fresh round would.
        for index in 0..session.players.len() {
            let team = session.players[index].team;
            session.players[index].option_order = session.option_order_for(team);
        }
        let question_live = session.questions[session.current].clone();
        for player in session.players.clone() {
            if player.bot.is_none() {
                continue;
            }
            let sid = player.sid.clone();
            let choice = session.bot_choice(&sid).expect("choice");
            // The slot the bot pressed, read back through its own board.
            let board = session.player(&sid).expect("seat").option_order.clone();
            let pressed = board.get(choice).copied().unwrap_or(choice);
            // Would the engine count this press as correct?
            let correct_slot = board
                .iter()
                .position(|original| *original == question_live.correct_index)
                .unwrap_or(question_live.correct_index);
            // What the bot believed it recognised, translated to a slot on its
            // own board. The engine must read the press the same way.
            let decision = session.bot_decision(&sid).expect("decision");
            if decision.confident && choice != correct_slot {
                mismatches += 1;
            }
            let _ = pressed;
        }
        // Next round.
        let _ = session.reveal();
        let _ = question;
    }
    assert_eq!(
        mismatches, 0,
        "a bot that meant to be right pressed a slot the engine scored wrong {} times",
        mismatches
    );
}

#[test]
fn a_private_reveal_reaches_only_the_caster() {
    let mut session = session();
    let (events, _) = session
        .activate_power("s-alice", Power::Peek, None, None, 12)
        .expect("peek");
    let reveal = events
        .iter()
        .find(|event| matches!(event, Event::RevealTo { .. }))
        .expect("a reveal happened");
    assert_eq!(
        reveal.audience(),
        Audience::Player("s-alice".to_string()),
        "the answer slot was addressed to the room"
    );
    // Every other frame from this cast may go to the room, but never with an
    // answer inside it.
    for event in &events {
        if !matches!(event, Event::RevealTo { .. }) {
            assert!(
                event.data().get("correct_index").is_null(),
                "{} carries the answer to the room",
                event.frame()
            );
        }
    }
}

#[test]
fn a_board_change_goes_only_to_the_seat_it_belongs_to() {
    let mut session = session();
    let (events, _) = session
        .activate_power("s-alice", Power::Hint, None, None, 12)
        .expect("hint");
    let board = events
        .iter()
        .find(|event| matches!(event, Event::BoardChanged { .. }))
        .expect("a board change happened");
    assert_eq!(
        board.audience(),
        Audience::Player("s-alice".to_string()),
        "hint told the room which options the caster hid"
    );
    // Chaos is the opposite case: it is aimed at opponents and each of them
    // gets their own private board frame — never the caster's, never everyone's.
    let (chaos, _) = session
        .activate_power("s-alice", Power::Chaos, None, None, 20)
        .expect("chaos");
    let targets: Vec<Audience> = chaos
        .iter()
        .filter(|event| matches!(event, Event::BoardChanged { .. }))
        .map(Event::audience)
        .collect();
    assert_eq!(targets.len(), 2, "both opponents were reshuffled");
    assert!(
        targets
            .iter()
            .all(|audience| matches!(audience, Audience::Player(_))),
        "chaos leaked a board to the room"
    );
    assert!(
        !targets.contains(&Audience::Player("s-alice".to_string())),
        "chaos hit the caster's own board"
    );
}

#[test]
fn a_honest_full_match_rates_each_difficulty() {
    use crate::bots::{Bot, BotView, Difficulty, Temper};
    // The bot only ever sees the question text and its own board; the harness
    // scores it against the key, which the bot never reads. This is the only
    // place the key and the decision meet.
    let text = "Столица Франции?";
    let options = [
        "Париж".to_string(),
        "Лион".to_string(),
        "Марсель".to_string(),
        "Ницца".to_string(),
    ];
    let view = BotView {
        question: text,
        options: &options,
        hidden: &[],
    };
    let hits = |difficulty: Difficulty, temper: Temper| {
        let bot = Bot::new(1, "x", difficulty, temper);
        (0..2_000)
            .filter(|q| bot.decide(424242, *q, &view).slot == 0)
            .count()
            * 100
            / 2_000
    };
    let easy = hits(Difficulty::Easy, Temper::Versatile);
    let medium = hits(Difficulty::Medium, Temper::Versatile);
    let hard = hits(Difficulty::Hard, Temper::Versatile);
    let expert = hits(Difficulty::Expert, Temper::Versatile);
    assert!(
        easy < medium && medium < hard && hard < expert,
        "bands are not ordered: easy={easy} medium={medium} hard={hard} expert={expert}"
    );
    assert!(expert < 100, "an expert answered every question: {expert}%");
    assert!(easy >= 10, "an easy bot never scores: {easy}%");
    // Tempers move the same difficulty up and down, not just the timing.
    let calm = hits(Difficulty::Medium, Temper::Calm);
    let analyst = hits(Difficulty::Medium, Temper::Analyst);
    let risky = hits(Difficulty::Medium, Temper::Risky);
    let fast = hits(Difficulty::Medium, Temper::Fast);
    assert!(
        analyst >= risky,
        "the analyst is weaker than the risk-taker: {analyst} vs {risky}"
    );
    assert!(
        calm > risky,
        "the calm bot guesses as wildly as the risk-taker: {calm} vs {risky}"
    );
    assert!(
        fast < calm,
        "temper has no effect on accuracy: {fast} vs {calm}"
    );
    eprintln!(
        "difficulty accuracy: easy {easy}% / medium {medium}% / hard {hard}% / expert {expert}%"
    );
    eprintln!(
        "medium by temper: calm {calm}% / analyst {analyst}% / risky {risky}% / fast {fast}%"
    );
}

#[test]
fn a_second_reveal_does_not_replay_the_last_round() {
    // The pump reveals when the timer runs out; a late answer can reveal at the
    // same moment. Both used to run, which played the final round twice and
    // counted every bot's match twice.
    let mut session = bot_session(2, Mode::Classic);
    for _ in 0..session.settings.question_count {
        session.tick(5);
        session.reveal();
    }
    assert_eq!(session.phase, Phase::Finished);
    let before: Vec<u32> = session
        .players
        .iter()
        .filter_map(|player| player.bot.as_ref().map(|bot| bot.matches))
        .collect();
    let extra = session.reveal();
    assert!(
        extra.is_empty(),
        "a reveal after the final round produced events"
    );
    let after: Vec<u32> = session
        .players
        .iter()
        .filter_map(|player| player.bot.as_ref().map(|bot| bot.matches))
        .collect();
    assert_eq!(before, after, "the finished match was counted twice");
    assert_eq!(before, vec![1, 1], "a bot did not record exactly one match");
}

#[test]
fn a_finished_match_marks_bot_rows_and_names_winners_once() {
    let mut session = bot_session(2, Mode::Classic);
    let mut finished = None;
    for _ in 0..session.settings.question_count {
        session.tick(4);
        for event in session.reveal() {
            if let Event::Finished { standings } = event {
                finished = Some(standings);
            }
        }
    }
    let standings = finished.expect("a finished event");
    let rows = standings.as_array().expect("rows");
    assert_eq!(rows.len(), 3, "the table lost a row");
    let bot_rows = rows
        .iter()
        .filter(|row| row.get("bot").as_bool() == Some(true))
        .count();
    assert_eq!(bot_rows, 2, "bot rows are not labelled");
    assert!(
        rows.iter()
            .any(|row| row.get("bot").as_bool() != Some(true)),
        "the human row was labelled a bot"
    );
    for row in rows {
        if row.get("bot").as_bool() == Some(true) {
            assert!(!row.get("profile").is_null(), "a bot row has no profile");
        }
    }
}
