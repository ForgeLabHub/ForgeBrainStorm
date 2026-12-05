//! Wire protocol shared by the server, the browser client and the operator.
//!
//! Everything a client sends or receives is described here once:
//!
//! * [`ClientMessage`] — the WebSocket frames a client may send.
//! * [`ServerFrame`] — the frames the server emits.
//! * [`Endpoint`] — the HTTP API surface, with its required capability.
//! * Validation helpers that both sides call, so the browser can refuse a bad
//!   input before the round trip and the server refuses it again on arrival.
//!
//! The crate has no I/O and no async, which lets the `wasm32` client and the
//! server share one definition of "valid message" instead of drifting apart.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::collections::BTreeMap;

use forgebrain_json::{obj, Value};
use forgebrain_permissions::Capability;
use forgebrain_powers::Power;

/// Maximum length of a chat message.
pub const MAX_CHAT_CHARS: usize = 200;
/// Maximum length of a room topic.
pub const MAX_TOPIC_CHARS: usize = 60;
/// Maximum length of a display name.
pub const MAX_NAME_CHARS: usize = 24;
/// Room code length (six upper-case letters/digits).
pub const ROOM_CODE_LEN: usize = 6;
/// Largest accepted WebSocket frame, in bytes.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// A frame the client may send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage {
    /// Join a room by code.
    JoinRoom {
        /// Validated room code.
        code: String,
    },
    /// Leave the current room, keeping the socket.
    LeaveRoom,
    /// Start the game (host only).
    StartGame,
    /// Submit an answer by option slot.
    SubmitAnswer {
        /// Slot index in the player's own board.
        slot: usize,
    },
    /// Use a power.
    UsePower {
        /// Power id.
        power: Power,
        /// Target name or session id.
        target: Option<String>,
        /// Rewrite payload.
        question: Option<RewriteQuestion>,
    },
    /// Use one of the three ordinary power-ups.
    UsePowerUp {
        /// `double_points`, `freeze_time` or `remove_two_options`.
        kind: String,
    },
    /// Send a chat message.
    Chat {
        /// Sanitised text.
        text: String,
    },
    /// Send an emoji.
    Emoji {
        /// Emoji from the server palette.
        emoji: String,
    },
    /// Owner/admin: observe a room without joining.
    Spectate {
        /// Room code.
        code: String,
        /// True for ghost mode (invisible to players).
        ghost: bool,
    },
    /// Leave spectator mode.
    StopSpectating,
    /// Owner/admin: control a room.
    RoomControl(RoomCommand),
    /// Keepalive answer.
    Pong,
}

impl ClientMessage {
    /// Wire form, exactly what the client sends.
    pub fn to_value(&self) -> Value {
        match self {
            ClientMessage::JoinRoom { code } => {
                obj! { "type" => "join_room", "data" => obj! { "code" => code.clone() } }
            }
            ClientMessage::LeaveRoom => obj! { "type" => "leave_room", "data" => obj! {} },
            ClientMessage::StartGame => obj! { "type" => "start_game", "data" => obj! {} },
            ClientMessage::SubmitAnswer { slot } => {
                obj! { "type" => "submit_answer", "data" => obj! { "answer_index" => *slot } }
            }
            ClientMessage::UsePower {
                power,
                target,
                question,
            } => {
                let mut data = obj! { "power" => power.as_str() };
                if let Some(target) = target {
                    data.set("target", Value::from(target.clone()));
                }
                if let Some(question) = question {
                    data.set(
                        "payload",
                        obj! {
                            "question" => question.text.clone(),
                            "options" => Value::Array(question.options.iter().cloned().map(Value::from).collect()),
                            "correct_index" => question.correct_index,
                        },
                    );
                }
                obj! { "type" => "cheat_power", "data" => data }
            }
            ClientMessage::UsePowerUp { kind } => {
                obj! { "type" => "use_power_up", "data" => obj! { "power_up" => kind.clone() } }
            }
            ClientMessage::Chat { text } => {
                obj! { "type" => "chat_send", "data" => obj! { "text" => text.clone() } }
            }
            ClientMessage::Emoji { emoji } => {
                obj! { "type" => "emoji", "data" => obj! { "emoji" => emoji.clone() } }
            }
            ClientMessage::Spectate { code, ghost } => obj! {
                "type" => "admin_spectate_join",
                "data" => obj! { "code" => code.clone(), "ghost" => *ghost },
            },
            ClientMessage::StopSpectating => {
                obj! { "type" => "admin_spectate_leave", "data" => obj! {} }
            }
            ClientMessage::RoomControl(command) => {
                obj! { "type" => "room_control", "data" => command.to_value() }
            }
            ClientMessage::Pong => obj! { "type" => "pong", "data" => obj! {} },
        }
    }
}

/// A validated replacement question, as sent by `Rewrite`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteQuestion {
    /// Question text.
    pub text: String,
    /// Options, 2..=6.
    pub options: Vec<String>,
    /// Correct index within `options`.
    pub correct_index: usize,
}

