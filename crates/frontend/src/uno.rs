//! The UNO screen: lobby, table and actions.
//!
//! Everything here is a pure view/update extension of [`Ui`]: it parses the
//! server's redacted state, turns clicks into HTTP effects, and renders the
//! table. It never computes a rule the server also computes — `playable` comes
//! from the server, and an illegal action is refused there.

use forgebrain_json::{obj, Value};

use crate::{Effect, Msg, Node, Route, Sound, Ui};

/// One card in the viewer's hand or on the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnoCard {
    /// `red` / `yellow` / `green` / `blue`, `None` for a wild.
    pub color: Option<String>,
    /// `number` / `skip` / `reverse` / `draw_two` / `wild` / `wild_draw_four`.
    pub kind: String,
    /// Number value, when the card is a number.
    pub value: Option<u64>,
    /// Face glyph (`⊘`, `+2`, …).
    pub symbol: String,
    /// Stable key (`red:7`).
    pub key: String,
    /// Hand index; `0` for the top card.
    pub index: usize,
    /// The server says this card can be played now.
    pub playable: bool,
}

impl UnoCard {
    fn from_value(value: &Value) -> Self {
        Self {
            color: value.get("color").as_str().map(str::to_string),
            kind: value.get("kind").as_str().unwrap_or_default().to_string(),
            value: value.get("value").as_u64(),
            symbol: value.get("symbol").as_str().unwrap_or_default().to_string(),
            key: value.get("key").as_str().unwrap_or_default().to_string(),
            index: value.get("index").as_u64().unwrap_or(0) as usize,
            playable: value.get("playable").as_bool().unwrap_or(false),
        }
    }

    fn is_wild(&self) -> bool {
        self.color.is_none()
    }

    /// The face text: the number, or the action glyph.
    fn face(&self) -> String {
        match self.value {
            Some(value) => value.to_string(),
            None => self.symbol.clone(),
        }
    }

    fn label(&self) -> String {
        let color = self.color.as_deref().unwrap_or("wild");
        match self.value {
            Some(value) => format!("{color} {value}"),
            None => format!("{color} {}", self.symbol),
        }
    }

    /// Human-readable caption under the face glyph.
    fn caption(&self) -> String {
        match self.kind.as_str() {
            "skip" => "пропуск".into(),
            "reverse" => "реверс".into(),
            "draw_two" => "+2".into(),
            "wild" => "цвет".into(),
            "wild_draw_four" => "+4".into(),
            _ => self
                .color
                .as_deref()
                .map(color_label)
                .unwrap_or_default()
                .to_lowercase(),
        }
    }
}

/// One seat at the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnoSeat {
    /// Account id.
    pub id: i64,
    /// Display name.
    pub name: String,
    /// Cards in hand (a count; hands are private).
    pub cards: u64,
    /// Socket/poll still live.
    pub connected: bool,
    /// Called UNO after dropping to one card.
    pub called_uno: bool,
    /// This seat must act now.
    pub current: bool,
    /// Banked score.
    pub score: u64,
}

impl UnoSeat {
    fn from_value(value: &Value) -> Self {
        Self {
            id: value.get("id").as_i64().unwrap_or(0),
            name: value.get("name").as_str().unwrap_or_default().to_string(),
            cards: value.get("cards").as_u64().unwrap_or(0),
            connected: value.get("connected").as_bool().unwrap_or(true),
            called_uno: value.get("called_uno").as_bool().unwrap_or(false),
            current: value.get("current").as_bool().unwrap_or(false),
            score: value.get("score").as_u64().unwrap_or(0),
        }
    }
}

