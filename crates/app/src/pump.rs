//! The room clock.
//!
//! One thread calls [`tick`] every second. It advances each session's logical
//! clock, ends a round whose timer expired, and sweeps rooms that nobody has
//! touched for half an hour. All game rules stay in `forgebrain-game`; this is
//! the only place that decides *when* to ask the engine to reveal.

use forgebrain_game::Phase;

use crate::state::App;

/// Advance every room by one step.
pub fn tick(app: &mut App) {
    let codes: Vec<String> = app.rooms.keys().cloned().collect();
    for code in codes {
        let elapsed = match app.rooms.get(&code) {
            Some(room) => room.elapsed(),
            None => continue,
        };
        let mut events = Vec::new();
        {
            let Some(room) = app.rooms.get_mut(&code) else {
                continue;
            };
            room.session.tick(elapsed);
            if room.session.phase == Phase::Playing && !app.world_paused {
                // Bots answer through the same entry point a socket uses, so a
                // bot can never bypass a rule. This is the whole of the bot
                // "AI": the engine decided who answers and when, this only
                // delivers it.
                for sid in room.session.bots_ready_to_answer(elapsed) {
                    let Some(choice) = room.session.bot_choice(&sid) else {
                        continue;
                    };
                    match room.session.answer(&sid, choice, elapsed) {
                        Ok(answered) => events.extend(answered),
                        // A blinded or jinxed bot simply misses this window and
                        // tries again next second, exactly like a human would.
                        Err(_) => continue,
                    }
                }
                // The engine already reveals the moment the last player answers
                // (see `Session::answer`); the clock only has to end a round
                // whose timer ran out.
                let expired = room.session.remaining() == 0;
                if expired {
                    events.extend(room.session.reveal());
                }
            }
            // An empty room is closed rather than leaked.
            let idle = crate::store::now_secs() - room.last_activity > 1_800;
            let empty = room.members.is_empty() && room.session.players.is_empty();
            if idle && empty && !room.closed {
                room.closed = true;
                events.extend(room.session.close());
            }
        }
        // A closed room is retained for the audit trail but removed from play
        // once it has been idle for a further ten minutes.
        crate::transport::deliver(app, &code, &events, None);
        let remove = app.rooms.get(&code).is_some_and(|room| {
            room.closed && crate::store::now_secs() - room.last_activity > 2_400
        });
        if remove {
            app.rooms.remove(&code);
        }
        if !events.is_empty() {
            let _ = app.store.save();
        }
    }
    // UNO has no socket heartbeat of its own: an abandoned table would
    // otherwise hold one of the finite room slots forever.
    let now = crate::store::now_secs();
    let stale: Vec<String> = app
        .uno_rooms
        .iter()
        .filter(|(_, room)| now - room.last_activity > 7_200)
        .map(|(code, _)| code.clone())
        .collect();
    let removed = !stale.is_empty();
    for code in stale {
        app.uno_rooms.remove(&code);
    }
    if removed {
        app.save_uno_rooms();
    }

    // Approvals expire in the background too, so a stale card cannot be used.
    for row in &mut app.store.approvals {
        if row.status == "pending" && now > row.expires_at {
            row.status = "expired".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::{starter_bank, Room};
    use crate::state::App;
    use forgebrain_game::{Mode, SessionSettings};

    fn app_with_room() -> App {
        let mut app = App::in_memory(std::env::temp_dir());
        let room = Room::new(
            "ABC123",
            1,
            SessionSettings::for_mode(Mode::Blitz),
            7,
            crate::store::now_secs() - 60,
        );
        app.rooms.insert("ABC123".into(), room);
        app
    }

    #[test]
    fn a_running_room_reveals_when_the_timer_expires() {
        let mut app = app_with_room();
        {
            let room = app.rooms.get_mut("ABC123").expect("room");
            room.attach("s1", Some(10), "ann", false).expect("join");
            room.session.start(starter_bank("")).expect("start");
            // Blitz is a 10-second mode; the room is already a minute old.
            room.created_at = crate::store::now_secs() - 60;
        }
        tick(&mut app);
        let room = app.rooms.get("ABC123").expect("room");
        // The round is over and the next question is live: the pump's job is to
        // advance, not to stall on question one.
        assert_eq!(room.session.current, 1, "the round must advance");
        assert!(
            !room.session.chronicle.is_empty(),
            "the round is in the history"
        );
        assert!(!room.session.players.is_empty(), "the seat survives");
    }

    #[test]
    fn a_paused_world_does_not_reveal() {
        let mut app = app_with_room();
        app.world_paused = true;
        {
            let room = app.rooms.get_mut("ABC123").expect("room");
            room.attach("s1", Some(10), "ann", false).expect("join");
            room.session.start(starter_bank("")).expect("start");
            room.created_at = crate::store::now_secs() - 60;
        }
        tick(&mut app);
        let room = app.rooms.get("ABC123").expect("room");
        assert_eq!(room.session.phase, Phase::Playing);
    }

    #[test]
    fn an_empty_room_is_closed_and_then_swept() {
        let mut app = app_with_room();
        {
            let room = app.rooms.get_mut("ABC123").expect("room");
            room.last_activity = crate::store::now_secs() - 2_000;
        }
        tick(&mut app);
        assert!(app.rooms.get("ABC123").expect("room").closed);
        {
            let room = app.rooms.get_mut("ABC123").expect("room");
            room.last_activity = crate::store::now_secs() - 3_000;
        }
        tick(&mut app);
        assert!(!app.rooms.contains_key("ABC123"), "the room is gone");
    }

    #[test]
    fn an_abandoned_uno_table_is_swept() {
        let mut app = app_with_room();
        let mut room =
            crate::uno::UnoRoom::new("UNO123", 1, "host", 4, 9, crate::store::now_secs() - 8_000);
        room.last_activity = crate::store::now_secs() - 8_000;
        app.uno_rooms.insert("UNO123".into(), room);
        tick(&mut app);
        assert!(
            !app.uno_rooms.contains_key("UNO123"),
            "an idle UNO table must not hold a slot forever"
        );
    }

    #[test]
    fn stale_approvals_expire() {
        let mut app = app_with_room();
        app.store.approvals.push(crate::store::ApprovalRow {
            id: "apr_1".into(),
            tool: "create_file".into(),
            digest: "x".into(),
            arguments: forgebrain_json::Value::Null,
            summary: "x".into(),
            status: "pending".into(),
            created_at: 0,
            expires_at: 1,
            ai_session: String::new(),
        });
        tick(&mut app);
        assert_eq!(app.store.approvals[0].status, "expired");
    }
}
