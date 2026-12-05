//! The ForgeBrain web client.
//!
//! # Architecture
//!
//! The client is a Model–View–Update loop written entirely in Rust and compiled
//! to `wasm32-unknown-unknown`:
//!
//! ```text
//!  browser event ──► Msg ──► Ui::update ──► Vec<Effect> ──► JS bridge ──► DOM
//!                                   │                        (fetch/ws/sound)
//!                                   └──► Ui::view ──► HTML
//! ```
//!
//! * [`Ui`] holds the whole client state (session, room, board, drawer, panels).
//! * [`Ui::update`] is a pure state transition: it takes a [`Msg`] and returns
//!   the side effects the host must perform ([`Effect`]). It performs no I/O,
//!   which is why the UI is testable on the host without a browser.
//! * [`Ui::view`] builds a [`Node`] tree; [`Node::to_html`] is the renderer.
//!
//! The JavaScript in `web/boot.js` is a ~100-line bootstrap with no application
//! logic: it forwards DOM events as [`Msg`] and executes [`Effect`]s. That is
//! the only non-Rust code that runs in the browser, and it holds no rules.
//!
//! # Why not a virtual-DOM diff
//!
//! The page is small (one screen plus overlays) and re-rendering it costs less
//! than reconciling a patch list — and it removes a whole class of "UI state
//! disagrees with model state" bugs. Focus is restored from
//! `data-focus-key` after each render so typing survives a redraw.
//!
//! # Hidden roles
//!
//! The client *renders* what it is told, but it never decides privilege: every
//! panel here is a view over data the server only sends to an account that
//! holds the capability. `Ui::capabilities` mirrors the server's
//! [`Principal`](forgebrain_permissions::Principal) for navigation only.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use forgebrain_json::{obj, Value};
use forgebrain_permissions::{Capability, Tier};
use forgebrain_powers::{CatalogueEntry, Category, Power};
use forgebrain_proto::{ClientMessage, Endpoint, RoomCommand, ServerFrame, ENDPOINTS};

use crate::uno::{UnoSummary, UnoTable};

pub mod abi;
pub mod uno;
pub mod views;

pub use views::*;

// ── Rendering primitives ────────────────────────────────────

/// One element or text node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// Element with tag, attributes and children.
    Element {
        /// Tag name (`div`, `button`, …).
        tag: &'static str,
        /// Attributes, already escaped on render.
        attrs: Vec<(String, String)>,
        /// Children.
        children: Vec<Node>,
    },
    /// Text node.
    Text(String),
    /// Pre-rendered HTML fragment (used for inline SVG icons only — the
    /// content is always a compile-time literal, never user input).
    RawHtml(&'static str),
}

impl Node {
    /// Element with children.
    pub fn el(tag: &'static str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Self {
        Node::Element {
            tag,
            attrs,
            children,
        }
    }

    /// Element with a class and children.
    pub fn h(tag: &'static str, class: &str, children: Vec<Node>) -> Self {
        Node::el(tag, vec![("class".into(), class.into())], children)
    }

    /// `<div class=…>`
    pub fn div(class: &str, children: Vec<Node>) -> Self {
        Node::h("div", class, children)
    }

    /// `<span class=…>`
    pub fn span(class: &str, children: Vec<Node>) -> Self {
        Node::h("span", class, children)
    }

    /// `<p class=…>`
    pub fn p(class: &str, children: Vec<Node>) -> Self {
        Node::h("p", class, children)
    }

    /// `<li class=…>`
    pub fn li(class: &str, children: Vec<Node>) -> Self {
        Node::h("li", class, children)
    }

    /// `<button>` with a delegated action.
    pub fn button(action: &str, class: &str, label: &str) -> Self {
        let mut node = Node::el(
            "button",
            vec![
                ("type".into(), "button".into()),
                ("class".into(), class.into()),
                ("data-action".into(), action.into()),
            ],
            vec![Node::Text(label.to_string())],
        );
        if let Node::Element { attrs, .. } = &mut node {
            attrs.push(("aria-label".into(), label.to_string()));
        }
        node
    }

    /// A button that is disabled with a reason in the tooltip.
    pub fn button_disabled(action: &str, class: &str, label: &str, title: &str) -> Self {
        let mut node = Node::button(action, class, label);
        if let Node::Element { attrs, .. } = &mut node {
            attrs.push(("disabled".into(), String::new()));
            attrs.push(("title".into(), title.to_string()));
            attrs.push(("aria-disabled".into(), "true".into()));
        }
        node
    }

    /// Text node.
    pub fn text(value: impl Into<String>) -> Self {
        Node::Text(value.into())
    }

    /// Add an attribute.
    pub fn attr(mut self, key: &str, value: impl Into<String>) -> Self {
        if let Node::Element { attrs, .. } = &mut self {
            attrs.push((key.to_string(), value.into()));
        }
        self
    }

    /// Add a class without disturbing existing ones.
    pub fn class(mut self, extra: &str) -> Self {
        if let Node::Element { attrs, .. } = &mut self {
            match attrs.iter_mut().find(|(key, _)| key == "class") {
                Some((_, value)) => {
                    if !value.is_empty() {
                        value.push(' ');
                    }
                    value.push_str(extra);
                }
                None => attrs.push(("class".into(), extra.to_string())),
            }
        }
        self
    }

    /// Add children.
    pub fn children(mut self, extra: Vec<Node>) -> Self {
        if let Node::Element { children, .. } = &mut self {
            children.extend(extra);
        }
        self
    }

    /// Render to HTML.
    pub fn to_html(&self) -> String {
        let mut out = String::with_capacity(512);
        self.write_html(&mut out);
        out
    }

    fn write_html(&self, out: &mut String) {
        match self {
            Node::Text(text) => escape_into(out, text),
            Node::RawHtml(html) => out.push_str(html),
            Node::Element {
                tag,
                attrs,
                children,
            } => {
                out.push('<');
                out.push_str(tag);
                for (key, value) in attrs {
                    out.push(' ');
                    out.push_str(key);
                    if !value.is_empty() {
                        out.push_str("=\"");
                        escape_into(out, value);
                        out.push('"');
                    }
                }
                out.push('>');
                if !is_void(tag) {
                    for child in children {
                        child.write_html(out);
                    }
                    out.push_str("</");
                    out.push_str(tag);
                    out.push('>');
                }
            }
        }
    }

    /// All `data-action` values in the tree — used by tests to prove a control
    /// is reachable and by the bootstrap to bind nothing it cannot dispatch.
    pub fn actions(&self) -> Vec<String> {
        let mut found = Vec::new();
        self.collect_actions(&mut found);
        found
    }

    fn collect_actions(&self, found: &mut Vec<String>) {
        if let Node::Element {
            attrs, children, ..
        } = self
        {
            for (key, value) in attrs {
                if key == "data-action" {
                    found.push(value.clone());
                }
            }
            for child in children {
                child.collect_actions(found);
            }
        }
    }

    /// Plain text content, for accessibility assertions in tests.
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        match self {
            Node::Text(text) => out.push_str(text),
            Node::RawHtml(_) => {}
            Node::Element { children, .. } => {
                for child in children {
                    child.collect_text(out);
                }
            }
        }
    }
}

fn is_void(tag: &str) -> bool {
    matches!(tag, "input" | "img" | "br" | "hr" | "meta" | "link")
}

fn escape_into(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            ch => out.push(ch),
        }
    }
}

// ── Effects ─────────────────────────────────────────────────

/// What the host must do after an update. The wasm build maps each one to a
/// small JavaScript call; native tests assert on them directly.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Send a WebSocket frame.
    Ws(ClientMessage),
    /// Perform an HTTP request; the answer comes back as [`Msg::HttpResult`].
    Http {
        /// HTTP method.
        method: &'static str,
        /// Path (already built).
        path: String,
        /// JSON body, empty for GET.
        body: Option<Value>,
        /// Request tag, echoed back so the update knows what arrived.
        tag: &'static str,
    },
    /// Navigate to a route.
    Navigate(String),
    /// Play a sound by id.
    Sound(Sound),
    /// Persist a preference.
    Store {
        /// Key.
        key: String,
        /// Value.
        value: String,
    },
    /// Move keyboard focus to a `data-focus-key`.
    Focus(String),
    /// Scroll the options list into view.
    ScrollTo(String),
    /// Set the document title.
    Title(String),
    /// Announce to a screen reader.
    Announce(String),
    /// Schedule a follow-up action after a delay. Used for polling a UNO
    /// table without any JavaScript-side timer logic.
    Poll {
        /// Delay in milliseconds.
        ms: u64,
        /// Action to dispatch when the delay elapses.
        action: &'static str,
    },
}

/// Sound ids. Files are bundled under `web/public/sounds/` (locally generated,
/// see `assets/licenses/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    /// Button click.
    Click,
    /// A power was activated.
    Power,
    /// Correct answer.
    Correct,
    /// Wrong answer.
    Wrong,
    /// A player joined.
    Join,
    /// A player left.
    Leave,
    /// Notification.
    Notify,
    /// Round win.
    Win,
    /// Round loss.
    Lose,
    /// Tick of the last seconds.
    Tick,
    /// An error.
    Error,
}