/// The whole table as this viewer may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnoTable {
    /// Join code.
    pub code: String,
    /// `lobby` / `playing` / `finished`.
    pub phase: String,
    /// Active colour.
    pub current_color: Option<String>,
    /// `1` or `-1`.
    pub direction: i64,
    /// Seat that must act.
    pub current: Option<i64>,
    /// Winner's account id.
    pub winner: Option<i64>,
    /// Face-up card.
    pub top: Option<UnoCard>,
    /// The viewer's own hand.
    pub hand: Vec<UnoCard>,
    /// All seats.
    pub players: Vec<UnoSeat>,
    /// Seats that must call UNO.
    pub exposed: Vec<i64>,
    /// Index the viewer must play after a draw.
    pub must_play: Option<usize>,
    /// Viewer account id.
    pub you: i64,
    /// Host account id.
    pub host: i64,
    /// The viewer is seated.
    pub seated: bool,
    /// The viewer is the host.
    pub is_host: bool,
    /// Cards left in the draw pile.
    pub draw_count: u64,
    /// Turns taken.
    pub turn: u64,
    /// Recent events.
    pub log: Vec<String>,
}

impl UnoTable {
    fn from_value(value: &Value) -> Self {
        Self {
            code: value.get("code").as_str().unwrap_or_default().to_string(),
            phase: value.get("phase").as_str().unwrap_or("lobby").to_string(),
            current_color: value.get("current_color").as_str().map(str::to_string),
            direction: value.get("direction").as_i64().unwrap_or(1),
            current: value.get("current").as_i64(),
            winner: value.get("winner").as_i64(),
            top: value
                .get("top")
                .is_object()
                .then(|| UnoCard::from_value(value.get("top"))),
            hand: value
                .get("hand")
                .as_array()
                .map(|list| list.iter().map(UnoCard::from_value).collect())
                .unwrap_or_default(),
            players: value
                .get("players")
                .as_array()
                .map(|list| list.iter().map(UnoSeat::from_value).collect())
                .unwrap_or_default(),
            exposed: value
                .get("exposed")
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
            must_play: value.get("must_play").as_u64().map(|index| index as usize),
            you: value.get("you").as_i64().unwrap_or(0),
            host: value.get("host").as_i64().unwrap_or(0),
            seated: value.get("seated").as_bool().unwrap_or(false),
            is_host: value.get("is_host").as_bool().unwrap_or(false),
            draw_count: value.get("draw_count").as_u64().unwrap_or(0),
            turn: value.get("turn").as_u64().unwrap_or(0),
            log: value
                .get("log")
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn seat(&self, id: i64) -> Option<&UnoSeat> {
        self.players.iter().find(|seat| seat.id == id)
    }

    fn is_my_turn(&self) -> bool {
        self.phase == "playing" && self.current == Some(self.you)
    }
}

/// A lobby row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnoSummary {
    /// Join code.
    pub code: String,
    /// `lobby` / `playing` / `finished`.
    pub phase: String,
    /// Seated players.
    pub players: Vec<UnoSeat>,
    /// Seat cap.
    pub max_players: u64,
    /// Host account id.
    pub host: i64,
}

impl UnoSummary {
    fn from_value(value: &Value) -> Self {
        Self {
            code: value.get("code").as_str().unwrap_or_default().to_string(),
            phase: value.get("phase").as_str().unwrap_or("lobby").to_string(),
            players: value
                .get("players")
                .as_array()
                .map(|list| list.iter().map(UnoSeat::from_value).collect())
                .unwrap_or_default(),
            max_players: value.get("max_players").as_u64().unwrap_or(4),
            host: value.get("host").as_i64().unwrap_or(0),
        }
    }
}

const COLORS: [(&str, &str); 4] = [
    ("red", "Красный"),
    ("yellow", "Жёлтый"),
    ("green", "Зелёный"),
    ("blue", "Синий"),
];

impl Ui {
    /// The code of the table currently on screen, if any.
    fn uno_code(&self) -> Option<String> {
        match &self.route {
            Route::Uno(code) => Some(code.clone()),
            _ => self.uno.as_ref().map(|table| table.code.clone()),
        }
    }

