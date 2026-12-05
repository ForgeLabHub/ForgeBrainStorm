# 🧠 ForgeBrainStorm

**Realtime AI quiz + UNO: pick a topic or a table, invite friends by code, play.**
**Платформа викторин и UNO в реальном времени: тема — любая, вопросы пишет ИИ,
друзья подключаются по коду комнаты.**

<p>
  <a href="docs/index.md"><img alt="docs" src="https://img.shields.io/badge/docs-полная%20документация-blue"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.89%2B-000000?logo=rust">
  <img alt="WASM" src="https://img.shields.io/badge/WASM-client-654FF0?logo=webassembly">
  <img alt="JSON store" src="https://img.shields.io/badge/storage-JSON%20schema%2010-4B5563">
  <a href="LICENSE"><img alt="license" src="https://img.shields.io/badge/license-MIT-green"></a>
</p>

---

## Что это / What it is

Один Rust-процесс `crates/app` отдаёт HTTP API, WebSocket и WASM-клиент.
Состояние — один JSON-документ `var/forgebrain.json` (schema 10), запись
атомарная. PostgreSQL, Redis, Node и сторонние крейты не нужны.

- **Викторина** — десять режимов, вопросы от ИИ-провайдера с офлайн-банком,
  общий таймер, усиления, рейтинг и история.
- **UNO** — полноценная многопользовательская игра на 2–10 человек: 108 карт,
  skip/reverse/+2/wild/+4, выбор цвета, UNO и штрафы, комнаты и рестарт.
- **Роли** — `player`, `cheater`, `admin`, `owner`; заявки на роль, выдача и
  отзыв, одноразовые коды.
- **Owner Control Center** — заявки, роли, комнаты, Ghost Spectate, мир,
  ИИ-оператор, код и аудит.

## Быстрый старт

```bash
./tools/dev/build_web.sh          # wasm-клиент -> web/wasm/
cargo run -p forgebrain-app       # http://localhost:8787
```

При первом запуске печатается сгенерированный пароль владельца (или берите
`FORGEBRAIN_OWNER_CODE`); в `var/forgebrain.json` лежит только хеш.
Проверка живого сервера:

```bash
python3 tools/smoke_core.py --base http://localhost:8787
```

Переменные: `FORGEBRAIN_DATA` (JSON-файл), `FORGEBRAIN_PORT`,
`FORGEBRAIN_ROOT`, `FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`.

## Режимы

### Викторина

| Режим | Код | Правила |
|---|---|---|
| 🎯 Классика | `classic` | 100 очков, без жизней |
| ❤️ На выживание | `lives` | 3 жизни, ошибка отнимает одну |
| ⚡ Блиц | `blitz` | 10 с, скорость важнее точности |
| 👥 Команды | `teams` | Две стороны, общий счёт |
| 🎯 Соло | `solo` | Каждый сам за себя |
| 🏃 Марафон | `marathon` | 25 с, повышенные очки |
| 💀 Внезапная смерть | `survival` | 3 жизни, ошибки выбивают |
| ⚔️ Дуэль | `duel` | 10 с, только быстрый ответ |
| 🤝 Кооператив | `coop` | Одна общая сторона |
| 🌪️ Хаос | `chaos` | 3 жизни, 12 с, всё сразу |

Формулы и краевые случаи — [docs/game-modes.md](docs/game-modes.md).

### UNO

108 карт, 7 на руку, четыре цвета, числа 0–9, skip, reverse, +2, wild и +4.
Правила, API, хранение и интерфейс — [docs/uno.md](docs/uno.md).

## Архитектура

```
браузер
  │  HTTP /api/*, /app.css, /boot.js, /wasm/*
  ▼
crates/app (std HTTP + WebSocket)
  ├── crates/game        викторина и UNO
  ├── crates/powers      способности
  ├── crates/permissions Tier / Capability
  ├── crates/operator    ИИ-оператор и approvals
  ├── crates/proto       ENDPOINTS и права
  ├── crates/json        Value, JSON-store
  └── crates/frontend    SSR + WASM
        │
        └── var/forgebrain.json (schema 10)
```

