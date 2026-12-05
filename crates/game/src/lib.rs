//! Authoritative game sessions.
//!
//! The server keeps one [`Session`] per room and never trusts a client with
//! game state: every score, timer and effect is computed here and broadcast as
//! an [`Event`]. Because the crate is pure (no clock, no sockets, no database)
//! the whole rule set — including all 24 powers, shields, perks, ghost
//! observation, pause and rollback — is unit-testable in microseconds.
//!
//! # Audiences
//!
//! Every [`Event`] declares who may see it ([`Audience`]). The server uses that
//! to route a frame to the room broadcast, to one socket, or to a list of
//! victims. This is what keeps `Peek` private and `Phantom` quiet without the
//! WebSocket layer having to know any power semantics.
//!
//! # Determinism
//!
//! Time is a `now` parameter, never `Instant::now()`, so a test can step the
//! clock. Shuffles are seeded ([`Session::seed`]) so a replay of the same
//! inputs produces the same events.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::collections::BTreeMap;

pub mod bots;
pub mod uno;

pub use bots::Bot;

use forgebrain_json::{obj, Value};
use forgebrain_powers::{Activation, Effect, Perk, Power, PowerState, Rejection, RewritePayload};

/// The ten game modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Normal scoring, no elimination.
    Classic,
    /// Three lives.
    Lives,
    /// Speed is worth much more than accuracy.
    Blitz,
    /// Two teams, shared score.
    Teams,
    /// Every player answers the same question at the same time, alone.
    Solo,
    /// Questions get harder each round.
    Marathon,
    /// Wrong answer ends your run.
    Survival,
    /// Only the fastest correct answer scores.
    Duel,
    /// Cooperative: the room shares one score.
    Coop,
    /// Everything at once.
    Chaos,
}

impl Mode {
    /// All ten, in lobby order.
    pub const ALL: [Mode; 10] = [
        Mode::Classic,
        Mode::Lives,
        Mode::Blitz,
        Mode::Teams,
        Mode::Solo,
        Mode::Marathon,
        Mode::Survival,
        Mode::Duel,
        Mode::Coop,
        Mode::Chaos,
    ];

    /// Wire id.
    pub const fn as_str(self) -> &'static str {
        match self {
            Mode::Classic => "classic",
            Mode::Lives => "lives",
            Mode::Blitz => "blitz",
            Mode::Teams => "teams",
            Mode::Solo => "solo",
            Mode::Marathon => "marathon",
            Mode::Survival => "survival",
            Mode::Duel => "duel",
            Mode::Coop => "coop",
            Mode::Chaos => "chaos",
        }
    }

    /// Parse a wire id.
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == raw)
    }

    /// Display title.
    pub const fn title(self) -> &'static str {
        match self {
            Mode::Classic => "Классика",
            Mode::Lives => "Три жизни",
            Mode::Blitz => "Блиц",
            Mode::Teams => "Командный",
            Mode::Solo => "Соло",
            Mode::Marathon => "Марафон",
            Mode::Survival => "Выживание",
            Mode::Duel => "Дуэль",
            Mode::Coop => "Кооператив",
            Mode::Chaos => "Хаос",
        }
    }

    /// Lives at the start, or `None` when nobody is eliminated.
    pub const fn lives(self) -> Option<u8> {
        match self {
            Mode::Lives | Mode::Survival | Mode::Chaos => Some(3),
            _ => None,
        }
    }

    /// Seconds per question for this mode.
    pub const fn timer_secs(self) -> u64 {
        match self {
            Mode::Blitz | Mode::Duel => 10,
            Mode::Chaos => 12,
            Mode::Marathon => 25,
            _ => 20,
        }
    }

    /// Two-team modes.
    pub const fn is_team(self) -> bool {
        matches!(self, Mode::Teams | Mode::Coop)
    }

    /// Base points for a correct answer.
    pub const fn base_points(self) -> i64 {
        match self {
            Mode::Blitz | Mode::Duel => 60,
            Mode::Marathon => 140,
            Mode::Chaos => 120,
            _ => 100,
        }
    }

    /// Speed bonus multiplier for this mode.
    pub const fn speed_weight(self) -> f64 {
        match self {
            Mode::Blitz | Mode::Duel => 1.0,
            Mode::Chaos => 0.5,
            Mode::Marathon => 0.2,
            _ => 0.4,
        }
    }
}

/// Room lifecycle phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Before the first question.
    Lobby,
    /// A question is live.
    Playing,
    /// Frozen by an owner/admin; the clock does not advance.
    Paused,
    /// Between questions.
    Reveal,
    /// All questions answered.
    Finished,
}

impl Phase {
    /// Wire id.
    pub const fn as_str(self) -> &'static str {
        match self {
            Phase::Lobby => "lobby",
            Phase::Playing => "playing",
            Phase::Paused => "paused",
            Phase::Reveal => "reveal",
            Phase::Finished => "finished",
        }
    }
}

/// One question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Text.
    pub text: String,
    /// Options in display order.
    pub options: Vec<String>,
    /// Correct index.
    pub correct_index: usize,
}

impl Question {
    /// Validate and build. Returns `None` for a question that cannot be asked.
    pub fn new(text: String, options: Vec<String>, correct_index: usize) -> Option<Self> {
        let text = text.trim();
        if text.chars().count() < 3 || text.chars().count() > 200 {
            return None;
        }
        if !(2..=6).contains(&options.len()) || correct_index >= options.len() {
            return None;
        }
        if options
            .iter()
            .any(|option| option.trim().is_empty() || option.chars().count() > 80)
        {
            return None;
        }
        Some(Self {
            text: text.to_string(),
            options: options
                .into_iter()
                .map(|option| option.trim().to_string())
                .collect(),
            correct_index,
        })
    }

    /// Wire shape sent to players (never includes the answer).
    pub fn to_value(&self, index: usize, order: &[usize]) -> Value {
        obj! {
            "index" => index,
            "question" => self.text.as_str(),
            "options" => Value::Array(
                order.iter()
                    .filter_map(|slot| self.options.get(*slot))
                    .map(|option| Value::from(option.as_str()))
                    .collect()
            ),
        }
    }
}

/// A timed scoring perk active on a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerkState {
    /// Which perk.
    pub perk: Perk,
    /// Unix-ish logical second when it stops applying.
    pub until: u64,
}

/// Per-player state inside a session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    /// Account id, `None` for a guest.
    pub user_id: Option<i64>,
    /// Socket id, stable per connection.
    pub sid: String,
    /// Display name.
    pub name: String,
    /// Score.
    pub score: i64,
    /// Consecutive correct answers.
    pub streak: u32,
    /// Correct answers.
    pub total_correct: u32,
    /// Lives left.
    pub lives: u8,
    /// Answered the live question already.
    pub answered: bool,
    /// Index the player picked, in option order.
    pub answer_index: Option<usize>,
    /// Watching instead of playing.
    pub spectator: bool,
    /// Team seat.
    pub team: Option<u8>,
    /// Chat silenced for the rest of the game.
    pub muted: bool,
    /// Next answer scores nothing.
    pub jinxed: bool,
    /// Cannot answer until this second.
    pub blind_until: Option<u64>,
    /// Absorbs one hostile power.
    pub shield: bool,
    /// Active perks.
    pub perks: Vec<PerkState>,
    /// Streak bonus reduced until this second.
    pub cursed_until: Option<u64>,
    /// Power usage hidden from public notices until this second.
    pub phantom_until: Option<u64>,
    /// Score multiplier armed for the next correct answer.
    pub multiplier: u8,
    /// Last score checkpoint, for `Rewind`.
    pub checkpoint: i64,
    /// Own option order (a permutation of `0..len`).
    pub option_order: Vec<usize>,
    /// Indexes hidden from this player this round.
    pub hidden_options: Vec<usize>,
    /// Socket dropped.
    pub disconnected: bool,
    /// Ghost observer: present in the room, invisible to players.
    pub ghost: bool,
    /// Set when this seat is driven by a bot rather than a socket.
    pub bot: Option<Bot>,
}

impl PlayerState {
    /// Fresh player.
    pub fn new(user_id: Option<i64>, sid: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            user_id,
            sid: sid.into(),
            name: name.into(),
            score: 0,
            streak: 0,
            total_correct: 0,
            lives: 3,
            answered: false,
            answer_index: None,
            spectator: false,
            team: None,
            muted: false,
            jinxed: false,
            blind_until: None,
            shield: false,
            perks: Vec::new(),
            cursed_until: None,
            phantom_until: None,
            multiplier: 1,
            checkpoint: 0,
            option_order: Vec::new(),
            hidden_options: Vec::new(),
            disconnected: false,
            ghost: false,
            bot: None,
        }
    }

    /// Currently active perk of `kind`.
    pub fn perk(&self, kind: Perk, now: u64) -> bool {
        self.perks
            .iter()
            .any(|state| state.perk == kind && state.until > now)
    }

    /// Public wire shape. Never contains a role, a hidden flag or a cheat hint.
    pub fn to_value(&self, now: u64) -> Value {
        obj! {
            "id" => self.sid.as_str(),
            "name" => self.name.as_str(),
            "score" => self.score,
            "streak" => self.streak,
            "lives" => self.lives,
            "team" => self.team,
            "answered" => self.answered,
            "eliminated" => self.spectator,
            "disconnected" => self.disconnected,
            "muted" => self.muted,
            "shielded" => self.shield,
            "blinded" => self.blind_until.is_some_and(|until| until > now),
            // A bot is labelled, always. It wears an avatar and shows its
            // difficulty, but it never passes itself off as a person: the mark
            // is what keeps "looks alive" from becoming "pretends to be human".
            "is_bot" => self.bot.is_some(),
            "bot" => self.bot.is_some(),
            "avatar" => self.bot.as_ref().map(|bot| bot.avatar.clone()),
            "difficulty" => self.bot.as_ref().map(|bot| bot.difficulty.as_str()),
            "temper" => self.bot.as_ref().map(|bot| bot.temper.as_str()),
        }
    }
}

