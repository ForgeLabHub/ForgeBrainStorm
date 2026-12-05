# Актуальный рантайм

Продукт — один Rust-процесс без PostgreSQL, Redis, Node и сторонних крейтов.
Состояние — один JSON-документ, клиент — WASM, который отдаёт тот же процесс.

```
браузер
  │  HTTP /api/*, /app.css, /boot.js, /wasm/*
  ▼
crates/app (std HTTP + WebSocket)
  ├── crates/game      правила викторины и UNO
  ├── crates/powers    способности
  ├── crates/permissions роли и capabilities
  ├── crates/operator  ИИ-оператор и approvals
  ├── crates/proto     таблица endpoint'ов и права
  ├── crates/json      JSON, пароли, хранилище
  └── crates/frontend  SSR + WASM-клиент
        │
        └── var/forgebrain.json (schema 10, атомарная запись)
```

## Крейты

| Крейт | Ответственность |
|---|---|
| `crates/app` | HTTP/WS сервер, сессии, CSRF, rate limit, комнаты, API |
| `crates/game` | чистые правила: `Mode`, `Session`, `UnoState` |
| `crates/frontend` | маршруты, SSR-разметка, WASM-клиент |
| `crates/powers` | каталог способностей |
| `crates/permissions` | `Tier`, `Capability`, проверка прав |
| `crates/operator` | ИИ-оператор, approvals, MCP |
| `crates/proto` | `ENDPOINTS`, `match_endpoint`, wire-события |
| `crates/json` | `Value`, парсинг, JSON-store |

## Запрос и безопасность

1. `GET /api/csrf` выдаёт cookie `fb_csrf` и JSON `{csrf}`.
2. Мутирующие запросы присылают `X-CSRF-Token` с тем же значением.
3. Сессия — HttpOnly cookie `fb_session`; токен хранится хешем.
4. `forgebrain_proto::ENDPOINTS` — единственный источник прав: диспетчер
   проверяет `Capability` до вызова handler'а.
5. Пароли — scrypt-подобный хеш с солью; владелец создаётся из
   `FORGEBRAIN_OWNER_CODE` (≥ 12 символов) один раз.
6. Rate limit выключен по умолчанию: за прокси `ConnectInfo` — адрес прокси.

## Роли и регистрация

- `player` — обычная регистрация; `cheater` — приватные способности;
  `admin` — панель; `owner` — Owner Control Center.
- Регистрация с кодом (`FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`) сразу
  выдаёт соответствующую роль. Без кода создаётся обычный игрок.
- Заявка на роль: `POST /api/applications` с желаемой ролью; статус `pending`;
  `GET /api/applications/mine` — своя заявка; `GET /api/owner/applications` и
  `POST /api/owner/applications/decide` — рассмотрение владельцем.
- Выдача и отзыв ролей: `POST /api/owner/roles/grant`,
  `POST /api/owner/roles/revoke`. Роль `owner` через эти вызовы не выдаётся.
- Коды ролей создаются/редактируются/отзываются в Owner Control Center;
  одноразовый код помечается использованным и повторно не принимается.

## Owner Control Center

Маршруты `/owner/:tab`: `overview`, `ai`, `code`, `applications`, `rolecodes`,
`rooms`, `world`. Возможности:

- обзор метрик и состояния системы (`/api/owner/system`);
- заявки: одобрение и отклонение (запрошенная роль `cheater` или `admin`);
- роли: выдача и отзыв;
- коды ролей: `GET|POST /api/owner/rolecodes`,
  `POST /api/owner/rolecodes/revoke|update`; код показывается один раз, в
  store лежит только хеш;
- комнаты и Ghost Spectate (`/api/owner/ghost/enter|leave`);
- пауза/возобновление мира, rewrite, rollback, chronicle;
- ИИ-оператор: tools, plan, call, approvals;
- код: дерево, файл, patch, apply, verify, checkpoint, rollback;
- аудит: каждое действие пишется в `store.audit`.

## Игры

- Викторина: `/lobby`, `/room/:code`; десять режимов, WebSocket-цикл.
- UNO: `/uno`, `/uno/:code`; отдельные комнаты и серверный движок,
  см. [uno.md](uno.md).
- Оба режима используют одну сессию, один CSRF и один JSON-store, но не
  делят состояние комнат.

## Запуск и проверка

```bash
./tools/dev/build_web.sh
cargo run -p forgebrain-app          # http://localhost:8787
python3 tools/smoke_core.py --base http://localhost:8787
make verify                          # fmt + clippy -D warnings + tests + docs-check
```

Переменные: `FORGEBRAIN_DATA` (JSON-файл), `FORGEBRAIN_PORT`, `FORGEBRAIN_ROOT`,
`FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`.

## Legacy

`crates/server`, `frontend/`, `app/`, `templates/`, `static/`, `run.py` остаются в
дереве как исторический стек и **не входят в сборку** актуального рантайма.
Документы `rust-backend.md`, `architecture/system-context.md` и часть
`modules/` описывают его; не используйте их как инструкцию по текущему продукту.
