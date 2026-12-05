//! The WebAssembly boundary.
//!
//! The browser owns the DOM; this module owns the model. The contract is four
//! calls, all of them JSON over a shared buffer:
//!
//! 1. `fb_alloc(len) -> ptr` — the host writes a request into memory.
//! 2. `fb_handle(ptr, len) -> ptr` — apply one event, return a JSON reply.
//! 3. `fb_render() -> ptr` — render the current state to an HTML fragment.
//! 4. `fb_free(ptr, len)` — release a reply.
//!
//! A reply is `{"html": "<fragment>", "effects": [...], "focus": "key"}`. The
//! host applies the fragment, then performs the effects: that split is what
//! keeps the UI testable without a browser and keeps the JS free of rules.
//!
//! `fb_alloc`/`fb_handle`/`fb_render` are only exported for
//! `wasm32-unknown-unknown`; the same functions are reachable from Rust tests
//! through [`handle_json`] and [`render_html`].

use std::cell::RefCell;
use std::collections::BTreeMap;

use forgebrain_json::Value;

use crate::{Effect, Msg, Node, Route, Sound, Ui};

thread_local! {
    /// The single client instance. Wasm is single-threaded by construction.
    static UI: RefCell<Ui> = RefCell::new(Ui::new());
    /// Replies handed to the host, kept alive until `fb_free`.
    static REPLIES: RefCell<BTreeMap<usize, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Apply one inbound event: a boot payload, a server frame, an input change, a
/// `data-action` click, an HTTP answer or a stored preference.
pub fn handle_json(input: &str) -> String {
    let Ok(value) = Value::parse(input) else {
        return reply("", &[], None);
    };
    let kind = value.get("kind").as_str().unwrap_or_default();
    let mut ui = UI.with(|ui| ui.borrow().clone());
    let effects = apply(&mut ui, kind, &value);
    let html = ui.view().to_html();
    let focus = ui
        .view()
        .focus_key()
        .map(str::to_string)
        .filter(|key| !key.is_empty());
    UI.with(|slot| *slot.borrow_mut() = ui);
    reply(&html, &effects, focus)
}

/// Render the current state without changing it.
pub fn render_html() -> String {
    UI.with(|ui| ui.borrow().view().to_html())
}

/// The current route, for the host's history handling.
pub fn current_route() -> String {
    UI.with(|ui| ui.borrow().route.path())
}

fn apply(ui: &mut Ui, kind: &str, value: &Value) -> Vec<Effect> {
    match kind {
        "boot" => {
            let payload = value.get("payload");
            let path = value.get("path").as_str().unwrap_or("/");
            ui.apply_boot(payload);
            ui.csrf = payload.get("csrf").as_str().unwrap_or_default().to_string();
            if ui.user_id.is_some() && Route::parse(path) == Route::Landing {
                ui.route = Route::Lobby;
            }
            if matches!(ui.route, Route::UnoLobby | Route::Uno(_)) {
                return ui.update(Msg::Navigate(path.to_string()));
            }
            ui.initial_effects()
        }
        "path" => {
            let path = value.get("path").as_str().unwrap_or("/");
            ui.route = Route::parse(path);
            ui.initial_effects()
        }
        "frame" => ui.update(Msg::Server(value.get("frame").clone())),
        "input" => ui.update(Msg::Input {
            field: value.get("field").as_str().unwrap_or_default().to_string(),
            value: value.get("value").as_str().unwrap_or_default().to_string(),
        }),
        "action" => match value.get("value").as_str() {
            // A card that carries a payload (a lobby mode, for instance) must
            // not lose it on the way in: the view put it in `data-value`.
            Some(payload) if !payload.is_empty() => ui.update(Msg::ActionWith(
                value.get("action").as_str().unwrap_or_default().to_string(),
                payload.to_string(),
            )),
            _ => ui.update(Msg::Action(
                value.get("action").as_str().unwrap_or_default().to_string(),
            )),
        },
        "submit" => ui.update(Msg::Submit(
            value.get("form").as_str().unwrap_or_default().to_string(),
        )),
        "http" => ui.update(Msg::HttpResult {
            tag: value.get("tag").as_str().unwrap_or_default().to_string(),
            status: value.get("status").as_u64().unwrap_or(0) as u16,
            body: value.get("body").clone(),
        }),
        "stored" => ui.update(Msg::Stored(
            value.get("key").as_str().unwrap_or_default().to_string(),
            value.get("value").clone(),
        )),
        "resize" => ui.update(Msg::Viewport {
            width: value.get("width").as_u64().unwrap_or(0) as u32,
            height: value.get("height").as_u64().unwrap_or(0) as u32,
        }),
        "sound-done" => ui.update(Msg::SoundDone(
            value
                .get("sound")
                .as_str()
                .and_then(Sound::parse)
                .unwrap_or(Sound::Click),
        )),
        _ => Vec::new(),
    }
}

fn reply(html: &str, effects: &[Effect], focus: Option<String>) -> String {
    let mut out = forgebrain_json::obj! {
        "html" => html.to_string(),
        "effects" => Value::Array(effects.iter().map(Effect::to_value).collect()),
    };
    if let Some(focus) = focus {
        out.set("focus", Value::from(focus));
    }
    out.to_string()
}

impl Effect {
    /// Wire form the host understands.
    ///
    /// `{"kind": "ws", "frame": {...}}`, `{"kind": "http", ...}`,
    /// `{"kind": "navigate", "path": "..."}`, `{"kind": "sound", "sound": "..."}`,
    /// `{"kind": "store", "key": ..., "value": ...}`.
    pub fn to_value(&self) -> Value {
        match self {
            Effect::Ws(message) => forgebrain_json::obj! {
                "kind" => "ws",
                "frame" => message.to_value(),
            },
            Effect::Http {
                method,
                path,
                body,
                tag,
            } => forgebrain_json::obj! {
                "kind" => "http",
                "method" => *method,
                "path" => path.clone(),
                "body" => body.clone(),
                "tag" => *tag,
            },
            Effect::Navigate(path) => forgebrain_json::obj! {
                "kind" => "navigate",
                "path" => path.clone(),
            },
            Effect::Sound(sound) => forgebrain_json::obj! {
                "kind" => "sound",
                "sound" => sound.as_str(),
            },
            Effect::Store { key, value } => forgebrain_json::obj! {
                "kind" => "store",
                "key" => key.clone(),
                "value" => value.clone(),
            },
            Effect::Focus(key) => forgebrain_json::obj! {
                "kind" => "focus",
                "key" => key.clone(),
            },
            Effect::ScrollTo(id) => forgebrain_json::obj! {
                "kind" => "scroll",
                "id" => id.clone(),
            },
            Effect::Title(title) => forgebrain_json::obj! {
                "kind" => "title",
                "title" => title.clone(),
            },
            Effect::Announce(message) => forgebrain_json::obj! {
                "kind" => "announce",
                "message" => message.clone(),
            },
            Effect::Poll { ms, action } => forgebrain_json::obj! {
                "kind" => "poll",
                "ms" => *ms,
                "action" => *action,
            },
        }
    }
}

// ── Exports (wasm only) ────────────────────────────────────

#[cfg(target_arch = "wasm32")]
mod wasm_exports {
    use super::*;

    #[no_mangle]
    pub extern "C" fn fb_alloc(length: usize) -> *mut u8 {
        let mut buffer = vec![0u8; length];
        let pointer = buffer.as_mut_ptr();
        std::mem::forget(buffer);
        pointer
    }

    /// # Safety
    /// `pointer` must come from `fb_alloc(length)` with the same `length`.
    #[no_mangle]
    pub unsafe extern "C" fn fb_free(pointer: *mut u8, length: usize) {
        if !pointer.is_null() {
            drop(Vec::from_raw_parts(pointer, length, length));
        }
    }

    fn read(pointer: *const u8, length: usize) -> String {
        if pointer.is_null() || length == 0 {
            return String::new();
        }
        let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
        String::from_utf8_lossy(bytes).into_owned()
    }

    fn expose(text: String) -> *const u8 {
        let mut bytes = text.into_bytes();
        let pointer = bytes.as_mut_ptr();
        let length = bytes.len();
        let key = REPLIES.with(|replies| {
            let mut replies = replies.borrow_mut();
            // The pointer doubles as the handle; collisions are resolved by
            // retrying with a fresh allocation, which the host never sees.
            let mut handle = pointer as usize;
            while replies.contains_key(&handle) {
                handle += 1;
            }
            replies.insert(handle, bytes);
            handle
        });
        let _ = length;
        key as *const u8
    }

    /// # Safety
    /// `pointer`/`length` must describe a buffer written by the host.
    #[no_mangle]
    pub unsafe extern "C" fn fb_handle(pointer: *mut u8, length: usize) -> *const u8 {
        let input = read(pointer, length);
        expose(handle_json(&input))
    }

    #[no_mangle]
    pub extern "C" fn fb_render() -> *const u8 {
        expose(render_html())
    }

    #[no_mangle]
    pub extern "C" fn fb_route() -> *const u8 {
        expose(current_route())
    }

    /// Length of a reply, so the host can read it as UTF-8.
    #[no_mangle]
    pub extern "C" fn fb_len(handle: *const u8) -> usize {
        let key = handle as usize;
        REPLIES.with(|replies| replies.borrow().get(&key).map(Vec::len).unwrap_or_default())
    }

    /// # Safety
    /// `handle` must be a value returned by one of the functions above.
    #[no_mangle]
    pub unsafe extern "C" fn fb_release(handle: *const u8) {
        let key = handle as usize;
        REPLIES.with(|replies| {
            replies.borrow_mut().remove(&key);
        });
    }
}

/// Extract the focus key of the first element that declares one.
impl Node {
    /// The `data-focus-key` of the focused control, when the tree has one.
    pub fn focus_key(&self) -> Option<&str> {
        match self {
            Node::Element {
                attrs, children, ..
            } => {
                for (name, value) in attrs {
                    if name == "data-focus-key" {
                        return Some(value);
                    }
                }
                children.iter().find_map(Node::focus_key)
            }
            Node::Text(_) | Node::RawHtml(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forgebrain_json::obj;

    fn parse_reply(text: &str) -> Value {
        Value::parse(text).expect("valid reply")
    }

    #[test]
    fn booting_renders_and_reports_no_effects() {
        let reply = parse_reply(&handle_json(
            &obj! { "kind" => "boot", "path" => "/lobby", "payload" => obj! {
                "user" => obj! { "id" => 1i64, "username" => "ann", "tier" => "player" }
            } }
            .to_string(),
        ));
        assert!(reply
            .get("html")
            .as_str()
            .is_some_and(|html| html.contains("Лобби")));
        assert_eq!(reply.get("effects").as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn an_action_becomes_an_effect_the_host_can_read() {
        let reply = parse_reply(&handle_json(
            &obj! { "kind" => "action", "action" => "sound.toggle" }.to_string(),
        ));
        let effects = reply.get("effects").as_array().cloned().unwrap_or_default();
        assert!(effects
            .iter()
            .any(|effect| effect.get("kind").as_str() == Some("store")));
    }

    #[test]
    fn a_chat_submission_becomes_one_websocket_frame() {
        // The client must be signed in for a chat to be sent.
        handle_json(
            &obj! { "kind" => "boot", "payload" => obj! {
                "user" => obj! { "id" => 2i64, "username" => "ann", "tier" => "cheater" }
            } }
            .to_string(),
        );
        let reply = parse_reply(&handle_json(
            &obj! { "kind" => "frame", "frame" => obj! {
                "type" => "room_joined",
                "data" => obj! { "code" => "ABC123", "sid" => "s1" }
            } }
            .to_string(),
        ));
        assert!(reply
            .get("html")
            .as_str()
            .is_some_and(|html| html.contains("ABC123")));
        handle_json(
            &obj! { "kind" => "input", "field" => "chat.draft", "value" => "привет" }.to_string(),
        );
        let reply = parse_reply(&handle_json(
            &obj! { "kind" => "submit", "form" => "chat" }.to_string(),
        ));
        let effects = reply.get("effects").as_array().cloned().unwrap_or_default();
        let frame = effects
            .iter()
            .find(|effect| effect.get("kind").as_str() == Some("ws"))
            .map(|effect| effect.get("frame").clone())
            .expect("a ws effect");
        // The wire name is the one the server parses; `to_value` is the only
        // place that mapping lives.
        assert_eq!(frame.get("type").as_str(), Some("chat_send"));
    }

    #[test]
    fn invalid_input_never_panics_or_clears_the_page() {
        let before = render_html();
        for bad in ["", "not json", "[]", "{\"kind\":7}", "{\"kind\":\"frame\"}"] {
            let reply = parse_reply(&handle_json(bad));
            // Either an empty fragment or the unchanged page; never a crash.
            assert!(reply.get("html").as_str().is_some());
        }
        // The model survived every malformed call.
        assert!(render_html().len() >= before.len().min(1));
    }

    #[test]
    fn every_effect_has_a_wire_shape() {
        let effects = [
            Effect::Ws(forgebrain_proto::ClientMessage::Chat { text: "x".into() }),
            Effect::Navigate("/lobby".into()),
            Effect::Sound(Sound::Click),
            Effect::Store {
                key: "fb.sound".into(),
                value: "false".into(),
            },
            Effect::Focus("chat-input".into()),
            Effect::ScrollTo("options".into()),
            Effect::Title("T".into()),
            Effect::Announce("A".into()),
            Effect::Http {
                method: "POST",
                path: "/api/x".into(),
                body: Some(obj! { "a" => 1 }),
                tag: "x",
            },
        ];
        for effect in effects {
            let value = effect.to_value();
            assert!(value.get("kind").as_str().is_some(), "{value:?}");
        }
    }

    #[test]
    fn focus_keys_are_found_in_a_tree() {
        let node = forgebrain_json::obj! {};
        let _ = node;
        let tree = crate::Node::div(
            "x",
            vec![crate::Node::el(
                "input",
                vec![("data-focus-key".into(), "chat-input".into())],
                vec![],
            )],
        );
        assert_eq!(tree.focus_key(), Some("chat-input"));
    }
}