/// Who may see an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// Everyone in the room.
    Room,
    /// One player's socket only.
    Player(String),
    /// The listed players only.
    These(Vec<String>),
    /// Room owners/admins observing the room.
    Staff,
}

/// Something that happened in the session.
///
/// Each variant maps to exactly one WebSocket frame name, so the transport
/// layer is a translation table rather than a second rules engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A question went live.
    Question {
        /// Question index.
        index: usize,
        /// Total questions.
        total: usize,
        /// Question and options.
        payload: Value,
        /// Seconds allowed.
        time_limit: u64,
        /// Seconds left right now.
        time_remaining: u64,
    },
    /// Score/state of every player changed.
    Players,
    /// A power was used and everyone should see it.
    PowerUsed {
        /// Caster display name.
        player: String,
        /// Power id.
        power: &'static str,
        /// One-line consequence for the ticker.
        detail: String,
    },
    /// A bot's live numbers, sent to staff after every reveal.
    ///
    /// Bots are part of the room, so the panel can show their accuracy and
    /// record without a second request. It carries nothing about the question
    /// and is never public.
    BotReport {
        /// Seat id.
        sid: String,
        /// Lifetime accuracy, percent.
        accuracy: u8,
        /// Mean seconds waited before answering.
        mean_wait_secs: u32,
        /// Matches played.
        matches: u32,
        /// Matches won.
        wins: u32,
        /// Matches lost.
        losses: u32,
    },
    /// A bot joined, left or changed profile; the panel re-reads the list.
    ///
    /// Carries the roster version so a client can drop a duplicate frame.
    BotsChanged {
        /// Roster version after the change.
        epoch: u64,
    },
    /// A power was applied quietly (Phantom).
    PowerHidden {
        /// Power id, for the staff log only.
        power: &'static str,
    },
    /// One player sees the correct option (Peek, and anything else private).
    RevealTo {
        /// The only socket allowed to see it.
        player: String,
        /// Correct index in that player's option order.
        correct_index: usize,
    },
    /// One player's board is reordered or hidden.
    ///
    /// This is per-seat state (Hint, Chaos, Reroll), so it goes to that seat
    /// alone: broadcasting it told everyone which options a rival had hidden,
    /// and made every client hide the caster's choices.
    BoardChanged {
        /// The only socket this applies to.
        player: String,
        /// New option order.
        order: Vec<usize>,
        /// Hidden indexes.
        hidden: Vec<usize>,
    },
    /// A player cannot answer yet.
    Blinded {
        /// Remaining seconds.
        seconds: u64,
    },
    /// Hostile power absorbed by a shield.
    ShieldBlocked {
        /// Player who was protected.
        player: String,
    },
    /// A player was removed from play.
    Eliminated {
        /// Player id.
        player: String,
        /// Reason code.
        reason: &'static str,
    },
    /// The clock changed.
    Clock {
        /// Seconds left.
        remaining: u64,
        /// True when the round is frozen.
        paused: bool,
    },
    /// An answer was scored.
    Answered {
        /// Player id.
        player: String,
        /// Correct?
        correct: bool,
        /// Points awarded.
        points: i64,
    },
    /// The round is over; correct index and per-player deltas.
    RevealRound {
        /// Correct index.
        correct_index: usize,
        /// Scores after the round.
        scores: Value,
    },
    /// The game finished.
    Finished {
        /// Final standings.
        standings: Value,
    },
    /// Purely visual effect (Decoy and celebration flares).
    Cosmetic {
        /// Animation id the client knows.
        animation: &'static str,
        /// Target player, when the animation is aimed.
        target: Option<String>,
    },
    /// A staff-visible notice (owner/admin).
    StaffNotice {
        /// Text.
        message: String,
    },
}

impl Event {
    /// WebSocket frame type name.
    pub const fn frame(&self) -> &'static str {
        match self {
            Event::Question { .. } => "question_emitted",
            Event::Players => "players_updated",
            Event::PowerUsed { .. } => "power_used",
            Event::PowerHidden { .. } => "power_hidden",
            Event::BotReport { .. } => "bot_report",
            Event::BotsChanged { .. } => "bots_changed",
            Event::RevealTo { .. } => "power_reveal",
            Event::BoardChanged { .. } => "options_changed",
            Event::Blinded { .. } => "blinded",
            Event::ShieldBlocked { .. } => "shield_blocked",
            Event::Eliminated { .. } => "eliminated",
            Event::Clock { .. } => "clock",
            Event::Answered { .. } => "player_answered",
            Event::RevealRound { .. } => "round_reveal",
            Event::Finished { .. } => "game_over",
            Event::Cosmetic { .. } => "cosmetic",
            Event::StaffNotice { .. } => "staff_notice",
        }
    }

    /// Payload without a `type` field.
    pub fn data(&self) -> Value {
        match self {
            Event::Question {
                index,
                total,
                payload,
                time_limit,
                time_remaining,
            } => obj! {
                "index" => *index,
                "total" => *total,
                "question" => payload.clone(),
                "time_limit" => *time_limit,
                "time_remaining" => *time_remaining,
            },
            Event::Players => obj! {},
            Event::PowerUsed {
                player,
                power,
                detail,
            } => obj! {
                "player" => player.as_str(),
                "power" => *power,
                "detail" => detail.as_str(),
            },
            Event::PowerHidden { .. } => obj! {},
            Event::BotReport {
                sid,
                accuracy,
                mean_wait_secs,
                matches,
                wins,
                losses,
            } => obj! {
                "sid" => sid.as_str(),
                "accuracy" => *accuracy,
                "mean_wait_secs" => *mean_wait_secs,
                "matches" => *matches,
                "wins" => *wins,
                "losses" => *losses,
            },
            Event::BotsChanged { epoch } => obj! { "epoch" => *epoch },
            Event::RevealTo { correct_index, .. } => {
                obj! { "correct_index" => *correct_index }
            }
            Event::BoardChanged { order, hidden, .. } => obj! {
                "order" => Value::Array(order.iter().map(|i| Value::from(*i)).collect()),
                "hidden" => Value::Array(hidden.iter().map(|i| Value::from(*i)).collect()),
            },
            Event::Blinded { seconds } => obj! { "seconds" => *seconds },
            Event::ShieldBlocked { player } => obj! { "player" => player.as_str() },
            Event::Eliminated { player, reason } => obj! {
                "player" => player.as_str(),
                "reason" => *reason,
            },
            Event::Clock { remaining, paused } => obj! {
                "remaining" => *remaining,
                "paused" => *paused,
            },
            Event::Answered {
                player,
                correct,
                points,
            } => obj! {
                "player" => player.as_str(),
                "correct" => *correct,
                "points" => *points,
            },
            Event::RevealRound {
                correct_index,
                scores,
            } => obj! {
                "correct_index" => *correct_index,
                "scores" => scores.clone(),
            },
            Event::Finished { standings } => obj! { "standings" => standings.clone() },
            Event::Cosmetic { animation, target } => obj! {
                "animation" => *animation,
                "target" => target.clone(),
            },
            Event::StaffNotice { message } => obj! { "message" => message.as_str() },
        }
    }

    /// Full frame: `{"type": ..., "data": ...}`.
    pub fn to_frame(&self) -> Value {
        obj! {
            "type" => self.frame(),
            "data" => self.data(),
        }
    }

    /// Who is allowed to receive this frame.
    pub fn audience(&self) -> Audience {
        match self {
            // A private reveal goes to one socket; everyone else would learn
            // the answer without paying for the power.
            Event::RevealTo { player, .. } => Audience::Player(player.clone()),
            // A board belongs to one seat.
            Event::BoardChanged { player, .. } => Audience::Player(player.clone()),
            // A bot's numbers are for the people running the room, never for
            // the players racing it.
            Event::PowerHidden { .. } | Event::BotReport { .. } => Audience::Staff,
            _ => Audience::Room,
        }
    }
}

/// Settings clamped at creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSettings {
    /// Mode.
    pub mode: Mode,
    /// Seconds per question.
    pub timer_secs: u64,
    /// How many questions.
    pub question_count: usize,
    /// Seat limit (ghost observers and staff do not count).
    pub max_players: usize,
    /// Topic label.
    pub topic: String,
}

impl SessionSettings {
    /// Defaults for a mode.
    pub fn for_mode(mode: Mode) -> Self {
        Self {
            mode,
            timer_secs: mode.timer_secs(),
            question_count: 10,
            max_players: 30,
            topic: "Общая тема".to_string(),
        }
    }

    /// Clamp into supported ranges so no client can ask for a 0-second round.
    pub fn clamped(mut self) -> Self {
        // Three seconds is the shortest round a human can read a question in;
        // the API documents this same floor.
        self.timer_secs = self.timer_secs.clamp(3, 120);
        self.question_count = self.question_count.clamp(1, 50);
        self.max_players = self.max_players.clamp(1, 100);
        self.topic = self.topic.chars().take(200).collect();
        self
    }
}

