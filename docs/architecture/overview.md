# Устройство продукта

Актуальная система — один Rust-процесс `crates/app` и WASM-клиент
`crates/frontend`. Legacy-стек (`crates/server`, `frontend/`, Flask `app/`)
остаётся в дереве, но не входит в сборку; его описание — в
[system-context.md](system-context.md) и [rust-backend.md](../rust-backend.md).

## Процессы

```
браузер
  │  HTTP /api/*, /app.css, /boot.js, /wasm/*
  ▼
crates/app (std HTTP + WebSocket) :8787
  ├── crates/game       викторина и UNO
  ├── crates/powers     способности
  ├── crates/permissions Tier / Capability
  ├── crates/operator   ИИ-оператор, approvals, MCP
  ├── crates/proto      ENDPOINTS и права
  ├── crates/json       Value, JSON-store
  └── crates/frontend   SSR-разметка + WASM
        │
        └── var/forgebrain.json (schema 10)
```

Нет PostgreSQL, Redis, Node и внешних крейтов. Один процесс отдаёт и API, и
клиент; состояние переживает рестарт через JSON-файл.

## Слои

| Слой | Каталог | Ответственность |
|---|---|---|
| Правила | `crates/game` | `Mode`, `Session`, `UnoState`; без I/O |
| Приложение | `crates/app` | HTTP/WS, сессии, CSRF, комнаты, API |
| Клиент | `crates/frontend` | маршруты, SSR, WASM, обработка событий |
| Права | `crates/permissions`, `crates/proto` | tier, capability, таблица endpoint'ов |
| Инфраструктура | `crates/json` | JSON, пароли, атомарное хранилище |

Правило: `domain` не знает про HTTP; `app` не пересчитывает правила сам, а
вызывает `game`. Приватные данные (рука UNO, варианты викторины) не попадают в
broadcast — только в ответ зрителю.

## Состояние игры

- Комнаты викторины и UNO живут в памяти процесса; изменения UNO зеркалируются
  в `store.uno_rooms`, завершённые матчи — в `store.uno_matches`.
- Таймер, приём ответа, очередь ходов и начисление очков — на сервере.
- Клиент рисует события `question_emitted`, `timer_update`,
  `question_result`, `game_over` и ответы `/api/uno/*`.
- `game_over` — единственный источник итогов викторины.

## Роли и доступ

`Tier`: `player`, `cheater`, `admin`, `owner`. `Capability` проверяется в
диспетчере до handler'а по таблице `forgebrain_proto::ENDPOINTS`. Регистрация с
кодом сразу выдаёт роль; заявки на роль проходят через `pending` и рассматриваются
в Owner Control Center. Подробнее — [runtime.md](../runtime.md).

## Фронтенд

| Путь | Экран |
|---|---|
| `/` | лендинг и вход |
| `/lobby`, `/room/:code` | викторина |
| `/uno`, `/uno/:code` | UNO: лобби и стол |
| `/leaderboard`, `/profile`, `/settings` | рейтинг, профиль, настройки |
| `/admin/:section`, `/owner/:tab` | админка и Owner Control Center |

`crates/frontend/src/views.rs` собирает SSR-разметку, `uno.rs` — стол UNO,
`abi.rs` — мост к JS/WASM, `boot.js` — гидратация и вызовы API.

## Конфигурация и секреты

`FORGEBRAIN_DATA`, `FORGEBRAIN_PORT`, `FORGEBRAIN_ROOT`,
`FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`. Владелец создаётся один раз;
смена переменной позже не меняет существующий пароль. Секреты — только в
окружении, см. [security/secrets.md](../security/secrets.md).

## Проверка

```bash
make verify                 # fmt + clippy -D warnings + tests + docs-check
./tools/dev/build_web.sh    # wasm-клиент
python3 tools/smoke_core.py --base http://localhost:8787
```