/// Owner/admin room command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomCommand {
    /// Freeze the clock.
    Pause,
    /// Resume the clock.
    Resume,
    /// Remove a player.
    Kick {
        /// Target player.
        target: String,
    },
    /// Hand the host role to a player.
    Host {
        /// Target player.
        target: String,
    },
    /// End the room.
    Close,
    /// Restart with a fresh question set.
    Restart,
    /// Set the remaining seconds.
    Timer {
        /// Seconds.
        seconds: u64,
    },
    /// Move a player to another team.
    Team {
        /// Target player.
        target: String,
        /// Team index.
        team: u8,
    },
}

impl RoomCommand {
    /// Capability required to issue this command.
    pub const fn capability(&self) -> Capability {
        Capability::RoomsControl
    }

    /// Wire name.
    pub const fn name(&self) -> &'static str {
        match self {
            RoomCommand::Pause => "pause",
            RoomCommand::Resume => "resume",
            RoomCommand::Kick { .. } => "kick",
            RoomCommand::Host { .. } => "host",
            RoomCommand::Close => "close",
            RoomCommand::Restart => "restart",
            RoomCommand::Timer { .. } => "timer",
            RoomCommand::Team { .. } => "team",
        }
    }

    /// Wire payload.
    pub fn to_value(&self) -> Value {
        let action = match self {
            RoomCommand::Pause => "pause",
            RoomCommand::Resume => "resume",
            RoomCommand::Kick { .. } => "kick",
            RoomCommand::Host { .. } => "host",
            RoomCommand::Close => "close",
            RoomCommand::Restart => "restart",
            RoomCommand::Timer { .. } => "timer",
            RoomCommand::Team { .. } => "team",
        };
        let mut value = obj! { "action" => action };
        match self {
            RoomCommand::Kick { target } | RoomCommand::Host { target } => {
                value.set("target", Value::from(target.clone()));
            }
            RoomCommand::Timer { seconds } => value.set("seconds", Value::from(*seconds)),
            RoomCommand::Team { target, team } => {
                value.set("target", Value::from(target.clone()));
                value.set("team", Value::from(*team));
            }
            _ => {}
        }
        value
    }
}

/// Why a client frame was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// The text is not a JSON object.
    NotJson,
    /// `type` missing or not a string.
    NoType,
    /// Unknown `type`.
    UnknownType,
    /// A field failed validation.
    Invalid {
        /// Field name.
        field: &'static str,
        /// Machine code for the client.
        code: &'static str,
        /// Message for the player.
        message: &'static str,
    },
    /// Frame larger than [`MAX_FRAME_BYTES`].
    TooLarge,
}

impl ProtocolError {
    /// Machine code.
    pub const fn code(&self) -> &'static str {
        match self {
            ProtocolError::NotJson => "bad_json",
            ProtocolError::NoType => "no_type",
            ProtocolError::UnknownType => "unknown_type",
            ProtocolError::Invalid { code, .. } => code,
            ProtocolError::TooLarge => "frame_too_large",
        }
    }

    /// Human message.
    pub const fn message(&self) -> &'static str {
        match self {
            ProtocolError::NotJson => "Некорректное сообщение",
            ProtocolError::NoType => "Не указан тип сообщения",
            ProtocolError::UnknownType => "Неизвестный тип сообщения",
            ProtocolError::Invalid { message, .. } => message,
            ProtocolError::TooLarge => "Сообщение слишком длинное",
        }
    }
}

