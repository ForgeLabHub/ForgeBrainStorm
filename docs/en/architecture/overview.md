# Product architecture

The current system is one Rust process, `crates/app`, and the WASM client in
`crates/frontend`. The legacy stack (`crates/server`, `frontend/`, Flask `app/`)
stays in the tree but is not part of the build; it is described in
[system-context.md](system-context.md) and [rust-backend.md](../../rust-backend.md).

## Processes

```
browser
  │  HTTP /api/*, /app.css, /boot.js, /wasm/*
  ▼
crates/app (std HTTP + WebSocket) :8787
  ├── crates/game       quiz and UNO
  ├── crates/powers     abilities
  ├── crates/permissions Tier / Capability
  ├── crates/operator   AI operator, approvals, MCP
  ├── crates/proto      ENDPOINTS and permissions
  ├── crates/json       Value, JSON store
  └── crates/frontend   SSR markup + WASM
        │
        └── var/forgebrain.json (schema 10)
```

There is no PostgreSQL, Redis, Node, or third-party crate. One process serves
both the API and the client; state survives a restart through the JSON file.

## Layers

| Layer | Directory | Responsibility |
|---|---|---|
| Rules | `crates/game` | `Mode`, `Session`, `UnoState`; no I/O |
| Application | `crates/app` | HTTP/WS, sessions, CSRF, rooms, API |
| Client | `crates/frontend` | routes, SSR, WASM, event handling |
| Permissions | `crates/permissions`, `crates/proto` | tier, capability, endpoint table |
| Infrastructure | `crates/json` | JSON, passwords, atomic storage |

Rule: the domain does not know about HTTP; `app` does not recalculate rules but
calls `game`. Private data (UNO hand, quiz options) never goes into a broadcast;
it is sent only to the viewer.

## Game state

- Quiz and UNO rooms live in process memory; UNO changes are mirrored into
  `store.uno_rooms`, and finished matches into `store.uno_matches`.
- The timer, answer intake, turn order, and scoring are server-side.
- The client renders `question_emitted`, `timer_update`, `question_result`,
  `game_over`, and `/api/uno/*` responses.
- `game_over` is the only source of quiz results.

## Roles and access

`Tier`: `player`, `cheater`, `admin`, `owner`. `Capability` is checked in the
dispatcher before the handler using `forgebrain_proto::ENDPOINTS`. Registration
with a code grants the role immediately; role applications go through `pending`
and are reviewed in Owner Control Center. See [runtime.md](../runtime.md).

## Frontend

| Path | Screen |
|---|---|
| `/` | landing and login |
| `/lobby`, `/room/:code` | quiz |
| `/uno`, `/uno/:code` | UNO: lobby and table |
| `/leaderboard`, `/profile`, `/settings` | rating, profile, settings |
| `/admin/:section`, `/owner/:tab` | staff panel and Owner Control Center |

`crates/frontend/src/views.rs` builds SSR markup, `uno.rs` builds the UNO table,
`abi.rs` is the JS/WASM bridge, and `boot.js` hydrates and calls the API.

## Configuration and secrets

`FORGEBRAIN_DATA`, `FORGEBRAIN_PORT`, `FORGEBRAIN_ROOT`,
`FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`. The
owner is created once; changing the variable later does not change the existing
password. Secrets live only in the environment, see
[security/secrets.md](../security/secrets.md).

## Verification

```bash
make verify                 # fmt + clippy -D warnings + tests + docs-check
./tools/dev/build_web.sh    # wasm client
python3 tools/smoke_core.py --base http://localhost:8787
```
