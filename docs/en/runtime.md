# Current runtime

The product is one Rust process without PostgreSQL, Redis, Node, or third-party
crates. State is a single JSON document; the client is WASM served by the same
process.

```
browser
  │  HTTP /api/*, /app.css, /boot.js, /wasm/*
  ▼
crates/app (std HTTP + WebSocket)
  ├── crates/game        quiz and UNO rules
  ├── crates/powers      abilities
  ├── crates/permissions roles and capabilities
  ├── crates/operator    AI operator and approvals
  ├── crates/proto       endpoint table and permissions
  ├── crates/json        JSON, passwords, storage
  └── crates/frontend    SSR + WASM client
        │
        └── var/forgebrain.json (schema 10, atomic writes)
```

## Crates

| Crate | Responsibility |
|---|---|
| `crates/app` | HTTP/WS server, sessions, CSRF, rate limit, rooms, API |
| `crates/game` | pure rules: `Mode`, `Session`, `UnoState` |
| `crates/frontend` | routes, SSR markup, WASM client |
| `crates/powers` | ability catalogue |
| `crates/permissions` | `Tier`, `Capability`, permission checks |
| `crates/operator` | AI operator, approvals, MCP |
| `crates/proto` | `ENDPOINTS`, `match_endpoint`, wire events |
| `crates/json` | `Value`, parsing, JSON store |

## Requests and security

1. `GET /api/csrf` issues the `fb_csrf` cookie and `{csrf}` JSON.
2. Mutating requests send `X-CSRF-Token` with the same value.
3. The session is an HttpOnly `fb_session` cookie; only a token hash is stored.
4. `forgebrain_proto::ENDPOINTS` is the single source of permissions: the
   dispatcher checks `Capability` before calling a handler.
5. Passwords use a salted scrypt-like hash; the owner is created once from
   `FORGEBRAIN_OWNER_CODE` (at least 12 characters).
6. Rate limiting is off by default: behind a proxy `ConnectInfo` is the proxy
   address.

## Roles and registration

- `player` is ordinary registration; `cheater` gets private abilities; `admin`
  gets the staff panel; `owner` gets Owner Control Center.
- Registration with a code (`FORGEBRAIN_OWNER_CODE`,
  `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`) grants that role at once.
  Without a code the account is a regular player.
- Role application: `POST /api/applications` with the requested role; the status
  is `pending`; `GET /api/applications/mine` lists your applications;
  `GET /api/owner/applications` and `POST /api/owner/applications/decide` let the
  owner review them.
- Grant and revoke: `POST /api/owner/roles/grant`,
  `POST /api/owner/roles/revoke`. The `owner` role is never granted here.
- Role codes are created, edited, and revoked in Owner Control Center; a one-time
  code is marked used and rejected on a second attempt.

## Owner Control Center

Routes `/owner/:tab`: `overview`, `ai`, `code`, `applications`, `rolecodes`,
`rooms`, `world`. Capabilities:

- system metrics and state (`/api/owner/system`);
- applications: approve and reject (requested role `cheater` or `admin`);
- roles: grant and revoke;
- role codes: `GET|POST /api/owner/rolecodes`,
  `POST /api/owner/rolecodes/revoke|update`; the code is shown once and only its
  hash is stored;
- rooms and Ghost Spectate (`/api/owner/ghost/enter|leave`);
- pause/resume the world, rewrite, rollback, chronicle;
- AI operator: tools, plan, call, approvals;
- code: tree, file, patch, apply, verify, checkpoint, rollback;
- audit: every action is written to `store.audit`.

## Games

- Quiz: `/lobby`, `/room/:code`; ten modes, WebSocket loop.
- UNO: `/uno`, `/uno/:code`; separate rooms and a server-side engine, see
  [uno.md](uno.md).
- Both modes share one session, one CSRF token, and one JSON store, but never
  share room state.

## Run and verify

```bash
./tools/dev/build_web.sh
cargo run -p forgebrain-app          # http://localhost:8787
python3 tools/smoke_core.py --base http://localhost:8787
make verify                          # fmt + clippy -D warnings + tests + docs-check
```

Variables: `FORGEBRAIN_DATA` (JSON file), `FORGEBRAIN_PORT`, `FORGEBRAIN_ROOT`,
`FORGEBRAIN_OWNER_CODE`, `FORGEBRAIN_ADMIN_CODE` / `FORGEBRAIN_CHEATER_CODE`.

## Legacy

`crates/server`, `frontend/`, `app/`, `templates/`, `static/`, `run.py` remain in
the tree as historical stacks and are **not part of the current build**. The
documents `rust-backend.md`, `architecture/system-context.md`, and part of
`modules/` describe them; do not use those as instructions for the current
product.
