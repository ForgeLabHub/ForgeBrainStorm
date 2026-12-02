//! Live rooms: the transport half of the game engine.
//!
//! [`Room`] owns a [`forgebrain_game::Session`] (the authoritative rules) and
//! the socket registry (who is connected). Every rule decision is delegated to
//! the session; this layer only decides *who is told* and *whether the caller
//! may ask at all*.

use std::collections::BTreeMap;

use forgebrain_game::{Mode, Question, Session, SessionSettings};
use forgebrain_json::{obj, Value};
use forgebrain_powers::PowerState;

/// One connected socket.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// Socket id (unique per connection, never reused).
    pub sid: String,
    /// Account id, `None` for a guest.
    pub user_id: Option<i64>,
    /// Display name.
    pub name: String,
    /// True while the socket is open.
    pub connected: bool,
    /// True when this member observes invisibly (staff only).
    pub ghost: bool,
    /// Unix seconds of the last frame received, for the idle sweep.
    pub last_seen: i64,
}

impl Member {
    /// True when the socket is open.
    pub fn is_live(&self) -> bool {
        self.connected
    }
}

/// A room.
#[derive(Debug)]
pub struct Room {
    /// Join code (uppercase).
    pub code: String,
    /// Authoritative game state.
    pub session: Session,
    /// Sockets by id.
    pub members: BTreeMap<String, Member>,
    /// Frames waiting to be read by each socket.
    pub outboxes: BTreeMap<String, Vec<String>>,
    /// Set when the room is closed; the socket layer disconnects everyone.
    pub closed: bool,
    /// Owner-controlled lock: nobody new may join.
    pub locked: bool,
    /// Pending questions, so a restart can replay.
    pub question_bank: Vec<Question>,
    /// Unix seconds of creation.
    pub created_at: i64,
    /// When the room was last active, for the idle sweep.
    pub last_activity: i64,
    /// The host wants the lobby topped up with bots as people join.
    ///
    /// Off by default: bots only appear when somebody asks for them, so a room
    /// never fills itself behind the host's back.
    pub autofill_bots: bool,
}

impl Room {
    /// A fresh room in the lobby, owned by `host_user_id`.
    pub fn new(
        code: &str,
        host_user_id: i64,
        settings: SessionSettings,
        seed: u64,
        now: i64,
    ) -> Self {
        Self {
            code: code.to_string(),
            session: Session::new(code, host_user_id, settings, seed),
            members: BTreeMap::new(),
            outboxes: BTreeMap::new(),
            closed: false,
            locked: false,
            question_bank: Vec::new(),
            created_at: now,
            last_activity: now,
            autofill_bots: false,
        }
    }

    /// Whether an account still has a live socket in this room.
    pub fn is_present(&self, user_id: i64) -> bool {
        self.members
            .values()
            .any(|member| member.connected && member.user_id == Some(user_id))
    }

    /// Register a socket and seat it in the session.
    pub fn attach(
        &mut self,
        sid: &str,
        user_id: Option<i64>,
        name: &str,
        ghost: bool,
    ) -> Result<Vec<forgebrain_game::Event>, forgebrain_game::SessionError> {
        self.members.insert(
            sid.to_string(),
            Member {
                sid: sid.to_string(),
                user_id,
                name: name.to_string(),
                connected: true,
                ghost,
                last_seen: crate::store::now_secs(),
            },
        );
        self.outboxes.insert(sid.to_string(), Vec::new());
        if ghost {
            // A ghost is present but never seated: no score, no answer seat.
            let user_id = user_id.unwrap_or_default();
            return Ok(self.session.ghost_enter(user_id, name));
        }
        self.session.join(user_id, sid, name)
    }

    /// Queue a frame for one socket.
    pub fn send(&mut self, sid: &str, frame: &Value) {
        if let Some(box_) = self.outboxes.get_mut(sid) {
            // Bound the queue: a client that stops reading is disconnected
            // instead of growing the heap.
            if box_.len() < 512 {
                box_.push(frame.to_string());
            }
        }
    }

    /// Queue a frame for everyone.
    pub fn broadcast(&mut self, frame: &Value) {
        let text = frame.to_string();
        for box_ in self.outboxes.values_mut() {
            if box_.len() < 512 {
                box_.push(text.clone());
            }
        }
    }

    /// Queue a frame for every member except one.
    pub fn broadcast_except(&mut self, except: &str, frame: &Value) {
        let text = frame.to_string();
        for (sid, box_) in self.outboxes.iter_mut() {
            if sid != except && box_.len() < 512 {
                box_.push(text.clone());
            }
        }
    }

    /// Queue a frame for staff sockets only.
    pub fn send_staff(&mut self, frame: &Value, is_staff: impl Fn(Option<i64>) -> bool) {
        let text = frame.to_string();
        for member in self.members.values() {
            if is_staff(member.user_id) {
                if let Some(box_) = self.outboxes.get_mut(&member.sid) {
                    if box_.len() < 512 {
                        box_.push(text.clone());
                    }
                }
            }
        }
    }

