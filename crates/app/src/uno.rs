//! Live UNO rooms.
//!
//! The rules live in [`forgebrain_game::uno`]; this module owns the room
//! envelope — who hosts it, when it was last touched, whether it is closed —
//! and the per-viewer redaction. Live rooms are mirrored into the JSON store so
//! a restart resumes them; finished matches are appended to the match history.

use forgebrain_game::uno::{UnoRules, UnoState};
use forgebrain_json::{obj, Value};

/// The largest room the lobby will create.
pub const MAX_UNO_PLAYERS: usize = 10;

/// One UNO room.
#[derive(Debug)]
pub struct UnoRoom {
    /// Join code (uppercase, six characters).
    pub code: String,
    /// Account that created the room and may start/close it.
    pub host_user_id: i64,
    /// Seat cap chosen at creation.
    pub max_players: usize,
    /// Authoritative match.
    pub state: UnoState,
    /// Unix seconds of creation.
    pub created_at: i64,
    /// Unix seconds of the last action, for the idle sweep.
    pub last_activity: i64,
    /// Set when the host closed the room.
    pub closed: bool,
    /// True once the finished result has been written to the store.
    pub recorded: bool,
}

impl UnoRoom {
    /// A fresh lobby with the host already seated.
    pub fn new(
        code: &str,
        host_user_id: i64,
        host_name: &str,
        max_players: usize,
        seed: u64,
        now: i64,
    ) -> Self {
        let max_players = max_players.clamp(2, MAX_UNO_PLAYERS);
        let rules = UnoRules {
            max_players,
            ..UnoRules::default()
        };
        let mut state = UnoState::new(rules, seed);
        // The host is a seat, so `join` cannot fail for a valid new room.
        let _ = state.join(host_user_id, host_name);
        Self {
            code: code.to_string(),
            host_user_id,
            max_players,
            state,
            created_at: now,
            last_activity: now,
            closed: false,
            recorded: false,
        }
    }

    /// Seat an account (or reconnect an existing seat).
    pub fn join(&mut self, user_id: i64, name: &str) -> Result<(), forgebrain_game::uno::UnoError> {
        self.state.join(user_id, name)
    }

    /// Remove an account, handing the host role on if the host left.
    pub fn leave(&mut self, user_id: i64) -> bool {
        let removed = self.state.leave(user_id);
        if removed && self.host_user_id == user_id {
            if let Some(next) = self.state.players.first() {
                self.host_user_id = next.user_id;
            }
        }
        removed
    }

    /// True when the account may start, restart or close the room.
    pub fn is_host(&self, user_id: i64) -> bool {
        self.host_user_id == user_id
    }

    /// True when the room has nobody left in it.
    pub fn is_empty(&self) -> bool {
        self.state.players.is_empty()
    }

    /// The wire shape for one viewer, with the room envelope around the match.
    pub fn to_value(&self, viewer: i64) -> Value {
        let mut value = self.state.to_value(viewer);
        value.set("code", Value::from(self.code.as_str()));
        value.set("host", Value::from(self.host_user_id));
        value.set("max_players", Value::from(self.max_players));
        value.set("closed", Value::Bool(self.closed));
        value.set("seated", Value::Bool(self.state.index_of(viewer).is_some()));
        value.set("is_host", Value::Bool(self.is_host(viewer)));
        value
    }

    /// Full room for the JSON store, hands included. Server-only.
    pub fn to_storage(&self) -> Value {
        obj! {
            "code" => self.code.clone(),
            "host_user_id" => self.host_user_id,
            "max_players" => self.max_players,
            "created_at" => self.created_at,
            "last_activity" => self.last_activity,
            "closed" => self.closed,
            "recorded" => self.recorded,
            "state" => self.state.to_storage(),
        }
    }

    /// Rebuild a room written by [`Self::to_storage`].
    pub fn from_storage(value: &Value) -> Option<Self> {
        let code = value.get("code").as_str()?.to_string();
        if code.len() != 6 {
            return None;
        }
        let state = UnoState::from_storage(value.get("state"))?;
        Some(Self {
            code,
            host_user_id: value.get("host_user_id").as_i64()?,
            max_players: value.get("max_players").as_u64().unwrap_or(4) as usize,
            state,
            created_at: value.get("created_at").as_i64().unwrap_or(0),
            last_activity: value.get("last_activity").as_i64().unwrap_or(0),
            closed: value.get("closed").as_bool().unwrap_or(false),
            recorded: value.get("recorded").as_bool().unwrap_or(false),
        })
    }

    /// The lobby-list row: no hands, no viewer.
    pub fn summary(&self) -> Value {
        let mut value = self.state.to_public_value();
        value.set("code", Value::from(self.code.as_str()));
        value.set("host", Value::from(self.host_user_id));
        value.set("max_players", Value::from(self.max_players));
        value.set("created_at", Value::from(self.created_at));
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgebrain_game::uno::UnoPhase;

    #[test]
    fn a_new_room_seats_the_host_and_redacts_hands() {
        let room = UnoRoom::new("ABCDEF", 1, "host", 4, 9, 100);
        assert_eq!(room.state.players.len(), 1);
        assert!(room.is_host(1));
        let value = room.to_value(1);
        assert_eq!(value.get("code").as_str(), Some("ABCDEF"));
        assert_eq!(value.get("seated").as_bool(), Some(true));
        assert_eq!(value.get("is_host").as_bool(), Some(true));
    }

    #[test]
    fn a_room_survives_a_storage_round_trip_with_hands() {
        let mut room = UnoRoom::new("ABCDEF", 1, "host", 4, 9, 100);
        assert_eq!(room.join(2, "guest"), Ok(()));
        assert_eq!(room.state.start(), Ok(()));
        for player in &mut room.state.players {
            player.connected = false;
        }
        let hand = room.state.players[0].hand.clone();
        let encoded = room.to_storage();
        let restored = UnoRoom::from_storage(&encoded).expect("restores");
        assert_eq!(restored.code, "ABCDEF");
        assert_eq!(restored.state.players[0].hand, hand);
        assert!(!restored.state.players[0].connected);
        assert_eq!(restored.to_storage().to_string(), encoded.to_string());
    }

    #[test]
    fn leaving_hands_the_host_to_the_next_seat() {
        let mut room = UnoRoom::new("ABCDEF", 1, "host", 4, 9, 100);
        assert_eq!(room.join(2, "guest"), Ok(()));
        assert!(room.leave(1));
        assert_eq!(room.host_user_id, 2);
        assert!(!room.is_empty());
    }

    #[test]
    fn an_empty_room_reports_empty() {
        let mut room = UnoRoom::new("ABCDEF", 1, "host", 4, 9, 100);
        assert!(room.leave(1));
        assert!(room.is_empty());
    }

    #[test]
    fn the_summary_never_contains_a_hand() {
        let mut room = UnoRoom::new("ABCDEF", 1, "host", 4, 9, 100);
        assert_eq!(room.join(2, "guest"), Ok(()));
        assert_eq!(room.state.start(), Ok(()));
        assert_eq!(room.state.phase, UnoPhase::Playing);
        let encoded = room.summary().to_string();
        assert!(!encoded.contains("\"hand\""));
    }
}