impl Sound {
    /// File stem.
    pub const fn as_str(self) -> &'static str {
        match self {
            Sound::Click => "click",
            Sound::Power => "power",
            Sound::Correct => "correct",
            Sound::Wrong => "wrong",
            Sound::Join => "join",
            Sound::Leave => "leave",
            Sound::Notify => "notify",
            Sound::Win => "win",
            Sound::Lose => "lose",
            Sound::Tick => "tick",
            Sound::Error => "error",
        }
    }

    /// Parse a wire id (`"power"`).
    pub fn parse(value: &str) -> Option<Self> {
        Sound::ALL.into_iter().find(|sound| sound.as_str() == value)
    }

    /// All sounds, for the settings screen.
    pub const ALL: [Sound; 11] = [
        Sound::Click,
        Sound::Power,
        Sound::Correct,
        Sound::Wrong,
        Sound::Join,
        Sound::Leave,
        Sound::Notify,
        Sound::Win,
        Sound::Lose,
        Sound::Tick,
        Sound::Error,
    ];
}

// ── Messages ────────────────────────────────────────────────

/// Everything that can change the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// Boot with the initial session payload from the server.
    Boot(Value),
    /// Navigate to a route.
    Navigate(String),
    /// A server WebSocket frame arrived.
    Server(Value),
    /// An HTTP request finished.
    HttpResult {
        /// Tag the request was sent with.
        tag: String,
        /// Status code (0 for a network failure).
        status: u16,
        /// Response body.
        body: Value,
    },
    /// The user clicked something.
    Action(String),
    /// A rendered control was activated together with the `data-value` it
    /// carried (a lobby card carries the mode it stands for).
    ActionWith(String, String),
    /// The user typed into a field.
    Input {
        /// Field key (`data-field`-ish, stable).
        field: String,
        /// New value.
        value: String,
    },
    /// The user submitted a form.
    Submit(String),
    /// Login/registration result.
    Auth {
        /// True when the browser got a session.
        ok: bool,
    },
    /// Toggle sound on/off.
    ToggleSound,
    /// Change volume 0..100.
    SetVolume(u8),
    /// Toggle reduced motion.
    ToggleReducedMotion,
    /// A power was activated from the palette.
    UsePower(Power),
    /// Pick a target for the pending power.
    PickTarget(String),
    /// Close the power palette.
    ClosePowers,
    /// Open the power palette.
    OpenPowers,
    /// Filter the palette by category.
    FilterCategory(Option<Category>),
    /// Search the palette.
    SearchPowers(String),
    /// Toggle a favourite.
    ToggleFavourite(Power),
    /// Open the admin panel section.
    OpenAdmin(String),
    /// Open an owner tab.
    OpenOwner(String),
    /// Owner: request an approval decision.
    Approve(String),
    /// Owner: reject an approval.
    Reject(String),
    /// Owner: toggle ghost mode.
    ToggleGhost,
    /// Owner: run the operator plan for a request.
    Plan(String),
    /// Owner: send a chat line to the operator.
    OperatorInput(String),
    /// Owner: submit the operator chat.
    OperatorSubmit,
    /// Owner: pick a file in the code editor.
    OpenFile(String),
    /// Owner: edit the code buffer.
    CodeInput(String),
    /// Owner: prepare a patch.
    PreparePatch,
    /// Owner: apply the approved patch.
    ApplyPatch,
    /// Owner: run verification.
    VerifyCode,
    /// Clear a transient toast.
    ClearToast,
    /// A stored preference was read back from the browser.
    Stored(String, Value),
    /// The viewport changed (drives the mobile layout decision).
    Viewport {
        /// CSS pixels.
        width: u32,
        /// CSS pixels.
        height: u32,
    },
    /// A sound finished playing (so the host can pool players).
    SoundDone(Sound),
    /// Nothing (used by tests and no-op links).
    Noop,
}

// ── Client state ────────────────────────────────────────────

/// A currently active power effect shown in the in-game indicator strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveEffect {
    /// Power that caused it.
    pub power: Power,
    /// Who it affects.
    pub target: String,
    /// Seconds left.
    pub seconds: u64,
}

/// A toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// Text.
    pub text: String,
    /// Tone: `ok`, `warn`, `error`, `info`.
    pub tone: &'static str,
}

/// Which top-level screen is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Landing + login.
    Landing,
    /// Lobby / room list.
    Lobby,
    /// UNO lobby.
    UnoLobby,
    /// A UNO table.
    Uno(String),
    /// Inside a room (lobby or playing).
    Room(String),
    /// Leaderboard.
    Leaderboard,
    /// Own profile.
    Profile,
    /// Settings.
    Settings,
    /// Administration panel.
    Admin(String),
    /// Owner control centre.
    Owner(String),
    /// Not found.
    NotFound,
}

impl Route {
    /// Parse a path (`/owner/ai` → `Route::Owner("ai")`).
    pub fn parse(path: &str) -> Self {
        let clean = path.trim_matches('/');
        let mut parts = clean.split('/');
        match (parts.next().unwrap_or(""), parts.next()) {
            ("", _) => Route::Landing,
            ("lobby", _) => Route::Lobby,
            ("room", Some(code)) => Route::Room(code.to_ascii_uppercase()),
            ("uno", Some(code)) => Route::Uno(code.to_ascii_uppercase()),
            ("uno", None) => Route::UnoLobby,
            ("leaderboard", _) => Route::Leaderboard,
            ("profile", _) => Route::Profile,
            ("settings", _) => Route::Settings,
            ("admin", Some(section)) => Route::Admin(section.to_string()),
            ("admin", None) => Route::Admin("overview".to_string()),
            ("owner", Some(tab)) => Route::Owner(tab.to_string()),
            ("owner", None) => Route::Owner("overview".to_string()),
            _ => Route::NotFound,
        }
    }

    /// Canonical path.
    pub fn path(&self) -> String {
        match self {
            Route::Landing => "/".to_string(),
            Route::Lobby => "/lobby".to_string(),
            Route::Room(code) => format!("/room/{code}"),
            Route::UnoLobby => "/uno".to_string(),
            Route::Uno(code) => format!("/uno/{code}"),
            Route::Leaderboard => "/leaderboard".to_string(),
            Route::Profile => "/profile".to_string(),
            Route::Settings => "/settings".to_string(),
            Route::Admin(section) => format!("/admin/{section}"),
            Route::Owner(tab) => format!("/owner/{tab}"),
            Route::NotFound => "/404".to_string(),
        }
    }
}

/// One player row in the current room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerRow {
    /// Socket id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Score.
    pub score: i64,
    /// Streak.
    pub streak: u32,
    /// Lives.
    pub lives: u8,
    /// Answered the live question.
    pub answered: bool,
    /// Eliminated.
    pub eliminated: bool,
    /// Host.
    pub host: bool,
    /// Disconnected.
    pub disconnected: bool,
    /// Shielded.
    pub shielded: bool,
    /// True when the seat is driven by a bot, so the row can be labelled.
    pub bot: bool,
    /// The bot's avatar token, when it has one.
    pub avatar: Option<String>,
    /// The bot's difficulty, when it has one.
    pub difficulty: Option<String>,
}

impl PlayerRow {
    fn from_value(value: &Value) -> Self {
        Self {
            id: value.get("id").as_str().unwrap_or_default().to_string(),
            name: value.get("name").as_str().unwrap_or_default().to_string(),
            score: value.get("score").as_i64().unwrap_or_default(),
            streak: value.get("streak").as_u64().unwrap_or_default() as u32,
            lives: value.get("lives").as_u64().unwrap_or_default() as u8,
            answered: value.get("answered").as_bool().unwrap_or(false),
            eliminated: value.get("eliminated").as_bool().unwrap_or(false),
            host: value.get("is_host").as_bool().unwrap_or(false),
            disconnected: value.get("disconnected").as_bool().unwrap_or(false),
            shielded: value.get("shielded").as_bool().unwrap_or(false),
            // Bots look like players everywhere except this label: they never
            // pass themselves off as people.
            bot: value.get("is_bot").as_bool().unwrap_or(false),
            avatar: value.get("avatar").as_str().map(str::to_string),
            difficulty: value.get("difficulty").as_str().map(str::to_string),
        }
    }
}

/// One bot in the room panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRow {
    /// Seat id (`bot:<n>`), the handle every panel action uses.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Avatar token.
    pub avatar: String,
    /// Difficulty id (`easy`, `medium`, `hard`, `expert`).
    pub difficulty: String,
    /// Character id (`calm`, `fast`, `analyst`, `risky`, `versatile`).
    pub temper: String,
    /// Lifetime accuracy, percent. Zero when the server withheld it.
    pub accuracy: u8,
    /// Mean seconds waited before answering.
    pub mean_wait_secs: u32,
    /// Matches played.
    pub matches: u32,
    /// Matches won.
    pub wins: u32,
    /// Matches lost.
    pub losses: u32,
}

impl BotRow {
    fn from_value(value: &Value) -> Self {
        Self {
            id: value.get("sid").as_str().unwrap_or_default().to_string(),
            name: value.get("name").as_str().unwrap_or_default().to_string(),
            avatar: value.get("avatar").as_str().unwrap_or_default().to_string(),
            difficulty: value
                .get("difficulty")
                .as_str()
                .unwrap_or_default()
                .to_string(),
            temper: value.get("temper").as_str().unwrap_or_default().to_string(),
            accuracy: value.get("accuracy").as_u64().unwrap_or_default() as u8,
            mean_wait_secs: value.get("mean_wait_secs").as_u64().unwrap_or_default() as u32,
            matches: value.get("matches").as_u64().unwrap_or_default() as u32,
            wins: value.get("wins").as_u64().unwrap_or_default() as u32,
            losses: value.get("losses").as_u64().unwrap_or_default() as u32,
        }
    }

