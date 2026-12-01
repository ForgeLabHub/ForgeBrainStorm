//! The state the library half of the server needs.
//!
//! `owner_dashboard` reads the connection table and the room registry, so those
//! types have to live in the library — `main.rs` (which owns the full `AppState`
//! with config, AI router, watchdog and vault) cannot be named from here.
//!
//! [`AppState`] is the piece of that picture the services are allowed to see.
//! `main.rs` keeps its own, wider struct of the same name and is expected to
//! convert into this one; nothing here knows about configuration or I/O setup.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::services::registry::RoomRegistry;

/// A single live websocket connection, as far as the dashboard cares.
///
/// Only the identity of the user behind the socket matters here.
#[derive(Debug, Clone)]
pub struct Connection {
    /// The authenticated user, if the socket ever logged in.
    pub user_id: Option<i64>,
}

/// The connection table: one entry per connected socket.
pub type Connections = HashMap<String, Connection>;

/// State shared by the service layer.
#[derive(Clone)]
pub struct AppState {
    /// Postgres pool.
    pub pool: sqlx::PgPool,
    /// Live rooms.
    pub rooms: Arc<Mutex<RoomRegistry>>,
    /// Live websockets.
    pub connections: Arc<Mutex<Connections>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_count_unique_users() {
        let mut connections = Connections::new();
        connections.insert("a".to_string(), Connection { user_id: Some(1) });
        connections.insert("b".to_string(), Connection { user_id: Some(1) });
        connections.insert("c".to_string(), Connection { user_id: None });

        let users = connections
            .values()
            .filter_map(|c| c.user_id)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(users.len(), 1, "two sockets of one user count once");
        assert_eq!(connections.len(), 3, "anonymous sockets still count");
    }
}