/// Parse a client frame into a typed message.
///
/// The parser is deliberately strict: unknown types are an error (not silently
/// ignored, which hides client bugs) and every field is validated.
pub fn parse_client_message(text: &str) -> Result<ClientMessage, ProtocolError> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    let value = Value::parse(text).map_err(|_| ProtocolError::NotJson)?;
    if value.as_object().is_none() {
        return Err(ProtocolError::NotJson);
    }
    let kind = value.get("type").as_str().ok_or(ProtocolError::NoType)?;
    let data = value.get("data");
    match kind {
        "join_room" => {
            let code = data.get("code").as_str().unwrap_or_default();
            let code = validate_room_code(code)?;
            Ok(ClientMessage::JoinRoom { code })
        }
        "leave_room" => Ok(ClientMessage::LeaveRoom),
        "start_game" => Ok(ClientMessage::StartGame),
        "submit_answer" => {
            let slot = data
                .get("answer_index")
                .as_usize()
                .ok_or(ProtocolError::Invalid {
                    field: "answer_index",
                    code: "bad_answer",
                    message: "Некорректный ответ",
                })?;
            if slot > 15 {
                return Err(ProtocolError::Invalid {
                    field: "answer_index",
                    code: "bad_answer",
                    message: "Некорректный ответ",
                });
            }
            Ok(ClientMessage::SubmitAnswer { slot })
        }
        "cheat_power" => {
            let power = data.get("power").as_str().and_then(Power::parse).ok_or(
                ProtocolError::Invalid {
                    field: "power",
                    code: "power_unknown",
                    message: "Неизвестная способность",
                },
            )?;
            let target = data
                .get("target")
                .as_str()
                .map(str::trim)
                .filter(|target| !target.is_empty())
                .map(|target| target.chars().take(64).collect::<String>());
            let question = if power == Power::Rewrite {
                Some(parse_rewrite(data.get("payload"))?)
            } else {
                None
            };
            Ok(ClientMessage::UsePower {
                power,
                target,
                question,
            })
        }
        "use_power_up" => {
            let kind = data.get("power_up").as_str().unwrap_or_default();
            if !matches!(kind, "double_points" | "freeze_time" | "remove_two_options") {
                return Err(ProtocolError::Invalid {
                    field: "power_up",
                    code: "power_up_unknown",
                    message: "Неизвестное усиление",
                });
            }
            Ok(ClientMessage::UsePowerUp {
                kind: kind.to_string(),
            })
        }
        "chat_send" => {
            let text = data.get("text").as_str().unwrap_or_default();
            let text = sanitize_text(text).ok_or(ProtocolError::Invalid {
                field: "text",
                code: "bad_chat",
                message: "Сообщение пустое или слишком длинное",
            })?;
            Ok(ClientMessage::Chat { text })
        }
        "emoji" => {
            let emoji = data.get("emoji").as_str().unwrap_or_default();
            if emoji.is_empty() || emoji.chars().count() > 8 {
                return Err(ProtocolError::Invalid {
                    field: "emoji",
                    code: "bad_emoji",
                    message: "Некорректный эмодзи",
                });
            }
            Ok(ClientMessage::Emoji {
                emoji: emoji.to_string(),
            })
        }
        "admin_spectate_join" => {
            let code = validate_room_code(data.get("code").as_str().unwrap_or_default())?;
            let ghost = data.get("ghost").as_bool().unwrap_or(false);
            Ok(ClientMessage::Spectate { code, ghost })
        }
        "admin_spectate_leave" => Ok(ClientMessage::StopSpectating),
        "room_control" => {
            let command = data.get("action").as_str().unwrap_or_default();
            let target = data
                .get("target")
                .as_str()
                .map(|target| target.chars().take(64).collect::<String>());
            let command = match command {
                "pause" => RoomCommand::Pause,
                "resume" => RoomCommand::Resume,
                "close" => RoomCommand::Close,
                "restart" => RoomCommand::Restart,
                "kick" => RoomCommand::Kick {
                    target: require_target(target)?,
                },
                "host" => RoomCommand::Host {
                    target: require_target(target)?,
                },
                "timer" => RoomCommand::Timer {
                    seconds: data.get("seconds").as_u64().unwrap_or(20).clamp(1, 600),
                },
                "team" => RoomCommand::Team {
                    target: require_target(target)?,
                    team: data.get("team").as_u64().unwrap_or(0).min(7) as u8,
                },
                _ => {
                    return Err(ProtocolError::Invalid {
                        field: "action",
                        code: "bad_command",
                        message: "Неизвестная команда комнаты",
                    })
                }
            };
            Ok(ClientMessage::RoomControl(command))
        }
        "pong" => Ok(ClientMessage::Pong),
        _ => Err(ProtocolError::UnknownType),
    }
}

fn require_target(target: Option<String>) -> Result<String, ProtocolError> {
    target.ok_or(ProtocolError::Invalid {
        field: "target",
        code: "no_target",
        message: "Выберите игрока",
    })
}

fn parse_rewrite(payload: &Value) -> Result<RewriteQuestion, ProtocolError> {
    let text = payload.get("question").as_str().unwrap_or_default();
    let text = sanitize_text(text).ok_or(ProtocolError::Invalid {
        field: "question",
        code: "bad_question",
        message: "Вопрос: 3–200 символов",
    })?;
    let Some(raw) = payload.get("options").as_array() else {
        return Err(ProtocolError::Invalid {
            field: "options",
            code: "bad_options",
            message: "Нужно 2–6 вариантов",
        });
    };
    if !(2..=6).contains(&raw.len()) {
        return Err(ProtocolError::Invalid {
            field: "options",
            code: "bad_options",
            message: "Нужно 2–6 вариантов",
        });
    }
    let mut options = Vec::with_capacity(raw.len());
    for option in raw {
        let clean = option
            .as_str()
            .and_then(sanitize_text)
            .ok_or(ProtocolError::Invalid {
                field: "options",
                code: "bad_options",
                message: "Пустой вариант ответа",
            })?;
        options.push(clean);
    }
    let correct_index = payload
        .get("correct_index")
        .as_usize()
        .filter(|index| *index < options.len())
        .ok_or(ProtocolError::Invalid {
            field: "correct_index",
            code: "bad_correct",
            message: "Отметьте верный вариант",
        })?;
    Ok(RewriteQuestion {
        text,
        options,
        correct_index,
    })
}

/// Validate a room code: exactly [`ROOM_CODE_LEN`] ASCII letters/digits,
/// upper-cased on the way in so `abc123` and `ABC123` are the same room.
pub fn validate_room_code(raw: &str) -> Result<String, ProtocolError> {
    let code: String = raw.trim().to_ascii_uppercase();
    if code.len() != ROOM_CODE_LEN
        || !code
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
    {
        return Err(ProtocolError::Invalid {
            field: "code",
            code: "bad_room_code",
            message: "Код комнаты: 6 латинских букв или цифр",
        });
    }
    Ok(code)
}

