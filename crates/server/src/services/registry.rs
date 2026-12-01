//! In-memory room registry.
//!
//! Rooms live in this process only (see the roadmap: persistence is a later
//! step), so the registry owns their lifecycle: creation with a live-room
//! budget, lookup for the WS layer, snapshots for HTTP, and the reaper that
//! keeps abandoned rooms from eating the budget forever.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use parking_lot::RwLock;
use rand::Rng;
use serde::Serialize;

use crate::domain::room::{Room, RoomSettings, RoomState};
use crate::error::{AppError, AppResult};

/// How long a room with no connected players may sit in the registry.
///
/// Without this, "create a room and close the tab" would hold a slot of the
/// `max_rooms` budget until the process restarted.
pub const EMPTY_ROOM_TTL: Duration = Duration::from_secs(15 * 60);

/// Cloneable handle to the process-wide room map.
#[derive(Clone)]
pub struct RoomRegistry {
    rooms: Arc<DashMap<String, Arc<RwLock<Room>>>>,
    max_rooms: usize,
}

impl RoomRegistry {
    /// Create an empty registry that will hold at most `max_rooms` live rooms.
    pub fn new(max_rooms: usize) -> Self {
        Self {
            rooms: Arc::new(DashMap::new()),
            max_rooms,
        }
    }

    /// Create a room for `host_user_id`.
    ///
    /// Reaps abandoned rooms first, so a stale lobby can never block a real
    /// one, then enforces the budget on what is left.
    pub fn create(
        &self,
        host_user_id: i64,
        host_name: &str,
        mut settings: RoomSettings,
    ) -> AppResult<RoomSnapshot> {
        settings.clamp();
        self.reap_idle(EMPTY_ROOM_TTL);

        if self.rooms.len() >= self.max_rooms {
            return Err(AppError::Conflict("Достигнут лимит комнат".into()));
        }

        // Generate a unique code using atomic insert to prevent race conditions
        let mut attempts = 0;
        let max_attempts = 100;

        loop {
            let code = gen_code();
            let room = Room::new(
                code.clone(),
                host_user_id,
                host_name.to_string(),
                settings.clone(),
            );

            // Use entry API for atomic check-and-insert
            use dashmap::mapref::entry::Entry;
            match self.rooms.entry(code.clone()) {
                Entry::Vacant(entry) => {
                    let snapshot = RoomSnapshot::from_room(&room);
                    entry.insert(Arc::new(RwLock::new(room)));
                    self.publish_active_rooms();
                    return Ok(snapshot);
                }
                Entry::Occupied(_) => {
                    attempts += 1;
                    if attempts >= max_attempts {
                        return Err(AppError::Internal(anyhow::anyhow!(
                            "Failed to generate unique room code after {} attempts",
                            max_attempts
                        )));
                    }
                    continue;
                }
            }
        }
    }

    /// Number of rooms currently held in memory.
    pub fn len(&self) -> usize {
        self.rooms.len()
    }

    /// True when nothing is held.
    pub fn is_empty(&self) -> bool {
        self.rooms.is_empty()
    }

    /// Snapshot for one code, if it exists.
    pub fn get(&self, code: &str) -> Option<RoomSnapshot> {
        self.rooms
            .get(code)
            .map(|room| RoomSnapshot::from_room(&room.read()))
    }

    /// Shared room handle for the WS layer.
    pub fn get_arc(&self, code: &str) -> Option<Arc<RwLock<Room>>> {
        self.rooms.get(code).map(|room| Arc::clone(&room))
    }

    /// Lobby listing: only rooms someone is connected to.
    pub fn list_public(&self) -> Vec<RoomSnapshot> {
        self.rooms
            .iter()
            .filter_map(|room| {
                let snapshot = RoomSnapshot::from_room(&room.read());
                (snapshot.player_count > 0).then_some(snapshot)
            })
            .collect()
    }

    /// Admin listing: every room, including ones the lobby hides.
    pub fn list_all(&self) -> Vec<RoomSnapshot> {
        let mut rooms: Vec<RoomSnapshot> = self
            .rooms
            .iter()
            .map(|room| RoomSnapshot::from_room(&room.read()))
            .collect();
        rooms.sort_by(|left, right| right.player_count.cmp(&left.player_count));
        rooms
    }