    /// Human title for the difficulty.
    pub fn difficulty_title(&self) -> &'static str {
        match self.difficulty.as_str() {
            "easy" => "лёгкий",
            "medium" => "средний",
            "hard" => "сложный",
            "expert" => "эксперт",
            _ => "—",
        }
    }

    /// Human title for the character.
    pub fn temper_title(&self) -> &'static str {
        match self.temper.as_str() {
            "calm" => "спокойный",
            "fast" => "быстрый",
            "analyst" => "аналитик",
            "risky" => "рискованный",
            "versatile" => "универсальный",
            _ => "—",
        }
    }
}

/// The live question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveQuestion {
    /// Text.
    pub text: String,
    /// Options as shown to this player.
    pub options: Vec<String>,
    /// Index into `questions`.
    pub index: usize,
    /// Total questions.
    pub total: usize,
    /// Seconds allowed.
    pub limit: u64,
    /// Seconds left.
    pub remaining: u64,
    /// Indexes hidden by a hint.
    pub hidden: Vec<usize>,
    /// The player already answered.
    pub answered: bool,
    /// Revealed correct slot (after a Peek).
    pub revealed: Option<usize>,
}

/// One operator approval card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCard {
    /// Id.
    pub id: String,
    /// Tool.
    pub tool: String,
    /// Summary.
    pub summary: String,
    /// Arguments rendered as pretty JSON.
    pub arguments: String,
    /// Status.
    pub status: String,
}

/// One file in the live code editor tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeFile {
    /// Path.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
}

/// Whole client state.
#[derive(Debug, Clone)]
pub struct Ui {
    /// Current route.
    pub route: Route,
    /// Account id when signed in.
    pub user_id: Option<i64>,
    /// Display name.
    pub username: String,
    /// Tier mirrored from the server for navigation only.
    pub tier: Tier,
    /// Room code when inside a room.
    pub room: Option<String>,
    /// UNO lobby rows.
    pub uno_rooms: Vec<UnoSummary>,
    /// The UNO table on screen.
    pub uno: Option<UnoTable>,
    /// Join-code draft.
    pub uno_join_code: String,
    /// Seat cap draft.
    pub uno_max_players: u32,
    /// Card index awaiting a colour choice.
    pub uno_pending: Option<usize>,
    /// A table-state request is in flight, so a poll does not stack.
    pub uno_inflight: bool,
    /// Last winner announced, so polling does not repeat the banner.
    pub uno_last_winner: Option<i64>,
    /// Room phase (`lobby`, `playing`, …).
    pub phase: String,
    /// Mode id.
    pub mode: String,
    /// Topic.
    pub topic: String,
    /// Host?
    pub is_host: bool,
    /// Spectating?
    pub is_spectator: bool,
    /// Own socket id.
    pub sid: String,
    /// Players.
    pub players: Vec<PlayerRow>,
    /// Live question.
    pub question: Option<LiveQuestion>,
    /// Own power meter.
    pub meter: Option<Value>,
    /// Power palette open?
    pub powers_open: bool,
    /// Palette category filter.
    pub power_filter: Option<Category>,
    /// Palette search.
    pub power_search: String,
    /// Favourites.
    pub favourites: Vec<Power>,
    /// Power awaiting a target.
    pub pending_power: Option<Power>,
    /// Active effects own/visible.
    pub effects: Vec<ActiveEffect>,
    /// Chat lines (name, text).
    pub chat: Vec<(String, String)>,
    /// Chat draft.
    pub chat_draft: String,
    /// Toasts.
    pub toasts: Vec<Toast>,
    /// Sound on?
    pub sound: bool,
    /// Volume 0..100.
    pub volume: u8,
    /// Reduced motion?
    pub reduced_motion: bool,
    /// Selected admin section.
    pub admin_section: String,
    /// Selected owner tab.
    pub owner_tab: String,
    /// Current CSRF token (double-submit).
    pub csrf: String,
    /// Pending approvals (owner).
    pub approvals: Vec<ApprovalCard>,
    /// Operator conversation (role, text).
    pub operator_log: Vec<(String, String)>,
    /// Operator input draft.
    pub operator_draft: String,
    /// Planned steps from the operator.
    pub operator_plan: Vec<String>,
    /// Code tree.
    pub code_tree: Vec<CodeFile>,
    /// Currently open file.
    pub code_file: Option<String>,
    /// Editor buffer.
    pub code_buffer: String,
    /// Diff preview to confirm.
    pub code_diff: Option<String>,
    /// Verification output.
    pub code_output: Option<String>,
    /// Ghost mode on?
    pub ghost: bool,
    /// Worlds paused?
    pub world_paused: bool,
    /// Applications (owner view).
    pub applications: Vec<Value>,
    /// One-time role codes (owner view).
    pub role_codes: Vec<Value>,
    /// The plaintext code just minted, shown once.
    pub role_code_new: Option<String>,
    /// Draft label for a new or renamed role code.
    pub role_code_label: String,
    /// Role application draft.
    pub application_reason: String,
    /// Errors from the last request.
    pub last_error: Option<String>,
    /// Login fields.
    pub login_username: String,
    /// Login password.
    pub login_password: String,
    /// Optional one-time role code used only during registration.
    pub role_code: String,
    /// Register mode?
    pub register: bool,
    /// Booted (first render done)?
    pub booted: bool,
    /// True when the viewport is phone-sized (drives layout hints).
    pub compact: bool,
    /// Bots in the room, as the server last reported them.
    pub bots: Vec<BotRow>,
    /// The bot panel is open.
    pub bots_open: bool,
    /// Draft name for the next bot.
    pub bot_name_draft: String,
    /// Difficulty picked in the panel.
    pub bot_difficulty: String,
    /// Character picked in the panel.
    pub bot_temper: String,
    /// Avatar picked in the panel, empty means "let the server choose".
    pub bot_avatar: String,
    /// How many bots "add" asks for.
    pub bot_count: u32,
    /// Auto-fill switch, mirrored from the server.
    pub bot_autofill: bool,
    /// Seat limits, mirrored from the server so the panel cannot ask for too
    /// many and be refused for no visible reason.
    pub bot_max_players: usize,
    /// Bot ceiling from the server.
    pub bot_max_bots: usize,
    /// Roster version, so duplicate `bots_changed` frames are ignored.
    pub bot_epoch: u64,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    /// A fresh client at the landing screen.
    pub fn new() -> Self {
        Self {
            route: Route::Landing,
            user_id: None,
            username: String::new(),
            tier: Tier::Player,
            room: None,
            uno_rooms: Vec::new(),
            uno: None,
            uno_join_code: String::new(),
            uno_max_players: 4,
            uno_pending: None,
            uno_inflight: false,
            uno_last_winner: None,
            phase: "lobby".to_string(),
            mode: "classic".to_string(),
            topic: String::new(),
            is_host: false,
            is_spectator: false,
            sid: String::new(),
            players: Vec::new(),
            question: None,
            meter: None,
            powers_open: false,
            power_filter: None,
            power_search: String::new(),
            favourites: Vec::new(),
            pending_power: None,
            effects: Vec::new(),
            chat: Vec::new(),
            chat_draft: String::new(),
            toasts: Vec::new(),
            sound: true,
            volume: 70,
            reduced_motion: false,
            admin_section: "overview".to_string(),
            owner_tab: "overview".to_string(),
            csrf: String::new(),
            approvals: Vec::new(),
            operator_log: Vec::new(),
            operator_draft: String::new(),
            operator_plan: Vec::new(),
            code_tree: Vec::new(),
            code_file: None,
            code_buffer: String::new(),
            code_diff: None,
            code_output: None,
            ghost: false,
            world_paused: false,
            applications: Vec::new(),
            role_codes: Vec::new(),
            role_code_new: None,
            role_code_label: String::new(),
            application_reason: String::new(),
            last_error: None,
            login_username: String::new(),
            login_password: String::new(),
            role_code: String::new(),
            register: false,
            booted: false,
            compact: false,
            bots: Vec::new(),
            bots_open: false,
            bot_name_draft: String::new(),
            bot_difficulty: "medium".to_string(),
            bot_temper: "versatile".to_string(),
            bot_avatar: String::new(),
            bot_count: 1,
            bot_autofill: false,
            bot_max_players: 30,
            bot_max_bots: 20,
            bot_epoch: 0,
        }
    }

