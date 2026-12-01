# 🧠 BrainStorm — Мозговой Штурм

**Realtime AI quiz platform: pick a topic, the model writes the questions, friends join by code and play.**
**Платформа викторин в реальном времени: тема — любая, вопросы пишет ИИ, друзья подключаются по коду комнаты.**

<p>
  <a href="docs/index.md"><img alt="docs" src="https://img.shields.io/badge/docs-полная%20документация-blue"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.89%2B-000000?logo=rust">
  <img alt="SvelteKit" src="https://img.shields.io/badge/SvelteKit-5-FF3E00?logo=svelte">
  <img alt="PostgreSQL" src="https://img.shields.io/badge/PostgreSQL-16%2B-4169E1?logo=postgresql">
  <a href="LICENSE"><img alt="license" src="https://img.shields.io/badge/license-MIT-green"></a>
</p>

---

## Что это / What it is

Хост выбирает тему, сложность и режим — бэкенд генерирует вопросы через ИИ
(OpenRouter по умолчанию, офлайн-банк как резерв), создаёт комнату с
шестизначным кодом. Игроки заходят по коду, отвечают одновременно, очки идут в
рейтинг, XP и историю игр.

The host picks a topic, difficulty and mode; the backend asks an LLM for the
questions (OpenRouter by default, offline bank as fallback) and opens a room with
a six-character code. Players join, answer in parallel, and results land in the
leaderboard, XP and game history.

## Режимы игры / Game modes

| Режим | Код | Правила |
|---|---|---|
| 🎯 Классика | `classic` | Верный ответ — 100 очков, без жизней |
| ⚔️ Каждый за себя | `ffa` | Очки зависят от скорости: 40 на последней секунде … 100 мгновенно |
| ❤️ На выживание | `lives` | 3 жизни, ошибка отнимает одну, последний выживший заканчивает раунд |
| ⚡ Блиц | `blitz` | Таймер фиксирован на 10 с, серия верных ответов даёт до ×2 очков |
| 👥 Команды | `team` | Игроки рассаживаются в «Синие» и «Красные», побеждает сумма очков команды |
| 🎓 Тренировка | `sandbox` | Без жизней и без записи в рейтинг — просто попробовать |
| 🤝 Кооператив | `coop` | Одна общая сторона: очки всех игроков складываются в общую копилку |
| 📺 Своя Игра | `svoyaigra` | Таймер 15 с, очки 60…100 растут с ответом |
| 💀 Внезапная смерть | `sudden` | Одна жизнь, 20 с, ошибка выбивает, верный ответ 120…200 |
| 🏃 Марафон | `marathon` | Ровно 30 вопросов по 20 с, очки 50…100 растут с серией |

Полные правила, формулы очков и краевые случаи — [docs/game-modes.md](docs/game-modes.md).

## Возможности / Features

- **Комнаты в реальном времени** — WebSocket, общий таймер, мгновенные результаты и таблица лидеров.
- **Десять режимов** — от классики до кооператива, внезапной смерти и марафона ([docs/game-modes.md](docs/game-modes.md)).
- **Усиления** — двойные очки, заморозка таймера, удаление двух вариантов; рука приходит только владельцу.
- **Роли** — `player`, `cheater` (приватные способности в игре) и `admin` (панель управления); права проверяет сервер.
- **ИИ-провайдеры** — маршрутизатор с приоритетами, переключение из админки, кэш вопросов.
- **Аккаунты и прогресс** — регистрация, уровни по XP, монеты, история игр, рейтинг.
- **Админка** — статистика, пользователи и роли, баны, комнаты, рассылка, ИИ-провайдер, аудит-лог.
- **Тёмный «glass» UI** — Svelte 5 runes, Tailwind, адаптив от телефона до проектора.

## Архитектура / Architecture

```
frontend/ (SvelteKit, adapter-node)      crates/server/ (axum + tokio)
┌───────────────────────────┐   /api, /ws   ┌──────────────────────────────┐
│ /                landing   │ ───────────▶ │ routes/   HTTP (auth, rooms, │
│ /auth/login|register       │              │           ai, leaderboard…)   │
│ /lobby  /room/create       │              │ ws/       игровой цикл       │
│ /room/[code]  /profile     │ ◀─────────── │ domain/   правила без I/O    │
│ /leaderboard  /admin       │              │                              │
│ /settings  /rules          │   события    │ services/ AI, БД, кэш        │
└───────────────────────────┘              └──────────────┬───────────────┘
                                                          │ sqlx
                                                   PostgreSQL 16+
```

- Слои и правила зависимостей: [docs/rust-backend.md](docs/rust-backend.md).
- Модули: [docs/modules/](docs/modules/), контекст системы: [docs/architecture/system-context.md](docs/architecture/system-context.md).
- Схема БД: [docs/database/storage.md](docs/database/storage.md).

## Новый рантайм: без базы и без внешних крейтов

