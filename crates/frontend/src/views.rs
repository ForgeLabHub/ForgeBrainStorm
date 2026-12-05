//! Rendering: one method per screen or panel.
//!
//! Every view is a pure function of [`Ui`] state. Privileged panels are only
//! rendered when the mirrored capability is present *and* the server has sent
//! the data — hiding a panel is a convenience, never the security boundary.

use forgebrain_permissions::{Capability, Tier};
use forgebrain_powers::{Category, Power};

use crate::{
    budget_percent, filter_palette, meter_entry, quick_slots, LiveQuestion, Node, Route, Sound, Ui,
};

impl Ui {
    // ── Shell ───────────────────────────────────────────────

    /// Sidebar / bottom navigation.
    pub fn render_sidebar(&self) -> Node {
        let mut items = vec![
            self.nav_item(
                "Лобби",
                "/lobby",
                "nav:/lobby",
                self.route == Route::Lobby || self.route_is_room(),
            ),
            self.nav_item("UNO", "/uno", "nav:/uno", self.route_is_uno()),
            self.nav_item(
                "Рейтинг",
                "/leaderboard",
                "nav:/leaderboard",
                self.route == Route::Leaderboard,
            ),
            self.nav_item(
                "Профиль",
                "/profile",
                "nav:/profile",
                self.route == Route::Profile,
            ),
            self.nav_item(
                "Настройки",
                "/settings",
                "nav:/settings",
                self.route == Route::Settings,
            ),
        ];
        // Privileged entries exist in the DOM only for accounts that hold the
        // capability; the server refuses the routes regardless.
        if self.can(Capability::AdminAccess) {
            items.push(self.nav_item(
                "Управление",
                "/admin/overview",
                "admin:overview",
                matches!(self.route, Route::Admin(_)),
            ));
        }
        if self.can(Capability::RolesManage) {
            items.push(
                self.nav_item(
                    "Owner",
                    "/owner/overview",
                    "owner:overview",
                    matches!(self.route, Route::Owner(_)),
                )
                .class("nav-item--owner"),
            );
        }

        let brand = Node::div(
            "brand",
            vec![Node::el(
                "a",
                vec![
                    ("href".into(), "/".into()),
                    ("class".into(), "brand-link".into()),
                    ("data-action".into(), "nav:/".into()),
                ],
                vec![
                    Node::RawHtml(BRAND_MARK),
                    Node::span("brand-text", vec![Node::text("Forge")]),
                    Node::span("brand-text brand-text--accent", vec![Node::text("Brain")]),
                ],
            )],
        );

        let footer = Node::div(
            "sidebar-footer",
            vec![
                self.sound_toggle(),
                Node::span(
                    "user-chip",
                    vec![Node::text(if self.username.is_empty() {
                        "Гость".to_string()
                    } else {
                        self.username.clone()
                    })],
                ),
            ],
        );

        Node::el(
            "nav",
            vec![
                ("class".into(), "fb-sidebar".into()),
                ("aria-label".into(), "Основная навигация".into()),
            ],
            vec![brand, Node::div("nav-items", items), footer],
        )
    }

    fn nav_item(&self, label: &str, path: &str, action: &str, active: bool) -> Node {
        let class = if active {
            "nav-item nav-item--active"
        } else {
            "nav-item"
        };
        Node::el(
            "a",
            vec![
                ("href".into(), path.to_string()),
                ("class".into(), class.into()),
                ("data-action".into(), action.into()),
                ("role".into(), "link".into()),
                (
                    "aria-current".into(),
                    if active { "page" } else { "false" }.into(),
                ),
            ],
            vec![Node::text(label)],
        )
    }

    fn sound_toggle(&self) -> Node {
        Node::el(
            "button",
            vec![
                ("type".into(), "button".into()),
                ("class".into(), "sound-toggle".into()),
                ("data-action".into(), "sound.toggle".into()),
                ("aria-pressed".into(), self.sound.to_string()),
                (
                    "aria-label".into(),
                    if self.sound {
                        "Выключить звук".into()
                    } else {
                        "Включить звук".into()
                    },
                ),
                ("title".into(), format!("Громкость: {}%", self.volume)),
            ],
            vec![Node::RawHtml(if self.sound {
                ICON_SOUND_ON
            } else {
                ICON_SOUND_OFF
            })],
        )
    }

    /// `<main>` — dispatches to the current screen.
    pub fn render_main(&self) -> Node {
        let content = match &self.route {
            Route::Landing => self.render_landing(),
            Route::Lobby => self.render_lobby(),
            Route::Room(code) => self.render_room(code),
            Route::UnoLobby => self.render_uno_lobby(),
            Route::Uno(code) => self.render_uno_table(code),
            Route::Leaderboard => {
                self.render_placeholder("Рейтинг", "Здесь таблица лидеров: очки, игры, победы.")
            }
            Route::Profile => self.render_profile(),
            Route::Settings => self.render_settings(),
            Route::Admin(section) => self.render_admin(section),
            Route::Owner(tab) => self.render_owner(tab),
            Route::NotFound => Node::div(
                "panel panel--center",
                vec![
                    Node::h("h1", "panel-title", vec![Node::text("Страница не найдена")]),
                    Node::button("nav:/", "btn btn--primary", "На главную"),
                ],
            ),
        };
        Node::el(
            "main",
            vec![
                ("class".into(), "fb-main".into()),
                ("id".into(), "main".into()),
                ("role".into(), "main".into()),
                ("tabindex".into(), "-1".into()),
            ],
            vec![content],
        )
    }

    fn render_placeholder(&self, title: &str, text: &str) -> Node {
        Node::div(
            "panel",
            vec![
                Node::h("h1", "panel-title", vec![Node::text(title)]),
                Node::h("p", "muted", vec![Node::text(text)]),
            ],
        )
    }

    // ── Landing / auth ──────────────────────────────────────

    fn render_landing(&self) -> Node {
        let title = if self.register {
            "Регистрация"
        } else {
            "Вход"
        };
        let form = Node::div(
            "auth-card",
            vec![
                Node::h("h2", "panel-title", vec![Node::text(title)]),
                self.text_field(
                    "Логин",
                    "login.username",
                    "login-username",
                    &self.login_username,
                    "text",
                ),
                self.text_field(
                    "Пароль",
                    "login.password",
                    "login-password",
                    &self.login_password,
                    "password",
                ),
                if self.register {
                    self.text_field(
                        "Код роли (необязательно)",
                        "login.role_code",
                        "login-role-code",
                        &self.role_code,
                        "text",
                    )
                } else {
                    Node::div("", vec![])
                },
                Node::div(
                    "auth-actions",
                    vec![
                        Node::button("submit:login", "btn btn--primary btn--block", title),
                        Node::button(
                            "auth.toggle",
                            "btn btn--ghost btn--block",
                            if self.register {
                                "У меня есть аккаунт"
                            } else {
                                "Создать аккаунт"
                            },
                        ),
                    ],
                ),
                if self.last_error.is_some() {
                    Node::div(
                        "alert alert--error",
                        vec![Node::text(self.last_error.clone().unwrap_or_default())],
                    )
                } else {
                    Node::div("", vec![])
                },
            ],
        );

        Node::div(
            "landing",
            vec![
                Node::div(
                    "landing-hero",
                    vec![
                        Node::h(
                            "h1",
                            "hero-title",
                            vec![
                                Node::text("Мозговой штурм "),
                                Node::span("hero-accent", vec![Node::text("в реальном времени")]),
                            ],
                        ),
                        Node::h(
                            "p",
                            "hero-sub",
                            vec![Node::text(
                                "Десять режимов, живые комнаты, мгновенные ответы.",
                            )],
                        ),
                        Node::div(
                            "hero-badges",
                            vec![
                                Node::span("badge", vec![Node::text("10 режимов")]),
                                Node::span("badge", vec![Node::text("Реальное время")]),
                                Node::span("badge", vec![Node::text("Мобильный UI")]),
                            ],
                        ),
                    ],
                ),
                form,
            ],
        )
    }