    /// Take the frames queued for a socket, keeping the queue itself.
    ///
    /// `remove` here (the first version) deleted the map entry, so every frame
    /// delivered after the socket's first flush went nowhere: the queue it was
    /// written to no longer existed.
    pub fn drain(&mut self, sid: &str) -> Vec<String> {
        match self.outboxes.get_mut(sid) {
            Some(queue) => std::mem::take(queue),
            None => Vec::new(),
        }
    }

    /// The socket ids of everyone currently connected.
    pub fn live_sids(&self) -> Vec<String> {
        self.members
            .values()
            .filter(|member| member.connected)
            .map(|member| member.sid.clone())
            .collect()
    }

    /// Staff-visible summary (owner/admin only, enforced by the caller).
    pub fn to_admin_value(&self) -> Value {
        obj! {
            "code" => self.code.clone(),
            "phase" => self.session.phase.as_str(),
            "mode" => self.session.settings.mode.as_str(),
            "players" => self.session.players.iter().filter(|player| !player.spectator).count(),
            "spectators" => self.session.players.iter().filter(|player| player.spectator).count(),
            "ghosts" => self.session.ghosts.len(),
            "connected" => self.live_sids().len(),
            "locked" => self.locked,
            "closed" => self.closed,
            "current" => self.session.current + 1,
            "total" => self.session.questions.len(),
            "created_at" => crate::store::iso(self.created_at),
            "paused" => self.session.phase == forgebrain_game::Phase::Paused,
        }
    }

    /// The public lobby entry: no ghosts, no staff, no hidden numbers.
    pub fn to_public_value(&self) -> Value {
        let seated = self
            .session
            .players
            .iter()
            .filter(|player| !player.spectator && !player.ghost)
            .count();
        obj! {
            "code" => self.code.clone(),
            "phase" => self.session.phase.as_str(),
            "mode" => self.session.settings.mode.as_str(),
            "players" => seated,
            "max_players" => self.session.settings.max_players,
            "topic" => self.session.settings.topic.clone(),
            "locked" => self.locked,
        }
    }

    /// Per-player power meters, newest snapshot for one socket.
    pub fn meter(&self, sid: &str) -> Option<&PowerState> {
        self.session.meters.get(sid)
    }

    /// Reset every meter at the start of a game.
    pub fn reset_meters(&mut self) {
        for (sid, meter) in &mut self.session.meters {
            if self
                .session
                .players
                .iter()
                .any(|player| &player.sid == sid && player.spectator)
            {
                continue;
            }
            meter.reset();
        }
    }

    /// Elapsed seconds since creation, used as the session clock.
    pub fn elapsed(&self) -> u64 {
        (crate::store::now_secs() - self.created_at).max(0) as u64
    }

    /// Mode helper for the admin panel.
    pub fn mode(&self) -> Mode {
        self.session.settings.mode
    }
}

/// Default questions used when a room is created without a topic bank.
///
/// They live here (not in the engine) so the engine stays content-free.
pub fn starter_bank(topic: &str) -> Vec<Question> {
    const EARTH: [(&str, [&str; 4], usize); 6] = [
        ("Столица Франции?", ["Лион", "Париж", "Марсель", "Ницца"], 1),
        (
            "Самая длинная река мира?",
            ["Амазонка", "Нил", "Янцзы", "Миссисипи"],
            1,
        ),
        (
            "Сколько планет в Солнечной системе?",
            ["7", "8", "9", "10"],
            1,
        ),
        (
            "Кто написал «Войну и мир»?",
            ["Достоевский", "Толстой", "Тургенев", "Чехов"],
            1,
        ),
        ("Химический символ золота?", ["Ag", "Au", "Fe", "Cu"], 1),
        (
            "Год первого полёта человека в космос?",
            ["1957", "1961", "1969", "1975"],
            1,
        ),
    ];
    const SPACE: [(&str, [&str; 4], usize); 4] = [
        (
            "Ближайшая к Солнцу планета?",
            ["Венера", "Меркурий", "Марс", "Земля"],
            1,
        ),
        (
            "Что такое световой год?",
            ["Время", "Расстояние", "Яркость", "Масса"],
            1,
        ),
        ("Сколько лун у Марса?", ["0", "1", "2", "4"], 2),
        (
            "Кто первым вышел в открытый космос?",
            ["Гагарин", "Леонов", "Армстронг", "Терешкова"],
            1,
        ),
    ];
    const CODE: [(&str, [&str; 4], usize); 4] = [
        (
            "Что делает `cargo test`?",
            [
                "Собирает релиз",
                "Запускает тесты",
                "Публикует крейт",
                "Форматирует код",
            ],
            1,
        ),
        (
            "Тип результата операции, которая может не удаться?",
            ["Option", "Result", "Vec", "Box"],
            1,
        ),
        (
            "Что такое ownership?",
            [
                "Сборщик мусора",
                "Модель владения памятью",
                "Макрос",
                "Трейт",
            ],
            1,
        ),
        (
            "Какой файл описывает пакет?",
            ["Cargo.toml", "package.json", "Makefile", "go.mod"],
            0,
        ),
    ];
    let mut questions = Vec::new();
    let pool: Vec<(&str, [&str; 4], usize)> = match topic.to_lowercase().as_str() {
        "космос" | "space" => SPACE.iter().chain(EARTH.iter()).copied().collect(),
        "код" | "code" | "rust" => CODE.iter().chain(EARTH.iter()).copied().collect(),
        _ => EARTH.to_vec(),
    };
    for (index, (text, options, correct)) in pool.iter().enumerate() {
        if let Some(question) = Question::new(
            format!("{}. {}", index + 1, text),
            options.iter().map(|option| (*option).to_string()).collect(),
            *correct,
        ) {
            questions.push(question);
        }
    }
    questions
}