/// Sanitise player-visible text: strip control characters, collapse runs of
/// whitespace, enforce [`MAX_CHAT_CHARS`], reject empty results.
pub fn sanitize_text(raw: &str) -> Option<String> {
    let filtered: String = raw
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    let filtered = filtered.replace(['\n', '\t'], " ");
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_CHAT_CHARS).collect())
}

/// Validate a display name: printable, no control characters, bounded length.
pub fn validate_display_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if !(2..=MAX_NAME_CHARS).contains(&count) {
        return None;
    }
    // Letters (Cyrillic included — `is_alphanumeric` is Unicode-aware), digits,
    // underscore and hyphen. No whitespace, punctuation, markup or control
    // characters can reach a display name, a URL or a log line.
    if !trimmed
        .chars()
        .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
    {
        return None;
    }
    Some(trimmed.to_string())
}

// ── HTTP surface ────────────────────────────────────────────

/// One HTTP endpoint, with the capability it requires.
///
/// The server builds its router from this table and the client builds its
/// navigation from it, so a route cannot exist in one place and not the other.
/// `public: true` endpoints need no session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    /// HTTP method.
    pub method: &'static str,
    /// Path, with `:param` segments.
    pub path: &'static str,
    /// Capability required, `None` for public endpoints.
    pub capability: Option<Capability>,
    /// True when the endpoint may be called without a session.
    pub public: bool,
}

impl Endpoint {
    const fn new(method: &'static str, path: &'static str, capability: Capability) -> Self {
        Self {
            method,
            path,
            capability: Some(capability),
            public: false,
        }
    }

    const fn open(method: &'static str, path: &'static str) -> Self {
        Self {
            method,
            path,
            capability: None,
            public: true,
        }
    }

    /// Wire description for the client's route table.
    pub fn to_value(&self) -> Value {
        obj! {
            "method" => self.method,
            "path" => self.path,
            "public" => self.public,
            "capability" => self.capability.map(|capability| capability.as_str()),
        }
    }
}