    /// Load whatever the route needs: the lobby list or one table.
    pub(crate) fn uno_navigate(&mut self) -> Vec<Effect> {
        match self.route.clone() {
            Route::UnoLobby => vec![Effect::Http {
                method: "GET",
                path: "/api/uno/rooms".into(),
                body: None,
                tag: "uno_rooms",
            }],
            Route::Uno(code) => {
                self.uno_inflight = true;
                vec![Effect::Http {
                    method: "GET",
                    path: format!("/api/uno/rooms/{code}"),
                    body: None,
                    tag: "uno_state",
                }]
            }
            _ => Vec::new(),
        }
    }

    /// Handle an UNO HTTP result. Returns `None` for a tag it does not own.
    pub(crate) fn uno_http(&mut self, tag: &str, status: u16, body: &Value) -> Option<Vec<Effect>> {
        if !tag.starts_with("uno_") {
            return None;
        }
        let mut effects = Vec::new();
        if !(200..300).contains(&status) {
            self.uno_inflight = false;
            let on_table = matches!(self.route, Route::Uno(_));
            if status == 404 && on_table {
                self.toast("Стол закрыт или не найден", "error");
                effects.push(Effect::Navigate("/uno".into()));
            } else {
                if status != 429 && status < 500 {
                    let message = body
                        .get("error")
                        .get("message")
                        .as_str()
                        .unwrap_or("Ошибка UNO");
                    self.last_error = Some(message.to_string());
                    self.toast(message, "error");
                }
                if on_table {
                    // A throttled or failed poll must not stop the table forever.
                    effects.push(Effect::Poll {
                        ms: if status == 429 { 4000 } else { 1500 },
                        action: "uno.poll",
                    });
                }
            }
            return Some(effects);
        }
        match tag {
            "uno_rooms" => {
                self.uno_rooms = body
                    .get("rooms")
                    .as_array()
                    .map(|list| list.iter().map(UnoSummary::from_value).collect())
                    .unwrap_or_default();
            }
            "uno_created" => {
                let code = body.get("code").as_str().unwrap_or_default().to_string();
                if code.is_empty() {
                    self.toast("Не удалось создать стол UNO", "error");
                } else {
                    self.route = Route::Uno(code.clone());
                    self.uno_last_winner = None;
                    effects.push(Effect::Navigate(format!("/uno/{code}")));
                    effects.push(Effect::Sound(Sound::Join));
                    effects.push(Effect::Http {
                        method: "GET",
                        path: format!("/api/uno/rooms/{code}"),
                        body: None,
                        tag: "uno_state",
                    });
                }
            }
            "uno_left" | "uno_closed" => {
                self.uno = None;
                self.uno_pending = None;
                self.route = Route::UnoLobby;
                effects.push(Effect::Navigate("/uno".into()));
                effects.push(Effect::Http {
                    method: "GET",
                    path: "/api/uno/rooms".into(),
                    body: None,
                    tag: "uno_rooms",
                });
            }
            "uno_state" | "uno_action" | "uno_join" | "uno_start" | "uno_restart" => {
                self.uno_inflight = false;
                let table = UnoTable::from_value(body);
                let joined = tag == "uno_join";
                let joined_code = table.code.clone();
                let winner = table.winner;
                let won = winner.is_some() && winner == Some(table.you);
                let finished = table.phase == "finished";
                let was_finished = self
                    .uno
                    .as_ref()
                    .is_some_and(|previous| previous.phase == "finished");
                if was_finished && table.phase == "playing" {
                    self.toasts.clear();
                    self.uno_last_winner = None;
                }
                // A poll must not cancel a colour choice that is still valid.
                let pending = self.uno_pending.filter(|index| {
                    table.phase == "playing"
                        && table.is_my_turn()
                        && table.hand.iter().any(|card| card.index == *index)
                });
                self.uno = Some(table);
                self.uno_pending = pending;
                if joined && !joined_code.is_empty() && !matches!(self.route, Route::Uno(_)) {
                    self.route = Route::Uno(joined_code.clone());
                    effects.push(Effect::Navigate(format!("/uno/{joined_code}")));
                    effects.push(Effect::Sound(Sound::Join));
                }
                if finished && winner.is_some() && self.uno_last_winner != winner {
                    self.uno_last_winner = winner;
                    if won {
                        self.toast("Вы победили в UNO!", "ok");
                        effects.push(Effect::Sound(Sound::Win));
                    } else {
                        self.toast("Матч UNO завершён", "info");
                        effects.push(Effect::Sound(Sound::Lose));
                    }
                }
                if matches!(self.route, Route::Uno(_)) {
                    effects.push(Effect::Poll {
                        ms: 2000,
                        action: "uno.poll",
                    });
                }
            }
            _ => {}
        }
        Some(effects)
    }