    fn text_field(
        &self,
        label: &str,
        field: &str,
        focus_key: &str,
        value: &str,
        kind: &str,
    ) -> Node {
        let input_id = format!("field-{focus_key}");
        Node::div(
            "field",
            vec![
                Node::el(
                    "label",
                    vec![("for".into(), input_id.clone())],
                    vec![Node::text(label)],
                ),
                Node::el(
                    "input",
                    vec![
                        ("id".into(), input_id),
                        ("class".into(), "input".into()),
                        ("type".into(), kind.into()),
                        ("data-field".into(), field.into()),
                        ("data-focus-key".into(), focus_key.into()),
                        ("value".into(), value.into()),
                        ("autocomplete".into(), "username".into()),
                        ("required".into(), String::new()),
                    ],
                    vec![],
                ),
            ],
        )
    }

    // ── Lobby ───────────────────────────────────────────────

    fn render_lobby(&self) -> Node {
        Node::div(
            "panel",
            vec![
                Node::div(
                    "panel-head",
                    vec![
                        Node::h("h1", "panel-title", vec![Node::text("Лобби")]),
                        Node::button("room.create", "btn btn--primary", "Создать комнату"),
                    ],
                ),
                Node::h(
                    "p",
                    "muted",
                    vec![Node::text(
                        "Введите код комнаты или создайте новую — игра начнётся сразу.",
                    )],
                ),
                self.text_field("Код комнаты", "lobby.code", "lobby-code", "", "text"),
                Node::div(
                    "lobby-grid",
                    vec![
                        self.lobby_card("classic", "Классика", "10 вопросов, очки за скорость"),
                        self.lobby_card("lives", "Три жизни", "3 ошибки — и вы наблюдатель"),
                        self.lobby_card("blitz", "Блиц", "10 секунд на вопрос"),
                        self.lobby_card("teams", "Командный", "Синие против Красных"),
                    ],
                ),
            ],
        )
    }

    fn lobby_card(&self, mode: &str, title: &str, text: &str) -> Node {
        // `data-mode` is what the click handler reads; the visible label stays
        // human-readable.
        Node::div(
            "card card--interactive",
            vec![
                Node::h("h3", "card-title", vec![Node::text(title)]),
                Node::h("p", "card-text", vec![Node::text(text)]),
                Node::el(
                    "button",
                    vec![
                        ("type".into(), "button".into()),
                        ("class".into(), "btn btn--small".into()),
                        ("data-action".into(), "lobby.mode".into()),
                        ("data-value".into(), mode.to_string()),
                        ("aria-label".into(), format!("Выбрать режим {title}")),
                    ],
                    vec![Node::text("Выбрать")],
                ),
            ],
        )
    }

    // ── Room / game ─────────────────────────────────────────

    fn render_room(&self, code: &str) -> Node {
        let mut head_items = vec![
            Node::h(
                "h1",
                "panel-title",
                vec![
                    Node::text("Комната "),
                    Node::span("room-code", vec![Node::text(code.to_string())]),
                ],
            ),
            Node::span("chip chip--muted", vec![Node::text(self.mode_title())]),
            Node::span("chip", vec![Node::text(self.phase_label())]),
        ];
        if self.ghost {
            // Only ever rendered for a client the server already admitted as a
            // ghost, so this does not disclose anything to players.
            head_items.push(Node::span(
                "chip chip--owner",
                vec![Node::text("Скрытое наблюдение")],
            ));
        }
        if self.is_host {
            head_items.push(Node::button("room.start", "btn btn--primary", "Начать"));
        }
        // The panel is the host's; staff reach any room through the same API.
        if self.is_host || self.privileged() {
            head_items.push(Node::button("bots.open", "btn btn--ghost", "Боты"));
        }
        head_items.push(Node::button("room.leave", "btn btn--ghost", "Выйти"));

        let mut body = vec![Node::div("room-head", head_items)];
        if !self.topic.is_empty() {
            body.push(Node::h(
                "p",
                "room-topic",
                vec![Node::text(self.topic.clone())],
            ));
        }
        body.push(self.render_game());
        if self.bots_open && (self.is_host || self.privileged()) {
            body.push(self.render_bots_panel());
        }
        body.push(Node::div(
            "room-lower",
            vec![self.render_players(), self.render_chat()],
        ));

        Node::div("panel panel--room", body)
    }

    fn mode_title(&self) -> String {
        forgebrain_powers::catalogue()
            .first()
            .map(|_| ())
            .and_then(|_| {
                [
                    "classic", "lives", "blitz", "teams", "solo", "marathon", "survival", "duel",
                    "coop", "chaos",
                ]
                .contains(&self.mode.as_str())
                .then_some(())
            })
            .map(|_| self.mode.clone())
            .unwrap_or_else(|| self.mode.clone())
    }