/// The full HTTP API surface.
pub const ENDPOINTS: &[Endpoint] = &[
    // Public
    Endpoint::open("GET", "/api/health"),
    Endpoint::open("GET", "/api/version"),
    Endpoint::open("GET", "/api/ai/providers"),
    Endpoint::open("GET", "/api/leaderboard"),
    Endpoint::open("GET", "/api/rooms"),
    Endpoint::open("GET", "/api/rooms/:code"),
    Endpoint::new("POST", "/api/rooms", Capability::RoomCreate),
    Endpoint::open("POST", "/api/auth/login"),
    Endpoint::open("POST", "/api/auth/register"),
    Endpoint::open("POST", "/api/auth/logout"),
    Endpoint::open("GET", "/api/csrf"),
    // Player
    Endpoint::new("GET", "/api/me", Capability::ProfileReadSelf),
    Endpoint::new("PATCH", "/api/me", Capability::ProfileUpdateSelf),
    Endpoint::new("GET", "/api/me/history", Capability::ProfileReadSelf),
    Endpoint::new("GET", "/api/powers", Capability::PowerBudgetRead),
    Endpoint::new("POST", "/api/rooms/bots", Capability::BotSummon),
    // UNO: a second game mode with its own rooms. The lobby and a table's
    // public state are readable; every mutation needs the same player
    // capabilities as the quiz (create / join / play).
    Endpoint::open("GET", "/api/uno/rooms"),
    Endpoint::new("POST", "/api/uno/rooms", Capability::RoomCreate),
    Endpoint::open("GET", "/api/uno/rooms/:code"),
    Endpoint::new("POST", "/api/uno/rooms/join", Capability::RoomJoin),
    Endpoint::new("POST", "/api/uno/rooms/leave", Capability::GamePlay),
    Endpoint::new("POST", "/api/uno/rooms/start", Capability::GamePlay),
    Endpoint::new("POST", "/api/uno/rooms/action", Capability::GamePlay),
    Endpoint::new("POST", "/api/uno/rooms/restart", Capability::GamePlay),
    Endpoint::new("POST", "/api/uno/rooms/close", Capability::GamePlay),
    // The bot panel: one contract for adding, editing and removing bots.
    // Every path is served with the caller's own tier checked *and* the room
    // ownership checked inside the handler, so a host can never reach another
    // host's room.
    Endpoint::new("GET", "/api/rooms/bots/list", Capability::BotSummon),
    Endpoint::new("POST", "/api/rooms/bots/update", Capability::BotSummon),
    Endpoint::new("POST", "/api/rooms/bots/remove", Capability::BotSummon),
    Endpoint::new("POST", "/api/rooms/bots/autofill", Capability::BotSummon),
    Endpoint::new(
        "POST",
        "/api/applications",
        Capability::RoleApplicationSubmit,
    ),
    Endpoint::new(
        "GET",
        "/api/applications/mine",
        Capability::RoleApplicationReadSelf,
    ),
    // Admin
    Endpoint::new("GET", "/api/admin/overview", Capability::AdminOverviewRead),
    Endpoint::new("GET", "/api/admin/users", Capability::UsersRead),
    Endpoint::new(
        "POST",
        "/api/admin/users/moderate",
        Capability::UsersModerate,
    ),
    Endpoint::new("POST", "/api/admin/users/reset", Capability::UsersReset),
    Endpoint::new("DELETE", "/api/admin/users/:id", Capability::UsersDelete),
    Endpoint::new("GET", "/api/admin/rooms", Capability::RoomsRead),
    Endpoint::new("GET", "/api/admin/rooms/:code", Capability::RoomsRead),
    Endpoint::new("POST", "/api/admin/rooms/control", Capability::RoomsControl),
    Endpoint::new("POST", "/api/admin/game/question", Capability::GameControl),
    Endpoint::new("POST", "/api/admin/game/state", Capability::GameControl),
    Endpoint::new("POST", "/api/admin/powers/apply", Capability::PowerAdmin),
    Endpoint::new("POST", "/api/admin/bots", Capability::BotDeploy),
    Endpoint::new("GET", "/api/admin/sessions", Capability::SessionsManage),
    Endpoint::new(
        "POST",
        "/api/admin/sessions/revoke",
        Capability::SessionsManage,
    ),
    Endpoint::new("GET", "/api/admin/moderation", Capability::ModerationManage),
    Endpoint::new("GET", "/api/admin/ai", Capability::AiRead),
    Endpoint::new("POST", "/api/admin/ai/switch", Capability::AiRead),
    Endpoint::new("GET", "/api/admin/system", Capability::SystemRead),
    Endpoint::new("GET", "/api/admin/audit", Capability::AuditRead),
    // Owner
    Endpoint::new(
        "GET",
        "/api/owner/applications",
        Capability::ApplicationsReview,
    ),
    Endpoint::new(
        "POST",
        "/api/owner/applications/decide",
        Capability::ApplicationsReview,
    ),
    Endpoint::new("POST", "/api/owner/roles/grant", Capability::RolesManage),
    Endpoint::new("POST", "/api/owner/roles/revoke", Capability::RolesManage),
    Endpoint::new("GET", "/api/owner/rolecodes", Capability::RolesManage),
    Endpoint::new("POST", "/api/owner/rolecodes", Capability::RolesManage),
    Endpoint::new(
        "POST",
        "/api/owner/rolecodes/revoke",
        Capability::RolesManage,
    ),
    Endpoint::new(
        "POST",
        "/api/owner/rolecodes/update",
        Capability::RolesManage,
    ),
    Endpoint::new("GET", "/api/owner/rooms", Capability::RoomsRead),
    Endpoint::new("POST", "/api/owner/ghost/enter", Capability::GhostMode),
    Endpoint::new("POST", "/api/owner/ghost/leave", Capability::GhostMode),
    Endpoint::new("POST", "/api/owner/world/pause", Capability::WorldControl),
    Endpoint::new("POST", "/api/owner/world/resume", Capability::WorldControl),
    Endpoint::new("POST", "/api/owner/rewrite", Capability::RealityRewrite),
    Endpoint::new(
        "GET",
        "/api/owner/chronicle/:code",
        Capability::ChronicleRead,
    ),
    Endpoint::new("POST", "/api/owner/rollback", Capability::Rollback),
    Endpoint::new("GET", "/api/owner/system", Capability::SystemRead),
    Endpoint::new("POST", "/api/owner/config", Capability::SystemConfigure),
    Endpoint::new("GET", "/api/owner/ai/tools", Capability::AiOperate),
    Endpoint::new("POST", "/api/owner/ai/plan", Capability::AiOperate),
    Endpoint::new("POST", "/api/owner/ai/call", Capability::AiOperate),
    Endpoint::new(
        "POST",
        "/api/owner/ai/approve",
        Capability::ApproveMutations,
    ),
    Endpoint::new("GET", "/api/owner/ai/approvals", Capability::AiOperate),
    Endpoint::new("GET", "/api/owner/code/tree", Capability::CodeEdit),
    Endpoint::new("GET", "/api/owner/code/file", Capability::CodeEdit),
    Endpoint::new("POST", "/api/owner/code/patch", Capability::CodeEdit),
    Endpoint::new("POST", "/api/owner/code/apply", Capability::CodeEdit),
    Endpoint::new("POST", "/api/owner/code/verify", Capability::CodeVerify),
    Endpoint::new(
        "POST",
        "/api/owner/code/checkpoint",
        Capability::CodeCheckpoint,
    ),
    Endpoint::new(
        "GET",
        "/api/owner/code/checkpoints",
        Capability::CodeCheckpoint,
    ),
    Endpoint::new(
        "POST",
        "/api/owner/code/rollback",
        Capability::CodeCheckpoint,
    ),
    Endpoint::new("POST", "/api/owner/preview", Capability::DeployPreview),
    // MCP (JSON-RPC over HTTP, same capability as the in-app operator)
    Endpoint::new("POST", "/api/mcp", Capability::AiOperate),
];

