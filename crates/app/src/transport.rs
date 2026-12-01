//! Turning engine events into frames on the right sockets.
//!
//! The engine says *what happened*; this module decides *who is told*. The
//! mapping is exhaustive over [`Audience`], so a new event cannot silently
//! default to "everyone" — it has to name its audience.

use forgebrain_game::{Audience, Event};
use forgebrain_json::Value;

use crate::state::App;

/// Deliver events to the room's sockets.
///
/// `actor` is recorded for diagnostics only; it never widens an audience.
pub fn deliver(app: &mut App, code: &str, events: &[Event], actor: Option<i64>) {
    if events.is_empty() {
        return;
    }
    // Staff membership must be resolved before the room is borrowed mutably.
    let staff_ids: Vec<i64> = app
        .store
        .users
        .iter()
        .filter(|user| user.tier.at_least(forgebrain_permissions::Tier::Admin))
        .map(|user| user.id)
        .collect();
    let Some(room) = app.rooms.get_mut(code) else {
        return;
    };
    for event in events {
        let frame = event.to_frame();
        match event.audience() {
            Audience::Room => room.broadcast(&frame),
            Audience::Player(sid) => room.send(&sid, &frame),
            Audience::These(sids) => {
                for sid in sids {
                    room.send(&sid, &frame);
                }
            }
            Audience::Staff => room.send_staff(&frame, |user_id| {
                user_id.is_some_and(|id| staff_ids.contains(&id))
            }),
        }
    }
    room.last_activity = crate::store::now_secs();
    app.counters
        .ws_frames
        .fetch_add(events.len() as u64, std::sync::atomic::Ordering::Relaxed);
    let _ = actor;
}

/// Send one frame to one socket in a room.
pub fn send_to(app: &mut App, code: &str, sid: &str, frame: &Value) {
    if let Some(room) = app.rooms.get_mut(code) {
        room.send(sid, frame);
    }
}

/// Send a frame to every socket in a room.
pub fn broadcast(app: &mut App, code: &str, frame: &Value) {
    if let Some(room) = app.rooms.get_mut(code) {
        room.broadcast(frame);
    }
}
