# Матрица проверок

Актуальный рантайм — `crates/app` + `crates/frontend`. Цифры ниже получены
05.12.2026 на HEAD рабочей ветки.

| Проверка | Что доказывает | Команда | Результат |
| --- | --- | --- | --- |
| Rust workspace | fmt, check, clippy `-D warnings`, все тесты | `make verify` | 634 passed, 0 failed, 0 warnings |
| UNO-движок | колода, раздача, ходы, skip/reverse/+2/wild/+4, UNO, штрафы, 2–10 игроков, сериализация | `cargo test -p forgebrain-game uno` | 31 passed |
| UNO API | права, скрытые руки, чужие ходы, рестарт, персистентность | `cargo test -p forgebrain-app uno` | 12 passed |
| UNO frontend | разметка стола, подписи карт, «Ваш ход», рубашки | `cargo test -p forgebrain-frontend` | 78 passed |
| JSON-store | схема 8 → 10, round-trip `uno_rooms`, коды ролей, повреждённый файл | `cargo test -p forgebrain-app store` | 15 passed |
| Коды ролей | хеш, одноразовость, отзыв, повторная регистрация → 409 | `cargo test -p forgebrain-app role_code` | 5 passed |
| Заявки | запрошенная роль `admin`, одобрение выдаёт её | `cargo test -p forgebrain-app application_can_request` | 1 passed |
| Живой HTTP+WS | регистрация → комната → вопрос → ответ → чат → права | `python3 tools/smoke_core.py` | all checks passed |
| UNO live | создание, вход, старт, ход, wild, рестарт, рестарт сервера | `tools/smoke_core.py` + браузер/`persist_check.py` | passed |
| RBAC live | owner создаёт код, регистрация получает admin, повтор → 409, заявка admin одобрена | ручной HTTP-сценарий (см. отчёт) | passed |
| Документация | обязательные файлы, живые ссылки, 11 разделов модулей, PDF | `make docs-check` | согласована |
| Зависимости | RustSec-уязвимости в `Cargo.lock` | `cargo audit` | 0 уязвимостей; 2 допустимых предупреждения (`chrono` unmaintained, `pin-project-lite` yanked) |
| UNO E2E | создание, вход, старт, ход, wild, UNO, победа, реванш в браузере | ручной браузерный сценарий | passed |
| Роли E2E | код роли, регистрация, заявка, одобрение, отзыв в браузере/HTTP | ручной сценарий | passed |
| Секреты | ключи не попадают в коммиты | `gitleaks` в CI | CI |

## Что не проверяется автоматически

- Несколько реплик: состояние комнат живёт в памяти процесса; UNO-столы
  восстанавливаются из JSON, но одновременная работа двух процессов над одним
  файлом не поддерживается.
- Нагрузка и стабильность WebSocket при большом числе игроков.
- Rate limiting включён. За прокси нужен `FORGEBRAIN_TRUST_PROXY=1`, иначе все
  запросы ключуются по адресу прокси; напрямую выставленный рантайм эту
  переменную включать не должен.
- Качество вопросов, сгенерированных внешним ИИ-провайдером.
- Legacy Flask/SvelteKit/PostgreSQL: их тесты не являются проверкой актуального
  рантайма и в отчёте не учитываются.