    /// Handle a click whose action belongs to UNO. Returns `None` otherwise.
    pub(crate) fn uno_action(&mut self, action: &str) -> Option<Vec<Effect>> {
        let click = || vec![Effect::Sound(Sound::Click)];
        if let Some(code) = action.strip_prefix("uno.join:") {
            return Some(self.uno_post(
                "/api/uno/rooms/join",
                obj! { "code" => code.to_uppercase() },
                "uno_join",
            ));
        }
        if let Some(index) = action.strip_prefix("uno.play:") {
            let index = index.parse::<usize>().ok()?;
            let Some(table) = &self.uno else {
                return Some(Vec::new());
            };
            let Some(card) = table.hand.iter().find(|card| card.index == index) else {
                return Some(Vec::new());
            };
            if card.is_wild() {
                self.uno_pending = Some(index);
                return Some(Vec::new());
            }
            let code = self.uno_code()?;
            return Some(self.uno_post(
                "/api/uno/rooms/action",
                obj! {
                    "code" => code,
                    "action" => obj! { "type" => "play", "index" => index },
                },
                "uno_action",
            ));
        }
        if let Some(color) = action.strip_prefix("uno.color:") {
            let Some(index) = self.uno_pending.take() else {
                return Some(Vec::new());
            };
            let code = self.uno_code()?;
            return Some(self.uno_post(
                "/api/uno/rooms/action",
                obj! {
                    "code" => code,
                    "action" => obj! {
                        "type" => "play",
                        "index" => index,
                        "color" => color,
                    },
                },
                "uno_action",
            ));
        }
        if let Some(target) = action.strip_prefix("uno.catch:") {
            let target = target.parse::<i64>().ok()?;
            let code = self.uno_code()?;
            return Some(self.uno_post(
                "/api/uno/rooms/action",
                obj! {
                    "code" => code,
                    "action" => obj! { "type" => "catch", "target" => target },
                },
                "uno_action",
            ));
        }
        if let Some(limit) = action.strip_prefix("uno.max:") {
            if let Ok(limit) = limit.parse::<u32>() {
                self.uno_max_players = limit.clamp(2, 10);
            }
            return Some(Vec::new());
        }
        let code = self.uno_code();
        let effects = match action {
            "uno.refresh" => vec![Effect::Http {
                method: "GET",
                path: "/api/uno/rooms".into(),
                body: None,
                tag: "uno_rooms",
            }],
            "uno.create" => self.uno_post(
                "/api/uno/rooms",
                obj! { "max_players" => self.uno_max_players },
                "uno_created",
            ),
            "uno.join" => {
                let code = self.uno_join_code.trim().to_uppercase();
                if code.is_empty() {
                    self.toast("Введите код стола", "error");
                    Vec::new()
                } else {
                    self.uno_post("/api/uno/rooms/join", obj! { "code" => code }, "uno_join")
                }
            }
            "uno.start" => match code {
                Some(code) => {
                    self.uno_post("/api/uno/rooms/start", obj! { "code" => code }, "uno_start")
                }
                None => Vec::new(),
            },
            "uno.restart" => match code {
                Some(code) => self.uno_post(
                    "/api/uno/rooms/restart",
                    obj! { "code" => code },
                    "uno_restart",
                ),
                None => Vec::new(),
            },
            "uno.leave" => match code {
                Some(code) => {
                    self.uno_post("/api/uno/rooms/leave", obj! { "code" => code }, "uno_left")
                }
                None => Vec::new(),
            },
            "uno.close" => match code {
                Some(code) => self.uno_post(
                    "/api/uno/rooms/close",
                    obj! { "code" => code },
                    "uno_closed",
                ),
                None => Vec::new(),
            },
            "uno.draw" => self.uno_table_action("draw", Value::Null),
            "uno.pass" => self.uno_table_action("pass", Value::Null),
            "uno.declare" => self.uno_table_action("declare_uno", Value::Null),
            "uno.cancel_color" => {
                self.uno_pending = None;
                Vec::new()
            }
            "uno.poll" => {
                if self.uno_inflight || !matches!(self.route, Route::Uno(_)) {
                    Vec::new()
                } else if let Some(code) = code {
                    self.uno_inflight = true;
                    vec![Effect::Http {
                        method: "GET",
                        path: format!("/api/uno/rooms/{code}"),
                        body: None,
                        tag: "uno_state",
                    }]
                } else {
                    Vec::new()
                }
            }
            _ => return None,
        };
        Some([click(), effects].concat())
    }

