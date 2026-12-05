//! WebSocket transport (RFC 6455) and the room protocol that runs on it.
//!
//! The handshake, framing, masking and close codes are implemented here;
//! fragmentation, compression and subprotocols are not negotiated, and any
//! attempt to use them closes the connection with the right status code.
//!
//! Every frame is parsed by [`forgebrain_proto::parse_client_message`] before
//! anything happens. Authorisation is then a *capability* check on the parsed
//! command — the same table the HTTP API uses — so a client cannot reach a
//! privileged action by speaking WebSocket instead of HTTP.

use std::io::{Read, Write};
use std::net::TcpStream;

use forgebrain_game::{Event, Phase};
use forgebrain_json::{obj, Value};
use forgebrain_permissions::{Capability, Tier};
use forgebrain_proto::{ClientMessage, ProtocolError, RoomCommand};

use crate::crypto;
use crate::state::{App, Auth};
use crate::store::now_secs;

/// Close codes used by this server.
pub mod close_code {
    /// Normal closure.
    pub const NORMAL: u16 = 1000;
    /// The receiver is going away.
    pub const GOING_AWAY: u16 = 1001;
    /// A frame violated the protocol.
    pub const PROTOCOL_ERROR: u16 = 1002;
    /// The payload is not acceptable (too big, not UTF-8).
    pub const UNSUPPORTED: u16 = 1003;
    /// The connection idled out.
    pub const IDLE: u16 = 4000;
    /// Too many messages.
    pub const RATE_LIMITED: u16 = 4001;
    /// Authentication required.
    pub const UNAUTHORIZED: u16 = 4401;
    /// Policy violation.
    pub const POLICY: u16 = 1008;
}

// ── Handshake ──────────────────────────────────────────────

/// Compute `Sec-WebSocket-Accept` for a client key.
pub fn accept_key(key: &str) -> String {
    let mut input = String::with_capacity(key.len() + 36);
    input.push_str(key);
    input.push_str("258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64(&crypto::sha1(input.as_bytes()))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Write the `101 Switching Protocols` response.
pub fn handshake(stream: &mut TcpStream, key: &str) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key)
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

// ── Framing ────────────────────────────────────────────────

/// A decoded frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// UTF-8 text message (already reassembled).
    Text(String),
    /// Binary message; the room protocol has none, so it is refused.
    Binary(Vec<u8>),
    /// Close with a code and reason.
    Close(u16, String),
    /// Keepalive.
    Ping(Vec<u8>),
    /// Keepalive answer.
    Pong(Vec<u8>),
}

/// Encode a text frame (server → client, never masked).
pub fn encode_text(text: &str) -> Vec<u8> {
    encode(0x1, text.as_bytes())
}

/// Encode a close frame.
pub fn encode_close(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = Vec::with_capacity(2 + reason.len());
    payload.extend_from_slice(&code.to_be_bytes());
    payload.extend_from_slice(reason.as_bytes());
    encode(0x8, &payload)
}

fn encode(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | opcode);
    let length = payload.len();
    if length < 126 {
        out.push(length as u8);
    } else if length <= u16::MAX as usize {
        out.push(126);
        out.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(length as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// Read one frame from a client.
///
/// Control frames are answered by the caller. Anything that is not a finished,
/// masked, text frame is an error with the close code to send.
/// Read exactly `buf.len()` bytes.
///
/// * `Ok(true)`  — the buffer is full;
/// * `Ok(false)` — the peer is gone *or* the read timed out with nothing read.
///
/// The socket loop deliberately uses a short read timeout so it can flush
/// frames queued by other players while it waits. Treating that timeout as a
/// disconnect (the first draft did) drops every idle client within a second.
fn read_exact_quiet(stream: &mut TcpStream, buf: &mut [u8]) -> Result<bool, (u16, String)> {
    let mut filled = 0;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(read) => filled += read,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if filled == 0 {
                    return Ok(false);
                }
                // A frame arrived in pieces: keep waiting for the rest rather
                // than dropping a half-read message.
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Ok(false),
        }
    }
    Ok(true)
}