`crates/app` — это сервер, который не зависит ни от одного стороннего крейта:
JSON, пароли, HTTP, WebSocket, игра и веб-клиент написаны на std. Он не требует
PostgreSQL, Node или ключей ИИ, и он же отдаёт браузеру сам клиент.

```bash
./tools/dev/build_web.sh                       # wasm-клиент -> web/wasm/
cargo run -p forgebrain-app                    # http://localhost:8787
```

При первом запуске печатается сгенерированный пароль владельца (или берите
`FORGEBRAIN_OWNER_PASSWORD`); дальше в `var/forgebrain.json` лежит только хеш.
Проверка живого сервера — `python3 tools/smoke_core.py --base http://localhost:8787`.

Крейты: `json`, `permissions`, `powers`, `operator`, `game`, `proto`, `frontend`
(wasm), `app` (сервер). Разделы ниже описывают прежний стек на Flask +
SvelteKit + PostgreSQL: он остаётся в дереве, но рантаймом больше не является.

## Быстрый старт / Quick start (прежний стек)

Нужны: Rust 1.89+ (пин — `rust-toolchain.toml`), Node 20+, PostgreSQL 16+.

```bash
# 1. База
createdb brainstorm

# 2. Бэкенд (миграции применяются при старте)
BRAINSTORM_DATABASE_URL=postgres://brainstorm:brainstorm@localhost:5432/brainstorm \
OPENROUTER_API_KEY=sk-or-... \
cargo run -p brainstorm        # http://localhost:5000

# 3. Фронтенд
cd frontend
npm install
npm run dev                    # http://localhost:5173, /api и /ws проксируются на :5000
```

Без ключа ИИ приложение остаётся работоспособным: маршрутизатор уходит на
офлайн-банк вопросов, партии идут, в логах будет `no provider available`.

Проверка, что всё живо:

```bash
curl -s localhost:5000/readyz                 # {"status":"ready"}
(cd frontend && npx svelte-check --tsconfig ./tsconfig.json)
cargo test --workspace
python scripts/smoke.py                       # регистрация → комната → партия → рейтинг
python scripts/e2e-modes.py                   # партии по WS: режимы, команды, блиц, тренировка
```

### Поднять всё одной командой / One-command restore

`scripts/up.sh` возвращает окружение из любого состояния — свежий контейнер,
убитый процесс, устаревшая сборка:

```bash
./scripts/up.sh
```

Скрипт ставит пиннутый тулчейн в `.toolchain/` (если его нет), создаёт `.env` из
`.env.example`, пересобирает бэкенд только когда исходники новее бинарника,
запускает API и dev-сервер отдельно от терминала (`setsid`) и ждёт `/readyz`.
Повторный запуск безопасен — он сначала останавливает предыдущие процессы.

Что переживает перезапуск: код и `.env` в рабочей копии, данные — в PostgreSQL
(Supabase), схема применяется миграциями при старте. В `.run/logs/` лежат
`server.log` и `frontend.log`.

### Docker

```bash
docker compose -f deploy/docker-compose.prod.yml up -d --build   # Postgres + backend + frontend + Caddy
```

Локальный стек с БД и Redis: `docker compose up`. Переменные
и требования — [BUILD.md](BUILD.md), продакшен — [docs/operations/deployment.md](docs/operations/deployment.md).

## Переменные окружения / Environment

| Переменная | Назначение | По умолчанию |
|---|---|---|
| `BRAINSTORM_DATABASE_URL` | строка подключения PostgreSQL | `postgres://brainstorm:brainstorm@localhost:5432/brainstorm` |
| `BRAINSTORM_SECRET_KEY` | подпись сессий, ≥ 32 байт в продакшене | dev-значение из `crates/server/config/default.toml` |
| `BRAINSTORM_LISTEN` | адрес прослушивания | `0.0.0.0:5000` |
| `BRAINSTORM_CORS_ORIGINS` | JSON-массив разрешённых origin | `["http://localhost:5173"]` |
| `BRAINSTORM_SESSION_COOKIE_SECURE` | cookie только по HTTPS | `false` |
| `OPENROUTER_API_KEY` | ключ OpenRouter (провайдер по умолчанию) | — |
| `OPENAI_API_KEY`, `GIGACHAT_CREDENTIALS` | альтернативные провайдеры | — |
| `RUST_LOG` | фильтр логов tracing | `brainstorm=info` |
| `ROOM_LOOKUP_RATE_LIMIT` | запросов `GET /api/rooms/:code` на клиента за окно | `30` |

Скрытые роли (`cheater`, `admin`, `owner`) больше не выдаются при регистрации:
ни паролем-кодом, ни ником, ни полем запроса. Регистрация всегда создаёт
`player`, а роль назначает владелец через `POST /api/admin/users/role` (или
оператор с доступом к базе — см. [docs/roles.md](docs/roles.md)).

Все значения из `crates/server/config/default.toml` переопределяются префиксом
`BRAINSTORM_`. Секреты в репозиторий не попадают: см. [docs/security/secrets.md](docs/security/secrets.md).