/// Why a session action failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    /// Wrong phase for this action.
    Phase,
    /// Room is full.
    Full,
    /// No such player.
    NoPlayer,
    /// Not the host.
    NotHost,
    /// Already answered this round.
    AlreadyAnswered,
    /// Cannot act while blinded.
    Blinded,
    /// Player is a spectator.
    Spectator,
    /// No live question.
    NoQuestion,
}

impl SessionError {
    /// Client error code.
    pub const fn code(self) -> &'static str {
        match self {
            SessionError::Phase => "wrong_phase",
            SessionError::Full => "room_full",
            SessionError::NoPlayer => "no_player",
            SessionError::NotHost => "not_host",
            SessionError::AlreadyAnswered => "already_answered",
            SessionError::Blinded => "blinded",
            SessionError::Spectator => "spectator",
            SessionError::NoQuestion => "no_question",
        }
    }
}

/// Chronicle entry: the room's history, used by `Chronicle` and by rollback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChronicleEntry {
    /// Logical second.
    pub at: u64,
    /// What happened.
    pub what: String,
    /// Actor account id, when there was one.
    pub actor: Option<i64>,
}

/// A score snapshot taken before a destructive action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// Monotonic id inside the session.
    pub id: u64,
    /// Logical second.
    pub at: u64,
    /// Label.
    pub label: String,
    /// Scores by player sid.
    pub scores: BTreeMap<String, i64>,
    /// Question index at the time.
    pub current: usize,
}

/// One live session (a room).
#[derive(Debug, Clone)]
pub struct Session {
    /// Join code.
    pub code: String,
    /// Host account id.
    pub host_user_id: i64,
    /// Phase.
    pub phase: Phase,
    /// Settings.
    pub settings: SessionSettings,
    /// Players, in join order.
    pub players: Vec<PlayerState>,
    /// Questions.
    pub questions: Vec<Question>,
    /// Current question index.
    pub current: usize,
    /// Logical clock (seconds since the session was created).
    pub now: u64,
    /// Absolute deadline of the live question, in the same clock.
    pub deadline: Option<u64>,
    /// Per-player power meters (budget + cooldowns).
    pub meters: BTreeMap<String, PowerState>,
    /// Accounts observing invisibly.
    pub ghosts: Vec<i64>,
    /// History.
    pub chronicle: Vec<ChronicleEntry>,
    /// Checkpoints for rollback.
    pub checkpoints: Vec<Checkpoint>,
    /// Shuffle seed, so replays are deterministic.
    pub seed: u64,
    /// Set when the room was closed.
    pub closed: bool,
    /// Seconds left when the room was paused, restored on resume.
    pub paused_remaining: Option<u64>,
    /// Roster version, bumped on every bot change so a client can drop stale
    /// duplicate frames.
    pub bot_epoch: u64,
    next_checkpoint: u64,
}

impl Session {
    /// Create a room in the lobby.
    pub fn new(
        code: impl Into<String>,
        host_user_id: i64,
        settings: SessionSettings,
        seed: u64,
    ) -> Self {
        Self {
            code: code.into(),
            host_user_id,
            phase: Phase::Lobby,
            settings: settings.clamped(),
            players: Vec::new(),
            questions: Vec::new(),
            current: 0,
            now: 0,
            deadline: None,
            meters: BTreeMap::new(),
            ghosts: Vec::new(),
            chronicle: Vec::new(),
            checkpoints: Vec::new(),
            seed,
            closed: false,
            paused_remaining: None,
            bot_epoch: 0,
            next_checkpoint: 1,
        }
    }