    /// Live rooms paired with their code, for maintenance tasks that need to
    /// mutate rooms in place instead of reading snapshots.
    pub fn entries(&self) -> Vec<(String, Arc<RwLock<Room>>)> {
        self.rooms
            .iter()
            .map(|entry| (entry.key().clone(), entry.value().clone()))
            .collect()
    }

    /// Drop a room; the sockets attached to it are told separately.
    pub fn remove(&self, code: &str) {
        self.rooms.remove(code);
        self.publish_active_rooms();
    }

    /// Remove rooms that have been empty for longer than `idle_timeout`.
    ///
    /// Returns how many were removed.
    pub fn reap_idle(&self, idle_timeout: Duration) -> usize {
        self.reap(|room| {
            let empty = room.players.values().all(|player| player.is_disconnected());
            empty && room.is_idle(idle_timeout)
        })
    }

    /// Remove finished rooms nobody touched for `idle_timeout`.
    ///
    /// Returns how many were removed.
    pub fn cleanup_stale(&self, idle_timeout: Duration) -> usize {
        self.reap(|room| room.state == RoomState::Finished && room.is_idle(idle_timeout))
    }

    /// One sweep of the reaper: finished rooms that sat idle, plus lobbies and
    /// abandoned games whose players all left long ago.
    ///
    /// A room with a connected player is never touched, whatever its state, so
    /// a paused game or a results screen keeps its data. A mid-game room whose
    /// players all disconnected is abandoned by definition — the socket
    /// cleanup drops disconnected players after a minute, and `EMPTY_ROOM_TTL`
    /// is an order of magnitude longer than the reconnect grace.
    pub fn sweep(&self, finished_ttl: Duration, empty_ttl: Duration) -> usize {
        self.reap(|room| {
            (room.state == RoomState::Finished && room.is_idle(finished_ttl))
                || (room.players.values().all(|player| player.is_disconnected())
                    && room.is_idle(empty_ttl))
        })
    }

    /// Remove every room matching `dead`, then refresh the gauge.
    ///
    /// A socket that is still attached keeps its `Arc`, so the room is closed
    /// before it leaves the map: without that flag the survivor would keep
    /// playing into a room nobody can rejoin, and its state would diverge from
    /// the registry forever.
    fn reap(&self, dead: impl Fn(&Room) -> bool) -> usize {
        let codes: Vec<String> = self
            .rooms
            .iter()
            .filter(|room| dead(&room.read()))
            .map(|room| room.key().clone())
            .collect();
        for code in &codes {
            if let Some(room) = self.rooms.get(code) {
                room.write().closed = true;
            }
            self.rooms.remove(code);
        }
        if !codes.is_empty() {
            self.publish_active_rooms();
        }
        codes.len()
    }

    fn publish_active_rooms(&self) {
        crate::metrics::Metrics::global().set_active_rooms(self.len());
    }
}

/// Serializable room summary for HTTP responses.
#[derive(Debug, Serialize)]
pub struct RoomSnapshot {
    /// Join code.
    pub code: String,
    /// Display name of the host.
    #[serde(rename = "host")]
    pub host_name: String,
    /// Lifecycle state.
    pub state: RoomState,
    /// Wire name of the mode.
    pub mode: String,
    /// Russian label of the mode.
    pub mode_title: String,
    /// Topic of the game.
    pub topic: String,
    /// Players currently connected.
    pub player_count: usize,
    /// Players known to the room, connected or not.
    pub total_players: usize,
    /// Seconds since the last client action, so admins can judge staleness.
    pub idle_secs: u64,
}

impl RoomSnapshot {
    /// Summary of a room that is not in the public lobby.
    ///
    /// Anyone holding a code may ask whether the room exists — the lobby's
    /// "join by code" needs that — but the topic and the host name are the
    /// content of a lobby nobody was invited to see, so they are withheld
    /// until the player actually joins.
    pub fn redacted(&self) -> Self {
        Self {
            code: self.code.clone(),
            host_name: String::new(),
            state: self.state,
            mode: self.mode.clone(),
            mode_title: self.mode_title.clone(),
            topic: String::new(),
            player_count: self.player_count,
            total_players: self.total_players,
            idle_secs: self.idle_secs,
        }
    }