    fn uno_table_action(&mut self, kind: &str, extra: Value) -> Vec<Effect> {
        let Some(code) = self.uno_code() else {
            return Vec::new();
        };
        let mut action = obj! { "type" => kind };
        if let Value::Object(fields) = extra {
            for (key, value) in fields {
                action.set(&key, value);
            }
        }
        self.uno_post(
            "/api/uno/rooms/action",
            obj! { "code" => code, "action" => action },
            "uno_action",
        )
    }

    fn uno_post(&self, path: &'static str, body: Value, tag: &'static str) -> Vec<Effect> {
        vec![Effect::Http {
            method: "POST",
            path: path.into(),
            body: Some(body),
            tag,
        }]
    }

    /// Text inputs owned by the UNO screen.
    pub(crate) fn uno_input(&mut self, field: &str, value: &str) -> bool {
        match field {
            "uno.join_code" => {
                self.uno_join_code = value.trim().to_uppercase().chars().take(8).collect();
                true
            }
            _ => false,
        }
    }

    // ── Views ───────────────────────────────────────────────

    /// `/uno` — create, join, and the open tables.
    pub(crate) fn render_uno_lobby(&self) -> Node {
        let mut create = vec![
            Node::h("h1", "panel-title", vec![Node::text("UNO")]),
            Node::p(
                "muted",
                vec![Node::text(
                    "Классическая UNO: 108 карт, четыре цвета, +2, +4 и UNO. Соберите стол и играйте по очереди.",
                )],
            ),
        ];
        let mut seats = Vec::new();
        for limit in [2u32, 3, 4, 5, 6] {
            let active = if self.uno_max_players == limit {
                "chip chip--active"
            } else {
                "chip"
            };
            seats.push(Node::button(
                &format!("uno.max:{limit}"),
                active,
                &format!("{limit} игрока"),
            ));
        }
        create.push(Node::div("uno-row", seats));
        create.push(Node::button(
            "uno.create",
            "btn btn--primary",
            "Создать стол",
        ));
        create.push(Node::div(
            "uno-join",
            vec![
                Node::el(
                    "input",
                    vec![
                        ("class".into(), "input".into()),
                        ("type".into(), "text".into()),
                        ("placeholder".into(), "Код стола".into()),
                        ("value".into(), self.uno_join_code.clone()),
                        ("data-field".into(), "uno.join_code".into()),
                        ("maxlength".into(), "8".into()),
                        ("aria-label".into(), "Код стола UNO".into()),
                    ],
                    Vec::new(),
                ),
                Node::button("uno.join", "btn", "Войти по коду"),
            ],
        ));

        let mut rows = Vec::new();
        for room in &self.uno_rooms {
            rows.push(render_uno_summary(room));
        }
        if rows.is_empty() {
            rows.push(Node::p(
                "muted",
                vec![Node::text("Открытых столов пока нет — создайте первый.")],
            ));
        }
        Node::div(
            "uno-lobby",
            vec![
                Node::div("panel uno-panel", create),
                Node::div(
                    "panel uno-panel",
                    vec![
                        Node::h("h2", "panel-subtitle", vec![Node::text("Открытые столы")]),
                        Node::div("uno-rooms", rows),
                        Node::button("uno.refresh", "btn btn--ghost", "Обновить"),
                    ],
                ),
            ],
        )
    }