    /// Advance the logical clock.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
    }

    fn log(&mut self, what: impl Into<String>, actor: Option<i64>) {
        self.chronicle.push(ChronicleEntry {
            at: self.now,
            what: what.into(),
            actor,
        });
    }

    /// Find a player by session id.
    pub fn player(&self, sid: &str) -> Option<&PlayerState> {
        self.players.iter().find(|player| player.sid == sid)
    }

    /// Find a player mutably.
    pub fn player_mut(&mut self, sid: &str) -> Option<&mut PlayerState> {
        self.players.iter_mut().find(|player| player.sid == sid)
    }

    /// Resolve a target by sid or display name (case-insensitive).
    pub fn resolve(&self, needle: &str) -> Option<&PlayerState> {
        let needle = needle.trim();
        let lower = needle.to_lowercase();
        self.players
            .iter()
            .find(|player| player.sid == needle || player.name.to_lowercase() == lower)
    }

    /// Seated players (ghosts, spectators excluded).
    fn seated(&self) -> impl Iterator<Item = &PlayerState> {
        self.players
            .iter()
            .filter(|player| !player.ghost && !player.spectator)
    }

    /// Join a player. A returning account keeps its state (reconnect).
    pub fn join(
        &mut self,
        user_id: Option<i64>,
        sid: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<Vec<Event>, SessionError> {
        let sid = sid.into();
        let name = name.into();
        if self.closed {
            return Err(SessionError::Phase);
        }
        // Reconnect: same account, new socket.
        if let Some(user_id) = user_id {
            if let Some(index) = self
                .players
                .iter()
                .position(|player| player.user_id == Some(user_id) && !player.ghost)
            {
                let old_sid = self.players[index].sid.clone();
                let meter = self.meters.remove(&old_sid);
                let player = &mut self.players[index];
                player.sid = sid.clone();
                player.disconnected = false;
                if let Some(meter) = meter {
                    self.meters.insert(sid, meter);
                }
                self.log(format!("{name} переподключился"), Some(user_id));
                return Ok(vec![Event::Players]);
            }
        }
        let seated = self.seated().count();
        let spectator = seated >= self.settings.max_players && self.phase != Phase::Lobby;
        if seated >= self.settings.max_players && self.phase == Phase::Lobby {
            return Err(SessionError::Full);
        }
        let mut player = PlayerState::new(user_id, sid.clone(), name.clone());
        player.spectator = spectator;
        player.lives = self.settings.mode.lives().unwrap_or(1);
        if self.settings.mode.is_team() {
            player.team = Some((seated % 2) as u8);
        }
        self.players.push(player);
        self.meters.insert(sid, PowerState::new());
        self.log(format!("{name} вошёл в комнату"), user_id);
        Ok(vec![Event::Players])
    }

    /// How many seats are taken by players (bots included, ghosts excluded).
    pub fn seated_count(&self) -> usize {
        self.seated().count()
    }

    /// How many bots are seated in this room.
    pub fn bot_count(&self) -> usize {
        self.players
            .iter()
            .filter(|player| player.bot.is_some())
            .count()
    }

    /// Seat one more bot, from `seed` and the room's own state.
    ///
    /// Returns `None` when the room is full or already holds
    /// [`bots::MAX_BOTS_PER_ROOM`] bots. A bot is a normal seat: it counts
    /// against `max_players` and appears in the standings.
    pub fn add_bot(&mut self) -> Option<&PlayerState> {
        if self.closed || self.bot_count() >= bots::MAX_BOTS_PER_ROOM {
            return None;
        }
        if self.seated().count() >= self.settings.max_players {
            return None;
        }
        let id = self.next_bot_id();
        let bot = bots::Bot::seeded(
            id,
            bots::name_for(id),
            self.seed,
            bots::default_difficulty(self.seed, id),
            bots::default_temper(self.seed, id),
        );
        let mut seat = bot.seating();
        if self.settings.mode.is_team() {
            seat.team = Some((self.seated().count() % 2) as u8);
        }
        seat.lives = self.settings.mode.lives().unwrap_or(1);
        let sid = seat.sid.clone();
        let name = seat.name.clone();
        self.players.push(seat);
        self.meters.insert(sid, PowerState::new());
        self.log(format!("{name} вошёл в комнату"), None);
        self.players.last()
    }

    /// Seat a bot with an explicit profile, as the room panel asks for.
    ///
    /// Returns the new seat id, or `None` when the room is closed, full or at
    /// the bot ceiling. A name already in the room is rejected so two bots
    /// never share a label — the caller asks for a fresh name instead.
    pub fn add_bot_with(
        &mut self,
        name: &str,
        difficulty: bots::Difficulty,
        temper: bots::Temper,
        avatar: Option<&str>,
    ) -> Option<String> {
        if self.closed || self.bot_count() >= bots::MAX_BOTS_PER_ROOM {
            return None;
        }
        if self.seated().count() >= self.settings.max_players {
            return None;
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 24 {
            return None;
        }
        if self
            .players
            .iter()
            .any(|player| player.name.eq_ignore_ascii_case(name))
        {
            return None;
        }
        let id = self.next_bot_id();
        let mut bot = bots::Bot::seeded(id, name, self.seed, difficulty, temper);
        if let Some(avatar) = avatar {
            if bots::AVATARS.contains(&avatar) {
                bot.avatar = avatar.to_string();
            }
        }
        let mut seat = bot.seating();
        if self.settings.mode.is_team() {
            seat.team = Some((self.seated().count() % 2) as u8);
        }
        seat.lives = self.settings.mode.lives().unwrap_or(1);
        let sid = seat.sid.clone();
        self.players.push(seat);
        self.meters.insert(sid.clone(), PowerState::new());
        self.log(format!("{name} вошёл в комнату"), None);
        Some(sid)
    }

    /// Change a bot's name, difficulty, temper or avatar by seat id.
    ///
    /// Only a bot seat can be edited; a human seat is never touched. Returns
    /// false when the seat is not a bot, the name is taken, or the profile is
    /// otherwise refused.
    pub fn configure_bot(
        &mut self,
        sid: &str,
        name: Option<&str>,
        difficulty: Option<bots::Difficulty>,
        temper: Option<bots::Temper>,
        avatar: Option<&str>,
    ) -> bool {
        let taken: Vec<String> = self
            .players
            .iter()
            .filter(|player| player.sid != sid)
            .map(|player| player.name.to_lowercase())
            .collect();
        let Some(index) = self.players.iter().position(|player| player.sid == sid) else {
            return false;
        };
        if self.players[index].bot.is_none() {
            return false;
        }
        let Some(mut bot) = self.players[index].bot.clone() else {
            return false;
        };
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 24 {
                return false;
            }
            if taken.contains(&name.to_lowercase()) {
                return false;
            }
            bot.name = name.to_string();
        }
        if let Some(avatar) = avatar {
            if !bots::AVATARS.contains(&avatar) {
                return false;
            }
            bot.avatar = avatar.to_string();
        }
        if let Some(difficulty) = difficulty {
            bot.difficulty = difficulty;
            bot.skill = bots::band_skill(difficulty, bot.temper, self.seed, bot.id);
        }
        if let Some(temper) = temper {
            bot.temper = temper;
            bot.skill = bots::band_skill(bot.difficulty, temper, self.seed, bot.id);
            bot.hesitation =
                bots::band_hesitation(bot.difficulty, temper, self.seed, u64::from(bot.id));
        }
        self.players[index].name = bot.name.clone();
        self.players[index].bot = Some(bot);
        self.log(
            format!("профиль бота {} изменён", self.players[index].name),
            None,
        );
        true
    }

    /// Remove one bot by seat id, leaving no meter or seat behind.
    pub fn remove_bot_by_sid(&mut self, sid: &str) -> bool {
        let Some(index) = self
            .players
            .iter()
            .position(|player| player.sid == sid && player.bot.is_some())
        else {
            return false;
        };
        let name = self.players[index].name.clone();
        self.players.remove(index);
        self.meters.remove(sid);
        self.log(format!("{name} удалён"), None);
        true
    }

    /// The next unused bot name, so the panel never offers a duplicate.
    ///
    /// Walks the palette in order and falls back past its end, which is what
    /// keeps two bots from ever sharing a label.
    pub fn free_bot_name(&self) -> String {
        let taken: Vec<String> = self
            .players
            .iter()
            .map(|player| player.name.to_lowercase())
            .collect();
        for index in 0..(bots::NAMES.len() as u32 * 4) {
            let candidate = bots::name_for(index);
            if !taken.contains(&candidate.to_lowercase()) {
                return candidate;
            }
        }
        // Every palette name is in use: derive one that still cannot collide.
        let mut index = self.players.len() as u32;
        loop {
            let candidate = format!("Бот {}", index + 1);
            if !taken.contains(&candidate.to_lowercase()) {
                return candidate;
            }
            index += 1;
        }
    }

    /// A counter the client can watch to know its bot list is stale.
    ///
    /// Every change to the roster bumps it, so a panel that receives two
    /// `bots_changed` frames in a row can ignore the duplicate.
    pub fn bump_bot_epoch(&mut self) {
        self.bot_epoch = self.bot_epoch.wrapping_add(1);
    }

    /// Current bot roster version.
    pub fn bot_epoch(&self) -> u64 {
        self.bot_epoch
    }

    /// The public profile of every bot in the room.
    pub fn bot_profiles(&self) -> Vec<forgebrain_json::Value> {
        self.players
            .iter()
            .filter_map(|player| player.bot.as_ref())
            .map(|bot| bot.to_profile_value())
            .collect()
    }

    /// Record the finished match for every bot, so their stats accumulate.
    fn record_bot_finish(&mut self) {
        let standings = self.standings();
        for player in &mut self.players {
            let Some(bot) = player.bot.as_mut() else {
                continue;
            };
            let place = standings
                .iter()
                .position(|(name, _)| name == &player.name)
                .map_or(standings.len(), |index| index + 1);
            bot.record_match(place);
        }
    }

    /// Fill the lobby up to `total` seats with bots, stopping at the room limit.
    ///
    /// Returns how many were actually seated.
    pub fn add_lobby_bots(&mut self, total: usize) -> usize {
        let mut seated = 0;
        while self.seated().count() < total {
            if self.add_bot().is_none() {
                break;
            }
            seated += 1;
        }
        seated
    }

    /// Send `count` bots into this room, whoever is playing in it.
    ///
    /// This is the staff action: it works in any phase, by design — a Cheater
    /// or the Owner may drop bots on a live game. The hard cap still applies.
    pub fn send_bot(&mut self, count: usize) -> usize {
        let mut sent = 0;
        for _ in 0..count {
            if self.add_bot().is_none() {
                break;
            }
            sent += 1;
        }
        sent
    }

    /// Remove the most recently seated bot, freeing its seat.
    pub fn remove_bot(&mut self) -> bool {
        let Some(index) = self.players.iter().rposition(|player| player.bot.is_some()) else {
            return false;
        };
        let sid = self.players[index].sid.clone();
        let name = self.players[index].name.clone();
        self.players.remove(index);
        self.meters.remove(&sid);
        self.log(format!("{name} удалён"), None);
        true
    }

    /// Remove every bot in the room.
    pub fn clear_bots(&mut self) -> usize {
        let before = self.bot_count();
        self.players.retain(|player| player.bot.is_none());
        self.meters
            .retain(|sid, _| self.players.iter().any(|player| &player.sid == sid));
        before
    }

    /// Seats whose bot should answer by `now`.
    ///
    /// The room clock calls this once a second and then calls [`Session::answer`]
    /// for each returned id — the same entry point a socket uses, so a bot can
    /// never bypass a rule.
    pub fn bots_ready_to_answer(&self, now: u64) -> Vec<String> {
        self.bots_wanting_answer(now)
            .into_iter()
            .filter(|sid| !self.is_bot_blinded(sid, now))
            .collect()
    }

    /// The bots that are due to answer, including any that are currently
    /// blinded. The room clock uses [`Session::bots_ready_to_answer`], which
    /// drops the blinded ones; this is exposed so a caller can explain a skip.
    pub fn bots_wanting_answer(&self, now: u64) -> Vec<String> {
        if self.phase != Phase::Playing || self.closed || self.paused_remaining.is_some() {
            return Vec::new();
        }
        if self.questions.get(self.current).is_none() {
            return Vec::new();
        }
        let timer = self.settings.timer_secs.max(1);
        let elapsed = self
            .deadline
            .map(|deadline| timer.saturating_sub(deadline.saturating_sub(now)))
            .unwrap_or(timer);
        self.players
            .iter()
            .filter(|player| !player.spectator && !player.answered && !player.disconnected)
            .filter_map(|player| {
                let bot = player.bot.as_ref()?;
                if bot.wants_to_answer(self.seed, self.current, timer, elapsed) {
                    Some(player.sid.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Are this bot's eyes covered at `now`? A blinded bot does not press:
    /// the same `SessionError::Blinded` a human socket would get.
    pub fn is_bot_blinded(&self, sid: &str, now: u64) -> bool {
        self.player(sid)
            .is_some_and(|player| player.blind_until.is_some_and(|until| until > now))
    }

    /// The option slot a seated bot picks for the live question.
    ///
    /// The bot decides from [`bots::BotView`] only: the question text and the
    /// options **as this seat sees them**. `Question::correct_index` is never
    /// read here, so a bot cannot know the answer before the reveal — the
    /// knowledge check in `bots::Bot::decide` is the entire brain.
    pub fn bot_choice(&self, sid: &str) -> Option<usize> {
        self.bot_decision(sid).map(|decision| decision.slot)
    }

    /// The bot's full decision (slot plus whether it believed it knew).
    pub fn bot_decision(&self, sid: &str) -> Option<bots::BotDecision> {
        let player = self.player(sid)?;
        let bot = player.bot.as_ref()?;
        let question = self.questions.get(self.current)?;
        // This seat's board: `option_order` maps slot -> dealt index, and an
        // empty order means "as dealt".
        let board: Vec<usize> = if player.option_order.is_empty() {
            (0..question.options.len()).collect()
        } else {
            player.option_order.clone()
        };
        let visible: Vec<String> = board
            .iter()
            .filter_map(|index| question.options.get(*index).cloned())
            .collect();
        if visible.len() != board.len() {
            // A rewrite raced the board; the bot sits this press out rather
            // than pressing an index that no longer exists.
            return None;
        }
        let hidden: Vec<usize> = board
            .iter()
            .enumerate()
            .filter(|(_, dealt)| player.hidden_options.contains(dealt))
            .map(|(slot, _)| slot)
            .collect();
        let view = bots::BotView {
            question: &question.text,
            options: &visible,
            hidden: &hidden,
        };
        Some(bot.decide(self.seed, self.current, &view))
    }

    fn next_bot_id(&self) -> u32 {
        self.players
            .iter()
            .filter_map(|player| player.bot.as_ref().map(|bot| bot.id))
            .max()
            .map_or(0, |id| id + 1)
    }

    /// Remove a player (leave).
    pub fn leave(&mut self, sid: &str) -> Vec<Event> {
        let before = self.players.len();
        self.players.retain(|player| player.sid != sid);
        self.meters.remove(sid);
        if self.players.len() == before {
            return Vec::new();
        }
        self.log(format!("участник {sid} вышел"), None);
        vec![Event::Players]
    }

    /// Enter as a ghost observer: present, invisible, not a participant.
    pub fn ghost_enter(&mut self, user_id: i64, name: &str) -> Vec<Event> {
        if !self.ghosts.contains(&user_id) {
            self.ghosts.push(user_id);
        }
        self.log(format!("{name} наблюдает скрытно"), Some(user_id));
        // Players are not told. Staff is.
        vec![Event::StaffNotice {
            message: format!("{name} вошёл в режиме наблюдения"),
        }]
    }

    /// Leave ghost observation.
    pub fn ghost_leave(&mut self, user_id: i64, name: &str) -> Vec<Event> {
        self.ghosts.retain(|id| *id != user_id);
        self.log(format!("{name} завершил скрытое наблюдение"), Some(user_id));
        vec![Event::StaffNotice {
            message: format!("{name} вышел из режима наблюдения"),
        }]
    }

    /// Is this account currently a ghost in this room?
    pub fn is_ghost(&self, user_id: i64) -> bool {
        self.ghosts.contains(&user_id)
    }

    /// Switch from ghost observation to real participation.
    pub fn ghost_join_as_player(
        &mut self,
        user_id: i64,
        sid: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<Vec<Event>, SessionError> {
        self.ghosts.retain(|id| *id != user_id);
        self.join(Some(user_id), sid, name)
    }

    /// Install the question set and start the first round.
    pub fn start(&mut self, questions: Vec<Question>) -> Result<Vec<Event>, SessionError> {
        if self.phase != Phase::Lobby || questions.is_empty() {
            return Err(SessionError::Phase);
        }
        self.questions = questions;
        self.current = 0;
        self.phase = Phase::Playing;
        self.deadline = Some(self.now + self.settings.timer_secs);
        // Compute the boards before borrowing the players mutably.
        let boards: Vec<Vec<usize>> = self
            .players
            .iter()
            .map(|player| self.option_order_for(player.team))
            .collect();
        for (player, order) in self.players.iter_mut().zip(boards) {
            player.answered = false;
            player.answer_index = None;
            player.multiplier = 1;
            player.hidden_options.clear();
            player.option_order = order;
        }
        self.log("игра началась", None);
        let mut events = vec![self.question_event()];
        events.push(Event::Players);
        Ok(events)
    }

    /// Build an option order for a player, shuffled for everyone in Chaos-like
    /// situations but identical inside a team so teammates see the same board.
    fn option_order_for(&self, team: Option<u8>) -> Vec<usize> {
        let Some(question) = self.questions.get(self.current) else {
            return Vec::new();
        };
        let mut order: Vec<usize> = (0..question.options.len()).collect();
        if let Some(team) = team {
            // Team members share the order derived from the team seat.
            shuffle(
                &mut order,
                self.seed ^ u64::from(team) ^ self.current as u64,
            );
        }
        order
    }

    fn question_event(&self) -> Event {
        let question = self.questions.get(self.current);
        let payload = match question {
            Some(question) => {
                let order: Vec<usize> = match self.players.first() {
                    Some(player) if !player.option_order.is_empty() => player.option_order.clone(),
                    _ => (0..question.options.len()).collect(),
                };
                question.to_value(self.current, &order)
            }
            None => obj! {},
        };
        let remaining = self.remaining();
        Event::Question {
            index: self.current,
            total: self.questions.len(),
            payload,
            time_limit: self.settings.timer_secs,
            time_remaining: remaining,
        }
    }

    /// Seconds left on the live question (0 when there is none).
    pub fn remaining(&self) -> u64 {
        // While paused the clock is frozen at the pause boundary; a tick must
        // not "use up" paused time, otherwise resume would hand out extra.
        if self.phase == Phase::Paused {
            if let Some(left) = self.paused_remaining {
                return left;
            }
        }
        match self.deadline {
            Some(deadline) => deadline.saturating_sub(self.now),
            None => 0,
        }
    }

    /// Pause the clock (Admin/Owner "World Pause").
    pub fn pause(&mut self) -> Vec<Event> {
        if self.phase == Phase::Playing {
            self.phase = Phase::Paused;
            let left = self.remaining();
            self.paused_remaining = Some(left);
            // Park the deadline on the pause boundary: `remaining()` reads the
            // frozen value from here on.
            self.deadline = Some(self.now + left);
            self.log("игра приостановлена", None);
        }
        vec![Event::Clock {
            remaining: self.paused_remaining.unwrap_or_default(),
            paused: true,
        }]
    }

    /// Resume the clock, keeping the remaining seconds.
    pub fn resume(&mut self) -> Vec<Event> {
        if self.phase == Phase::Paused {
            self.phase = Phase::Playing;
            let left = self
                .paused_remaining
                .take()
                .unwrap_or(self.settings.timer_secs);
            self.deadline = Some(self.now + left);
            self.log("игра продолжена", None);
        }
        vec![Event::Clock {
            remaining: self.remaining(),
            paused: false,
        }]
    }

    /// Admit one answer. Returns the events to broadcast.
    pub fn answer(
        &mut self,
        sid: &str,
        option_slot: usize,
        now: u64,
    ) -> Result<Vec<Event>, SessionError> {
        self.now = now;
        if self.phase != Phase::Playing {
            return Err(SessionError::Phase);
        }
        let Some(question) = self.questions.get(self.current) else {
            return Err(SessionError::NoQuestion);
        };
        let correct_slot = {
            let order = self
                .player(sid)
                .map(|player| player.option_order.clone())
                .unwrap_or_default();
            if order.is_empty() {
                question.correct_index
            } else {
                order
                    .iter()
                    .position(|original| *original == question.correct_index)
                    .unwrap_or(question.correct_index)
            }
        };
        // How long the seat took to press, before any borrow of `self`.
        let waited = self.settings.timer_secs.saturating_sub(self.remaining());
        let speed = self.remaining() as f64 / self.settings.timer_secs.max(1) as f64;
        let leader_before = self.leader_score(Some(sid));
        let mode = self.settings.mode;

        let (correct, points, member_scored) = {
            let Some(player) = self.player_mut(sid) else {
                return Err(SessionError::NoPlayer);
            };
            if player.spectator {
                return Err(SessionError::Spectator);
            }
            if player.answered {
                return Err(SessionError::AlreadyAnswered);
            }
            if player.blind_until.is_some_and(|until| until > now) {
                return Err(SessionError::Blinded);
            }
            player.answered = true;
            player.answer_index = Some(option_slot);

            let correct = option_slot == correct_slot;
            if let Some(bot) = player.bot.as_mut() {
                // Lifetime stats the panel shows; a bot's own numbers, not a
                // claim about a human. `waited` was measured before the borrow.
                bot.record_answer(correct, waited);
            }
            let previous = player.score;
            let points = score_answer(player, correct, mode, speed, now);
            (correct, points, player.score > previous)
        };

        let mut events = Vec::new();
        events.push(Event::Answered {
            player: sid.to_string(),
            correct,
            points,
        });

        // Magnet: rivals earn a bonus while a Magnet perk is live.
        if member_scored && correct {
            let beneficiaries: Vec<String> = self
                .players
                .iter()
                .filter(|player| {
                    player.sid != sid && !player.spectator && player.perk(Perk::Magnet, now)
                })
                .map(|player| player.sid.clone())
                .collect();
            for benefactor in beneficiaries {
                let bonus = (points / 2).max(10);
                if let Some(player) = self.player_mut(&benefactor) {
                    player.score += bonus;
                }
                let name = self.name_of(&benefactor);
                events.push(Event::PowerUsed {
                    player: name,
                    power: Power::Magnet.as_str(),
                    detail: format!("+{bonus} за ответ соперника"),
                });
            }
        }

        // Crown: bonus when this answer takes the lead on speed.
        if correct && leader_before <= points {
            let crowned = self
                .player(sid)
                .is_some_and(|player| player.perk(Perk::Crown, now));
            if crowned {
                let bonus = points / 4 + 25;
                if let Some(player) = self.player_mut(sid) {
                    player.score += bonus;
                }
                let name = self.name_of(sid);
                events.push(Event::PowerUsed {
                    player: name,
                    power: Power::Crown.as_str(),
                    detail: format!("+{bonus} за выход вперёд"),
                });
            }
        }

        if self.all_answered() {
            events.extend(self.reveal());
        }
        events.push(Event::Players);
        Ok(events)
    }

    fn name_of(&self, sid: &str) -> String {
        self.player(sid)
            .map(|player| player.name.clone())
            .unwrap_or_default()
    }

    fn leader_score(&self, excluding: Option<&str>) -> i64 {
        self.seated()
            .filter(|player| Some(player.sid.as_str()) != excluding)
            .map(|player| player.score)
            .max()
            .unwrap_or(0)
    }

    /// Has everyone still playing answered?
    pub fn all_answered(&self) -> bool {
        let mut any = false;
        for player in self.players.iter().filter(|p| !p.spectator && !p.ghost) {
            any = true;
            if !player.answered {
                return false;
            }
        }
        any
    }

    /// End the round: reveal the answer, reset answers, advance or finish.
    pub fn reveal(&mut self) -> Vec<Event> {
        let Some(question) = self.questions.get(self.current).cloned() else {
            return Vec::new();
        };
        // A reveal only means something while a question is live. Without this
        // guard the second call (pump and a late answer both firing) replayed
        // the last round, counted the match twice for every bot and pushed a
        // duplicate `game_over` to the room.
        if !matches!(self.phase, Phase::Playing | Phase::Paused) {
            return Vec::new();
        }
        let scores: Value = obj! {
            "players" => Value::Array(
                self.players
                    .iter()
                    .map(|player| obj! {
                        "id" => player.sid.as_str(),
                        "name" => player.name.as_str(),
                        "score" => player.score,
                        "streak" => player.streak,
                    })
                    .collect()
            )
        };
        let mut events = vec![Event::RevealRound {
            correct_index: question.correct_index,
            scores,
        }];

        for player in &mut self.players {
            player.answered = false;
            player.answer_index = None;
            player.hidden_options.clear();
            player.checkpoint = player.score;
        }

        // Each bot's own accuracy for this round, for the panel. Private to
        // staff: it is a bot's self-report, not public game information.
        for player in &self.players {
            let Some(bot) = player.bot.as_ref() else {
                continue;
            };
            events.push(Event::BotReport {
                sid: player.sid.clone(),
                accuracy: bot.mean_accuracy(),
                mean_wait_secs: bot.mean_wait_secs(),
                matches: bot.matches,
                wins: bot.wins,
                losses: bot.losses,
            });
        }

        if self.current + 1 >= self.questions.len() {
            self.phase = Phase::Finished;
            self.deadline = None;
            self.log("игра завершена", None);
            self.record_bot_finish();
            events.push(self.finished_event());
            return events;
        }

        self.current += 1;
        self.phase = Phase::Playing;
        self.deadline = Some(self.now + self.settings.timer_secs);
        for index in 0..self.players.len() {
            let team = self.players[index].team;
            self.players[index].option_order = self.option_order_for(team);
        }
        events.push(self.question_event());
        events
    }

    /// Final standings, highest first.
    pub fn standings(&self) -> Vec<(String, i64)> {
        let mut list: Vec<(String, i64)> = self
            .players
            .iter()
            .filter(|player| !player.ghost)
            .map(|player| (player.name.clone(), player.score))
            .collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list
    }

    fn finished_event(&self) -> Event {
        Event::Finished {
            standings: Value::Array(
                self.standings()
                    .into_iter()
                    .map(|(name, score)| {
                        // The result table says which rows were bots: a human's
                        // record must never quietly absorb a machine's win.
                        let bot = self
                            .players
                            .iter()
                            .find(|player| player.name == name)
                            .and_then(|player| player.bot.as_ref())
                            .map(|bot| {
                                obj! {
                                    "avatar" => bot.avatar.clone(),
                                    "difficulty" => bot.difficulty.as_str(),
                                    "temper" => bot.temper.as_str(),
                                }
                            });
                        obj! { "name" => name, "score" => score, "bot" => bot.is_some(), "profile" => bot }
                    })
                    .collect(),
            ),
        }
    }

    /// Activate a power for one player.
    ///
    /// The power engine ([`PowerState::activate`]) owns budget/cooldown/uses;
    /// this method owns the *effect*. Returning `None` from the effect closure
    /// means "nothing would change", and the meter is not charged.
    pub fn activate_power(
        &mut self,
        sid: &str,
        power: Power,
        target: Option<&str>,
        rewrite: Option<RewritePayload>,
        now: u64,
    ) -> Result<(Vec<Event>, Value), Rejection> {
        self.now = now;
        if !matches!(self.phase, Phase::Playing | Phase::Paused) {
            return Err(Rejection::NotPlaying);
        }
        let question_live = self.questions.get(self.current).is_some();
        let caster_team = self.player(sid).and_then(|player| player.team);
        let target_sid = match target {
            Some(needle) => {
                let resolved = self
                    .resolve(needle)
                    .filter(|player| player.sid != sid && !player.spectator && !player.ghost)
                    .map(|player| player.sid.clone());
                if power.targeting().needs_target() && resolved.is_none() {
                    return Err(Rejection::BadTarget);
                }
                resolved
            }
            None => None,
        };

        let request = Activation {
            power,
            target: target_sid.as_deref(),
            now_secs: now,
            question_live,
            team_mode: self.settings.mode.is_team(),
            caster_team,
            rewrite,
        };

        // Plan against the current state *before* taking the mutable borrow on
        // the meter: the plan is also what decides whether the meter is charged.
        let planned = self.plan_power(sid, &request, target_sid.as_deref());
        let effects = {
            let meter = self.meters.entry(sid.to_string()).or_default();
            meter.activate(&request, |_| planned)?.effects
        };
        let mut events = self.apply_effects(sid, power, &effects);
        let meter = self
            .meters
            .get(sid)
            .map(|meter| meter.snapshot(now))
            .unwrap_or(Value::Null);
        events.push(Event::Players);
        Ok((events, meter))
    }

    /// Compute the effects of a power against current state, without charging.
    fn plan_power(
        &self,
        sid: &str,
        request: &Activation<'_>,
        target_sid: Option<&str>,
    ) -> Option<Vec<Effect>> {
        let power = request.power;
        let me = self.player(sid)?;
        let now = request.now_secs;
        match power {
            Power::Peek => {
                let question = self.questions.get(self.current)?;
                Some(vec![Effect::RevealAnswer {
                    correct_index: question.correct_index,
                }])
            }
            Power::Freeze => self
                .deadline
                .map(|_| vec![Effect::ExtendClock { seconds: 10 }]),
            Power::Double => {
                if me.multiplier > 1 {
                    None
                } else {
                    Some(vec![Effect::ArmMultiplier {
                        player: sid.to_string(),
                        factor: 2,
                    }])
                }
            }
            Power::Nova => {
                if me.multiplier > 1 {
                    None
                } else {
                    Some(vec![
                        Effect::ArmMultiplier {
                            player: sid.to_string(),
                            factor: 3,
                        },
                        Effect::Cosmetic {
                            player: sid.to_string(),
                            animation: "nova-flare",
                        },
                    ])
                }
            }
            Power::Steal => {
                let (leader_sid, leader_score) = self
                    .players
                    .iter()
                    .filter(|player| player.sid != sid && !player.spectator && !player.ghost)
                    .map(|player| (player.sid.clone(), player.score))
                    .max_by_key(|(_, score)| *score)?;
                if leader_score <= 0 {
                    return None;
                }
                let amount = leader_score.min(50);
                Some(vec![Effect::MovePoints {
                    from: leader_sid,
                    to: sid.to_string(),
                    amount,
                }])
            }
            Power::Leech => {
                let payers: Vec<(String, i64)> = self
                    .players
                    .iter()
                    .filter(|player| {
                        player.sid != sid && !player.spectator && !player.ghost && player.score > 0
                    })
                    .map(|player| (player.sid.clone(), player.score.min(25)))
                    .collect();
                if payers.is_empty() {
                    return None;
                }
                let mut effects: Vec<Effect> = payers
                    .into_iter()
                    .map(|(payer, amount)| Effect::MovePoints {
                        from: payer,
                        to: sid.to_string(),
                        amount,
                    })
                    .collect();
                effects.push(Effect::Cosmetic {
                    player: sid.to_string(),
                    animation: "leech-drain",
                });
                Some(effects)
            }
            Power::Swap => {
                let (leader_sid, leader_score) = self
                    .players
                    .iter()
                    .filter(|player| player.sid != sid && !player.spectator && !player.ghost)
                    .map(|player| (player.sid.clone(), player.score))
                    .max_by_key(|(_, score)| *score)?;
                if leader_score <= me.score {
                    return None;
                }
                Some(vec![
                    Effect::SetScore {
                        player: leader_sid,
                        score: me.score,
                    },
                    Effect::SetScore {
                        player: sid.to_string(),
                        score: leader_score,
                    },
                ])
            }
            Power::Hijack => {
                let victim = target_sid?;
                let victim_state = self.player(victim)?;
                if victim_state.spectator {
                    return None;
                }
                let points = victim_state.score;
                Some(vec![
                    Effect::MovePoints {
                        from: victim.to_string(),
                        to: sid.to_string(),
                        amount: points,
                    },
                    Effect::KnockOut {
                        player: victim.to_string(),
                    },
                ])
            }
            Power::Rewrite => {
                let payload = request.rewrite.clone()?;
                let question = Question::new(payload.text, payload.options, payload.correct_index)?;
                Some(vec![Effect::ReplaceQuestion {
                    text: question.text,
                    options: question.options,
                    correct_index: question.correct_index,
                }])
            }
            Power::Mute => {
                let victim = target_sid?;
                if self.player(victim)?.muted {
                    None
                } else {
                    Some(vec![Effect::MuteChat {
                        player: victim.to_string(),
                    }])
                }
            }
            Power::Jinx => {
                let victim = target_sid?;
                if self.player(victim)?.jinxed {
                    None
                } else {
                    Some(vec![Effect::CurseAnswer {
                        player: victim.to_string(),
                    }])
                }
            }
            Power::Blind => {
                let victim = target_sid?;
                if self.player(victim)?.is_blind(now) {
                    None
                } else {
                    Some(vec![Effect::Blind {
                        player: victim.to_string(),
                        seconds: 10,
                    }])
                }
            }
            Power::Hint => {
                let question = self.questions.get(self.current)?;
                let hidden: Vec<usize> = (0..question.options.len())
                    .filter(|index| *index != question.correct_index)
                    .take(2)
                    .collect();
                if hidden.is_empty() {
                    None
                } else {
                    Some(vec![Effect::HideOptions {
                        player: sid.to_string(),
                        indexes: hidden,
                    }])
                }
            }
            Power::Chaos => {
                let opponents: Vec<String> = self
                    .players
                    .iter()
                    .filter(|player| player.sid != sid && !player.spectator && !player.ghost)
                    .map(|player| player.sid.clone())
                    .collect();
                if opponents.is_empty() {
                    return None;
                }
                Some(
                    opponents
                        .into_iter()
                        .map(|player| Effect::ShuffleOptions {
                            player,
                            order: Vec::new(),
                        })
                        .collect(),
                )
            }
            Power::Shield => {
                if me.shield {
                    None
                } else {
                    Some(vec![Effect::GrantShield {
                        player: sid.to_string(),
                    }])
                }
            }
            Power::Rewind => {
                if me.score == me.checkpoint {
                    None
                } else {
                    Some(vec![Effect::SetScore {
                        player: sid.to_string(),
                        score: me.checkpoint,
                    }])
                }
            }
            Power::Magnet => Some(vec![Effect::GrantPerk {
                player: sid.to_string(),
                perk: Perk::Magnet,
                seconds: 30,
            }]),
            Power::Overclock => {
                if me.perk(Perk::Overclock, now) {
                    None
                } else {
                    Some(vec![Effect::GrantPerk {
                        player: sid.to_string(),
                        perk: Perk::Overclock,
                        seconds: 30,
                    }])
                }
            }
            Power::Curse => {
                let victim = target_sid?;
                if self
                    .player(victim)?
                    .cursed_until
                    .is_some_and(|until| until > now)
                {
                    None
                } else {
                    Some(vec![Effect::CurseStreak {
                        player: victim.to_string(),
                        seconds: 60,
                    }])
                }
            }
            Power::Crown => {
                if me.perk(Perk::Crown, now) {
                    None
                } else {
                    Some(vec![Effect::GrantPerk {
                        player: sid.to_string(),
                        perk: Perk::Crown,
                        seconds: 30,
                    }])
                }
            }
            Power::Portal => {
                let team = me.team?;
                let teams = 2u8;
                if teams < 2 {
                    return None;
                }
                Some(vec![Effect::ChangeTeam {
                    player: sid.to_string(),
                    team: (team + 1) % teams,
                }])
            }
            Power::Phantom => {
                if me.phantom_until.is_some_and(|until| until > now) {
                    None
                } else {
                    Some(vec![Effect::StealthNotices {
                        player: sid.to_string(),
                        seconds: 45,
                    }])
                }
            }
            Power::Reroll => {
                let question = self.questions.get(self.current)?;
                if question.options.len() < 2 {
                    return None;
                }
                Some(vec![Effect::ShuffleOptions {
                    player: sid.to_string(),
                    order: Vec::new(),
                }])
            }
            Power::Decoy => Some(vec![Effect::Cosmetic {
                player: sid.to_string(),
                animation: "decoy-phantom",
            }]),
        }
    }

    /// Apply resolved effects to state and translate them into events.
    ///
    /// Shield resolution lives here rather than in each power: a hostile effect
    /// aimed at a shielded player is replaced by a single `ShieldAbsorbed`
    /// effect, so no power can forget to respect it.
    fn apply_effects(&mut self, caster: &str, power: Power, effects: &[Effect]) -> Vec<Event> {
        let now = self.now;
        let caster_name = self.name_of(caster);
        let phantom = power.is_hostile()
            && self
                .player(caster)
                .and_then(|player| player.phantom_until)
                .is_some_and(|until| until > now);

        let mut resolved: Vec<Effect> = Vec::with_capacity(effects.len());
        for effect in effects {
            let target = match effect {
                Effect::MovePoints { from, .. } => Some(from.as_str()),
                Effect::SetScore { player, .. } => Some(player.as_str()),
                Effect::ArmMultiplier { player, .. } => Some(player.as_str()),
                Effect::MuteChat { player } => Some(player.as_str()),
                Effect::CurseAnswer { player } => Some(player.as_str()),
                Effect::Blind { player, .. } => Some(player.as_str()),
                Effect::KnockOut { player } => Some(player.as_str()),
                Effect::ShuffleOptions { player, .. } => Some(player.as_str()),
                Effect::CurseStreak { player, .. } => Some(player.as_str()),
                Effect::ChangeTeam { player, .. } => Some(player.as_str()),
                _ => None,
            };
            let shielded = target
                .and_then(|sid| self.player(sid))
                .is_some_and(|player| player.shield && player.sid != caster);
            // A hostile power aimed at a shielded player is absorbed whole.
            if shielded && power.is_hostile() {
                if let Some(sid) = target {
                    resolved.push(Effect::ShieldAbsorbed {
                        player: sid.to_string(),
                    });
                }
                continue;
            }
            resolved.push(effect.clone());
        }

        let mut events = Vec::new();
        for effect in &resolved {
            match effect {
                Effect::RevealAnswer { correct_index } => {
                    let slot = self
                        .player(caster)
                        .map(|player| {
                            if player.option_order.is_empty() {
                                *correct_index
                            } else {
                                player
                                    .option_order
                                    .iter()
                                    .position(|original| original == correct_index)
                                    .unwrap_or(*correct_index)
                            }
                        })
                        .unwrap_or(*correct_index);
                    // Peek is a private read: only the caster's socket may
                    // see the answer slot. Sending it to the room turned a
                    // 1-cost hint into a room-wide answer sheet.
                    events.push(Event::RevealTo {
                        player: caster.to_string(),
                        correct_index: slot,
                    });
                }
                Effect::ExtendClock { seconds } => {
                    if let Some(deadline) = self.deadline {
                        self.deadline = Some(deadline + u64::from(*seconds));
                    }
                }
                Effect::MovePoints { from, to, amount } => {
                    // Never take more than the payer has: scores cannot go
                    // negative and the total in play is conserved.
                    let payer_score = self.player(from).map(|player| player.score).unwrap_or(0);
                    let amount = (*amount).clamp(0, payer_score);
                    if amount > 0 {
                        if let Some(player) = self.player_mut(from) {
                            player.score -= amount;
                        }
                        if let Some(player) = self.player_mut(to) {
                            player.score += amount;
                        }
                    }
                }
                Effect::SetScore { player, score } => {
                    if let Some(state) = self.player_mut(player) {
                        state.score = (*score).max(0);
                    }
                }
                Effect::ArmMultiplier { player, factor } => {
                    if let Some(state) = self.player_mut(player) {
                        state.multiplier = (*factor).max(1);
                    }
                }
                Effect::MuteChat { player } => {
                    if let Some(state) = self.player_mut(player) {
                        state.muted = true;
                    }
                }
                Effect::CurseAnswer { player } => {
                    if let Some(state) = self.player_mut(player) {
                        state.jinxed = true;
                    }
                }
                Effect::Blind { player, seconds } => {
                    if let Some(state) = self.player_mut(player) {
                        state.blind_until = Some(now + u64::from(*seconds));
                    }
                }
                Effect::KnockOut { player } => {
                    if let Some(state) = self.player_mut(player) {
                        state.spectator = true;
                    }
                    events.push(Event::Eliminated {
                        player: player.clone(),
                        reason: "hijack",
                    });
                }
                Effect::ReplaceQuestion {
                    text,
                    options,
                    correct_index,
                } => {
                    if let Some(slot) = self.questions.get_mut(self.current) {
                        *slot = Question {
                            text: text.clone(),
                            options: options.clone(),
                            correct_index: *correct_index,
                        };
                    }
                    for player in &mut self.players {
                        player.answered = false;
                        player.answer_index = None;
                        player.hidden_options.clear();
                    }
                    events.push(self.question_event());
                }
                Effect::ShuffleOptions { player, .. } => {
                    let question_len = self
                        .questions
                        .get(self.current)
                        .map(|question| question.options.len())
                        .unwrap_or(0);
                    if question_len < 2 {
                        continue;
                    }
                    let mut permutation: Vec<usize> = (0..question_len).collect();
                    let seed =
                        self.seed ^ self.current as u64 ^ hash_str(player) ^ now.wrapping_mul(31);
                    shuffle(&mut permutation, seed);
                    if let Some(state) = self.player_mut(player) {
                        state.option_order = permutation.clone();
                        state.hidden_options.clear();
                    }
                    events.push(Event::BoardChanged {
                        player: player.clone(),
                        order: permutation,
                        hidden: Vec::new(),
                    });
                }
                Effect::HideOptions { player, indexes } => {
                    if let Some(state) = self.player_mut(player) {
                        state.hidden_options = indexes.clone();
                    }
                    events.push(Event::BoardChanged {
                        player: player.clone(),
                        order: Vec::new(),
                        hidden: indexes.clone(),
                    });
                }
                Effect::GrantShield { player } => {
                    if let Some(state) = self.player_mut(player) {
                        state.shield = true;
                    }
                }
                Effect::ShieldAbsorbed { player } => {
                    if let Some(state) = self.player_mut(player) {
                        state.shield = false;
                    }
                    events.push(Event::ShieldBlocked {
                        player: player.clone(),
                    });
                }
                Effect::CurseStreak { player, seconds } => {
                    if let Some(state) = self.player_mut(player) {
                        state.cursed_until = Some(now + u64::from(*seconds));
                    }
                }
                Effect::GrantPerk {
                    player,
                    perk,
                    seconds,
                } => {
                    if let Some(state) = self.player_mut(player) {
                        state
                            .perks
                            .retain(|active| !(active.perk == *perk && active.until <= now));
                        state.perks.push(PerkState {
                            perk: *perk,
                            until: now + u64::from(*seconds),
                        });
                    }
                }
                Effect::ChangeTeam { player, team } => {
                    if let Some(state) = self.player_mut(player) {
                        state.team = Some(*team);
                        state.option_order.clear();
                    }
                }
                Effect::StealthNotices { player, seconds } => {
                    if let Some(state) = self.player_mut(player) {
                        state.phantom_until = Some(now + u64::from(*seconds));
                    }
                }
                Effect::Cosmetic { player, animation } => {
                    events.push(Event::Cosmetic {
                        animation,
                        target: Some(player.clone()),
                    });
                }
                Effect::Checkpoint { player, score } => {
                    if let Some(state) = self.player_mut(player) {
                        state.checkpoint = *score;
                    }
                }
            }
        }

        // A Phantom caster leaves no public trace of a hostile action; the
        // effects themselves still happened (results stay honest), and staff
        // still see the entry.
        if phantom {
            events.insert(
                0,
                Event::PowerHidden {
                    power: power.as_str(),
                },
            );
            events.push(Event::StaffNotice {
                message: format!("{} применил {} скрытно", caster_name, power.as_str()),
            });
        } else {
            events.insert(
                0,
                Event::PowerUsed {
                    player: caster_name,
                    power: power.as_str(),
                    detail: describe_effects(&resolved),
                },
            );
        }
        events
    }

    /// Score snapshot for rollback / owner `Chronicle`.
    pub fn checkpoint(&mut self, label: impl Into<String>) -> Checkpoint {
        let checkpoint = Checkpoint {
            id: self.next_checkpoint,
            at: self.now,
            label: label.into(),
            scores: self
                .players
                .iter()
                .map(|player| (player.sid.clone(), player.score))
                .collect(),
            current: self.current,
        };
        self.next_checkpoint += 1;
        self.checkpoints.push(checkpoint.clone());
        self.log(format!("контрольная точка {}", checkpoint.id), None);
        checkpoint
    }

    /// Restore scores from a checkpoint. Returns the number of players reset.
    pub fn rollback(&mut self, checkpoint_id: u64) -> Result<usize, SessionError> {
        let Some(checkpoint) = self
            .checkpoints
            .iter()
            .find(|checkpoint| checkpoint.id == checkpoint_id)
            .cloned()
        else {
            return Err(SessionError::NoPlayer);
        };
        let mut restored = 0;
        for player in &mut self.players {
            if let Some(score) = checkpoint.scores.get(&player.sid) {
                player.score = *score;
                player.checkpoint = *score;
                restored += 1;
            }
        }
        self.current = checkpoint
            .current
            .min(self.questions.len().saturating_sub(1));
        self.log(format!("откат к контрольной точке {}", checkpoint_id), None);
        Ok(restored)
    }

    /// Staff override of a player's score (Admin/Owner).
    pub fn set_score(&mut self, sid: &str, score: i64) -> bool {
        match self.player_mut(sid) {
            Some(player) => {
                player.score = score.max(0);
                player.checkpoint = player.score;
                true
            }
            None => false,
        }
    }

    /// Staff override of the remaining time (Admin/Owner).
    pub fn set_remaining(&mut self, seconds: u64) -> bool {
        if self.deadline.is_none() {
            return false;
        }
        self.deadline = Some(self.now + seconds.min(600));
        true
    }

    /// Replace the live question (Admin/Owner "Reality Rewrite").
    pub fn rewrite(&mut self, question: Question) -> Vec<Event> {
        if let Some(slot) = self.questions.get_mut(self.current) {
            *slot = question;
            for player in &mut self.players {
                player.answered = false;
                player.answer_index = None;
                player.hidden_options.clear();
            }
            self.log("вопрос изменён персоналом", None);
            return vec![self.question_event(), Event::Players];
        }
        Vec::new()
    }

    /// Kick a player by sid.
    pub fn kick(&mut self, sid: &str) -> bool {
        let before = self.players.len();
        self.players.retain(|player| player.sid != sid);
        self.meters.remove(sid);
        self.players.len() != before
    }

    /// Transfer the host role.
    pub fn set_host(&mut self, sid: &str) -> bool {
        match self.player(sid).and_then(|player| player.user_id) {
            Some(user_id) => {
                self.host_user_id = user_id;
                true
            }
            None => false,
        }
    }

    /// Close the room for good.
    pub fn close(&mut self) -> Vec<Event> {
        self.closed = true;
        self.phase = Phase::Finished;
        self.deadline = None;
        self.log("комната закрыта", None);
        vec![Event::StaffNotice {
            message: "Комната закрыта".to_string(),
        }]
    }

    /// Public lobby snapshot (no hidden fields at all).
    pub fn to_public_value(&self) -> Value {
        obj! {
            "code" => self.code.as_str(),
            "phase" => self.phase.as_str(),
            "mode" => self.settings.mode.as_str(),
            "mode_title" => self.settings.mode.title(),
            "topic" => self.settings.topic.as_str(),
            "timer_secs" => self.settings.timer_secs,
            "question_count" => self.settings.question_count,
            "questions_answered" => self.current,
            "players" => Value::Array(
                self.players
                    .iter()
                    .filter(|player| !player.ghost)
                    .map(|player| player.to_value(self.now))
                    .collect()
            ),
            "remaining" => self.remaining(),
            "paused" => self.phase == Phase::Paused,
        }
    }
}

/// Character-level scoring.
///
/// The order matters: curse first (consumes the answer), then the multiplier,
/// then the streak and speed bonuses, with the streak bonus reduced while a
/// `Curse` perk is live.
fn score_answer(player: &mut PlayerState, correct: bool, mode: Mode, speed: f64, now: u64) -> i64 {
    // A jinx is spent on the first answer after it lands, right or wrong.
    if std::mem::take(&mut player.jinxed) {
        player.streak = 0;
        if mode.lives().is_some() {
            player.lives = player.lives.saturating_sub(1);
        }
        return 0;
    }
    if !correct {
        player.streak = 0;
        if mode.lives().is_some() {
            player.lives = player.lives.saturating_sub(1);
            if player.lives == 0 {
                player.spectator = true;
            }
        }
        return 0;
    }
    player.streak += 1;
    player.total_correct += 1;

    let base = mode.base_points();
    let speed_bonus = {
        let weight = mode.speed_weight()
            * if player.perk(Perk::Overclock, now) {
                2.0
            } else {
                1.0
            };
        ((base as f64) * weight * speed.clamp(0.0, 1.0)).round() as i64
    };
    let mut streak_bonus = (player.streak.saturating_sub(1).min(5) as i64) * 20;
    if player.cursed_until.is_some_and(|until| until > now) {
        streak_bonus /= 2;
    }
    let multiplier = i64::from(player.multiplier.max(1));
    player.multiplier = 1;

    let points = (base + speed_bonus + streak_bonus) * multiplier;
    player.score = player.score.saturating_add(points.max(0));
    points
}

impl PlayerState {
    /// Is the player currently blinded?
    pub fn is_blind(&self, now: u64) -> bool {
        self.blind_until.is_some_and(|until| until > now)
    }
}

fn describe_effects(effects: &[Effect]) -> String {
    let mut parts = Vec::new();
    for effect in effects {
        parts.push(match effect {
            Effect::RevealAnswer { .. } => "подглядел ответ".to_string(),
            Effect::ExtendClock { seconds } => format!("+{seconds} с"),
            Effect::MovePoints { amount, .. } => format!("{amount} очков"),
            Effect::SetScore { .. } => "очки изменены".to_string(),
            Effect::ArmMultiplier { factor, .. } => format!("×{factor} на следующий ответ"),
            Effect::MuteChat { .. } => "заглушил чат".to_string(),
            Effect::CurseAnswer { .. } => "проклял ответ".to_string(),
            Effect::Blind { seconds, .. } => format!("ослепил на {seconds} с"),
            Effect::KnockOut { .. } => "вывел из игры".to_string(),
            Effect::ReplaceQuestion { .. } => "подменил вопрос".to_string(),
            Effect::ShuffleOptions { .. } => "перемешал варианты".to_string(),
            Effect::HideOptions { .. } => "скрыл варианты".to_string(),
            Effect::GrantShield { .. } => "поднял щит".to_string(),
            Effect::ShieldAbsorbed { .. } => "щит поглотил удар".to_string(),
            Effect::CurseStreak { .. } => "снизил серию".to_string(),
            Effect::GrantPerk { perk, .. } => match perk {
                Perk::Magnet => "включил магнит".to_string(),
                Perk::Overclock => "включил разгон".to_string(),
                Perk::Crown => "надел корону".to_string(),
            },
            Effect::ChangeTeam { team, .. } => format!("сменил команду на {}", team + 1),
            Effect::StealthNotices { .. } => "стал незаметным".to_string(),
            Effect::Cosmetic { animation, .. } => format!("эффект {animation}"),
            Effect::Checkpoint { .. } => "точка сохранения".to_string(),
        });
    }
    parts.join(", ")
}

/// Deterministic Fisher-Yates with an xorshift generator.
fn shuffle(items: &mut [usize], seed: u64) {
    let mut state = seed | 1;
    for index in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let pick = (state % (index as u64 + 1)) as usize;
        items.swap(index, pick);
    }
}

fn hash_str(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests;