/// Look up an endpoint by method and path, matching `:param` segments.
pub fn match_endpoint(method: &str, path: &str) -> Option<&'static Endpoint> {
    let path_segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    ENDPOINTS.iter().find(|endpoint| {
        if !endpoint.method.eq_ignore_ascii_case(method) {
            return false;
        }
        let pattern: Vec<&str> = endpoint.path.trim_matches('/').split('/').collect();
        pattern.len() == path_segments.len()
            && pattern
                .iter()
                .zip(&path_segments)
                .all(|(want, got)| want.starts_with(':') || want.eq_ignore_ascii_case(got))
    })
}

/// Match a request and extract its path parameters.
///
/// `match_endpoint` answers *whether* a path is routable; this answers *for
/// which room / user*. The server needs both, and a handler that reads
/// `request.params` is otherwise always empty.
pub fn match_endpoint_with_params(
    method: &str,
    path: &str,
) -> Option<(&'static Endpoint, BTreeMap<String, String>)> {
    let endpoint = match_endpoint(method, path)?;
    let pattern: Vec<&str> = endpoint.path.trim_matches('/').split('/').collect();
    let actual: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut params = BTreeMap::new();
    for (want, got) in pattern.iter().zip(actual.iter()) {
        if let Some(name) = want.strip_prefix(':') {
            // Percent-decoding is not needed for ids and codes, and the only
            // characters allowed through are the ones the validators accept.
            params.insert(name.to_string(), (*got).to_string());
        }
    }
    Some((endpoint, params))
}

/// Frames the server emits. The client switches on `type`; this enum is the
/// server-side source of truth for the name of each frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerFrame {
    /// Room joined, with the socket's own id.
    RoomJoined,
    /// Room state changed.
    RoomUpdated,
    /// Players changed.
    PlayersUpdated,
    /// A question is live.
    QuestionEmitted,
    /// A player answered.
    PlayerAnswered,
    /// Round revealed.
    RoundReveal,
    /// Game over.
    GameOver,
    /// A power was used publicly.
    PowerUsed,
    /// A power was used quietly.
    PowerHidden,
    /// Private answer reveal.
    PowerReveal,
    /// The caster's options changed.
    OptionsChanged,
    /// The player is blinded.
    Blinded,
    /// A shield absorbed a hostile power.
    ShieldBlocked,
    /// A player was eliminated.
    Eliminated,
    /// Clock changed.
    Clock,
    /// Private meter (budget + cooldowns).
    PowerState,
    /// Chat message.
    Chat,
    /// Chat history replay.
    ChatHistory,
    /// Emoji.
    Emoji,
    /// Cosmetic animation.
    Cosmetic,
    /// Notice for staff only.
    StaffNotice,
    /// Application decision.
    ApplicationUpdate,
    /// Approval queue changed.
    ApprovalUpdate,
    /// AI tool status.
    AiToolStatus,
    /// Ghost state changed.
    GhostState,
    /// Error envelope.
    Error,
    /// Keepalive.
    Ping,
}

impl ServerFrame {
    /// Every frame name, for the client's boot manifest.
    pub const ALL: &'static [ServerFrame] = &[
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
    ];

    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            ServerFrame::RoomJoined => "room_joined",
            ServerFrame::RoomUpdated => "room_updated",
            ServerFrame::PlayersUpdated => "players_updated",
            ServerFrame::QuestionEmitted => "question_emitted",
            ServerFrame::PlayerAnswered => "player_answered",
            ServerFrame::RoundReveal => "round_reveal",
            ServerFrame::GameOver => "game_over",
            ServerFrame::PowerUsed => "power_used",
            ServerFrame::PowerHidden => "power_hidden",
            ServerFrame::PowerReveal => "power_reveal",
            ServerFrame::OptionsChanged => "options_changed",
            ServerFrame::Blinded => "blinded",
            ServerFrame::ShieldBlocked => "shield_blocked",
            ServerFrame::Eliminated => "eliminated",
            ServerFrame::Clock => "clock",
            ServerFrame::PowerState => "power_state",
            ServerFrame::Chat => "chat",
            ServerFrame::ChatHistory => "chat_history",
            ServerFrame::Emoji => "emoji",
            ServerFrame::Cosmetic => "cosmetic",
            ServerFrame::StaffNotice => "staff_notice",
            ServerFrame::ApplicationUpdate => "application_update",
            ServerFrame::ApprovalUpdate => "approval_update",
            ServerFrame::AiToolStatus => "ai_tool_status",
            ServerFrame::GhostState => "ghost_state",
            ServerFrame::Error => "error",
            ServerFrame::Ping => "ping",
        }
    }

    /// Frames only a privileged socket may receive. The WebSocket layer filters
    /// every outgoing frame through this, so a hidden event cannot leak to a
    /// player by forgetting a check.
    pub const fn requires_privilege(self) -> bool {
        matches!(
            self,
            ServerFrame::StaffNotice
                | ServerFrame::ApplicationUpdate
                | ServerFrame::ApprovalUpdate
                | ServerFrame::AiToolStatus
                | ServerFrame::GhostState
        )
    }
}