## API и WebSocket

| Метод | Путь | Что делает |
|---|---|---|
| `POST` | `/api/auth/register`, `/api/auth/login`, `/api/auth/logout` | аккаунт и сессия (cookie `brainstorm_session`) |
| `GET` | `/api/auth/me` | профиль: XP, уровень, монеты, игры, очки |
| `GET` | `/api/rooms` | живые комнаты |
| `POST` | `/api/rooms` | создать комнату (тема, режим, сложность, число вопросов) |
| `GET` | `/api/rooms/:code` | снимок комнаты (нужна сессия; скрытые комнаты отдают только код и число игроков) |
| `GET` | `/api/leaderboard/top`, `/api/leaderboard/rank/:username` | рейтинг |
| `GET` | `/api/profile/games` | история игр |
| `POST` | `/api/ai/generate` | сгенерировать вопросы (публичный) |
| `GET`/`POST` | `/api/admin/*` | админка: статистика, пользователи и роли, баны, комнаты, рассылка, ИИ-провайдер, кэш, аудит (нужна роль `admin`) |

WebSocket `/ws`, сообщения `{ "type": ..., "data": {...} }`:

| Клиент → сервер | Сервер → клиент |
|---|---|
| `join_room {code}` | `room_joined`, `players_updated`, `player_joined`, `player_left` |
| `start_game {}` (хост) | `game_preparing`, `game_started`, `question_emitted` |
| `submit_answer {answer_index}` | `question_result`, `eliminated`, `game_over` |
| `use_power_up {power_up}` | `power_ups`, `options_hidden`, `power_up_used`, `timer_update` |
| `cheat_power {power, target?, payload?}` (только роль `cheater`) | `cheat_state`, `cheat_reveal`, `cheat_used`, `cheat_armed`, `options_shuffled`, `effect_applied`, `decoy` |

## Роли

| Роль | Как получить | Что даёт |
|---|---|---|
| `player` | обычная регистрация (пароль от 12 символов) | игра и рейтинг |
| `cheater` | назначает владелец (`/api/admin/users/role`) | 24 приватные способности с бюджетом и кулдауном (см. [docs/cheat-powers.md](docs/cheat-powers.md)) |
| `admin` | назначает владелец | панель `/admin` и весь `/api/admin/*` |
| `owner` | только владелец или оператор с доступом к базе | консоль владельца, выдача ролей |

Роль хранится в `users.role` и приходит в `register`/`login`/`me`. Подробности —
[docs/roles.md](docs/roles.md) и [docs/rust-backend.md](docs/rust-backend.md).

Подробности протокола — [docs/api/conventions.md](docs/api/conventions.md) и [docs/modules/realtime.md](docs/modules/realtime.md).

## Тесты и качество / Tests

```bash
make agent-verify             # rustfmt --check, cargo check, clippy -D warnings, cargo test
make frontend-check           # svelte-check (0 ошибок) + production build
make docs-check               # обязательные документы, ссылки, полнота спецификаций
python scripts/e2e-modes.py   # живая проверка режимов через HTTP + WebSocket
```

Что именно доказано каким тестом — [docs/verification/matrix.md](docs/verification/matrix.md).

## Структура репозитория

| Путь | Что это |
|---|---|
| `crates/server/` | бэкенд: axum, tokio, sqlx, WebSocket-игровой цикл, ИИ-провайдеры, миграции |
| `frontend/` | SvelteKit-приложение (Svelte 5 runes, Tailwind) |
| `deploy/` | production-стек: PostgreSQL + backend + frontend + Caddy |
| `docs/` | архитектура, API, БД, эксплуатация, безопасность, верификация |
| `scripts/` | `docs-check`, `ws-check`, `e2e-modes`, вспомогательные скрипты |
| `crates/server/experimental/` | прототипы из веток `arena/*` (RAG, DDA, Redis pub/sub, альтернативный WS-цикл) — **не в сборке**, см. [README](crates/server/experimental/README.md) |
| `app/`, `templates/`, `static/`, `run.py` | **legacy**: прежний Flask + Socket.IO монолит, продуктом не используется; живёт только ради старого деплоя |

## Документация

- [docs/index.md](docs/index.md) — карта документов.
- [docs/rust-backend.md](docs/rust-backend.md) — слои, домен, расширение.
- [docs/game-modes.md](docs/game-modes.md) — режимы и формулы очков.
- [BUILD.md](BUILD.md) — сборка с нуля, [DEPLOY.md](DEPLOY.md) — развёртывание.
- [ROADMAP.md](ROADMAP.md) — планы, [CHANGELOG.md](CHANGELOG.md) — история изменений.
- [CONTRIBUTING.md](CONTRIBUTING.md) — правила контрибуции, [AGENTS.md](AGENTS.md) — правила для ИИ-агентов.

## Лицензия

MIT — см. [LICENSE](LICENSE).