/// Read one frame from the wire.
///
/// `Ok(None)` means nothing arrived within the socket's read timeout — the
/// caller should keep looping, not close. An error carries the WebSocket close
/// code and reason to send back.
pub fn read_frame(
    stream: &mut TcpStream,
    max_bytes: usize,
) -> Result<Option<Frame>, (u16, String)> {
    let mut header = [0u8; 2];
    if !read_exact_quiet(stream, &mut header)? {
        return Ok(None);
    }
    let fin = header[0] & 0x80 != 0;
    let rsv = header[0] & 0x70;
    let opcode = header[0] & 0x0f;
    let masked = header[1] & 0x80 != 0;
    if rsv != 0 {
        return Err((close_code::PROTOCOL_ERROR, "rsv bits".into()));
    }
    if !masked {
        return Err((
            close_code::PROTOCOL_ERROR,
            "client frames must be masked".into(),
        ));
    }
    let mut length = (header[1] & 0x7f) as usize;
    if length == 126 {
        let mut extended = [0u8; 2];
        if !read_exact_quiet(stream, &mut extended)? {
            return Ok(None);
        }
        length = u16::from_be_bytes(extended) as usize;
    } else if length == 127 {
        let mut extended = [0u8; 8];
        if !read_exact_quiet(stream, &mut extended)? {
            return Ok(None);
        }
        let value = u64::from_be_bytes(extended);
        if value > max_bytes as u64 {
            return Err((close_code::UNSUPPORTED, "frame too large".into()));
        }
        length = value as usize;
    }
    if length > max_bytes {
        return Err((close_code::UNSUPPORTED, "frame too large".into()));
    }
    let mut mask = [0u8; 4];
    if !read_exact_quiet(stream, &mut mask)? {
        return Ok(None);
    }
    let mut payload = vec![0u8; length];
    if !read_exact_quiet(stream, &mut payload)? {
        return Ok(None);
    }
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[index % 4];
    }
    match opcode {
        0x0 => Err((close_code::PROTOCOL_ERROR, "unexpected continuation".into())),
        0x1 => {
            if !fin {
                return Err((
                    close_code::PROTOCOL_ERROR,
                    "fragmentation is not supported".into(),
                ));
            }
            let text = String::from_utf8(payload)
                .map_err(|_| (close_code::UNSUPPORTED, "invalid utf-8".into()))?;
            Ok(Some(Frame::Text(text)))
        }
        0x2 => Err((
            close_code::UNSUPPORTED,
            "binary frames are not supported".into(),
        )),
        0x8 => {
            if payload.len() < 2 {
                return Ok(Some(Frame::Close(close_code::NORMAL, String::new())));
            }
            let code = u16::from_be_bytes([payload[0], payload[1]]);
            let reason = String::from_utf8_lossy(&payload[2..])
                .chars()
                .take(120)
                .collect();
            Ok(Some(Frame::Close(code, reason)))
        }
        0x9 => Ok(Some(Frame::Ping(payload))),
        0xa => Ok(Some(Frame::Pong(payload))),
        _ => Err((close_code::PROTOCOL_ERROR, "unknown opcode".into())),
    }
}

// ── Connection ─────────────────────────────────────────────

/// What the socket layer knows about this connection.
#[derive(Debug)]
pub struct Conn {
    /// Socket id, stable for the connection's lifetime.
    pub sid: String,
    /// Account, when the cookie resolved.
    pub auth: Option<Auth>,
    /// Display name used in the room.
    pub name: String,
    /// Room code, empty until `room.join`.
    pub room: String,
    /// Frames received, for the per-connection budget.
    pub received: usize,
    /// Last keepalive.
    pub last_seen: i64,
    /// True when the server is closing.
    pub closing: bool,
}

impl Conn {
    /// New connection for an account (or a guest).
    pub fn new(sid: String, auth: Option<Auth>, rng: &mut crypto::Rng) -> Self {
        let name = match &auth {
            Some(auth) => auth.username.clone(),
            None => format!("гость-{}", rng.below(9_000) + 1_000),
        };
        Self {
            sid,
            auth,
            name,
            room: String::new(),
            received: 0,
            last_seen: now_secs(),
            closing: false,
        }
    }

    /// Tier for capability checks; a guest is a Player with no account.
    pub fn tier(&self) -> Tier {
        self.auth
            .as_ref()
            .map(|auth| auth.tier)
            .unwrap_or(Tier::Player)
    }