/// Build a `power_state` frame body.
pub fn power_state_frame(snapshot: Value) -> Value {
    obj! {
        "type" => ServerFrame::PowerState.as_str(),
        "data" => snapshot,
    }
}

/// The client catalogue of every power, ready to embed in the wasm bundle.
pub fn power_catalogue() -> Value {
    forgebrain_powers::catalogue_value()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ClientMessage {
        parse_client_message(text).expect("valid frame")
    }

    #[test]
    fn the_common_client_frames_parse() {
        assert_eq!(
            parse(r#"{"type":"join_room","data":{"code":"abc123"}}"#),
            ClientMessage::JoinRoom {
                code: "ABC123".into()
            }
        );
        assert_eq!(parse(r#"{"type":"start_game"}"#), ClientMessage::StartGame);
        assert_eq!(parse(r#"{"type":"pong"}"#), ClientMessage::Pong);
        assert_eq!(
            parse(r#"{"type":"submit_answer","data":{"answer_index":2}}"#),
            ClientMessage::SubmitAnswer { slot: 2 }
        );
        assert_eq!(
            parse(r#"{"type":"use_power_up","data":{"power_up":"freeze_time"}}"#),
            ClientMessage::UsePowerUp {
                kind: "freeze_time".into()
            }
        );
    }

    #[test]
    fn powers_parse_with_their_targets_and_payloads() {
        assert_eq!(
            parse(r#"{"type":"cheat_power","data":{"power":"blind","target":"bob"}}"#),
            ClientMessage::UsePower {
                power: Power::Blind,
                target: Some("bob".into()),
                question: None,
            }
        );
        let rewrite = parse(
            r#"{"type":"cheat_power","data":{"power":"rewrite","payload":{"question":"Новый вопрос?","options":["да","нет"],"correct_index":1}}}"#,
        );
        let ClientMessage::UsePower {
            power, question, ..
        } = rewrite
        else {
            panic!("expected a power frame");
        };
        assert_eq!(power, Power::Rewrite);
        let question = question.expect("payload");
        assert_eq!(question.options.len(), 2);
        assert_eq!(question.correct_index, 1);
    }

    #[test]
    fn unknown_or_malformed_frames_are_refused() {
        assert_eq!(
            parse_client_message(r#"{"type":"drop_tables"}"#),
            Err(ProtocolError::UnknownType)
        );
        assert_eq!(
            parse_client_message("not json"),
            Err(ProtocolError::NotJson)
        );
        assert_eq!(
            parse_client_message(r#"{"data":{}}"#),
            Err(ProtocolError::NoType)
        );
        assert_eq!(ProtocolError::UnknownType.code(), "unknown_type");
        assert_eq!(
            ProtocolError::UnknownType.message(),
            "Неизвестный тип сообщения"
        );
    }

    #[test]
    fn power_frames_reject_unknown_powers_and_bad_payloads() {
        assert!(matches!(
            parse_client_message(r#"{"type":"cheat_power","data":{"power":"sudo"}}"#),
            Err(ProtocolError::Invalid {
                code: "power_unknown",
                ..
            })
        ));
        assert!(matches!(
            parse_client_message(
                r#"{"type":"cheat_power","data":{"power":"rewrite","payload":{"question":"x","options":["a"],"correct_index":0}}}"#
            ),
            Err(ProtocolError::Invalid { .. })
        ));
        // A correct index outside the options is refused.
        assert!(matches!(
            parse_client_message(
                r#"{"type":"cheat_power","data":{"power":"rewrite","payload":{"question":"Вопрос?","options":["a","b"],"correct_index":5}}}"#
            ),
            Err(ProtocolError::Invalid {
                code: "bad_correct",
                ..
            })
        ));
    }

    #[test]
    fn room_codes_are_validated_and_normalised() {
        assert_eq!(validate_room_code(" abc123 ").expect("code"), "ABC123");
        for bad in ["", "ABC12", "ABCDEFG", "ABC-12", "АБВ123"] {
            assert!(validate_room_code(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn text_is_sanitised_the_same_way_on_both_sides() {
        assert_eq!(
            sanitize_text("  hello   world  "),
            Some("hello world".into())
        );
        assert_eq!(sanitize_text("line\nbreak"), Some("line break".into()));
        assert_eq!(sanitize_text("\u{7}bell\u{7}"), Some("bell".into()));
        assert_eq!(sanitize_text("   "), None);
        let long = "я".repeat(MAX_CHAT_CHARS + 50);
        assert_eq!(
            sanitize_text(&long).map(|text| text.chars().count()),
            Some(MAX_CHAT_CHARS)
        );
    }

    #[test]
    fn display_names_are_bounded_and_printable() {
        assert_eq!(validate_display_name(" Аня "), Some("Аня".into()));
        assert_eq!(validate_display_name("a"), None);
        assert_eq!(validate_display_name(""), None);
        assert_eq!(validate_display_name("bad\u{0}name"), None);
        assert_eq!(validate_display_name(&"x".repeat(MAX_NAME_CHARS + 1)), None);
    }

    /// Every frame the client can build must survive the server's parser.
    ///
    /// This is the test that would have caught the client sending `answer`
    /// while the server read `submit_answer`: the two halves each had a test,
    /// and the pair were never compared.
    #[test]
    fn everything_the_client_sends_round_trips() {
        let frames = [
            ClientMessage::JoinRoom {
                code: "ABC123".into(),
            },
            ClientMessage::LeaveRoom,
            ClientMessage::StartGame,
            ClientMessage::SubmitAnswer { slot: 3 },
            ClientMessage::UsePower {
                power: Power::Blind,
                target: Some("bob".into()),
                question: None,
            },
            ClientMessage::UsePower {
                power: Power::Peek,
                target: None,
                question: None,
            },
            ClientMessage::UsePower {
                power: Power::Rewrite,
                target: None,
                question: Some(RewriteQuestion {
                    text: "Какой язык компилируется в wasm?".into(),
                    options: vec!["Rust".into(), "Python".into()],
                    correct_index: 0,
                }),
            },
            ClientMessage::UsePowerUp {
                kind: "freeze_time".into(),
            },
            ClientMessage::Chat {
                text: "привет".into(),
            },
            ClientMessage::Emoji {
                emoji: "🔥".into()
            },
            ClientMessage::Spectate {
                code: "ABC123".into(),
                ghost: true,
            },
            ClientMessage::StopSpectating,
            ClientMessage::RoomControl(RoomCommand::Pause),
            ClientMessage::RoomControl(RoomCommand::Resume),
            ClientMessage::RoomControl(RoomCommand::Close),
            ClientMessage::RoomControl(RoomCommand::Restart),
            ClientMessage::RoomControl(RoomCommand::Kick {
                target: "bob".into(),
            }),
            ClientMessage::RoomControl(RoomCommand::Host {
                target: "bob".into(),
            }),
            ClientMessage::RoomControl(RoomCommand::Timer { seconds: 42 }),
            ClientMessage::RoomControl(RoomCommand::Team {
                target: "bob".into(),
                team: 2,
            }),
            ClientMessage::Pong,
        ];
        for frame in frames {
            let wire = frame.to_value().to_string();
            match parse_client_message(&wire) {
                Ok(parsed) => assert_eq!(parsed, frame, "wire was {wire}"),
                Err(error) => panic!("{frame:?} did not parse back: {error:?} (wire {wire})"),
            }
        }
    }

    #[test]
    fn room_commands_carry_their_capability() {
        let command = RoomCommand::Kick {
            target: "bob".into(),
        };
        assert_eq!(command.capability(), Capability::RoomsControl);
        assert_eq!(command.name(), "kick");
        assert_eq!(command.to_value().get("target").as_str(), Some("bob"));
    }

    #[test]
    fn the_endpoint_table_is_consistent() {
        let mut seen = std::collections::BTreeSet::new();
        for endpoint in ENDPOINTS {
            let key = format!("{} {}", endpoint.method, endpoint.path);
            assert!(seen.insert(key.clone()), "duplicate endpoint {key}");
            assert!(endpoint.path.starts_with("/api/"), "{key}");
            assert!(
                matches!(endpoint.method, "GET" | "POST" | "PATCH" | "DELETE"),
                "{key}"
            );
            match endpoint.capability {
                Some(_capability) => assert!(!endpoint.public, "{key}: capability but public"),
                None => assert!(endpoint.public, "{key}: no capability but not public"),
            }
        }
    }

    #[test]
    fn endpoints_match_with_parameters() {
        let room = match_endpoint("GET", "/api/rooms/ABC123").expect("room lookup");
        assert_eq!(room.path, "/api/rooms/:code");
        assert!(room.public);

        let ghost = match_endpoint("POST", "/api/owner/ghost/enter").expect("ghost");
        assert_eq!(ghost.capability, Some(Capability::GhostMode));

        assert!(match_endpoint("GET", "/api/owner/ghost/enter").is_none());
        assert!(match_endpoint("POST", "/api/undefined").is_none());
    }

    #[test]
    fn privileged_frames_are_marked() {
        for frame in [
            ServerFrame::StaffNotice,
            ServerFrame::ApprovalUpdate,
            ServerFrame::GhostState,
            ServerFrame::AiToolStatus,
            ServerFrame::ApplicationUpdate,
        ] {
            assert!(frame.requires_privilege(), "{frame:?}");
        }
        for frame in [
            ServerFrame::QuestionEmitted,
            ServerFrame::PowerUsed,
            ServerFrame::Chat,
        ] {
            assert!(!frame.requires_privilege(), "{frame:?}");
        }
    }

    #[test]
    fn the_power_catalogue_is_available_to_the_client() {
        let catalogue = power_catalogue();
        assert_eq!(catalogue.as_array().map(Vec::len), Some(24));
        assert!(Value::parse(&catalogue.to_string()).is_ok());
    }

    #[test]
    fn frames_larger_than_the_limit_are_refused_cheaply() {
        let huge = format!(
            r#"{{"type":"chat_send","data":{{"text":"{}"}}}}"#,
            "x".repeat(MAX_FRAME_BYTES)
        );
        assert_eq!(parse_client_message(&huge), Err(ProtocolError::TooLarge));
    }
}