Подробнее — [docs/runtime.md](docs/runtime.md),
[docs/architecture/overview.md](docs/architecture/overview.md),
[docs/database/storage.md](docs/database/storage.md).

## Роли и регистрация

| Роль | Как получить | Что даёт |
|---|---|---|
| `player` | обычная регистрация (пароль ≥ 8) | игра, рейтинг, заявки |
| `cheater` | код из `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`, код Owner Control Center или заявка | приватные способности |
| `admin` | код из `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`, код Owner Control Center или выдача владельцем | панель `/admin` |
| `owner` | `FORGEBRAIN_OWNER_CODE` при первом запуске | `/owner`, управление ролями |

Заявка: `POST /api/applications` → статус `pending`; владелец одобряет или
отклоняет в `/owner/applications`. Выдача и отзыв ролей —
`POST /api/owner/roles/grant|revoke`. Коды ролей создаются, редактируются и
отзываются в Owner Control Center; одноразовый код нельзя использовать повторно.

## Owner Control Center

`/owner/overview`, `/owner/applications`, `/owner/rolecodes`, `/owner/rooms`,
`/owner/world`, `/owner/ai`, `/owner/code`. Возможности: метрики, заявки, роли,
одноразовые коды, комнаты,
Ghost Spectate, пауза/возобновление мира, rewrite/rollback, ИИ-оператор,
patch/apply/verify/checkpoint, аудит.

## API

- `GET /api/health`, `GET /api/version` — живость.
- `GET /api/csrf` — cookie + токен; мутации шлют `X-CSRF-Token`.
- `/api/auth/*`, `/api/me` — аккаунт.
- `/api/rooms*` — викторина; `/api/uno/rooms*` — UNO.
- `/api/applications*`, `/api/owner/*`, `/api/admin/*` — роли и управление.
- `/api/mcp` — JSON-RPC оператора.

Полная таблица — `forgebrain_proto::ENDPOINTS`; соглашения —
[docs/api/conventions.md](docs/api/conventions.md).

## Тесты и качество

```bash
make verify                       # fmt + clippy -D warnings + tests + docs-check
./tools/dev/build_web.sh          # wasm
python3 tools/smoke_core.py --base http://localhost:8787
cargo test -p forgebrain-game uno
cargo test -p forgebrain-app uno
cargo test -p forgebrain-frontend uno
```

Что доказано каким тестом — [docs/verification/matrix.md](docs/verification/matrix.md).

## Структура

| Путь | Что это |
|---|---|
| `crates/app/` | HTTP/WS сервер, сессии, комнаты, API |
| `crates/game/` | правила викторины и UNO |
| `crates/frontend/` | SSR + WASM-клиент |
| `crates/powers/`, `crates/permissions/`, `crates/operator/`, `crates/proto/`, `crates/json/` | способности, права, оператор, контракты, хранилище |
| `web/` | `app.css`, `boot.js`, `wasm/` |
| `docs/` | архитектура, API, UNO, хранение, эксплуатация |
| `crates/server/`, `frontend/`, `app/`, `templates/`, `static/` | **legacy**, не входит в сборку |

## Legacy

`crates/server` (axum + PostgreSQL), `frontend/` (SvelteKit) и Flask-монолит
`app/` остаются в дереве как исторический стек. Актуальный рантайм — только
`crates/app` + `crates/frontend`. Документы `docs/rust-backend.md` и
`docs/architecture/system-context.md` описывают legacy и не являются
инструкцией по текущему продукту.

## Документация

- [docs/index.md](docs/index.md) — карта документов.
- [docs/runtime.md](docs/runtime.md) — актуальный рантайм, роли, запуск.
- [docs/uno.md](docs/uno.md) — правила, API и интерфейс UNO.
- [docs/game-modes.md](docs/game-modes.md) — режимы викторины.
- [docs/database/storage.md](docs/database/storage.md) — JSON-store и миграции.
- [BUILD.md](BUILD.md) — сборка, [CHANGELOG.md](CHANGELOG.md) — история.

## Лицензия

MIT — см. [LICENSE](LICENSE).