    /// `/uno/:code` — the table.
    pub(crate) fn render_uno_table(&self, code: &str) -> Node {
        let Some(table) = self.uno.as_ref().filter(|table| table.code == code) else {
            return Node::div(
                "panel uno-panel",
                vec![
                    Node::h("h1", "panel-title", vec![Node::text("UNO")]),
                    Node::p("muted", vec![Node::text("Загружаем стол…")]),
                    Node::button("nav:/uno", "btn", "К списку столов"),
                ],
            );
        };
        if !table.seated {
            return Node::div(
                "panel uno-panel",
                vec![
                    Node::h(
                        "h1",
                        "panel-title",
                        vec![Node::text(format!("Стол {code}"))],
                    ),
                    Node::p(
                        "muted",
                        vec![Node::text(
                            "Вы наблюдаете за столом. Занять место можно в лобби.",
                        )],
                    ),
                    Node::button("nav:/uno", "btn", "К списку столов"),
                ],
            );
        }

        let mut header = vec![
            Node::h(
                "h1",
                "panel-title",
                vec![Node::text(format!("UNO · {code}"))],
            ),
            Node::span(
                "uno-phase",
                vec![Node::text(match table.phase.as_str() {
                    "lobby" => "Лобби",
                    "playing" => "Игра",
                    _ => "Завершено",
                })],
            ),
        ];
        if table.phase == "playing" {
            let mine = table.is_my_turn();
            let label = if mine {
                "Ваш ход".to_string()
            } else {
                table
                    .players
                    .iter()
                    .find(|seat| seat.current)
                    .map(|seat| format!("Ход: {}", seat.name))
                    .unwrap_or_else(|| "Ход".to_string())
            };
            header.push(Node::span(
                if mine {
                    "uno-turn uno-turn--mine"
                } else {
                    "uno-turn"
                },
                vec![Node::text(label)],
            ));
        }
        if let Some(color) = &table.current_color {
            header.push(Node::span(
                &format!("uno-color uno-color--{color}"),
                vec![Node::text(color_label(color))],
            ));
        }
        header.push(Node::span(
            "uno-direction",
            vec![Node::text(if table.direction < 0 {
                "Направление: против часовой"
            } else {
                "Направление: по часовой"
            })],
        ));
        header.push(Node::span(
            "muted",
            vec![Node::text(format!("В колоде: {}", table.draw_count))],
        ));
        if table.is_host && table.phase != "playing" {
            header.push(Node::button(
                if table.phase == "finished" {
                    "uno.restart"
                } else {
                    "uno.start"
                },
                "btn btn--primary",
                if table.phase == "finished" {
                    "Ещё партию"
                } else {
                    "Начать матч"
                },
            ));
        }
        header.push(Node::button("uno.leave", "btn btn--ghost", "Выйти"));
        if table.is_host {
            header.push(Node::button("uno.close", "btn btn--danger", "Закрыть стол"));
        }

        let seats: Vec<Node> = table
            .players
            .iter()
            .map(|seat| {
                let mut classes = String::from("uno-seat");
                if seat.current {
                    classes.push_str(" uno-seat--current");
                }
                if !seat.connected {
                    classes.push_str(" uno-seat--offline");
                }
                let mut parts = vec![
                    Node::span("uno-seat__name", vec![Node::text(seat.name.clone())]),
                    Node::span(
                        "uno-seat__cards",
                        vec![Node::text(format!("{} карт", seat.cards))],
                    ),
                ];
                let shown = seat.cards.min(8);
                if shown > 0 {
                    let mut backs = Vec::new();
                    for _ in 0..shown {
                        backs.push(Node::span("uno-back", Vec::new()));
                    }
                    if seat.cards > shown {
                        backs.push(Node::span(
                            "uno-seat__more",
                            vec![Node::text(format!("+{}", seat.cards - shown))],
                        ));
                    }
                    parts.push(Node::div("uno-seat__backs", backs));
                }
                if seat.called_uno {
                    parts.push(Node::span("uno-badge", vec![Node::text("UNO")]));
                }
                if table.exposed.contains(&seat.id) && seat.id != table.you {
                    parts.push(Node::button(
                        &format!("uno.catch:{}", seat.id),
                        "btn btn--tiny btn--warn",
                        "Поймать",
                    ));
                }
                Node::div(&classes, parts)
            })
            .collect();

        let mut center = vec![Node::div(
            "uno-pile",
            vec![
                match &table.top {
                    Some(card) => render_uno_card(card, false, None),
                    None => Node::div("uno-card uno-card--empty", vec![Node::text("—")]),
                },
                Node::span("uno-pile__label", vec![Node::text("Верхняя карта")]),
            ],
        )];
        let draw_stack: Vec<Node> = (0..3)
            .map(|_| Node::span("uno-back uno-back--big", Vec::new()))
            .collect();
        center.push(Node::div(
            "uno-pile",
            vec![
                Node::div("uno-drawstack", draw_stack),
                Node::span(
                    "uno-pile__label",
                    vec![Node::text(format!("Колода · {}", table.draw_count))],
                ),
            ],
        ));
        if table.phase == "playing" {
            let my_turn = table.is_my_turn();
            let draw_class = if my_turn { "btn" } else { "btn btn--disabled" };
            let mut buttons = vec![Node::button("uno.draw", draw_class, "Взять карту")];
            if my_turn && table.must_play.is_some() {
                buttons.push(Node::button("uno.pass", "btn btn--ghost", "Пропустить"));
            }
            if table.exposed.contains(&table.you) {
                buttons.push(Node::button("uno.declare", "btn btn--warn", "Крикнуть UNO"));
            }
            center.push(Node::div("uno-actions", buttons));
        }
        if table.phase == "finished" {
            let text = table
                .winner
                .and_then(|id| table.seat(id))
                .map(|seat| format!("Победил {}", seat.name))
                .unwrap_or_else(|| "Матч завершён".to_string());
            center.push(Node::div(
                "uno-winner",
                vec![
                    Node::h("h2", "panel-subtitle", vec![Node::text(text)]),
                    Node::button("uno.restart", "btn btn--primary", "Сыграть ещё"),
                ],
            ));
        }

        let mut hand = Vec::new();
        for card in &table.hand {
            let enabled = table.is_my_turn() && card.playable && self.uno_pending.is_none();
            hand.push(render_uno_card(
                card,
                enabled,
                Some(&format!("uno.play:{}", card.index)),
            ));
        }
        if hand.is_empty() {
            hand.push(Node::p("muted", vec![Node::text("Карт на руке нет.")]));
        }
        let mut hand_block = vec![Node::h(
            "h2",
            "panel-subtitle",
            vec![Node::text("Ваши карты")],
        )];
        if let Some(index) = self.uno_pending {
            let mut colors = Vec::new();
            for (color, label) in COLORS {
                colors.push(Node::button(
                    &format!("uno.color:{color}"),
                    &format!("chip uno-chip--{color}"),
                    label,
                ));
            }
            colors.push(Node::button("uno.cancel_color", "chip", "Отмена"));
            let card = table
                .hand
                .iter()
                .find(|card| card.index == index)
                .map(UnoCard::label)
                .unwrap_or_default();
            hand_block.push(Node::div(
                "uno-colorpick",
                vec![
                    Node::span(
                        "muted",
                        vec![Node::text(format!("Выберите цвет для {card}"))],
                    ),
                    Node::div("uno-row", colors),
                ],
            ));
        }
        hand_block.push(Node::div("uno-hand", hand));

        let mut log = Vec::new();
        for line in &table.log {
            log.push(Node::li("uno-log__line", vec![Node::text(line.clone())]));
        }

        Node::div(
            "uno-table",
            vec![
                Node::div("panel uno-panel uno-header", header),
                Node::div("uno-seats", seats),
                Node::div("panel uno-panel uno-center", center),
                Node::div("panel uno-panel", hand_block),
                Node::div(
                    "panel uno-panel",
                    vec![
                        Node::h("h2", "panel-subtitle", vec![Node::text("Ход матча")]),
                        Node::el("ul", vec![("class".into(), "uno-log".into())], log),
                    ],
                ),
            ],
        )
    }
}

fn color_label(color: &str) -> &'static str {
    match color {
        "red" => "Красный",
        "yellow" => "Жёлтый",
        "green" => "Зелёный",
        "blue" => "Синий",
        _ => "Цвет",
    }
}

