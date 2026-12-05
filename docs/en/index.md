# ForgeBrainStorm documentation

Entry point. The current runtime is `crates/app` + `crates/frontend`; the legacy
stack is described separately and is not part of the build.

| Question | Document |
| --- | --- |
| Run it from scratch | [../../BUILD.md](../../BUILD.md) |
| What works and how to play | [../../README.md](../../README.md) |
| Current runtime, roles, run | [runtime.md](runtime.md) |
| UNO rules, API, storage | [uno.md](uno.md) |
| Quiz modes and formulas | [game-modes.md](game-modes.md) |
| Product architecture | [architecture/overview.md](architecture/overview.md) |
| JSON store and migrations | [database/storage.md](database/storage.md) |
| API conventions | [api/conventions.md](api/conventions.md) |
| Secrets | [security/secrets.md](security/secrets.md) |
| Evidence that it works | [verification/matrix.md](verification/matrix.md) |
| Deployment | [operations/deployment.md](operations/deployment.md) |
| Observability | [operations/monitoring.md](operations/monitoring.md) |
| Plans and changes | [../../ROADMAP.md](../../ROADMAP.md), [../../CHANGELOG.md](../../CHANGELOG.md) |
| Legacy Flask / old Rust | [architecture/system-context.md](architecture/system-context.md), [../../docs/rust-backend.md](../../docs/rust-backend.md) |

## What is current

- `crates/app` — HTTP/WS server, sessions, CSRF, rooms, API.
- `crates/game` — quiz and UNO rules.
- `crates/frontend` — SSR markup and WASM client.
- `crates/powers`, `permissions`, `operator`, `proto`, `json` — abilities,
  permissions, AI operator, contracts, and storage.
- `var/forgebrain.json` — the only state (schema 10, atomic writes).

`crates/server`, `frontend/`, `app/`, `templates/`, `static/`, `run.py` are
**legacy**. Documents about them are kept as history; do not use them as
instructions for the current product.

## Rules

1. A claim without a check is a promise. See [verification/matrix.md](verification/matrix.md).
2. A new module without a specification based on
   [modules/module-template.md](modules/module-template.md) is not ready
   (`make docs-check`).
3. Secrets come only from the environment; checked by `gitleaks` and `make doctor`.
4. Documentation must match the code; a mismatch is a bug.

## Development

- `make verify` — fmt, clippy `-D warnings`, tests, docs-check.
- `./tools/dev/build_web.sh` — WASM client.
- `python3 tools/smoke_core.py --base http://localhost:8787` — live scenario.