    fn phase_label(&self) -> &'static str {
        match self.phase.as_str() {
            "playing" => "игра",
            "paused" => "пауза",
            "reveal" => "итоги раунда",
            "finished" => "завершено",
            _ => "лобби",
        }
    }

    fn render_game(&self) -> Node {
        let Some(question) = &self.question else {
            return Node::div(
                "game-idle",
                vec![
                    Node::h(
                        "p",
                        "muted",
                        vec![Node::text("Ожидание старта. Хост нажмёт «Начать».")],
                    ),
                    self.render_meter_strip(),
                ],
            );
        };
        let mut children = vec![self.render_timer(question)];
        children.push(Node::el(
            "div",
            vec![("class".into(), "question-wrap".into())],
            vec![
                Node::span(
                    "question-counter",
                    vec![Node::text(format!(
                        "Вопрос {} из {}",
                        question.index + 1,
                        question.total
                    ))],
                ),
                Node::h(
                    "h2",
                    "question-text",
                    vec![Node::text(question.text.clone())],
                ),
            ],
        ));
        children.push(self.render_options(question));
        children.push(self.render_meter_strip());
        Node::el(
            "section",
            vec![
                ("class".into(), "game".into()),
                ("aria-label".into(), "Игровой раунд".into()),
            ],
            children,
        )
    }

    fn render_timer(&self, question: &LiveQuestion) -> Node {
        let elapsed = question.remaining.min(question.limit);
        let percent = if question.limit == 0 {
            0
        } else {
            (elapsed
                .saturating_mul(100)
                .checked_div(question.limit)
                .unwrap_or(0)) as u8
        };
        let danger = if question.remaining <= 5 {
            " timer--danger"
        } else {
            ""
        };
        Node::div(
            &format!("timer{danger}"),
            vec![
                Node::el("div", vec![("class".into(), "timer-fill".into())], vec![])
                    .attr("style", format!("width:{percent}%")),
                Node::span(
                    "timer-value",
                    vec![Node::text(format!("{} с", question.remaining))],
                ),
            ],
        )
    }

    fn render_options(&self, question: &LiveQuestion) -> Node {
        let mut buttons = Vec::new();
        for (slot, option) in question.options.iter().enumerate() {
            let hidden = question.hidden.contains(&slot);
            let revealed = question.revealed == Some(slot);
            let mut class = String::from("option");
            if hidden {
                class.push_str(" option--hidden");
            }
            if revealed {
                class.push_str(" option--correct");
            }
            if question.answered {
                class.push_str(" option--locked");
            }
            let label = format!("{}. {}", char::from(b'A' + slot as u8), option);
            let disabled = question.answered || self.is_spectator;
            let mut button = if hidden {
                Node::button_disabled(
                    &format!("answer:{slot}"),
                    &class,
                    "—",
                    "Вариант скрыт способностью",
                )
            } else if disabled {
                Node::button_disabled(
                    &format!("answer:{slot}"),
                    &class,
                    &label,
                    if self.is_spectator {
                        "Вы наблюдатель"
                    } else {
                        "Ответ уже принят"
                    },
                )
            } else {
                Node::button(&format!("answer:{slot}"), &class, &label)
            };
            button = button.attr("data-slot", slot.to_string());
            if revealed {
                button = button.attr("aria-current", "true");
            }
            buttons.push(button);
        }
        Node::el(
            "div",
            vec![
                ("class".into(), "options".into()),
                ("id".into(), "options".into()),
                ("role".into(), "group".into()),
                ("aria-label".into(), "Варианты ответа".into()),
            ],
            buttons,
        )
    }

    /// Compact meter + button that opens the palette. Deliberately a single
    /// row: the 24 powers never take space from the question.
    fn render_meter_strip(&self) -> Node {
        if !self.has_powers() {
            return Node::div("meter-strip meter-strip--empty", vec![]);
        }
        let meter = self.meter.clone().unwrap_or(forgebrain_json::Value::Null);
        let percent = budget_percent(&meter);
        let slots: Vec<Node> = quick_slots(&self.favourites)
            .into_iter()
            .map(|power| {
                let (uses, cooldown, available) =
                    meter_entry(&meter, power).unwrap_or((power.max_uses() as u64, 0, true));
                let class = if !available || uses == 0 {
                    "quick-slot quick-slot--off"
                } else {
                    "quick-slot"
                };
                let mut node = Node::el(
                    "button",
                    vec![
                        ("type".into(), "button".into()),
                        ("class".into(), class.into()),
                        ("data-action".into(), format!("power:{}", power.as_str())),
                        (
                            "title".into(),
                            format!("{} — {} очков", power.title(), power.cost()),
                        ),
                        ("aria-label".into(), power.title().into()),
                    ],
                    vec![
                        Node::RawHtml(icon_for(power)),
                        Node::span(
                            "quick-slot-cost",
                            vec![Node::text(power.cost().to_string())],
                        ),
                    ],
                );
                if !available || uses == 0 {
                    if let Node::Element { attrs, .. } = &mut node {
                        attrs.push(("disabled".into(), String::new()));
                        attrs.push((
                            "title".into(),
                            if uses == 0 {
                                format!("{} закончилась", power.title())
                            } else {
                                format!("{}: {} с", power.title(), cooldown)
                            },
                        ));
                    }
                }
                node
            })
            .collect();

        Node::div(
            "meter-strip",
            vec![
                Node::button(
                    "powers.open",
                    "powers-toggle",
                    &format!("Способности · {percent}%"),
                ),
                Node::div("quick-slots", slots),
                Node::div(
                    "meter-effects",
                    self.effects
                        .iter()
                        .take(3)
                        .map(|effect| {
                            Node::span(
                                "effect-chip",
                                vec![Node::text(format!(
                                    "{} {}",
                                    effect.power.title(),
                                    effect.seconds
                                ))],
                            )
                        })
                        .collect(),
                ),
            ],
        )
    }

    fn has_powers(&self) -> bool {
        self.can(Capability::PowerUse)
    }

    fn render_players(&self) -> Node {
        let rows: Vec<Node> = self
            .players
            .iter()
            .map(|player| {
                let mut classes = String::from("player-row");
                if player.answered {
                    classes.push_str(" player-row--answered");
                }
                if player.eliminated {
                    classes.push_str(" player-row--out");
                }
                if player.disconnected {
                    classes.push_str(" player-row--gone");
                }
                if player.bot {
                    classes.push_str(" player-row--bot");
                }
                let mut marks = Vec::new();
                if player.host {
                    marks.push(Node::span("dot dot--host", vec![Node::text("хост")]));
                }
                if player.shielded {
                    marks.push(Node::span("dot dot--shield", vec![Node::text("щит")]));
                }
                // A bot is always marked. The tag is not decoration: it is the
                // promise that a seat which plays like a person is still never
                // mistaken for one.
                if player.bot {
                    marks.push(Node::span("dot dot--bot", vec![Node::text("БОТ")]));
                    if let Some(difficulty) = &player.difficulty {
                        marks.push(Node::span(
                            "dot dot--difficulty",
                            vec![Node::text(bot_difficulty_title(difficulty))],
                        ));
                    }
                }
                let mut head = Vec::new();
                if let Some(avatar) = &player.avatar {
                    head.push(Node::span(
                        "player-avatar player-avatar--bot",
                        vec![Node::text(avatar.clone())],
                    ));
                }
                head.push(Node::span(
                    "player-name",
                    vec![Node::text(player.name.clone())],
                ));
                Node::div(
                    &classes,
                    vec![
                        Node::div("player-id", head),
                        Node::div("player-marks", marks),
                        Node::span("player-score", vec![Node::text(player.score.to_string())]),
                    ],
                )
            })
            .collect();
        Node::el(
            "section",
            vec![
                ("class".into(), "players-panel".into()),
                ("aria-label".into(), "Игроки".into()),
            ],
            vec![
                Node::h("h3", "panel-subtitle", vec![Node::text("Игроки")]),
                Node::div("player-list", rows),
            ],
        )
    }

    /// The bot panel: add, configure and remove, plus the switches that decide
    /// whether the room fills itself.
    ///
    /// Every control emits a command; none of them edits the roster locally.
    fn render_bots_panel(&self) -> Node {
        let mut children = vec![
            Node::div(
                "bots-head",
                vec![
                    Node::h("h3", "panel-subtitle", vec![Node::text("Боты")]),
                    Node::span(
                        "chip chip--muted",
                        vec![Node::text(format!(
                            "ботов {} · лимит {}",
                            self.bots.len(),
                            self.bot_max_bots
                        ))],
                    ),
                    Node::button("bots.close", "btn btn--ghost btn--small", "Закрыть"),
                ],
            ),
            Node::div(
                "bots-controls",
                vec![
                    Node::el(
                        "input",
                        vec![
                            ("class".into(), "input".into()),
                            ("type".into(), "text".into()),
                            ("data-field".into(), "bot.name".into()),
                            ("value".into(), self.bot_name_draft.clone()),
                            ("autocomplete".into(), "off".into()),
                            ("maxlength".into(), "24".into()),
                            ("placeholder".into(), "Имя бота".into()),
                            ("aria-label".into(), "Имя нового бота".into()),
                        ],
                        vec![],
                    ),
                    Node::button("bots.add_named", "btn btn--small", "Добавить с именем"),
                    Node::button(
                        "bots.difficulty",
                        "btn btn--small",
                        &format!("Сложность: {}", self.bot_difficulty_title()),
                    ),
                    Node::button(
                        "bots.count",
                        "btn btn--small",
                        &format!("Сколько: {}", self.bot_count),
                    ),
                    Node::button("bots.add", "btn btn--small btn--primary", "Добавить"),
                    Node::button("bots.remove_all", "btn btn--small", "Убрать всех"),
                    Node::button(
                        "bots.autofill",
                        if self.bot_autofill {
                            "btn btn--small btn--primary"
                        } else {
                            "btn btn--small"
                        },
                        if self.bot_autofill {
                            "Автодобавление: вкл"
                        } else {
                            "Автодобавление: выкл"
                        },
                    ),
                    Node::button("bots.fill", "btn btn--small", "Заполнить лобби"),
                    Node::button("bots.refresh", "btn btn--small", "Обновить"),
                ],
            ),
        ];

        if self.bots.is_empty() {
            children.push(Node::p(
                "muted",
                vec![Node::text("В комнате пока нет ботов.")],
            ));
        } else {
            let rows: Vec<Node> = self
                .bots
                .iter()
                .enumerate()
                .map(|(index, bot)| {
                    Node::div(
                        "bot-row",
                        vec![
                            Node::div(
                                "bot-ident",
                                vec![
                                    Node::span(
                                        "player-avatar player-avatar--bot",
                                        vec![Node::text(bot.avatar.clone())],
                                    ),
                                    Node::span("player-name", vec![Node::text(bot.name.clone())]),
                                    Node::span("dot dot--bot", vec![Node::text("БОТ")]),
                                ],
                            ),
                            Node::div(
                                "bot-stats",
                                vec![Node::text(format!(
                                    "{} · {} · {}% · {}В/{}П",
                                    bot.difficulty_title(),
                                    bot.temper_title(),
                                    bot.accuracy,
                                    bot.wins,
                                    bot.losses
                                ))],
                            ),
                            Node::div(
                                "bot-actions",
                                vec![
                                    Node::button(
                                        &format!("bot.{index}.difficulty"),
                                        "btn btn--small",
                                        "Сложность",
                                    ),
                                    Node::button(
                                        &format!("bot.{index}.temper"),
                                        "btn btn--small",
                                        "Характер",
                                    ),
                                    Node::button(
                                        &format!("bot.{index}.avatar"),
                                        "btn btn--small",
                                        "Аватар",
                                    ),
                                    Node::button(
                                        &format!("bot.{index}.remove"),
                                        "btn btn--small btn--danger",
                                        "Удалить",
                                    ),
                                ],
                            ),
                        ],
                    )
                })
                .collect();
            children.push(Node::div("bot-list", rows));
        }

        Node::el(
            "section",
            vec![
                ("class".into(), "bots-panel".into()),
                ("aria-label".into(), "Панель ботов".into()),
            ],
            vec![Node::div("bots-body", children)],
        )
    }

    fn render_chat(&self) -> Node {
        let messages: Vec<Node> = self
            .chat
            .iter()
            .rev()
            .take(30)
            .rev()
            .map(|(from, text)| {
                Node::div(
                    "chat-line",
                    vec![
                        Node::span("chat-from", vec![Node::text(format!("{from}: "))]),
                        Node::span("chat-text", vec![Node::text(text.clone())]),
                    ],
                )
            })
            .collect();
        Node::el(
            "section",
            vec![
                ("class".into(), "chat-panel".into()),
                ("aria-label".into(), "Чат".into()),
            ],
            vec![
                Node::h("h3", "panel-subtitle", vec![Node::text("Чат")]),
                Node::div("chat-log", messages),
                Node::div(
                    "chat-input-row",
                    vec![
                        Node::el(
                            "input",
                            vec![
                                ("class".into(), "input input--chat".into()),
                                ("type".into(), "text".into()),
                                ("data-field".into(), "chat.draft".into()),
                                ("data-focus-key".into(), "chat-input".into()),
                                ("value".into(), self.chat_draft.clone()),
                                ("maxlength".into(), "200".into()),
                                ("placeholder".into(), "Сообщение".into()),
                                ("aria-label".into(), "Сообщение в чат".into()),
                            ],
                            vec![],
                        ),
                        Node::button("chat.send", "btn btn--small", "Отправить"),
                    ],
                ),
            ],
        )
    }

    // ── Power palette ───────────────────────────────────────

    /// The overlay: a right-side drawer on desktop, a bottom sheet on mobile
    /// (the CSS decides which; the markup is identical).
    pub fn render_powers_overlay(&self) -> Node {
        let filtered = filter_palette(&self.power_search, self.power_filter, &self.favourites);
        let categories: Vec<Node> = std::iter::once(Node::button(
            "filter:all",
            if self.power_filter.is_none() {
                "chip chip--active"
            } else {
                "chip"
            },
            "Все",
        ))
        .chain(Category::ALL.into_iter().map(|category| {
            Node::button(
                &format!("filter:{}", category.as_str()),
                if self.power_filter == Some(category) {
                    "chip chip--active"
                } else {
                    "chip"
                },
                category_label(category),
            )
        }))
        .collect();

        let cards: Vec<Node> = filtered
            .iter()
            .filter_map(|entry| {
                let power = Power::parse(entry.id)?;
                let meter = self.meter.clone().unwrap_or(forgebrain_json::Value::Null);
                let (uses, cooldown, available) =
                    meter_entry(&meter, power).unwrap_or((entry.max_uses as u64, 0, true));
                let favourite = self.favourites.contains(&power);
                let state = if uses == 0 {
                    "исчерпана".to_string()
                } else if cooldown > 0 {
                    format!("{cooldown} с")
                } else if !available {
                    "нет очков".to_string()
                } else {
                    format!("×{uses}")
                };
                let class = if available && cooldown == 0 && uses > 0 {
                    "power-card"
                } else {
                    "power-card power-card--off"
                };
                let mut card = Node::el(
                    "article",
                    vec![
                        ("class".into(), class.into()),
                        ("data-power".into(), power.as_str().into()),
                    ],
                    vec![
                        Node::div(
                            "power-card-head",
                            vec![
                                Node::span("power-icon", vec![Node::RawHtml(icon_for(power))]),
                                Node::div(
                                    "power-titles",
                                    vec![
                                        Node::h("h4", "power-name", vec![Node::text(entry.title)]),
                                        Node::span(
                                            "power-category",
                                            vec![Node::text(category_label(entry.category))],
                                        ),
                                    ],
                                ),
                                Node::el(
                                    "button",
                                    vec![
                                        ("type".into(), "button".into()),
                                        (
                                            "class".into(),
                                            if favourite {
                                                "fav fav--on".into()
                                            } else {
                                                "fav".into()
                                            },
                                        ),
                                        ("data-action".into(), format!("fav:{}", power.as_str())),
                                        (
                                            "aria-label".into(),
                                            if favourite {
                                                "Убрать из избранного".to_string()
                                            } else {
                                                "В избранное".to_string()
                                            },
                                        ),
                                        ("aria-pressed".into(), favourite.to_string()),
                                    ],
                                    vec![Node::text(if favourite { "★" } else { "☆" })],
                                ),
                            ],
                        ),
                        Node::h("p", "power-desc", vec![Node::text(entry.description)]),
                        Node::div(
                            "power-card-foot",
                            vec![
                                Node::span(
                                    "power-cost",
                                    vec![Node::text(format!("{} очк.", entry.cost))],
                                ),
                                Node::span(
                                    "power-cd",
                                    vec![Node::text(format!("кд {} с", entry.cooldown))],
                                ),
                                Node::span("power-state", vec![Node::text(state)]),
                            ],
                        ),
                    ],
                );
                if available && cooldown == 0 && uses > 0 {
                    card = card.children(vec![Node::button(
                        &format!("power:{}", power.as_str()),
                        "btn btn--power",
                        if entry.targeting.needs_target() {
                            "Выбрать цель"
                        } else {
                            "Применить"
                        },
                    )]);
                }
                Some(card)
            })
            .collect();

        let mut sheet = vec![
            Node::div(
                "sheet-head",
                vec![
                    Node::h("h3", "sheet-title", vec![Node::text("Способности")]),
                    Node::button("powers.close", "sheet-close", "Закрыть"),
                ],
            ),
            Node::el(
                "input",
                vec![
                    ("class".into(), "input input--search".into()),
                    ("type".into(), "search".into()),
                    ("data-field".into(), "powers.search".into()),
                    ("data-focus-key".into(), "power-search".into()),
                    ("value".into(), self.power_search.clone()),
                    ("placeholder".into(), "Поиск способности".into()),
                    ("aria-label".into(), "Поиск способности".into()),
                ],
                vec![],
            ),
            Node::div("chips", categories),
            Node::div("power-grid", cards),
        ];
        if let Some(power) = self.pending_power {
            sheet.push(self.render_target_picker(power));
        }
        if !self.has_powers() {
            return Node::div("", vec![]);
        }

        Node::el(
            "div",
            vec![
                ("class".into(), "sheet-backdrop".into()),
                ("data-action".into(), "powers.close".into()),
            ],
            vec![Node::el(
                "div",
                vec![
                    ("class".into(), "power-sheet".into()),
                    ("role".into(), "dialog".into()),
                    ("aria-modal".into(), "true".into()),
                    ("aria-labelledby".into(), "power-sheet-title".into()),
                ],
                vec![Node::el(
                    "div",
                    vec![
                        ("id".into(), "power-sheet-title".into()),
                        ("class".into(), "visually-hidden".into()),
                    ],
                    vec![Node::text("Способности")],
                )]
                .into_iter()
                .chain(sheet)
                .collect(),
            )],
        )
    }

    fn render_target_picker(&self, power: Power) -> Node {
        let targets: Vec<Node> = self
            .players
            .iter()
            .filter(|player| player.id != self.sid && !player.eliminated)
            .map(|player| {
                Node::button(
                    &format!("target:{}", player.id),
                    "btn btn--target",
                    &player.name,
                )
            })
            .collect();
        Node::div(
            "target-picker",
            vec![
                Node::h(
                    "h4",
                    "target-title",
                    vec![Node::text(format!("{}: выберите цель", power.title()))],
                ),
                if targets.is_empty() {
                    Node::p("muted", vec![Node::text("Сейчас некого выбрать")])
                } else {
                    Node::div("target-list", targets)
                },
            ],
        )
    }

    // ── Profile / settings ──────────────────────────────────

    fn render_profile(&self) -> Node {
        Node::div(
            "panel",
            vec![
                Node::h("h1", "panel-title", vec![Node::text("Профиль")]),
                Node::div(
                    "profile-grid",
                    vec![
                        self.stat("Имя", &self.username),
                        self.stat("Статус", "в игре"),
                        self.stat("Любимых способностей", &self.favourites.len().to_string()),
                        self.stat("Роль", self.tier.as_str()),
                    ],
                ),
                if self.tier == Tier::Player {
                    Node::div(
                        "card application-form",
                        vec![
                            Node::h("h3", "panel-subtitle", vec![Node::text("Заявка на роль")]),
                            Node::p(
                                "muted",
                                vec![Node::text(
                                    "Опишите, зачем вам роль (от 20 символов). Owner рассмотрит заявку.",
                                )],
                            ),
                            Node::el(
                                "textarea",
                                vec![
                                    ("class".into(), "input".into()),
                                    ("data-field".into(), "application.reason".into()),
                                    ("data-focus-key".into(), "application-reason".into()),
                                    ("rows".into(), "4".into()),
                                    ("aria-label".into(), "Причина заявки".into()),
                                ],
                                vec![Node::text(self.application_reason.clone())],
                            ),
                            Node::div(
                                "application-actions",
                                vec![
                                    Node::button(
                                        "application:submit:cheater",
                                        "btn btn--small btn--primary",
                                        "Запросить cheater",
                                    ),
                                    Node::button(
                                        "application:submit:admin",
                                        "btn btn--small btn--ghost",
                                        "Запросить admin",
                                    ),
                                ],
                            ),
                        ],
                    )
                } else {
                    Node::div("", vec![])
                },
            ],
        )
    }

    fn stat(&self, label: &str, value: &str) -> Node {
        Node::div(
            "card",
            vec![
                Node::span("stat-label", vec![Node::text(label)]),
                Node::span("stat-value", vec![Node::text(value)]),
            ],
        )
    }

    fn render_settings(&self) -> Node {
        Node::div(
            "panel",
            vec![
                Node::h("h1", "panel-title", vec![Node::text("Настройки")]),
                Node::div(
                    "settings-group",
                    vec![
                        Node::h("h3", "panel-subtitle", vec![Node::text("Звук")]),
                        Node::div(
                            "switch-row",
                            vec![
                                Node::span("", vec![Node::text("Звуковые эффекты")]),
                                Node::el(
                                    "button",
                                    vec![
                                        ("type".into(), "button".into()),
                                        (
                                            "class".into(),
                                            if self.sound {
                                                "switch switch--on".into()
                                            } else {
                                                "switch".into()
                                            },
                                        ),
                                        ("data-action".into(), "sound.toggle".into()),
                                        ("aria-pressed".into(), self.sound.to_string()),
                                    ],
                                    vec![Node::text(if self.sound {
                                        "вкл"
                                    } else {
                                        "выкл"
                                    })],
                                ),
                            ],
                        ),
                        Node::div(
                            "switch-row",
                            vec![
                                Node::span("", vec![Node::text("Громкость")]),
                                Node::div(
                                    "volume",
                                    (0..=10)
                                        .map(|step| {
                                            let value = step * 10;
                                            Node::button(
                                                &format!("volume:{value}"),
                                                if self.volume / 10 == step {
                                                    "volume-dot volume-dot--on"
                                                } else {
                                                    "volume-dot"
                                                },
                                                "",
                                            )
                                        })
                                        .collect(),
                                ),
                            ],
                        ),
                    ],
                ),
                Node::div(
                    "settings-group",
                    vec![
                        Node::h("h3", "panel-subtitle", vec![Node::text("Доступность")]),
                        Node::div(
                            "switch-row",
                            vec![
                                Node::span("", vec![Node::text("Уменьшить анимации")]),
                                Node::el(
                                    "button",
                                    vec![
                                        ("type".into(), "button".into()),
                                        (
                                            "class".into(),
                                            if self.reduced_motion {
                                                "switch switch--on".into()
                                            } else {
                                                "switch".into()
                                            },
                                        ),
                                        ("data-action".into(), "motion.toggle".into()),
                                        ("aria-pressed".into(), self.reduced_motion.to_string()),
                                    ],
                                    vec![Node::text(if self.reduced_motion {
                                        "вкл"
                                    } else {
                                        "выкл"
                                    })],
                                ),
                            ],
                        ),
                        Node::h(
                            "p",
                            "muted",
                            vec![Node::text(
                                "Настройка сохраняется на устройстве и учитывается CSS \
                                 через prefers-reduced-motion.",
                            )],
                        ),
                    ],
                ),
                Node::div(
                    "settings-group",
                    vec![
                        Node::h("h3", "panel-subtitle", vec![Node::text("Сессия")]),
                        Node::button("auth.logout", "btn btn--ghost", "Выйти из аккаунта"),
                    ],
                ),
            ],
        )
    }

    // ── Admin ───────────────────────────────────────────────

    /// Admin panel; `section` is the tab id from the route.
    pub fn render_admin(&self, section: &str) -> Node {
        if !self.can(Capability::AdminAccess) {
            // A non-admin never sees the panel; the server also refuses the API.
            return self.render_placeholder(
                "Раздел недоступен",
                "У вашей учётной записи нет доступа к этому разделу.",
            );
        }
        let sections = [
            ("overview", "Обзор", Capability::AdminOverviewRead),
            ("users", "Пользователи", Capability::UsersRead),
            ("rooms", "Комнаты", Capability::RoomsRead),
            ("game", "Игра", Capability::GameControl),
            ("powers", "Способности", Capability::PowerAdmin),
            ("sessions", "Сессии", Capability::SessionsManage),
            ("moderation", "Модерация", Capability::ModerationManage),
            ("ai", "AI", Capability::AiRead),
            ("system", "Система", Capability::SystemRead),
            ("audit", "Аудит", Capability::AuditRead),
            ("settings", "Настройки", Capability::SystemRead),
        ];
        let tabs: Vec<Node> = sections
            .iter()
            .filter(|(_, _, capability)| self.can(*capability))
            .map(|(id, label, _)| {
                Node::button(
                    &format!("admin:{id}"),
                    if id == &section {
                        "tab tab--active"
                    } else {
                        "tab"
                    },
                    label,
                )
            })
            .collect();
        let body = match section {
            "users" => self.render_admin_users(),
            "rooms" => self.render_admin_rooms(),
            "audit" => self.render_admin_audit(),
            other => Node::div(
                "admin-card",
                vec![
                    Node::h(
                        "h2",
                        "panel-subtitle",
                        vec![Node::text(format!("Раздел: {other}"))],
                    ),
                    Node::p(
                        "muted",
                        vec![Node::text(
                            "Данные загружаются с сервера при открытии раздела.",
                        )],
                    ),
                ],
            ),
        };
        Node::div(
            "panel panel--admin",
            vec![
                Node::div(
                    "panel-head",
                    vec![
                        Node::h("h1", "panel-title", vec![Node::text("Управление")]),
                        Node::span("chip", vec![Node::text("admin")]),
                    ],
                ),
                Node::el(
                    "div",
                    vec![
                        ("class".into(), "tabs tabs--scroll".into()),
                        ("role".into(), "tablist".into()),
                    ],
                    tabs,
                ),
                body,
            ],
        )
    }

    fn render_admin_users(&self) -> Node {
        Node::div(
            "admin-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Пользователи")]),
                Node::el(
                    "div",
                    vec![("class".into(), "table-wrap".into())],
                    vec![Node::el(
                        "table",
                        vec![("class".into(), "table".into())],
                        vec![
                            Node::el(
                                "thead",
                                vec![],
                                vec![Node::el(
                                    "tr",
                                    vec![],
                                    vec![
                                        Node::el("th", vec![], vec![Node::text("Аккаунт")]),
                                        Node::el("th", vec![], vec![Node::text("Очки")]),
                                        Node::el("th", vec![], vec![Node::text("Действия")]),
                                    ],
                                )],
                            ),
                            Node::el(
                                "tbody",
                                vec![],
                                self.players
                                    .iter()
                                    .take(20)
                                    .map(|player| {
                                        Node::el(
                                            "tr",
                                            vec![],
                                            vec![
                                                Node::el(
                                                    "td",
                                                    vec![("data-label".into(), "Аккаунт".into())],
                                                    vec![Node::text(player.name.clone())],
                                                ),
                                                Node::el(
                                                    "td",
                                                    vec![("data-label".into(), "Очки".into())],
                                                    vec![Node::text(player.score.to_string())],
                                                ),
                                                Node::el(
                                                    "td",
                                                    vec![("data-label".into(), "Действия".into())],
                                                    vec![Node::button(
                                                        "admin:moderation",
                                                        "btn btn--small",
                                                        "Модерация",
                                                    )],
                                                ),
                                            ],
                                        )
                                    })
                                    .collect(),
                            ),
                        ],
                    )],
                ),
            ],
        )
    }

    fn render_admin_rooms(&self) -> Node {
        Node::div(
            "admin-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Комнаты")]),
                Node::div(
                    "room-actions",
                    vec![
                        Node::button("room.pause", "btn btn--small", "Пауза"),
                        Node::button("room.resume", "btn btn--small", "Продолжить"),
                        Node::button("room.close", "btn btn--small btn--danger", "Закрыть"),
                    ],
                ),
            ],
        )
    }

    fn render_admin_audit(&self) -> Node {
        Node::div(
            "admin-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Аудит")]),
                Node::p(
                    "muted",
                    vec![Node::text(
                        "Журнал неизменяем: каждая запись содержит автора, действие, \
                         цель и время.",
                    )],
                ),
            ],
        )
    }

    // ── Owner ───────────────────────────────────────────────

    /// Owner Control Center; `tab` is the tab id from the route.
    pub fn render_owner(&self, tab: &str) -> Node {
        if !self.can(Capability::RolesManage) {
            return self.render_placeholder(
                "Раздел недоступен",
                "У вашей учётной записи нет доступа к этому разделу.",
            );
        }
        let tabs = [
            ("overview", "Обзор", Capability::SystemRead),
            ("applications", "Заявки", Capability::ApplicationsReview),
            ("rolecodes", "Коды ролей", Capability::RolesManage),
            ("rooms", "Комнаты", Capability::RoomsRead),
            ("world", "Мир", Capability::WorldControl),
            ("ai", "AI-оператор", Capability::AiOperate),
            ("code", "Код", Capability::CodeEdit),
            ("audit", "Аудит", Capability::AuditRead),
            ("system", "Система", Capability::SystemRead),
        ];
        let tabs: Vec<Node> = tabs
            .iter()
            .filter(|(_, _, capability)| self.can(*capability))
            .map(|(id, label, _)| {
                Node::button(
                    &format!("owner:{id}"),
                    if id == &tab {
                        "tab tab--active tab--owner"
                    } else {
                        "tab tab--owner"
                    },
                    label,
                )
            })
            .collect();
        let body = match tab {
            "ai" => self.render_owner_ai(),
            "code" => self.render_owner_code(),
            "applications" => self.render_owner_applications(),
            "rolecodes" => self.render_owner_rolecodes(),
            "rooms" => self.render_owner_rooms(),
            "world" => self.render_owner_world(),
            other => Node::div(
                "owner-card",
                vec![
                    Node::h(
                        "h2",
                        "panel-subtitle",
                        vec![Node::text(format!("Owner · {other}"))],
                    ),
                    Node::p(
                        "muted",
                        vec![Node::text("Метрики подтягиваются из /api/owner/system.")],
                    ),
                ],
            ),
        };
        Node::div(
            "panel panel--owner",
            vec![
                Node::div(
                    "panel-head",
                    vec![
                        Node::h(
                            "h1",
                            "panel-title",
                            vec![Node::text("Owner Control Center")],
                        ),
                        Node::button(
                            "ghost.toggle",
                            if self.ghost {
                                "btn btn--owner btn--on"
                            } else {
                                "btn btn--owner"
                            },
                            if self.ghost {
                                "Ghost: вкл"
                            } else {
                                "Ghost: выкл"
                            },
                        ),
                    ],
                ),
                Node::el(
                    "div",
                    vec![
                        ("class".into(), "tabs tabs--scroll".into()),
                        ("role".into(), "tablist".into()),
                    ],
                    tabs,
                ),
                body,
            ],
        )
    }

    fn render_owner_ai(&self) -> Node {
        let log: Vec<Node> = self
            .operator_log
            .iter()
            .map(|(role, text)| {
                Node::div(
                    &format!("msg msg--{}", if role == "owner" { "me" } else { "bot" }),
                    vec![Node::text(text.clone())],
                )
            })
            .collect();
        let approvals: Vec<Node> = self
            .approvals
            .iter()
            .map(|approval| {
                Node::div(
                    "approval-card",
                    vec![
                        Node::div(
                            "approval-head",
                            vec![
                                Node::span(
                                    "approval-tool",
                                    vec![Node::text(approval.tool.clone())],
                                ),
                                Node::span(
                                    "chip chip--owner",
                                    vec![Node::text(approval.status.clone())],
                                ),
                            ],
                        ),
                        Node::h(
                            "p",
                            "approval-summary",
                            vec![Node::text(approval.summary.clone())],
                        ),
                        Node::el(
                            "pre",
                            vec![("class".into(), "diff".into())],
                            vec![Node::text(approval.arguments.clone())],
                        ),
                        Node::div(
                            "approval-actions",
                            vec![
                                Node::button(
                                    &format!("approve:{}", approval.id),
                                    "btn btn--primary btn--small",
                                    "Подтвердить",
                                ),
                                Node::button(
                                    &format!("reject:{}", approval.id),
                                    "btn btn--ghost btn--small",
                                    "Отклонить",
                                ),
                            ],
                        ),
                    ],
                )
            })
            .collect();
        let plan: Vec<Node> = self
            .operator_plan
            .iter()
            .map(|step| Node::li("plan-step", vec![Node::text(step.clone())]))
            .collect();

        Node::div(
            "owner-card owner-card--ai",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("AI-оператор")]),
                Node::div("operator-log", log),
                if plan.is_empty() {
                    Node::div("", vec![])
                } else {
                    Node::el("ol", vec![("class".into(), "plan".into())], plan)
                },
                Node::div(
                    "operator-input",
                    vec![
                        Node::el(
                            "textarea",
                            vec![
                                ("class".into(), "input input--area".into()),
                                ("data-field".into(), "operator.draft".into()),
                                ("data-focus-key".into(), "operator-input".into()),
                                ("rows".into(), "3".into()),
                                (
                                    "placeholder".into(),
                                    "Опишите задачу: «покажи активные комнаты» или «добавь тест»"
                                        .into(),
                                ),
                                ("aria-label".into(), "Запрос к AI-оператору".into()),
                            ],
                            vec![Node::text(self.operator_draft.clone())],
                        ),
                        Node::button("submit:operator", "btn btn--owner", "Запустить"),
                    ],
                ),
                Node::h(
                    "h3",
                    "panel-subtitle",
                    vec![Node::text("Ожидают подтверждения")],
                ),
                if approvals.is_empty() {
                    Node::p("muted", vec![Node::text("Нет ожидающих действий")])
                } else {
                    Node::div("approvals", approvals)
                },
            ],
        )
    }

    fn render_owner_code(&self) -> Node {
        let files: Vec<Node> = self
            .code_tree
            .iter()
            .take(200)
            .map(|file| {
                Node::button(
                    &format!("file:{}", file.path),
                    if self.code_file.as_deref() == Some(file.path.as_str()) {
                        "file-row file-row--active"
                    } else {
                        "file-row"
                    },
                    &file.path,
                )
            })
            .collect();
        Node::div(
            "owner-card owner-card--code",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Live Code Editor")]),
                Node::div(
                    "code-layout",
                    vec![
                        Node::div("file-tree", files),
                        Node::div(
                            "code-pane",
                            vec![
                                Node::el(
                                    "textarea",
                                    vec![
                                        ("class".into(), "input input--code".into()),
                                        ("data-field".into(), "code.buffer".into()),
                                        ("data-focus-key".into(), "code-buffer".into()),
                                        ("rows".into(), "18".into()),
                                        ("spellcheck".into(), "false".into()),
                                        ("aria-label".into(), "Содержимое файла".into()),
                                    ],
                                    vec![Node::text(self.code_buffer.clone())],
                                ),
                                Node::div(
                                    "code-actions",
                                    vec![
                                        Node::button("code.patch", "btn btn--small", "Diff"),
                                        Node::button(
                                            "code.apply",
                                            "btn btn--small btn--primary",
                                            "Применить",
                                        ),
                                        Node::button("code.verify", "btn btn--small", "Проверить"),
                                    ],
                                ),
                                if let Some(diff) = &self.code_diff {
                                    Node::el(
                                        "pre",
                                        vec![("class".into(), "diff".into())],
                                        vec![Node::text(diff.clone())],
                                    )
                                } else {
                                    Node::div("", vec![])
                                },
                                if let Some(output) = &self.code_output {
                                    Node::el(
                                        "pre",
                                        vec![("class".into(), "output".into())],
                                        vec![Node::text(output.clone())],
                                    )
                                } else {
                                    Node::div("", vec![])
                                },
                            ],
                        ),
                    ],
                ),
            ],
        )
    }

    fn render_owner_applications(&self) -> Node {
        let rows: Vec<Node> = self
            .applications
            .iter()
            .map(|application| {
                let id = application
                    .get("id")
                    .as_i64()
                    .unwrap_or_default()
                    .to_string();
                let status = application.get("status").as_str().unwrap_or_default();
                let actions = if status == "pending" {
                    Node::div(
                        "application-actions",
                        vec![
                            Node::button(
                                &format!("application:approve:{id}"),
                                "btn btn--small btn--primary",
                                "Одобрить",
                            ),
                            Node::button(
                                &format!("application:reject:{id}"),
                                "btn btn--small btn--ghost",
                                "Отклонить",
                            ),
                        ],
                    )
                } else {
                    Node::p("muted", vec![Node::text("Решение уже принято")])
                };
                Node::div(
                    "application-card",
                    vec![
                        Node::div(
                            "application-head",
                            vec![
                                Node::span(
                                    "application-user",
                                    vec![Node::text(
                                        application.get("username").as_str().unwrap_or_default(),
                                    )],
                                ),
                                Node::span("chip", vec![Node::text(status)]),
                            ],
                        ),
                        Node::p(
                            "application-reason",
                            vec![Node::text(
                                application.get("reason").as_str().unwrap_or_default(),
                            )],
                        ),
                        actions,
                    ],
                )
            })
            .collect();
        Node::div(
            "owner-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Заявки на роли")]),
                Node::p(
                    "muted",
                    vec![Node::text(
                        "Одобрять заявки может только Owner; каждое решение попадает в аудит.",
                    )],
                ),
                if rows.is_empty() {
                    Node::p("muted", vec![Node::text("Заявок нет")])
                } else {
                    Node::div("applications", rows)
                },
            ],
        )
    }

    fn render_owner_rolecodes(&self) -> Node {
        let rows: Vec<Node> = self
            .role_codes
            .iter()
            .map(|code| {
                let id = code.get("id").as_i64().unwrap_or_default();
                let used = code.get("used_by").as_i64().unwrap_or_default() > 0;
                let revoked = code.get("revoked").as_bool().unwrap_or(false);
                let status = if revoked {
                    "отозван"
                } else if used {
                    "использован"
                } else {
                    "активен"
                };
                Node::div(
                    "application-card",
                    vec![
                        Node::div(
                            "application-head",
                            vec![
                                Node::span(
                                    "application-user",
                                    vec![Node::text(format!(
                                        "#{id} · {}",
                                        code.get("tier").as_str().unwrap_or_default()
                                    ))],
                                ),
                                Node::span("chip", vec![Node::text(status)]),
                            ],
                        ),
                        Node::p(
                            "application-reason",
                            vec![Node::text(format!(
                                "{} · создан {}",
                                code.get("label").as_str().unwrap_or_default(),
                                code.get("created_at").as_str().unwrap_or_default()
                            ))],
                        ),
                        if revoked || used {
                            Node::div("", vec![])
                        } else {
                            Node::div(
                                "application-actions",
                                vec![
                                    Node::button(
                                        &format!("rolecode:update:{id}"),
                                        "btn btn--small",
                                        "Переименовать",
                                    ),
                                    Node::button(
                                        &format!("rolecode:revoke:{id}"),
                                        "btn btn--small btn--ghost",
                                        "Отозвать",
                                    ),
                                ],
                            )
                        },
                    ],
                )
            })
            .collect();
        Node::div(
            "owner-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Одноразовые коды ролей")]),
                Node::p(
                    "muted",
                    vec![Node::text(
                        "Код показывается один раз, хранится только хеш. Регистрация с кодом выдаёт роль и сжигает код.",
                    )],
                ),
                Node::div(
                    "field",
                    vec![
                        Node::el(
                            "label",
                            vec![("for".into(), "rolecode-label".into())],
                            vec![Node::text("Метка (необязательно)")],
                        ),
                        Node::el(
                            "input",
                            vec![
                                ("id".into(), "rolecode-label".into()),
                                ("class".into(), "input".into()),
                                ("type".into(), "text".into()),
                                ("data-field".into(), "rolecode.label".into()),
                                ("data-focus-key".into(), "rolecode-label".into()),
                                ("value".into(), self.role_code_label.clone()),
                                ("placeholder".into(), "например, «для модератора»".into()),
                            ],
                            vec![],
                        ),
                    ],
                ),
                Node::div(
                    "application-actions",
                    vec![
                        Node::button(
                            "rolecode:create:cheater",
                            "btn btn--small btn--primary",
                            "Создать код cheater",
                        ),
                        Node::button(
                            "rolecode:create:admin",
                            "btn btn--small btn--primary",
                            "Создать код admin",
                        ),
                    ],
                ),
                if let Some(code) = &self.role_code_new {
                    Node::div(
                        "card rolecode-reveal",
                        vec![
                            Node::p(
                                "muted",
                                vec![Node::text("Скопируйте сейчас — повторно код не показывается:")],
                            ),
                            Node::el("code", vec![], vec![Node::text(code.clone())]),
                        ],
                    )
                } else {
                    Node::div("", vec![])
                },
                if rows.is_empty() {
                    Node::p("muted", vec![Node::text("Кодов пока нет")])
                } else {
                    Node::div("applications", rows)
                },
            ],
        )
    }

    fn render_owner_rooms(&self) -> Node {
        Node::div(
            "owner-card",
            vec![
                Node::h(
                    "h2",
                    "panel-subtitle",
                    vec![Node::text("Управление комнатами")],
                ),
                Node::div(
                    "room-actions",
                    vec![
                        Node::button("ghost.toggle", "btn btn--owner", "Ghost Spectate"),
                        Node::button("room.pause", "btn btn--small", "World Pause"),
                        Node::button("room.resume", "btn btn--small", "World Resume"),
                    ],
                ),
            ],
        )
    }

    fn render_owner_world(&self) -> Node {
        Node::div(
            "owner-card",
            vec![
                Node::h("h2", "panel-subtitle", vec![Node::text("Состояние мира")]),
                Node::div(
                    "world-state",
                    vec![Node::span(
                        "chip",
                        vec![Node::text(if self.world_paused {
                            "мир на паузе"
                        } else {
                            "мир идёт"
                        })],
                    )],
                ),
                Node::div(
                    "room-actions",
                    vec![
                        Node::button("world.pause", "btn btn--small", "Приостановить всё"),
                        Node::button("world.resume", "btn btn--small", "Продолжить всё"),
                    ],
                ),
            ],
        )
    }

    // ── Toasts ──────────────────────────────────────────────

    /// Toast stack (`aria-live="polite"`).
    pub fn render_toasts(&self) -> Node {
        let items: Vec<Node> = self
            .toasts
            .iter()
            .map(|toast| {
                Node::el(
                    "div",
                    vec![
                        ("class".into(), format!("toast toast--{}", toast.tone)),
                        ("role".into(), "status".into()),
                    ],
                    vec![
                        Node::span("toast-text", vec![Node::text(toast.text.clone())]),
                        Node::el(
                            "button",
                            vec![
                                ("type".into(), "button".into()),
                                ("class".into(), "toast-close".into()),
                                ("data-action".into(), "toast.clear".into()),
                                ("aria-label".into(), "Закрыть уведомление".into()),
                            ],
                            vec![Node::text("×")],
                        ),
                    ],
                )
            })
            .collect();
        Node::el(
            "div",
            vec![
                ("class".into(), "toasts".into()),
                ("aria-live".into(), "polite".into()),
            ],
            items,
        )
    }
}