    fn from_room(room: &Room) -> Self {
        Self {
            code: room.code.clone(),
            host_name: room.host_name.clone(),
            state: room.state,
            mode: room.settings.mode.as_str().to_string(),
            mode_title: room.settings.mode.title().to_string(),
            topic: room.settings.topic.clone(),
            player_count: room
                .players
                .values()
                .filter(|player| !player.is_disconnected())
                .count(),
            total_players: room.players.len(),
            idle_secs: room.last_activity.elapsed().as_secs(),
        }
    }
}

/// Random six-letter join code (26^6 ≈ 3·10^8 combinations).
fn gen_code() -> String {
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| (b'A' + rng.gen_range(0..26)) as char)
        .collect()
}

/// Uptime and occupancy counters used by the sandbox status endpoint.
#[derive(Debug, Clone, Serialize)]
pub struct RegistryStats {
    /// Rooms in memory.
    pub rooms: usize,
    /// Configured budget.
    pub max_rooms: usize,
    /// Players across every room.
    pub players: usize,
}

impl RoomRegistry {
    /// Aggregate counters for diagnostics.
    pub fn stats(&self) -> RegistryStats {
        let players = self
            .rooms
            .iter()
            .map(|room| room.read().players.len())
            .sum();
        RegistryStats {
            rooms: self.len(),
            max_rooms: self.max_rooms,
            players,
        }
    }
}

/// `last_activity` is bumped on every accepted client action.
trait RoomIdle {
    fn is_idle(&self, timeout: Duration) -> bool;
}

impl RoomIdle for Room {
    fn is_idle(&self, timeout: Duration) -> bool {
        Instant::now().duration_since(self.last_activity) > timeout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> RoomSettings {
        RoomSettings::default()
    }

    #[test]
    fn create_returns_a_snapshot_and_stores_the_room() {
        let registry = RoomRegistry::new(3);
        let snapshot = registry.create(1, "host", settings()).expect("created");
        assert_eq!(snapshot.code.len(), 6);
        assert_eq!(snapshot.player_count, 0);
        assert!(registry.get(&snapshot.code).is_some());
    }

    #[test]
    fn a_room_nobody_joined_does_not_block_the_budget() {
        let registry = RoomRegistry::new(1);
        let snapshot = registry.create(1, "host", settings()).expect("created");
        // Simulate an abandoned lobby: created long ago, no players.
        registry
            .get_arc(&snapshot.code)
            .expect("room")
            .write()
            .last_activity = Instant::now() - EMPTY_ROOM_TTL - Duration::from_secs(1);

        registry
            .create(2, "other", settings())
            .expect("the stale room must be reaped, not counted");
    }

    #[test]
    fn a_live_room_does_block_the_budget() {
        let registry = RoomRegistry::new(1);
        registry.create(1, "host", settings()).expect("created");
        assert!(registry.create(2, "other", settings()).is_err());
    }

    #[test]
    fn public_listing_hides_rooms_without_players() {
        let registry = RoomRegistry::new(5);
        let snapshot = registry.create(1, "host", settings()).expect("created");
        assert!(registry.list_public().is_empty());
        assert_eq!(registry.list_all().len(), 1);
        assert_eq!(registry.list_all()[0].code, snapshot.code);
    }

    #[test]
    fn cleanup_stale_only_reaps_finished_rooms() {
        let registry = RoomRegistry::new(5);
        let snapshot = registry.create(1, "host", settings()).expect("created");
        let room = registry.get_arc(&snapshot.code).expect("room");
        room.write().state = RoomState::Finished;
        room.write().last_activity = Instant::now() - Duration::from_secs(600);

        assert_eq!(registry.cleanup_stale(Duration::from_secs(300)), 1);
        assert!(registry.get(&snapshot.code).is_none());
    }
}