    /// Capabilities held, mirrored from the tier. Navigation only — the server
    /// re-checks every request.
    pub fn capabilities(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| self.tier.grants(*capability))
            .collect()
    }

    /// Does the account hold `capability`? Used to build the nav.
    pub fn can(&self, capability: Capability) -> bool {
        self.user_id.is_some() && self.tier.grants(capability)
    }

    /// Apply the boot payload.
    pub fn apply_boot(&mut self, payload: &Value) {
        self.booted = true;
        let user = payload.get("user");
        if user.is_object() {
            self.user_id = user.get("id").as_i64();
            self.username = user
                .get("username")
                .as_str()
                .unwrap_or_default()
                .to_string();
            self.tier = user
                .get("tier")
                .as_str()
                .or_else(|| user.get("role").as_str())
                .and_then(Tier::parse)
                .unwrap_or(Tier::Player);
        }
        if let Some(path) = payload.get("path").as_str() {
            self.route = Route::parse(path);
        }
        let settings = payload.get("settings");
        if settings.is_object() {
            self.sound = settings.get("sound").as_bool().unwrap_or(true);
            self.volume = settings.get("volume").as_u64().unwrap_or(70).min(100) as u8;
            self.reduced_motion = settings.get("reduced_motion").as_bool().unwrap_or(false);
        }
        if let Some(favourites) = payload.get("favourites").as_array() {
            self.favourites = favourites
                .iter()
                .filter_map(|power| power.as_str().and_then(Power::parse))
                .collect();
        }
        if let Some(code) = payload.get("room").as_str() {
            if !code.is_empty() {
                self.route = Route::Room(code.to_uppercase());
                self.room = Some(code.to_uppercase());
            }
        }
    }

    /// Drop every piece of account state. Device-local preferences survive.
    pub fn reset_after_logout(&mut self) {
        let sound = self.sound;
        let volume = self.volume;
        let reduced_motion = self.reduced_motion;
        *self = Ui::new();
        self.sound = sound;
        self.volume = volume;
        self.reduced_motion = reduced_motion;
        self.booted = true;
    }

    /// The single state transition.
    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        let mut effects = Vec::new();
        match msg {
            Msg::Noop => {}
            Msg::Stored(key, value) => match (key.as_str(), &value) {
                ("fb.sound", Value::Bool(on)) => self.sound = *on,
                ("fb.sound", Value::String(text)) => self.sound = text != "false",
                ("fb.volume", Value::String(text)) => {
                    self.volume = text.parse::<u8>().unwrap_or(70).min(100)
                }
                ("fb.volume", value) => {
                    if let Some(number) = value.as_u64() {
                        self.volume = number.clamp(0, 100) as u8;
                    }
                }
                ("fb.reduced_motion", Value::Bool(on)) => self.reduced_motion = *on,
                ("fb.reduced_motion", Value::String(text)) => self.reduced_motion = text == "true",
                ("fb.favourites", Value::Array(list)) => {
                    self.favourites = list
                        .iter()
                        .filter_map(|entry| entry.as_str().and_then(Power::parse))
                        .take(8)
                        .collect();
                }
                _ => {}
            },
            Msg::Viewport { width, .. } => {
                self.compact = width < 720;
            }
            Msg::SoundDone(_) => {}
            Msg::Boot(payload) => {
                self.apply_boot(&payload);
                effects.push(Effect::Title("ForgeBrainStorm".to_string()));
                if self.loud() {
                    effects.push(Effect::Sound(Sound::Click));
                }
            }
            Msg::Navigate(path) => {
                self.route = Route::parse(&path);
                if self.loud() {
                    effects.push(Effect::Sound(Sound::Click));
                }
                effects.push(Effect::Navigate(path));
                effects.extend(self.uno_after_navigate());
            }
            Msg::ToggleSound => {
                self.sound = !self.sound;
                effects.push(Effect::Store {
                    key: "fb.sound".into(),
                    value: self.sound.to_string(),
                });
                if self.sound {
                    effects.push(Effect::Sound(Sound::Click));
                }
            }
            Msg::SetVolume(volume) => {
                self.volume = volume.min(100);
                effects.push(Effect::Store {
                    key: "fb.volume".into(),
                    value: self.volume.to_string(),
                });
            }
            Msg::ToggleReducedMotion => {
                self.reduced_motion = !self.reduced_motion;
                effects.push(Effect::Store {
                    key: "fb.reduced_motion".into(),
                    value: self.reduced_motion.to_string(),
                });
            }
            Msg::ClearToast => {
                self.toasts.clear();
            }
            Msg::Input { field, value } => self.apply_input(&field, value),
            Msg::Submit(form) => effects.extend(self.submit_form(&form)),
            Msg::Auth { ok } => {
                if !ok {
                    self.last_error = Some("Не удалось войти".into());
                    self.toast("Проверьте логин и пароль", "error");
                    effects.push(Effect::Sound(Sound::Error));
                } else {
                    self.last_error = None;
                    effects.push(Effect::Navigate("/lobby".into()));
                }
            }
            Msg::OpenPowers => {
                self.powers_open = true;
                self.pending_power = None;
                effects.push(Effect::Sound(Sound::Click));
                effects.push(Effect::Focus("power-search".into()));
            }
            Msg::ClosePowers => {
                self.powers_open = false;
                self.pending_power = None;
            }
            Msg::FilterCategory(category) => self.power_filter = category,
            Msg::SearchPowers(text) => self.power_search = text,
            Msg::ToggleFavourite(power) => {
                if let Some(index) = self.favourites.iter().position(|item| *item == power) {
                    self.favourites.remove(index);
                } else {
                    self.favourites.push(power);
                }
                let list: Vec<&str> = self.favourites.iter().map(|power| power.as_str()).collect();
                effects.push(Effect::Store {
                    key: "fb.favourites".into(),
                    value: list.join(","),
                });
            }
            Msg::UsePower(power) => {
                if power.targeting().needs_target() {
                    self.pending_power = Some(power);
                } else {
                    self.pending_power = None;
                    effects.extend(self.activate(power, None));
                }
            }
            Msg::PickTarget(target) => {
                if let Some(power) = self.pending_power.take() {
                    effects.extend(self.activate(power, Some(target)));
                }
            }
            Msg::OpenAdmin(section) => {
                self.admin_section = section.clone();
                self.route = Route::Admin(section.clone());
                effects.push(Effect::Navigate(format!("/admin/{section}")));
            }
            Msg::OpenOwner(tab) => {
                self.owner_tab = tab.clone();
                self.route = Route::Owner(tab.clone());
                effects.push(Effect::Navigate(format!("/owner/{tab}")));
                effects.extend(self.owner_load(&tab));
            }
            Msg::ToggleGhost => {
                self.ghost = !self.ghost;
                let path = if self.ghost {
                    "/api/owner/ghost/enter"
                } else {
                    "/api/owner/ghost/leave"
                };
                effects.push(Effect::Http {
                    method: "POST",
                    path: path.to_string(),
                    body: Some(obj! { "code" => self.room.clone() }),
                    tag: "ghost",
                });
                self.toast(
                    if self.ghost {
                        "Скрытое наблюдение включено"
                    } else {
                        "Скрытое наблюдение выключено"
                    },
                    "info",
                );
            }
            Msg::Approve(id) => {
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/ai/approve".into(),
                    body: Some(obj! { "approval_id" => id.clone(), "approve" => true }),
                    tag: "approval",
                });
                effects.push(Effect::Sound(Sound::Notify));
            }
            Msg::Reject(id) => {
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/ai/approve".into(),
                    body: Some(obj! { "approval_id" => id.clone(), "approve" => false }),
                    tag: "approval",
                });
            }
            Msg::Plan(request) => {
                self.operator_log
                    .push(("owner".to_string(), request.clone()));
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/ai/plan".into(),
                    body: Some(obj! { "request" => request.clone() }),
                    tag: "plan",
                });
                effects.push(Effect::Sound(Sound::Click));
            }
            Msg::OperatorInput(text) => self.operator_draft = text,
            Msg::OperatorSubmit => {
                let request = self.operator_draft.trim().to_string();
                self.operator_draft.clear();
                if !request.is_empty() {
                    effects.extend(self.update(Msg::Plan(request)));
                }
            }
            Msg::OpenFile(path) => {
                self.code_file = Some(path.clone());
                effects.push(Effect::Http {
                    method: "GET",
                    path: format!("/api/owner/code/file?path={}", url_encode(&path)),
                    body: None,
                    tag: "file",
                });
            }
            Msg::CodeInput(text) => self.code_buffer = text,
            Msg::PreparePatch => {
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/code/patch".into(),
                    body: Some(obj! {
                        "path" => self.code_file.clone(),
                        "content" => self.code_buffer.clone(),
                    }),
                    tag: "patch",
                });
            }
            Msg::ApplyPatch => {
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/code/apply".into(),
                    body: Some(obj! { "diff" => self.code_diff.clone() }),
                    tag: "apply",
                });
                effects.push(Effect::Sound(Sound::Notify));
            }
            Msg::VerifyCode => {
                effects.push(Effect::Http {
                    method: "POST",
                    path: "/api/owner/code/verify".into(),
                    body: Some(obj! { "package" => Value::Null }),
                    tag: "verify",
                });
                self.code_output = Some("Проверка запущена…".into());
            }
            Msg::HttpResult { tag, status, body } => {
                effects.extend(self.apply_http(&tag, status, &body));
            }
            Msg::Server(frame) => effects.extend(self.apply_server(&frame)),
            Msg::Action(action) => effects.extend(self.apply_action(&action)),
            Msg::ActionWith(action, value) => {
                if action == "lobby.mode" {
                    self.mode = value.clone();
                }
                effects.extend(self.apply_action(&action));
            }
        }
        effects
    }

    fn loud(&self) -> bool {
        self.sound && self.volume > 0
    }

    fn toast(&mut self, text: impl Into<String>, tone: &'static str) {
        self.toasts.push(Toast {
            text: text.into(),
            tone,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    fn apply_input(&mut self, field: &str, value: String) {
        if self.uno_input(field, &value) {
            return;
        }
        match field {
            "application.reason" => self.application_reason = value,
            "rolecode.label" => self.role_code_label = value,
            "login.username" => self.login_username = value,
            "login.password" => self.login_password = value,
            "login.role_code" => self.role_code = sanitize(&value, 120),
            "chat.draft" => self.chat_draft = sanitize(&value, 200),
            "powers.search" => self.power_search = sanitize(&value, 40),
            "operator.draft" => self.operator_draft = value,
            "code.buffer" => self.code_buffer = value,
            _ => {}
        }
    }

    /// Ask the server for the roster of the current room.
    fn refresh_bots(&mut self) -> Vec<Effect> {
        let Some(code) = self.room.clone() else {
            return Vec::new();
        };
        vec![Effect::Http {
            method: "GET",
            path: format!("/api/rooms/bots/list?room={code}"),
            body: None,
            tag: "bots",
        }]
    }

    /// One panel action against one room, with the room code filled in here so
    /// a view can never address a room by accident.
    fn bot_call(&mut self, tag: &'static str, body: Value) -> Vec<Effect> {
        let Some(code) = self.room.clone() else {
            self.toast("Сначала войдите в комнату", "error");
            return Vec::new();
        };
        let mut body = body;
        if let Value::Object(map) = &mut body {
            map.insert("room".to_string(), Value::from(code));
        }
        vec![Effect::Http {
            method: "POST",
            path: "/api/rooms/bots/update".to_string(),
            body: Some(body),
            tag,
        }]
    }

    /// Change one bot by seat id: difficulty, character, name or avatar.
    ///
    /// Only the field asked for is sent, so one press cannot clobber the rest
    /// of the profile.
    fn configure_bot_action(&mut self, sid: &str, field: &str, value: &str) -> Vec<Effect> {
        let mut body = obj! { "action" => "configure", "bot" => sid.to_string() };
        if let Value::Object(map) = &mut body {
            match field {
                "difficulty" => {
                    map.insert("difficulty".to_string(), Value::from(value));
                }
                "temper" => {
                    map.insert("temper".to_string(), Value::from(value));
                }
                "avatar" => {
                    map.insert("avatar".to_string(), Value::from(value));
                }
                "name" => {
                    map.insert("name".to_string(), Value::from(value));
                }
                _ => return Vec::new(),
            }
        }
        self.bot_call("bots_configure", body)
    }

    /// Remove one bot by seat id.
    fn remove_bot_action(&mut self, sid: &str) -> Vec<Effect> {
        self.bot_call(
            "bots_remove",
            obj! { "action" => "remove", "bot" => sid.to_string() },
        )
    }

    /// A `bot.<index>.<verb>` command from the panel, e.g. `bot.0.remove`.
    fn bot_row_action(&mut self, command: &str) -> Vec<Effect> {
        let mut parts = command.split('.');
        if parts.next() != Some("bot") {
            return Vec::new();
        }
        let Some(index) = parts.next().and_then(|raw| raw.parse::<usize>().ok()) else {
            return Vec::new();
        };
        let Some(verb) = parts.next() else {
            return Vec::new();
        };
        let Some(row) = self.bots.get(index).cloned() else {
            return Vec::new();
        };
        match verb {
            "remove" => self.remove_bot_action(&row.id),
            "difficulty" => {
                const LEVELS: [&str; 4] = ["easy", "medium", "hard", "expert"];
                let next = LEVELS
                    .iter()
                    .position(|level| *level == row.difficulty)
                    .map(|position| LEVELS[(position + 1) % LEVELS.len()])
                    .unwrap_or("medium");
                self.configure_bot_action(&row.id, "difficulty", next)
            }
            "temper" => {
                const MOODS: [&str; 5] = ["calm", "fast", "analyst", "risky", "versatile"];
                let next = MOODS
                    .iter()
                    .position(|mood| *mood == row.temper)
                    .map(|position| MOODS[(position + 1) % MOODS.len()])
                    .unwrap_or("versatile");
                self.configure_bot_action(&row.id, "temper", next)
            }
            "avatar" => {
                // Walk the safe avatar set; the server refuses anything else.
                const AVATARS: [&str; 12] =
                    ["A", "B", "C", "D", "E", "F", "G", "H", "K", "L", "M", "N"];
                let next = AVATARS
                    .iter()
                    .position(|avatar| *avatar == row.avatar)
                    .map(|position| AVATARS[(position + 1) % AVATARS.len()])
                    .unwrap_or(AVATARS[0]);
                self.configure_bot_action(&row.id, "avatar", next)
            }
            _ => Vec::new(),
        }
    }

    fn submit_form(&mut self, form: &str) -> Vec<Effect> {
        match form {
            "login" => {
                let path = if self.register {
                    "/api/auth/register"
                } else {
                    "/api/auth/login"
                };
                let mut body = obj! {
                    "username" => self.login_username.clone(),
                    "password" => self.login_password.clone(),
                };
                if self.register {
                    body.set("role_code", Value::from(self.role_code.trim().to_string()));
                }
                vec![
                    Effect::Http {
                        method: "POST",
                        path: path.into(),
                        body: Some(body),
                        tag: "auth",
                    },
                    Effect::Sound(Sound::Click),
                ]
            }
            "chat" => {
                let text = self.chat_draft.trim().to_string();
                if text.is_empty() {
                    return Vec::new();
                }
                self.chat_draft.clear();
                vec![Effect::Ws(ClientMessage::Chat { text })]
            }
            "operator" => self.update(Msg::OperatorSubmit),
            _ => Vec::new(),
        }
    }

    fn activate(&mut self, power: Power, target: Option<String>) -> Vec<Effect> {
        let mut effects = vec![Effect::Ws(ClientMessage::UsePower {
            power,
            target: target.clone(),
            question: None,
        })];
        if let Some(target) = target {
            self.effects.push(ActiveEffect {
                power,
                target,
                seconds: power.duration_secs().unwrap_or(0) as u64,
            });
        }
        if self.loud() {
            effects.push(Effect::Sound(Sound::Power));
        }
        self.powers_open = false;
        effects
    }

    /// Effects a freshly loaded route needs. The server renders the shell
    /// without I/O, so privileged tabs fetch their data after hydration.
    pub fn initial_effects(&mut self) -> Vec<Effect> {
        match self.route.clone() {
            Route::Owner(tab) => self.owner_load(&tab),
            Route::UnoLobby | Route::Uno(_) => self.uno_after_navigate(),
            _ => Vec::new(),
        }
    }

    fn owner_load(&self, tab: &str) -> Vec<Effect> {
        let path = match tab {
            "approvals" | "ai" => "/api/owner/ai/approvals",
            "code" => "/api/owner/code/tree",
            "applications" => "/api/owner/applications",
            "rolecodes" => "/api/owner/rolecodes",
            "audit" => "/api/admin/audit?limit=100",
            "system" => "/api/owner/system",
            _ => return Vec::new(),
        };
        vec![Effect::Http {
            method: "GET",
            path: path.into(),
            body: None,
            tag: match tab {
                "applications" => "applications",
                "rolecodes" => "rolecodes",
                "code" => "tree",
                "audit" => "audit",
                "system" => "system",
                _ => "approvals",
            },
        }]
    }

    fn apply_http(&mut self, tag: &str, status: u16, body: &Value) -> Vec<Effect> {
        if let Some(effects) = self.uno_http(tag, status, body) {
            return effects;
        }
        let ok = (200..300).contains(&status);
        if !ok {
            self.last_error = Some(
                body.get("error")
                    .get("message")
                    .as_str()
                    .unwrap_or("Ошибка запроса")
                    .to_string(),
            );
            self.toast(self.last_error.clone().unwrap_or_default(), "error");
            return vec![Effect::Sound(Sound::Error)];
        }
        let mut effects = Vec::new();
        match tag {
            // The bot panel answers in one shape for every action, so a single
            // branch keeps the roster in step.
            "bots" | "bots_add" | "bots_remove" | "bots_configure" | "bots_autofill" => {
                if let Some(list) = body.get("profiles").as_array() {
                    self.bots = list.iter().map(BotRow::from_value).collect();
                }
                if let Some(list) = body.get("bots").as_array() {
                    // `list` may be a count for some actions; only arrays carry
                    // rows.
                    self.bots = list.iter().map(BotRow::from_value).collect();
                }
                if let Some(count) = body.get("bots").as_u64() {
                    let _ = count;
                }
                if body.get("autofill").as_bool().is_some() {
                    self.bot_autofill = body.get("autofill").as_bool().unwrap_or(false);
                }
                if let Some(max) = body.get("max_players").as_u64() {
                    self.bot_max_players = max as usize;
                }
                if let Some(max) = body.get("max_bots").as_u64() {
                    self.bot_max_bots = max as usize;
                }
                if let Some(epoch) = body.get("epoch").as_u64() {
                    self.bot_epoch = epoch;
                }
            }
            "auth" => {
                let name = body
                    .get("username")
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                self.username = name;
                self.user_id = body.get("user_id").as_i64();
                self.tier = body
                    .get("tier")
                    .as_str()
                    .and_then(Tier::parse)
                    .unwrap_or(Tier::Player);
                self.route = Route::Lobby;
                return vec![
                    Effect::Navigate("/lobby".into()),
                    Effect::Sound(Sound::Join),
                    Effect::Announce("Вы вошли в игру".into()),
                ];
            }
            "logout" => {
                self.reset_after_logout();
                return vec![
                    Effect::Navigate("/".into()),
                    Effect::Sound(Sound::Click),
                    Effect::Announce("Вы вышли из аккаунта".into()),
                ];
            }
            "room.create" => {
                // The server picks the code; the client only follows it.
                let code = body.get("code").as_str().unwrap_or_default().to_uppercase();
                if code.is_empty() {
                    self.last_error = Some("не удалось создать комнату".into());
                    self.toast("Не удалось создать комнату", "error");
                    return effects;
                }
                self.room = Some(code.clone());
                self.route = Route::Room(code.clone());
                effects.push(Effect::Navigate(format!("/room/{code}")));
                effects.push(Effect::Sound(Sound::Join));
            }
            "approvals" => {
                self.approvals = body
                    .get("pending")
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .map(|item| ApprovalCard {
                                id: item.get("id").as_str().unwrap_or_default().to_string(),
                                tool: item.get("tool").as_str().unwrap_or_default().to_string(),
                                summary: item
                                    .get("summary")
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_string(),
                                arguments: item.get("arguments").to_pretty(),
                                status: item.get("status").as_str().unwrap_or_default().to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "plan" => {
                self.operator_plan = body
                    .get("steps")
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(|step| step.get("description").as_str())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(reply) = body.get("message").as_str() {
                    self.operator_log
                        .push(("assistant".into(), reply.to_string()));
                }
                let approval = body.get("approval");
                if approval.is_object() {
                    self.operator_log.push((
                        "assistant".into(),
                        format!(
                            "Требуется подтверждение: {} {}",
                            approval.get("tool").as_str().unwrap_or_default(),
                            approval.get("summary").as_str().unwrap_or_default()
                        ),
                    ));
                    self.approvals.push(ApprovalCard {
                        id: approval.get("id").as_str().unwrap_or_default().to_string(),
                        tool: approval
                            .get("tool")
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                        summary: approval
                            .get("summary")
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                        arguments: approval.get("arguments").to_pretty(),
                        status: "pending".into(),
                    });
                }
            }
            "approval" => {
                let id = body.get("id").as_str().unwrap_or_default().to_string();
                self.approvals.retain(|approval| approval.id != id);
                self.toast("Решение по заявке сохранено", "ok");
            }
            "tree" => {
                self.code_tree = body
                    .get("files")
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .map(|file| CodeFile {
                                path: file.get("path").as_str().unwrap_or_default().to_string(),
                                size: file.get("size").as_u64().unwrap_or_default(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "file" => {
                self.code_buffer = body.get("content").as_str().unwrap_or_default().to_string();
                self.code_file = body.get("path").as_str().map(str::to_string);
            }
            "patch" => {
                self.code_diff = Some(body.get("diff").as_str().unwrap_or_default().to_string());
                self.toast("Patch подготовлен: проверьте diff", "info");
            }
            "apply" => {
                self.code_diff = None;
                self.toast("Patch применён в sandbox", "ok");
            }
            "verify" => {
                self.code_output =
                    Some(body.get("output").as_str().unwrap_or_default().to_string());
            }
            "applications" => {
                self.applications = body.get("items").as_array().cloned().unwrap_or_default();
            }
            "rolecodes" => {
                self.role_codes = body
                    .get("role_codes")
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
            "rolecode.create" => {
                self.role_code_new = body.get("code").as_str().map(str::to_string);
                self.toast("Код создан: скопируйте его сейчас", "ok");
                effects.push(Effect::Http {
                    method: "GET",
                    path: "/api/owner/rolecodes".into(),
                    body: None,
                    tag: "rolecodes",
                });
            }
            "rolecode.revoke" => {
                self.toast("Код отозван", "ok");
                effects.push(Effect::Http {
                    method: "GET",
                    path: "/api/owner/rolecodes".into(),
                    body: None,
                    tag: "rolecodes",
                });
            }
            "rolecode.update" => {
                self.toast("Код переименован", "ok");
                effects.push(Effect::Http {
                    method: "GET",
                    path: "/api/owner/rolecodes".into(),
                    body: None,
                    tag: "rolecodes",
                });
            }
            "application.submit" => {
                self.application_reason.clear();
                self.toast("Заявка отправлена на рассмотрение", "ok");
            }
            "application.decide" => {
                self.toast("Решение по заявке сохранено", "ok");
                effects.push(Effect::Http {
                    method: "GET",
                    path: "/api/owner/applications".into(),
                    body: None,
                    tag: "applications",
                });
            }
            "ghost" => {
                self.ghost = body.get("ghost").as_bool().unwrap_or(self.ghost);
            }
            _ => {}
        }
        effects
    }

    fn apply_server(&mut self, frame: &Value) -> Vec<Effect> {
        let kind = frame.get("type").as_str().unwrap_or_default();
        let data = frame.get("data");
        let mut effects = Vec::new();

        // A privileged frame must never reach a client that cannot hold it.
        if let Some(known) = known_frame(kind) {
            if known.requires_privilege() && !self.privileged() {
                return effects;
            }
        }

        match kind {
            "room_joined" => {
                self.room = data.get("code").as_str().map(str::to_string);
                self.sid = data.get("sid").as_str().unwrap_or_default().to_string();
                self.is_host = data.get("is_host").as_bool().unwrap_or(false);
                self.is_spectator = data.get("is_spectator").as_bool().unwrap_or(false);
                self.topic = data.get("topic").as_str().unwrap_or_default().to_string();
                self.mode = data.get("mode").as_str().unwrap_or("classic").to_string();
                self.phase = "lobby".into();
                if let Some(code) = self.room.clone() {
                    self.route = Route::Room(code.clone());
                    effects.push(Effect::Navigate(format!("/room/{code}")));
                }
                effects.push(Effect::Sound(Sound::Join));
            }
            "players_updated" => {
                self.players = data
                    .get("players")
                    .as_array()
                    .map(|list| list.iter().map(PlayerRow::from_value).collect())
                    .unwrap_or_default();
            }
            "bots_changed" => {
                // Straight from the server: refetch only when the roster is
                // visible. A duplicate frame with the same epoch is dropped, so
                // two events for one change cannot double-add rows.
                let epoch = data.get("epoch").as_u64().unwrap_or(self.bot_epoch + 1);
                if epoch != self.bot_epoch {
                    self.bot_epoch = epoch;
                    if let Some(code) = self.room.clone() {
                        effects.push(Effect::Http {
                            method: "GET",
                            path: format!("/api/rooms/bots/list?room={code}"),
                            body: None,
                            tag: "bots",
                        });
                    }
                }
            }
            "bot_report" => {
                // A bot's live numbers, staff only. Updated in place so the
                // panel does not flicker on every reveal.
                let sid = data.get("sid").as_str().unwrap_or_default();
                if let Some(row) = self.bots.iter_mut().find(|row| row.id == sid) {
                    row.accuracy =
                        data.get("accuracy").as_u64().unwrap_or(row.accuracy as u64) as u8;
                    row.mean_wait_secs =
                        data.get("mean_wait_secs")
                            .as_u64()
                            .unwrap_or(row.mean_wait_secs as u64) as u32;
                    row.matches = data.get("matches").as_u64().unwrap_or(row.matches as u64) as u32;
                    row.wins = data.get("wins").as_u64().unwrap_or(row.wins as u64) as u32;
                    row.losses = data.get("losses").as_u64().unwrap_or(row.losses as u64) as u32;
                }
            }
            "question_emitted" => {
                let question = data.get("question");
                let options: Vec<String> = question
                    .get("options")
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(|option| option.as_str())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                self.question = Some(LiveQuestion {
                    text: question
                        .get("question")
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    options,
                    index: data.get("index").as_usize().unwrap_or_default(),
                    total: data.get("total").as_usize().unwrap_or_default(),
                    limit: data.get("time_limit").as_u64().unwrap_or(20),
                    remaining: data.get("time_remaining").as_u64().unwrap_or(20),
                    hidden: Vec::new(),
                    answered: false,
                    revealed: None,
                });
                self.phase = "playing".into();
                effects.push(Effect::ScrollTo("options".into()));
            }
            "player_answered" => {
                if data.get("player").as_str() == Some(self.sid.as_str()) {
                    if let Some(question) = self.question.as_mut() {
                        question.answered = true;
                    }
                }
                let correct = data.get("correct").as_bool().unwrap_or(false);
                effects.push(Effect::Sound(if correct {
                    Sound::Correct
                } else {
                    Sound::Wrong
                }));
            }
            "round_reveal" => {
                self.phase = "reveal".into();
                if let Some(question) = self.question.as_mut() {
                    question.revealed = data.get("correct_index").as_usize();
                }
            }
            "game_over" => {
                self.phase = "finished".into();
                effects.push(Effect::Sound(Sound::Win));
            }
            "power_state" => {
                self.meter = Some(data.clone());
            }
            "power_reveal" => {
                if let Some(question) = self.question.as_mut() {
                    question.revealed = data.get("correct_index").as_usize();
                }
            }
            "options_changed" => {
                if let Some(question) = self.question.as_mut() {
                    question.hidden = data
                        .get("hidden")
                        .as_array()
                        .map(|list| list.iter().filter_map(Value::as_usize).collect::<Vec<_>>())
                        .unwrap_or_default();
                }
            }
            "power_used" => {
                let power = data.get("power").as_str().and_then(Power::parse);
                self.toast(
                    format!(
                        "{} применил {}",
                        data.get("player").as_str().unwrap_or("Игрок"),
                        power.map(Power::title).unwrap_or("способность")
                    ),
                    "info",
                );
                effects.push(Effect::Sound(Sound::Power));
            }
            "shield_blocked" => {
                self.toast("Щит поглотил способность", "ok");
            }
            "blinded" => {
                self.toast("Вас ослепили", "warn");
            }
            "eliminated" => {
                let player = data.get("player").as_str().unwrap_or_default();
                if player == self.sid {
                    self.is_spectator = true;
                    self.toast("Вы выбыли из игры", "warn");
                }
            }
            "clock" => {
                if let Some(question) = self.question.as_mut() {
                    question.remaining = data.get("remaining").as_u64().unwrap_or(0);
                }
                if data.get("paused").as_bool() == Some(true) {
                    self.phase = "paused".into();
                } else if self.phase == "paused" {
                    self.phase = "playing".into();
                }
            }
            "chat" => {
                self.chat.push((
                    data.get("from").as_str().unwrap_or_default().to_string(),
                    data.get("text").as_str().unwrap_or_default().to_string(),
                ));
                if self.chat.len() > 100 {
                    self.chat.remove(0);
                }
                effects.push(Effect::Sound(Sound::Notify));
            }
            "chat_history" => {
                self.chat = data
                    .get("messages")
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .map(|message| {
                                (
                                    message.get("from").as_str().unwrap_or_default().to_string(),
                                    message.get("text").as_str().unwrap_or_default().to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "staff_notice" => {
                self.toast(data.get("message").as_str().unwrap_or_default(), "info");
            }
            "ghost_state" => {
                self.ghost = data.get("ghost").as_bool().unwrap_or(self.ghost);
            }
            "approval_update" => {
                effects.extend(self.update(Msg::HttpResult {
                    tag: "approvals".into(),
                    status: 200,
                    body: data.clone(),
                }));
            }
            "cosmetic" => {
                effects.push(Effect::Sound(Sound::Power));
            }
            "error" => {
                let message = data.get("message").as_str().unwrap_or("Ошибка").to_string();
                self.toast(message, "error");
                effects.push(Effect::Sound(Sound::Error));
            }
            _ => {}
        }
        effects
    }

    fn privileged(&self) -> bool {
        self.can(Capability::AdminAccess)
    }

    fn apply_action(&mut self, action: &str) -> Vec<Effect> {
        if let Some(effects) = self.uno_action(action) {
            return effects;
        }
        if let Some(form) = action.strip_prefix("submit:") {
            return self.update(Msg::Submit(form.to_string()));
        }
        if let Some(route) = action.strip_prefix("nav:") {
            return self.update(Msg::Navigate(route.to_string()));
        }
        if let Some(section) = action.strip_prefix("admin:") {
            return self.update(Msg::OpenAdmin(section.to_string()));
        }
        if let Some(tab) = action.strip_prefix("owner:") {
            return self.update(Msg::OpenOwner(tab.to_string()));
        }
        if let Some(category) = action.strip_prefix("filter:") {
            let category = match category {
                "all" => None,
                other => Category::ALL
                    .into_iter()
                    .find(|candidate| candidate.as_str() == other),
            };
            self.power_filter = category;
            return Vec::new();
        }
        if let Some(power) = action.strip_prefix("power:") {
            return match Power::parse(power) {
                Some(power) => self.update(Msg::UsePower(power)),
                None => Vec::new(),
            };
        }
        if let Some(power) = action.strip_prefix("fav:") {
            return match Power::parse(power) {
                Some(power) => self.update(Msg::ToggleFavourite(power)),
                None => Vec::new(),
            };
        }
        if let Some(target) = action.strip_prefix("target:") {
            return self.update(Msg::PickTarget(target.to_string()));
        }
        if let Some(answer) = action.strip_prefix("answer:") {
            return match answer.parse::<usize>() {
                Ok(slot) => vec![
                    Effect::Ws(ClientMessage::SubmitAnswer { slot }),
                    Effect::Sound(Sound::Click),
                ],
                Err(_) => Vec::new(),
            };
        }
        if let Some(rest) = action.strip_prefix("application:") {
            let mut parts = rest.splitn(2, ':');
            let decision = parts.next().unwrap_or_default();
            let argument = parts.next().unwrap_or_default();
            return match decision {
                "submit" => vec![Effect::Http {
                    method: "POST",
                    path: "/api/applications".into(),
                    body: Some(obj! {
                        "role" => argument,
                        "reason" => self.application_reason.trim().to_string(),
                    }),
                    tag: "application.submit",
                }],
                "approve" | "reject" => {
                    let Ok(id) = argument.parse::<i64>() else {
                        return Vec::new();
                    };
                    vec![Effect::Http {
                        method: "POST",
                        path: "/api/owner/applications/decide".into(),
                        body: Some(obj! { "id" => id, "decision" => decision }),
                        tag: "application.decide",
                    }]
                }
                _ => Vec::new(),
            };
        }
        if let Some(rest) = action.strip_prefix("rolecode:") {
            let mut parts = rest.splitn(2, ':');
            let verb = parts.next().unwrap_or_default();
            let argument = parts.next().unwrap_or_default();
            return match verb {
                "create" => vec![Effect::Http {
                    method: "POST",
                    path: "/api/owner/rolecodes".into(),
                    body: Some(obj! {
                        "tier" => argument,
                        "label" => self.role_code_label.trim().to_string(),
                    }),
                    tag: "rolecode.create",
                }],
                "revoke" => match argument.parse::<i64>() {
                    Ok(id) => vec![Effect::Http {
                        method: "POST",
                        path: "/api/owner/rolecodes/revoke".into(),
                        body: Some(obj! { "id" => id }),
                        tag: "rolecode.revoke",
                    }],
                    Err(_) => Vec::new(),
                },
                "update" => match argument.parse::<i64>() {
                    Ok(id) => vec![Effect::Http {
                        method: "POST",
                        path: "/api/owner/rolecodes/update".into(),
                        body: Some(obj! {
                            "id" => id,
                            "label" => self.role_code_label.trim().to_string(),
                        }),
                        tag: "rolecode.update",
                    }],
                    Err(_) => Vec::new(),
                },
                _ => Vec::new(),
            };
        }
        if let Some(id) = action.strip_prefix("approve:") {
            return self.update(Msg::Approve(id.to_string()));
        }
        if let Some(id) = action.strip_prefix("reject:") {
            return self.update(Msg::Reject(id.to_string()));
        }
        if let Some(path) = action.strip_prefix("file:") {
            return self.update(Msg::OpenFile(path.to_string()));
        }
        if let Some(kind) = action.strip_prefix("powerup:") {
            let mut effects = vec![Effect::Ws(ClientMessage::UsePowerUp {
                kind: kind.to_string(),
            })];
            if self.loud() {
                effects.push(Effect::Sound(Sound::Power));
            }
            return effects;
        }
        match action {
            "powers.open" => self.update(Msg::OpenPowers),
            "powers.close" => self.update(Msg::ClosePowers),
            "sound.toggle" => self.update(Msg::ToggleSound),
            "motion.toggle" => self.update(Msg::ToggleReducedMotion),
            "ghost.toggle" => self.update(Msg::ToggleGhost),
            "auth.toggle" => {
                self.register = !self.register;
                Vec::new()
            }
            "auth.logout" => vec![
                Effect::Http {
                    method: "POST",
                    path: "/api/auth/logout".into(),
                    body: None,
                    tag: "logout",
                },
                Effect::Sound(Sound::Click),
            ],
            "toast.clear" => self.update(Msg::ClearToast),
            "room.create" => vec![
                Effect::Http {
                    method: "POST",
                    path: "/api/rooms".into(),
                    body: Some(obj! {
                        "mode" => self.mode.clone(),
                        "topic" => self.topic.clone(),
                    }),
                    tag: "room.create",
                },
                Effect::Sound(Sound::Click),
            ],
            "room.start" => vec![
                Effect::Ws(ClientMessage::StartGame),
                Effect::Sound(Sound::Click),
            ],
            "room.leave" => vec![
                Effect::Ws(ClientMessage::LeaveRoom),
                Effect::Navigate("/lobby".into()),
            ],
            "room.close" => vec![Effect::Ws(ClientMessage::RoomControl(RoomCommand::Close))],
            "room.pause" => vec![Effect::Ws(ClientMessage::RoomControl(RoomCommand::Pause))],
            "room.resume" => vec![Effect::Ws(ClientMessage::RoomControl(RoomCommand::Resume))],
            "code.patch" => self.update(Msg::PreparePatch),
            "code.apply" => self.update(Msg::ApplyPatch),
            "code.verify" => self.update(Msg::VerifyCode),
            "chat.send" => self.update(Msg::Submit("chat".to_string())),
            // ---- Bot panel -------------------------------------------------
            // Every one of these is a real server call. Nothing here computes
            // a roster locally: the server is the only authority on who sits
            // at the table.
            "bots.open" => {
                self.bots_open = true;
                self.refresh_bots()
            }
            "bots.close" => {
                self.bots_open = false;
                Vec::new()
            }
            "bots.refresh" => self.refresh_bots(),
            "bots.add" => self.bot_call(
                "bots_add",
                obj! {
                    "action" => "add",
                    "count" => self.bot_count,
                    "difficulty" => self.bot_difficulty.clone(),
                    "temper" => self.bot_temper.clone(),
                },
            ),
            "bots.add_named" => {
                let name = self.bot_name_draft.trim().to_string();
                if name.is_empty() {
                    self.toast("Введите имя бота", "error");
                    return Vec::new();
                }
                self.bot_call(
                    "bots_add",
                    obj! {
                        "action" => "add",
                        "count" => 1,
                        "name" => name,
                        "difficulty" => self.bot_difficulty.clone(),
                        "temper" => self.bot_temper.clone(),
                        "avatar" => self.bot_avatar.clone(),
                    },
                )
            }
            "bots.remove_all" => self.bot_call("bots", obj! { "action" => "remove_all" }),
            "bots.difficulty" => {
                // Cycle easy -> medium -> hard -> expert for the *next* bot.
                const LEVELS: [&str; 4] = ["easy", "medium", "hard", "expert"];
                let index = LEVELS
                    .iter()
                    .position(|level| *level == self.bot_difficulty)
                    .unwrap_or(1);
                self.bot_difficulty = LEVELS[(index + 1) % LEVELS.len()].to_string();
                Vec::new()
            }
            "bots.count" => {
                let next = match self.bot_count {
                    1 => 2,
                    2 => 3,
                    3 => 5,
                    _ => 1,
                };
                self.bot_count = next.min(self.bot_max_bots as u32);
                Vec::new()
            }
            "bots.autofill" => {
                let on = !self.bot_autofill;
                self.bot_autofill = on;
                self.bot_call(
                    "bots_autofill_toggle",
                    obj! { "action" => "autofill", "on" => on },
                )
            }
            "bots.fill" => self.bot_call(
                "bots_autofill",
                obj! { "target" => self.bot_max_players.max(2) },
            ),
            _ if action.starts_with("bot.") => self.bot_row_action(action),
            _ => Vec::new(),
        }
    }

    /// Render the whole page.
    pub fn view(&self) -> Node {
        let mut attrs = vec![
            ("class".to_string(), "fb-app".to_string()),
            (
                "data-reduced-motion".to_string(),
                self.reduced_motion.to_string(),
            ),
        ];
        if self.reduced_motion {
            attrs.push(("data-motion".into(), "reduced".into()));
        }
        let mut children = vec![self.render_sidebar(), self.render_main()];
        children.push(self.render_toasts());
        if self.powers_open && self.route_is_room() && self.can(Capability::PowerUse) {
            children.push(self.render_powers_overlay());
        }
        Node::el("div", attrs, children)
    }

    /// Route helper used by views.
    pub fn route_is_room(&self) -> bool {
        matches!(self.route, Route::Room(_))
    }

    /// Full document (used by the standalone preview renderer).
    pub fn view_document(&self) -> String {
        let boot = if self.reduced_motion {
            r#"data-motion="reduced""#
        } else {
            ""
        };
        format!(
            "<!doctype html><html lang=\"ru\" {boot}><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
             <meta name=\"color-scheme\" content=\"dark\">\
             <title>ForgeBrainStorm</title>\
             <link rel=\"stylesheet\" href=\"/app.css\"></head>\
             <body><div id=\"app-root\">{}</div><script src=\"/boot.js\"></script></body></html>",
            self.view().to_html()
        )
    }
}

fn sanitize(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max)
        .collect()
}

fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Look up a server frame by its wire name.
pub fn known_frame(name: &str) -> Option<ServerFrame> {
    const FRAMES: [ServerFrame; 28] = [
        ServerFrame::RoomJoined,
        ServerFrame::RoomUpdated,
        ServerFrame::PlayersUpdated,
        ServerFrame::QuestionEmitted,
        ServerFrame::PlayerAnswered,
        ServerFrame::RoundReveal,
        ServerFrame::GameOver,
        ServerFrame::PowerUsed,
        ServerFrame::PowerHidden,
        ServerFrame::PowerReveal,
        ServerFrame::OptionsChanged,
        ServerFrame::Blinded,
        ServerFrame::ShieldBlocked,
        ServerFrame::Eliminated,
        ServerFrame::Clock,
        ServerFrame::PowerState,
        ServerFrame::Chat,
        ServerFrame::ChatHistory,
        ServerFrame::Emoji,
        ServerFrame::Cosmetic,
        ServerFrame::StaffNotice,
        ServerFrame::ApplicationUpdate,
        ServerFrame::ApprovalUpdate,
        ServerFrame::AiToolStatus,
        ServerFrame::GhostState,
        ServerFrame::Error,
        ServerFrame::Ping,
        ServerFrame::RoomUpdated,
    ];
    FRAMES.into_iter().find(|frame| frame.as_str() == name)
}

/// The static route/endpoint table the client uses for navigation.
pub fn endpoint_table() -> Value {
    Value::Array(ENDPOINTS.iter().map(Endpoint::to_value).collect())
}

/// Full catalogue of the 24 powers for the palette.
pub fn power_catalogue() -> Vec<CatalogueEntry> {
    forgebrain_powers::catalogue()
}

/// The palette filtered by the current search/category state (pure, tested).
pub fn filter_palette(
    search: &str,
    category: Option<Category>,
    favourites: &[Power],
) -> Vec<CatalogueEntry> {
    let needle = search.trim().to_lowercase();
    let mut list: Vec<CatalogueEntry> = power_catalogue()
        .into_iter()
        .filter(|entry| {
            let matches_category = category.is_none_or(|wanted| entry.category == wanted);
            let matches_search = needle.is_empty()
                || entry.title.to_lowercase().contains(&needle)
                || entry.description.to_lowercase().contains(&needle)
                || entry.id.contains(&needle);
            matches_category && matches_search
        })
        .collect();
    // Favourites first, then catalogue order.
    list.sort_by_key(|entry| {
        let favourite = Power::parse(entry.id).is_some_and(|power| favourites.contains(&power));
        if favourite {
            0
        } else {
            1
        }
    });
    list
}

/// Which power slots to show in the quick bar (favourites, padded with the
/// cheapest information powers so the bar is never empty on a fresh account).
pub fn quick_slots(favourites: &[Power]) -> Vec<Power> {
    let mut slots: Vec<Power> = favourites.iter().copied().take(4).collect();
    for fallback in [Power::Peek, Power::Hint, Power::Shield, Power::Double] {
        if slots.len() >= 4 {
            break;
        }
        if !slots.contains(&fallback) {
            slots.push(fallback);
        }
    }
    slots
}

/// Budget indicator helper: percentage of the starting budget left.
pub fn budget_percent(meter: &Value) -> u8 {
    let budget = meter.get("budget").as_u64().unwrap_or(0);
    let max = meter.get("budget_max").as_u64().unwrap_or(1).max(1);
    ((budget.min(max) * 100) / max) as u8
}

/// Read the per-power state from a meter payload.
pub fn meter_entry(meter: &Value, power: Power) -> Option<(u64, u64, bool)> {
    meter
        .get("powers")
        .as_array()?
        .iter()
        .find(|entry| entry.get("id").as_str() == Some(power.as_str()))
        .map(|entry| {
            (
                entry.get("uses_left").as_u64().unwrap_or(0),
                entry.get("cooldown").as_u64().unwrap_or(0),
                entry.get("available").as_bool().unwrap_or(false),
            )
        })
}

/// Icons: locally generated SVGs, referenced by path. Kept here so the client
/// and the server agree on the set and a missing file is a test failure.
pub const POWER_ICONS: [(&str, &str); 24] = [
    (
        "peek",
        include_str!("../../../web/public/icons/powers/peek.svg"),
    ),
    (
        "freeze",
        include_str!("../../../web/public/icons/powers/freeze.svg"),
    ),
    (
        "steal",
        include_str!("../../../web/public/icons/powers/steal.svg"),
    ),
    (
        "double",
        include_str!("../../../web/public/icons/powers/double.svg"),
    ),
    (
        "hijack",
        include_str!("../../../web/public/icons/powers/hijack.svg"),
    ),
    (
        "rewrite",
        include_str!("../../../web/public/icons/powers/rewrite.svg"),
    ),
    (
        "mute",
        include_str!("../../../web/public/icons/powers/mute.svg"),
    ),
    (
        "jinx",
        include_str!("../../../web/public/icons/powers/jinx.svg"),
    ),
    (
        "leech",
        include_str!("../../../web/public/icons/powers/leech.svg"),
    ),
    (
        "blind",
        include_str!("../../../web/public/icons/powers/blind.svg"),
    ),
    (
        "swap",
        include_str!("../../../web/public/icons/powers/swap.svg"),
    ),
    (
        "hint",
        include_str!("../../../web/public/icons/powers/hint.svg"),
    ),
    (
        "chaos",
        include_str!("../../../web/public/icons/powers/chaos.svg"),
    ),
    (
        "shield",
        include_str!("../../../web/public/icons/powers/shield.svg"),
    ),
    (
        "rewind",
        include_str!("../../../web/public/icons/powers/rewind.svg"),
    ),
    (
        "magnet",
        include_str!("../../../web/public/icons/powers/magnet.svg"),
    ),
    (
        "portal",
        include_str!("../../../web/public/icons/powers/portal.svg"),
    ),
    (
        "overclock",
        include_str!("../../../web/public/icons/powers/overclock.svg"),
    ),
    (
        "phantom",
        include_str!("../../../web/public/icons/powers/phantom.svg"),
    ),
    (
        "curse",
        include_str!("../../../web/public/icons/powers/curse.svg"),
    ),
    (
        "crown",
        include_str!("../../../web/public/icons/powers/crown.svg"),
    ),
    (
        "reroll",
        include_str!("../../../web/public/icons/powers/reroll.svg"),
    ),
    (
        "decoy",
        include_str!("../../../web/public/icons/powers/decoy.svg"),
    ),
    (
        "nova",
        include_str!("../../../web/public/icons/powers/nova.svg"),
    ),
];

#[cfg(test)]
mod tests;
