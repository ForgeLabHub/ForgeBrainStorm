# Соглашения API

Актуальный рантайм — `crates/app`; таблица маршрутов и прав —
`forgebrain_proto::ENDPOINTS`. Legacy-разделы про Flask/Socket.IO к текущему
продукту не относятся.

## Правила

| Правило | Деталь |
|---|---|
| Формат | JSON для `/api/*`, HTML/WASM для страниц |
| Живость | `GET /api/health`, `GET /api/version` |
| Аутентификация | HttpOnly cookie `fb_session` |
| CSRF | `GET /api/csrf` → cookie `fb_csrf` + JSON `{csrf}`; мутации шлют `X-CSRF-Token` |
| Права | `Capability` из `ENDPOINTS`, проверяется до handler'а |
| Ошибки | `{ "error": { "code", "message" } }` + HTTP-статус |
| Ограничения | числа проверяются и зажимаются на сервере |
| Секреты | только окружение; в ответах и логах их нет |

## Группы маршрутов

- `/api/auth/*`, `/api/me`, `/api/csrf` — аккаунт и сессия.
- `/api/rooms*`, `/api/rooms/bots*` — викторина.
- `/api/uno/rooms*` — UNO, см. [uno.md](../uno.md).
- `/api/applications*`, `/api/owner/applications*` — заявки на роли.
- `/api/owner/roles/*` — выдача и отзыв ролей.
- `/api/admin/*` — админка.
- `/api/owner/*` — Owner Control Center, ИИ-оператор, код, Ghost, мир.
- `/api/mcp` — JSON-RPC для оператора.

Точный список с методами и capability — `forgebrain_proto::ENDPOINTS`
(`crates/proto/src/lib.rs`). Клиент не должен знать больше, чем этот список.

## Ошибки

| Код | Когда |
|---|---|
| `400` | невалидное тело, неизвестное действие, недопустимый ход |
| `401` | нет сессии |
| `403` | нет capability, CSRF, чужая комната |
| `404` | комната/стол не найдены |
| `409` | конфликт состояния (не ваш ход, матч уже идёт, стол занят) |
| `429` | rate limit (если включён) |

## Как менять API

1. Добавить `Endpoint` в `ENDPOINTS` с capability.
2. Добавить handler и смонтировать его в `build_router`.
3. Обновить клиент и тест в `crates/app/src/api/tests.rs`.
4. Обновить документацию и `docs/verification/matrix.md`, если появилось новое
   утверждение.