fn category_label(category: Category) -> &'static str {
    match category {
        Category::Attack => "Атака",
        Category::Defense => "Защита",
        Category::Manipulation => "Манипуляция",
        Category::Information => "Информация",
        Category::Utility => "Утилита",
    }
}

/// Inline SVG for a power, from the bundled icon set (never a network request).
fn icon_for(power: Power) -> &'static str {
    crate::POWER_ICONS
        .iter()
        .find(|(id, _)| *id == power.as_str())
        .map(|(_, svg)| *svg)
        .unwrap_or(ICON_UNKNOWN)
}

/// Available sound files, for the settings screen and the host bridge.
pub fn sound_manifest() -> Vec<(&'static str, String)> {
    Sound::ALL
        .iter()
        .map(|sound| (sound.as_str(), format!("/sounds/{}.ogg", sound.as_str())))
        .collect()
}

const BRAND_MARK: &str = r##"<svg class="brand-mark" viewBox="0 0 28 28" width="28" height="28" aria-hidden="true"><defs><linearGradient id="fbg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7c5cff"/><stop offset="1" stop-color="#22d3ee"/></linearGradient></defs><path d="M14 2.5 25 8.5v11L14 25.5 3 19.5v-11L14 2.5Z" fill="none" stroke="url(#fbg)" stroke-width="1.8"/><circle cx="14" cy="14" r="4" fill="url(#fbg)"/></svg>"##;

const ICON_SOUND_ON: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M4 9.5v5h3.2L12 19V5L7.2 9.5H4Z"/><path d="M15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a7.6 7.6 0 0 1 0 11"/></svg>"#;

const ICON_SOUND_OFF: &str = r#"<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M4 9.5v5h3.2L12 19V5L7.2 9.5H4Z"/><path d="M16 10l4 4M20 10l-4 4"/></svg>"#;

const ICON_UNKNOWN: &str = r#"<svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6v.4"/><circle cx="12" cy="17" r=".9" fill="currentColor" stroke="none"/></svg>"#;

/// Human title for a bot difficulty, as the server spells it.
fn bot_difficulty_title(raw: &str) -> &'static str {
    match raw {
        "easy" => "лёгкий",
        "medium" => "средний",
        "hard" => "сложный",
        "expert" => "эксперт",
        // An unknown level is still shown as a bot, never as a human.
        _ => "бот",
    }
}

impl Ui {
    /// Title of the difficulty the "add" button will use.
    fn bot_difficulty_title(&self) -> &'static str {
        bot_difficulty_title(&self.bot_difficulty)
    }
}
