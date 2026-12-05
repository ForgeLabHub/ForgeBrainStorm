# Документация ForgeBrainStorm

Точка входа. Актуальный рантайм — `crates/app` + `crates/frontend`; legacy-стек
описан отдельно и в сборку не входит.

| Вопрос | Документ |
| --- | --- |
| Запустить с нуля | [../BUILD.md](../BUILD.md) |
| Что уже работает и как играть | [../README.md](../README.md) |
| Актуальный рантайм, роли, запуск | [runtime.md](runtime.md) |
| Правила UNO, API, хранение | [uno.md](uno.md) |
| Режимы викторины и формулы | [game-modes.md](game-modes.md) |
| Устройство продукта | [architecture/overview.md](architecture/overview.md) |
| JSON-store и миграции | [database/storage.md](database/storage.md) |
| Соглашения API | [api/conventions.md](api/conventions.md) |
| Секреты | [security/secrets.md](security/secrets.md) |
| Чем доказано, что работает | [verification/matrix.md](verification/matrix.md) |
| Развёртывание | [operations/deployment.md](operations/deployment.md) |
| Наблюдаемость | [operations/monitoring.md](operations/monitoring.md) |
| Планы и изменения | [../ROADMAP.md](../ROADMAP.md), [../CHANGELOG.md](../CHANGELOG.md) |
| Legacy Flask / старый Rust | [architecture/system-context.md](architecture/system-context.md), [rust-backend.md](rust-backend.md) |

## Что актуально

- `crates/app` — HTTP/WS сервер, сессии, CSRF, комнаты, API.
- `crates/game` — правила викторины и UNO.
- `crates/frontend` — SSR-разметка и WASM-клиент.
- `crates/powers`, `permissions`, `operator`, `proto`, `json` — способности,
  права, ИИ-оператор, контракты и хранилище.
- `var/forgebrain.json` — единственное состояние (schema 10, атомарная запись).

`crates/server`, `frontend/`, `app/`, `templates/`, `static/`, `run.py` —
**legacy**. Документы про них сохранены как история; не используйте их как
инструкцию по текущему продукту.

## Правила

1. Утверждение без проверки — обещание. См. [verification/matrix.md](verification/matrix.md).
2. Новый модуль без спецификации по [modules/module-template.md](modules/module-template.md)
   не считается готовым (`make docs-check`).
3. Секреты — только через окружение; проверяется `gitleaks` и `make doctor`.
4. Документация должна совпадать с кодом; расхождение считается багом.

## Разработка

- `make verify` — fmt, clippy `-D warnings`, тесты, docs-check.
- `./tools/dev/build_web.sh` — WASM-клиент.
- `python3 tools/smoke_core.py --base http://localhost:8787` — живой сценарий.