fn render_uno_card(card: &UnoCard, enabled: bool, action: Option<&str>) -> Node {
    let color = card.color.as_deref().unwrap_or("wild");
    let mut class = format!("uno-card uno-card--{color}");
    if !enabled && action.is_some() {
        class.push_str(" uno-card--dim");
    }
    let mut attrs = vec![
        ("class".into(), class),
        ("type".into(), "button".into()),
        ("aria-label".into(), card.label()),
    ];
    if let Some(action) = action {
        attrs.push(("data-action".into(), action.to_string()));
        if !enabled {
            attrs.push(("disabled".into(), String::new()));
        }
    } else {
        attrs.push(("disabled".into(), String::new()));
    }
    Node::el(
        "button",
        attrs,
        vec![
            Node::span("uno-card__value", vec![Node::text(card.face())]),
            Node::span("uno-card__key", vec![Node::text(card.caption())]),
        ],
    )
}

fn render_uno_summary(room: &UnoSummary) -> Node {
    let names = room
        .players
        .iter()
        .map(|seat| seat.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    Node::div(
        "uno-room",
        vec![
            Node::span("uno-room__code", vec![Node::text(room.code.clone())]),
            Node::span(
                "muted",
                vec![Node::text(format!(
                    "{}/{} · {}",
                    room.players.len(),
                    room.max_players,
                    match room.phase.as_str() {
                        "lobby" => "ждёт игроков",
                        "playing" => "идёт матч",
                        _ => "завершён",
                    }
                ))],
            ),
            Node::span("uno-room__names", vec![Node::text(names)]),
            Node::button(&format!("uno.join:{}", room.code), "btn btn--tiny", "Сесть"),
        ],
    )
}

impl Ui {
    /// Load the lobby or table when the route changed through the sidebar.
    pub(crate) fn uno_after_navigate(&mut self) -> Vec<Effect> {
        self.uno_pending = None;
        self.uno_navigate()
    }

    /// Route helper for the sidebar highlight.
    pub(crate) fn route_is_uno(&self) -> bool {
        matches!(self.route, Route::UnoLobby | Route::Uno(_))
    }
}

/// A no-op reference that keeps [`Msg`] imported for the module docs; the
/// update loop stays in `lib.rs`.
const _: Option<Msg> = None;