    /// The permission subject.
    pub fn principal(&self) -> forgebrain_permissions::Principal {
        match &self.auth {
            Some(auth) => auth.principal(),
            None => forgebrain_permissions::Principal::guest(),
        }
    }

    /// Flush queued frames for this socket to the wire.
    pub fn flush(&self, app: &mut App, stream: &mut TcpStream) -> std::io::Result<usize> {
        let Some(room) = app.rooms.get_mut(&self.room) else {
            return Ok(0);
        };
        let frames = room.drain(&self.sid);
        let count = frames.len();
        for frame in frames {
            stream.write_all(&encode_text(&frame))?;
        }
        stream.flush()?;
        if count > 0 {
            app.counters
                .ws_frames
                .fetch_add(count as u64, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(count)
    }
}

/// Re-resolve the socket's session before a command runs.
///
/// A socket is authenticated once at the handshake, but a ban, a role change or
/// a session revocation must take effect on the live connection too. Returning
/// `false` means the caller must close the socket.
pub fn refresh_auth(app: &mut App, conn: &mut Conn) -> bool {
    let Some(token) = conn.auth.as_ref().map(|auth| auth.token.clone()) else {
        return true;
    };
    let Some(fresh) = app.authenticate(&token) else {
        return false;
    };
    if app.store.user(fresh.user_id).is_none_or(|user| user.banned) {
        return false;
    }
    conn.auth = Some(fresh);
    true
}

/// Handle one text frame. Returns frames to send back directly (outside a room)
/// and whether the connection should close.
pub fn handle_text(app: &mut App, conn: &mut Conn, text: &str) -> (Vec<Value>, bool) {
    conn.received += 1;
    conn.last_seen = now_secs();
    if conn.received > 600 {
        return (
            vec![error_frame("rate_limited", "слишком много сообщений")],
            true,
        );
    }
    let message = match forgebrain_proto::parse_client_message(text) {
        Ok(message) => message,
        Err(error) => return (vec![protocol_error_frame(error)], false),
    };
    // Per-command capability check, using the same table as the HTTP API.
    let capability = match &message {
        ClientMessage::RoomControl(command) => Some(command.capability()),
        ClientMessage::Spectate { ghost, .. } => Some(if *ghost {
            Capability::GhostMode
        } else {
            Capability::RoomsRead
        }),
        ClientMessage::StopSpectating => Some(Capability::RoomsRead),
        ClientMessage::UsePower { .. } => Some(Capability::PowerUse),
        ClientMessage::UsePowerUp { .. } => Some(Capability::PowerUse),
        ClientMessage::JoinRoom { .. } => Some(Capability::RoomJoin),
        ClientMessage::SubmitAnswer { .. } => Some(Capability::GamePlay),
        ClientMessage::Chat { .. } | ClientMessage::Emoji { .. } => Some(Capability::ChatSend),
        ClientMessage::StartGame | ClientMessage::LeaveRoom | ClientMessage::Pong => None,
    };
    if let Some(capability) = capability {
        if let Err(error) = conn.principal().require(capability) {
            app.counters
                .denied
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Some(auth) = &conn.auth {
                app.audit_denied(auth, "ws.command", &conn.room, capability);
            }
            return (
                vec![error_frame(error.code(), error.public_message())],
                false,
            );
        }
    }
    match message {
        ClientMessage::Pong => (Vec::new(), false),
        ClientMessage::Chat { text } => chat(app, conn, &text),
        ClientMessage::Emoji { emoji } => {
            if conn.room.is_empty() {
                return (
                    vec![error_frame("no_room", "сначала войдите в комнату")],
                    false,
                );
            }
            let allowed = ["👍", "🔥", "😂", "🎯", "👀", "💀"];
            if !allowed.contains(&emoji.as_str()) {
                return (vec![error_frame("bad_emoji", "неизвестный эмодзи")], false);
            }
            let frame = obj! {
                "type" => "emoji",
                "data" => obj! { "from" => conn.name.clone(), "emoji" => emoji },
            };
            crate::transport::broadcast(app, &conn.room, &frame);
            (Vec::new(), false)
        }
        ClientMessage::JoinRoom { code } => join(app, conn, &code),
        ClientMessage::LeaveRoom => {
            if !conn.room.is_empty() {
                leave_room(app, conn);
            }
            (vec![obj! { "type" => "room_left" }], false)
        }
        ClientMessage::StartGame => {
            let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
            let (events, error) = {
                let Some(room) = app.rooms.get_mut(&conn.room) else {
                    return (vec![error_frame("no_room", "комната не найдена")], false);
                };
                let is_host = room.session.host_user_id == user_id.unwrap_or_default();
                if !is_host && !conn.tier().at_least(Tier::Admin) {
                    (
                        Vec::new(),
                        Some(error_frame("forbidden", "начинать может хост")),
                    )
                } else {
                    let want = room.session.settings.question_count;
                    let bank = if room.question_bank.is_empty() {
                        crate::rooms::starter_bank(&room.session.settings.topic)
                    } else {
                        room.question_bank.clone()
                    };
                    let bank = crate::rooms::take_questions(bank, want);
                    room.reset_meters();
                    match room.session.start(bank) {
                        Ok(events) => (events, None),
                        Err(error) => (
                            Vec::new(),
                            Some(error_frame(error.code(), "нельзя начать сейчас")),
                        ),
                    }
                }
            };
            if let Some(error) = error {
                return (vec![error], false);
            }
            crate::transport::deliver(app, &conn.room, &events, user_id);
            (Vec::new(), false)
        }
        ClientMessage::SubmitAnswer { slot } => {
            let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
            let now = app
                .rooms
                .get(&conn.room)
                .map(|room| room.session.now)
                .unwrap_or(0);
            let result = match app.rooms.get_mut(&conn.room) {
                Some(room) => room.session.answer(&conn.sid, slot, now),
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            match result {
                Ok(events) => {
                    crate::transport::deliver(app, &conn.room, &events, user_id);
                    (Vec::new(), false)
                }
                Err(error) => (vec![error_frame(error.code(), "ответ не принят")], false),
            }
        }
        ClientMessage::UsePower {
            power,
            target,
            question,
        } => {
            let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
            let now = match app.rooms.get(&conn.room) {
                Some(room) => room.session.now,
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            let rewrite = question.map(|rewrite| forgebrain_powers::RewritePayload {
                text: rewrite.text,
                options: rewrite.options,
                correct_index: rewrite.correct_index,
            });
            let sid = conn.sid.clone();
            let result = match app.rooms.get_mut(&conn.room) {
                Some(room) => {
                    room.session
                        .activate_power(&sid, power, target.as_deref(), rewrite, now)
                }
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            match result {
                Ok((events, snapshot)) => {
                    crate::transport::deliver(app, &conn.room, &events, user_id);
                    let frame = forgebrain_proto::power_state_frame(snapshot);
                    crate::transport::send_to(app, &conn.room, &conn.sid, &frame);
                    (Vec::new(), false)
                }
                Err(rejection) => (
                    vec![error_frame(rejection.code(), rejection.message())],
                    false,
                ),
            }
        }
        ClientMessage::UsePowerUp { kind } => {
            // The three classic power-ups are ordinary powers with a fixed id.
            let power = match kind.as_str() {
                "double_points" => forgebrain_powers::Power::Double,
                "freeze_time" => forgebrain_powers::Power::Freeze,
                "remove_two_options" => forgebrain_powers::Power::Hint,
                _ => return (vec![error_frame("bad_powerup", "неизвестный бонус")], false),
            };
            handle_text(
                app,
                conn,
                &obj! {
                    "type" => "power",
                    "data" => obj! { "power" => power.as_str() },
                }
                .to_string(),
            )
        }
        ClientMessage::Spectate { code, ghost } => spectate(app, conn, &code, ghost),
        ClientMessage::StopSpectating => {
            if !conn.room.is_empty() {
                leave_room(app, conn);
            }
            (
                vec![obj! { "type" => "ghost_state", "data" => obj! { "ghost" => false } }],
                false,
            )
        }
        ClientMessage::RoomControl(command) => room_command(app, conn, command),
    }
}

fn chat(app: &mut App, conn: &mut Conn, text: &str) -> (Vec<Value>, bool) {
    let Some(sanitized) = forgebrain_proto::sanitize_text(text) else {
        return (vec![error_frame("bad_text", "пустое сообщение")], false);
    };
    if conn.room.is_empty() {
        return (
            vec![error_frame("no_room", "сначала войдите в комнату")],
            false,
        );
    }
    let muted = conn
        .auth
        .as_ref()
        .and_then(|auth| app.store.user(auth.user_id))
        .is_some_and(|user| !user.muted_until.is_empty());
    if muted {
        return (vec![error_frame("muted", "вы лишены права писать")], false);
    }
    let enabled = app
        .store
        .config
        .get("chat_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !enabled {
        return (vec![error_frame("chat_disabled", "чат отключён")], false);
    }
    if !app.rate.hit(&format!("chat:{}", conn.sid), 30, 60) {
        return (vec![error_frame("rate_limited", "слишком часто")], false);
    }
    let frame = obj! {
        "type" => "chat",
        "data" => obj! { "from" => conn.name.clone(), "text" => sanitized.clone() },
    };
    crate::transport::broadcast(app, &conn.room, &frame);
    app.store.chat_log.push(obj! {
        "at" => crate::store::now_iso(),
        "room" => conn.room.clone(),
        "from" => conn.name.clone(),
        "text" => sanitized,
    });
    if app.store.chat_log.len() > 5_000 {
        app.store.chat_log.drain(..500);
    }
    (Vec::new(), false)
}

fn join(app: &mut App, conn: &mut Conn, code: &str) -> (Vec<Value>, bool) {
    let code = match forgebrain_proto::validate_room_code(code) {
        Ok(code) => code,
        Err(error) => return (vec![protocol_error_frame(error)], false),
    };
    if conn.room == code {
        return (Vec::new(), false);
    }
    if !conn.room.is_empty() {
        leave_room(app, conn);
    }
    let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
    let ghost = match (&conn.auth, app.rooms.get(&code)) {
        (Some(auth), Some(room)) => room.session.is_ghost(auth.user_id),
        _ => false,
    };
    let Some(room) = app.rooms.get_mut(&code) else {
        return (vec![error_frame("no_room", "комната не найдена")], false);
    };
    if room.locked {
        return (
            vec![error_frame("locked", "комната закрыта для входа")],
            false,
        );
    }
    let events = match room.attach(&conn.sid, user_id, &conn.name, ghost) {
        Ok(events) => events,
        Err(error) => {
            return (
                vec![error_frame(error.code(), "не удалось войти в комнату")],
                false,
            )
        }
    };
    if let Some(auth) = &conn.auth {
        if let Some(user) = app.store.user_mut(auth.user_id) {
            user.room = code.clone();
        }
    }
    conn.room = code.clone();
    let joined = match app.rooms.get(&code) {
        Some(room) => obj! {
            "type" => "room_joined",
            "data" => obj! {
                "code" => code.clone(),
                "sid" => conn.sid.clone(),
                "is_host" => room.session.host_user_id == user_id.unwrap_or_default(),
                "is_spectator" => ghost,
                "ghost" => ghost,
                "topic" => room.session.settings.topic.clone(),
                "mode" => room.session.settings.mode.as_str(),
            },
        },
        None => return (Vec::new(), false),
    };
    crate::transport::deliver(app, &code, &events, user_id);
    send_meter(app, conn);
    (vec![joined], false)
}

fn spectate(app: &mut App, conn: &mut Conn, code: &str, ghost: bool) -> (Vec<Value>, bool) {
    let code = match forgebrain_proto::validate_room_code(code) {
        Ok(code) => code,
        Err(error) => return (vec![protocol_error_frame(error)], false),
    };
    let Some(auth) = conn.auth.clone() else {
        return (vec![error_frame("unauthorized", "нужен вход")], false);
    };
    let Some(room) = app.rooms.get_mut(&code) else {
        return (vec![error_frame("no_room", "комната не найдена")], false);
    };
    let events = if ghost {
        room.session.ghost_enter(auth.user_id, &auth.username)
    } else {
        // A non-ghost observer is seated as a spectator, which is public.
        match room.attach(&conn.sid, Some(auth.user_id), &auth.username, false) {
            Ok(events) => events,
            Err(error) => {
                return (
                    vec![error_frame(error.code(), "не удалось подключиться")],
                    false,
                )
            }
        }
    };
    conn.room = code.clone();
    crate::transport::deliver(app, &code, &events, Some(auth.user_id));
    (
        vec![obj! {
            "type" => "ghost_state",
            "data" => obj! { "ghost" => ghost, "room" => code },
        }],
        false,
    )
}

fn room_command(app: &mut App, conn: &mut Conn, command: RoomCommand) -> (Vec<Value>, bool) {
    let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
    match command {
        RoomCommand::Pause | RoomCommand::Resume => {
            let pausing = matches!(command, RoomCommand::Pause);
            let events: Vec<Event> = match app.rooms.get_mut(&conn.room) {
                Some(room) => {
                    if pausing {
                        room.session.pause()
                    } else {
                        room.session.resume()
                    }
                }
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            crate::transport::deliver(app, &conn.room, &events, user_id);
            (Vec::new(), false)
        }
        RoomCommand::Kick { target } => {
            let events: Vec<Event> = match app.rooms.get_mut(&conn.room) {
                Some(room) => {
                    let sid = room
                        .session
                        .resolve(&target)
                        .map(|player| player.sid.clone());
                    match sid {
                        Some(sid) if room.session.kick(&sid) => vec![Event::Players],
                        _ => vec![Event::Players],
                    }
                }
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            crate::transport::deliver(app, &conn.room, &events, user_id);
            (Vec::new(), false)
        }
        RoomCommand::Host { target } => {
            let events: Vec<Event> = match app.rooms.get_mut(&conn.room) {
                Some(room) => {
                    let sid = room
                        .session
                        .resolve(&target)
                        .map(|player| player.sid.clone());
                    match sid {
                        Some(sid) if room.session.set_host(&sid) => vec![Event::Players],
                        _ => vec![Event::Players],
                    }
                }
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            crate::transport::deliver(app, &conn.room, &events, user_id);
            (Vec::new(), false)
        }
        RoomCommand::Close => {
            if let Some(room) = app.rooms.get_mut(&conn.room) {
                room.closed = true;
                let events = room.session.close();
                crate::transport::deliver(app, &conn.room, &events, user_id);
            }
            (vec![obj! { "type" => "room_closed" }], true)
        }
        RoomCommand::Restart => {
            let seed = app.rng.u64();
            let code = conn.room.clone();
            if let Some(room) = app.rooms.get_mut(&code) {
                let host = room.session.host_user_id;
                let settings = room.session.settings.clone();
                room.session = forgebrain_game::Session::new(&code, host, settings, seed);
                room.closed = false;
            }
            (Vec::new(), false)
        }
        RoomCommand::Timer { seconds } => {
            if let Some(room) = app.rooms.get_mut(&conn.room) {
                room.session.set_remaining(seconds.clamp(0, 600));
                let frame = obj! {
                    "type" => "clock",
                    "data" => obj! { "remaining" => room.session.remaining(), "paused" => room.session.phase == Phase::Paused },
                };
                crate::transport::broadcast(app, &conn.room, &frame);
            }
            (Vec::new(), false)
        }
        RoomCommand::Team { target, team } => {
            let events: Vec<Event> = match app.rooms.get_mut(&conn.room) {
                Some(room) => {
                    let sid = room
                        .session
                        .resolve(&target)
                        .map(|player| player.sid.clone());
                    match sid.and_then(|sid| room.session.player_mut(&sid)) {
                        Some(player) => {
                            player.team = Some(team.min(1));
                            vec![Event::Players]
                        }
                        None => vec![Event::Players],
                    }
                }
                None => return (vec![error_frame("no_room", "комната не найдена")], false),
            };
            crate::transport::deliver(app, &conn.room, &events, user_id);
            (Vec::new(), false)
        }
    }
}

fn send_meter(app: &mut App, conn: &Conn) {
    let snapshot = app.rooms.get(&conn.room).and_then(|room| {
        room.meter(&conn.sid)
            .map(|meter| meter.snapshot(room.session.now))
    });
    if let Some(snapshot) = snapshot {
        let frame = forgebrain_proto::power_state_frame(snapshot);
        crate::transport::send_to(app, &conn.room, &conn.sid, &frame);
    }
}

fn leave_room(app: &mut App, conn: &mut Conn) {
    let code = std::mem::take(&mut conn.room);
    if code.is_empty() {
        return;
    }
    let user_id = conn.auth.as_ref().map(|auth| auth.user_id);
    let events = match app.rooms.get_mut(&code) {
        Some(room) => {
            if let Some(id) = user_id {
                if room.session.is_ghost(id) {
                    room.session.ghost_leave(id, &conn.name);
                }
            }
            let events = room.session.leave(&conn.sid);
            room.members.remove(&conn.sid);
            room.outboxes.remove(&conn.sid);
            events
        }
        None => Vec::new(),
    };
    crate::transport::deliver(app, &code, &events, user_id);
    if let Some(id) = user_id {
        if let Some(user) = app.store.user_mut(id) {
            user.room.clear();
        }
    }
}

/// Build an error frame the client already understands.
pub fn error_frame(code: &str, message: &str) -> Value {
    obj! {
        "type" => "error",
        "data" => obj! { "code" => code, "message" => message },
    }
}

fn protocol_error_frame(error: ProtocolError) -> Value {
    error_frame(error.code(), error.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accept_key_matches_rfc_6455() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn text_frames_are_encoded_unmasked_with_the_right_lengths() {
        let short = encode_text("hi");
        assert_eq!(short, vec![0x81, 0x02, b'h', b'i']);
        let medium = encode_text(&"a".repeat(200));
        assert_eq!(medium[0], 0x81);
        assert_eq!(medium[1], 126);
        assert_eq!(u16::from_be_bytes([medium[2], medium[3]]), 200);
        assert_eq!(medium.len(), 4 + 200);
        let large = encode_text(&"a".repeat(70_000));
        assert_eq!(large[1], 127);
        assert_eq!(large.len(), 10 + 70_000);
    }

    #[test]
    fn a_close_frame_carries_its_code() {
        let frame = encode_close(close_code::POLICY, "bye");
        assert_eq!(frame[0], 0x88);
        assert_eq!(frame[2..4], close_code::POLICY.to_be_bytes());
    }

    #[test]
    fn errors_are_shaped_like_the_client_expects() {
        let frame = error_frame("no_room", "комната не найдена");
        assert_eq!(frame.get("type").as_str(), Some("error"));
        assert_eq!(frame.get("data").get("code").as_str(), Some("no_room"));
    }
}

#[cfg(test)]
mod flow_tests {
    //! The socket protocol driven in-process: no network, real handlers.
    //!
    //! A frame-level bug here is invisible to the HTTP tests and awkward to see
    //! over a live socket, which is exactly the class of bug that let the client
    //! send `answer` while the server read `submit_answer`.
    use super::*;
    use forgebrain_proto::ClientMessage;

    fn app() -> App {
        let mut app = App::in_memory(std::env::temp_dir());
        app.store
            .config
            .insert("registration_open".into(), Value::from(true));
        app
    }

    fn account(app: &mut App, name: &str) -> Auth {
        let user = app
            .register(name, "longenough1", "127.0.0.1:9")
            .expect("register");
        let (auth, _) = app
            .login(&user.username, "longenough1", "127.0.0.1:9", "test")
            .expect("login");
        auth
    }

    fn conn(app: &mut App, auth: Auth, sid: &str) -> Conn {
        Conn::new(sid.to_string(), Some(auth), &mut app.rng)
    }

    fn room(app: &mut App, code: &str, host: &Auth) {
        let settings = forgebrain_game::SessionSettings::for_mode(forgebrain_game::Mode::Classic);
        let mut room = crate::rooms::Room::new(code, host.user_id, settings, 7, 0);
        room.question_bank = crate::rooms::starter_bank("code");
        app.rooms.insert(code.to_string(), room);
    }

    #[test]
    fn a_live_socket_follows_demotion_ban_and_revocation() {
        let mut app = app();
        let auth = account(&mut app, "host");
        let mut host = conn(&mut app, auth.clone(), "s1");

        app.store.user_mut(auth.user_id).expect("account").tier = Tier::Player;
        assert!(refresh_auth(&mut app, &mut host));
        assert_eq!(host.tier(), Tier::Player, "demotion reaches the socket");

        app.store.user_mut(auth.user_id).expect("account").banned = true;
        assert!(
            !refresh_auth(&mut app, &mut host),
            "a ban closes the socket"
        );
    }

    #[test]
    fn a_revoked_session_cannot_keep_using_its_socket() {
        let mut app = app();
        let auth = account(&mut app, "host");
        let mut host = conn(&mut app, auth.clone(), "s1");
        app.store.revoke_sessions(auth.user_id, None);
        assert!(!refresh_auth(&mut app, &mut host));
    }

    #[test]
    fn a_host_can_join_then_start_and_gets_a_question() {
        let mut app = app();
        let auth = account(&mut app, "host");
        room(&mut app, "ABC123", &auth);
        let mut host = conn(&mut app, auth, "s1");

        let (frames, close) = handle_text(
            &mut app,
            &mut host,
            r#"{"type":"join_room","data":{"code":"ABC123"}}"#,
        );
        assert!(!close);
        assert_eq!(frames[0].get("type").as_str(), Some("room_joined"));

        let (frames, close) = handle_text(&mut app, &mut host, r#"{"type":"start_game"}"#);
        assert!(!close);
        // The start emits no direct frames; the events go to the outbox.
        assert!(frames.is_empty(), "{frames:?}");
        let queued: Vec<String> = app
            .rooms
            .get("ABC123")
            .unwrap()
            .outboxes
            .get("s1")
            .cloned()
            .unwrap_or_default();
        assert!(
            queued
                .iter()
                .any(|frame| frame.contains("question_emitted")),
            "{queued:?}"
        );
    }

    #[test]
    fn an_answer_and_a_chat_travel_the_wire_the_client_writes() {
        let mut app = app();
        let auth = account(&mut app, "host");
        room(&mut app, "ABC123", &auth);
        let mut host = conn(&mut app, auth, "s1");
        handle_text(
            &mut app,
            &mut host,
            r#"{"type":"join_room","data":{"code":"ABC123"}}"#,
        );
        handle_text(&mut app, &mut host, r#"{"type":"start_game"}"#);

        // Exactly what `ClientMessage::SubmitAnswer.to_value()` produces.
        let wire = ClientMessage::SubmitAnswer { slot: 1 }
            .to_value()
            .to_string();
        let (frames, close) = handle_text(&mut app, &mut host, &wire);
        assert!(!close);
        assert!(frames.is_empty(), "{frames:?}");

        let wire = ClientMessage::Chat {
            text: "привет".into(),
        }
        .to_value()
        .to_string();
        let (frames, close) = handle_text(&mut app, &mut host, &wire);
        assert!(!close, "{frames:?}");
    }

    #[test]
    fn a_non_host_cannot_start_the_game() {
        let mut app = app();
        let host_auth = account(&mut app, "host");
        room(&mut app, "ABC123", &host_auth);
        let other = account(&mut app, "other");
        let mut guest = conn(&mut app, other, "s2");
        handle_text(
            &mut app,
            &mut guest,
            r#"{"type":"join_room","data":{"code":"ABC123"}}"#,
        );
        let (frames, _) = handle_text(&mut app, &mut guest, r#"{"type":"start_game"}"#);
        let code = frames
            .first()
            .map(|frame| frame.get("data").get("code").as_str().unwrap_or_default())
            .unwrap_or_default();
        assert_eq!(code, "forbidden", "{frames:?}");
    }

    #[test]
    fn a_malformed_frame_is_refused_without_closing_the_socket() {
        let mut app = app();
        let auth = account(&mut app, "host");
        let mut host = conn(&mut app, auth, "s1");
        for bad in [
            "",
            "{}",
            "[]",
            r#"{"type":"nope"}"#,
            r#"{"type":"join_room"}"#,
        ] {
            let (frames, close) = handle_text(&mut app, &mut host, bad);
            assert!(!close, "{bad}");
            let kind = frames
                .first()
                .map(|frame| frame.get("type").as_str().unwrap_or_default())
                .unwrap_or_default();
            assert_eq!(kind, "error", "{bad} -> {frames:?}");
        }
    }
}