/// A bank trimmed to the number of questions the room asked for.
///
/// The starter bank holds a handful of questions per topic; a room that asks
/// for four must not play six. When the bank is shorter than the request the
/// bank wins — the honest answer is "the room ends early", never "play the
/// same question twice".
pub fn take_questions(mut bank: Vec<Question>, want: usize) -> Vec<Question> {
    if want == 0 || bank.len() <= want {
        return bank;
    }
    bank.truncate(want);
    bank
}

/// Parse a mode name, defaulting to classic.
pub fn mode_from(value: &str) -> Mode {
    Mode::parse(value).unwrap_or(Mode::Classic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgebrain_game::Phase;

    fn room() -> Room {
        Room::new("ABC123", 1, SessionSettings::for_mode(Mode::Classic), 7, 0)
    }

    #[test]
    fn a_joiner_is_seated_and_a_ghost_is_not() {
        let mut room = room();
        room.attach("s1", Some(10), "ann", false).expect("join");
        room.attach("s2", Some(20), "boss", true).expect("ghost");
        assert_eq!(room.session.players.iter().filter(|p| !p.ghost).count(), 1);
        assert!(room.session.ghosts.contains(&20));
        // A ghost never appears in the public player list.
        let public = room.to_public_value();
        assert_eq!(public.get("players").as_u64(), Some(1));
        let admin = room.to_admin_value();
        assert_eq!(admin.get("ghosts").as_u64(), Some(1));
    }

    #[test]
    fn a_drained_queue_keeps_accepting_frames() {
        let mut room = room();
        room.attach("s1", Some(10), "ann", false).expect("join");
        room.send("s1", &forgebrain_json::obj! { "type" => "first" });
        assert_eq!(room.drain("s1").len(), 1);
        // The socket is still connected: the next frame must arrive.
        room.send("s1", &forgebrain_json::obj! { "type" => "second" });
        let frames = room.drain("s1");
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert!(frames[0].contains("second"));
    }

    #[test]
    fn frames_are_queued_per_socket_and_drained_once() {
        let mut room = room();
        room.attach("s1", Some(10), "ann", false).expect("join");
        room.attach("s2", Some(11), "bob", false).expect("join");
        room.broadcast(&obj! { "type" => "players" });
        room.broadcast_except("s2", &obj! { "type" => "private" });
        assert_eq!(
            room.drain("s1"),
            vec![r#"{"type":"players"}"#, r#"{"type":"private"}"#]
        );
        assert_eq!(room.drain("s2"), vec![r#"{"type":"players"}"#]);
        assert!(room.drain("s1").is_empty(), "drained once");
    }

    #[test]
    fn a_full_outbox_drops_instead_of_growing() {
        let mut room = room();
        room.attach("s1", Some(10), "ann", false).expect("join");
        for index in 0..600 {
            room.send("s1", &obj! { "type" => "noise", "n" => index });
        }
        assert_eq!(room.outboxes.get("s1").map(Vec::len), Some(512));
    }

    #[test]
    fn the_starter_bank_is_valid_and_topic_aware() {
        for topic in ["", "космос", "код", "anything"] {
            let bank = starter_bank(topic);
            assert!(bank.len() >= 6, "{topic}");
            for question in &bank {
                assert_eq!(question.options.len(), 4);
                assert!(question.correct_index < 4);
                assert!(!question.text.is_empty());
            }
        }
        assert_eq!(starter_bank("космос").len(), 10);
    }

    #[test]
    fn mode_parsing_falls_back_to_classic() {
        assert_eq!(mode_from("blitz"), Mode::Blitz);
        assert_eq!(mode_from("nonsense"), Mode::Classic);
    }

    #[test]
    fn a_room_can_start_and_leave_the_lobby() {
        let mut room = room();
        room.attach("s1", Some(10), "ann", false).expect("join");
        let events = room.session.start(starter_bank("")).expect("start");
        assert!(!events.is_empty());
        assert_eq!(room.session.phase, Phase::Playing);
        let _ = room.elapsed();
    }
}
