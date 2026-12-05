# Changelog

All notable changes to BrainStorm are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 2026-12-05 — UNO, интеграция ролей и актуализация документации

### Added
- Одноразовые коды ролей: `GET|POST /api/owner/rolecodes`,
  `POST /api/owner/rolecodes/revoke|update`; код показывается один раз,
  хранится только хеш, повторная регистрация с ним отклоняется.
- Заявка указывает желаемую роль (`cheater` или `admin`); одобрение выдаёт
  именно её. Профиль игрока содержит форму заявки, Owner-панель — кнопки
  одобрения/отклонения.
- Второй игровой режим UNO: движок на 108 карт (`crates/game/src/uno.rs`),
  комнаты 2–10 игроков, HTTP API `/api/uno/rooms*`, WASM-интерфейс `/uno` и
  `/uno/:code`, стили карт и стола.
- Живые столы UNO зеркалируются в `store.uno_rooms` и восстанавливаются после
  рестарта; завершённые партии — в `store.uno_matches`.
- Документация: `docs/uno.md`, `docs/runtime.md`; обновлены README,
  архитектура, режимы, API, JSON-store и changelog.

### Changed
- JSON-store schema 10: таблица `role_codes` и поле `requested_role` в заявках;
  документ schema 8/9 мигрирует без потери строк.
- `smoke_core.py` проверяет актуальное правило «один стол на присутствующего
  хоста»: брошенный стол не блокирует создание нового, а сидящий хост — блокирует.
- README и docs/index.md описывают актуальный рантайм `crates/app`, а legacy
  Flask/SvelteKit/PostgreSQL вынесены в явный раздел «Legacy».

### Fixed
- Рестарт UNO-партии сразу запускает новую, если игроков достаточно.
- Верхняя карта UNO больше не приглушается как неиграбельная.
- Брошенный стол UNO закрывается по бездействию и больше не занимает слот
  навсегда.
- Живой WebSocket перепроверяет сессию перед каждой отправкой: бан или отзыв
  закрывает даже простаивающее соединение.
- Индекс принудительной карты (`must_play`) больше не раскрывается другим
  игрокам; рестарт UNO разрешён только после завершённого матча.
- Переход в UNO из бокового меню сразу загружает список столов, а вход в стол
  по кнопке «Сесть» или по коду открывает игровой экран, а не оставляет в лобби.
- Рантайм-состояние `var/` (хеши паролей, сессии, руки UNO) добавлено в
  `.gitignore`.

## 2026-11-29 — main собрана из всех веток

- `main` теперь содержит всё: hardening (rate limiting, передача хоста, закрытие комнат,
  предупреждение о провайдерах), банк вопросов, дизайн-систему, крейты `domain`/`protocol`/
  `storage`/`ai` и sandbox lifecycle manager.
- Сборка `main` починина: `FromRow` в storage-моделях, дубликат `base64` в манифесте сервера,
  `uuid` и документация в `forgebrain-ai`, ре-экспорт типов `sandbox`, `Clone` у `ValidationError`,
  сравнение `Environment` вместо строки, четыре ошибки `svelte-check` в дизайн-системе.
- Watchdog больше не держит write-блокировку на весь цикл — `/sandbox/watchdog` не зависает.
- CSRF переписан на рабочий double-submit: `GET /api/csrf` выдаёт cookie, SPA шлёт `X-CSRF-Token`,
  неаутентифицированные вызовы не блокируются. Раньше middleware отклонял все POST (403).
- `scripts/up.sh` поднимает окружение с нуля, `scripts/smoke.py` проверяет HTTP+WS сквозь весь флоу.

## [Unreleased]

### Added
- Persistent question bank (`question_bank`, migration `20240101000004`). Live games used to
  bypass the AI cache and wait 7-15 s for the provider on every start; generated questions are
  now stored per topic/difficulty/option-count and served least-recently-used first. A repeat
  topic starts in ~0.3 s instead of ~8 s, and repeats stay rare until a topic's pool is used up.

### Changed
- Expanded the Flask offline question bank with 16 new questions. Reduced-choice
  rounds now retain the correct answer instead of grading a distractor as correct.
- The Rust backend is a Cargo workspace: `rust-server/` moved to `crates/server/`
  (same crate name, `brainstorm`), shared dependencies live in the root
  `[workspace.dependencies]`, and `xtask/` adds `cargo xtask ci` — the exact
  `fmt --check` + `clippy -D warnings` + `test` gate CI runs. Build artifacts move to
  the repository-root `target/`; scripts, Makefile, Docker and compose files follow.
- The toolchain is pinned in `rust-toolchain.toml` (1.89.0) and CI verifies the pin
  instead of floating on `stable`. The previously declared `rust-version = "1.85"` was
  wrong — `Cargo.lock` already required 1.89 (`uuid 1.29.3`), so the crate could not be
  built on its stated MSRV. See `docs/adr/0001-cargo-workspace.md`.
- `docs/ARCHITECTURE.md` maps every current module to its target crate and states the
  layer rules; `.github/PULL_REQUEST_TEMPLATE.md` and issue templates encode the
  review contract (one topic per PR, tests, changelog, docs).

### Added
- Proposal system for the lobby: players propose a settings change (topic, mode,
  difficulty, question count, options, timer, AI provider), vote on it and the host
  accepts it. Values are validated before a proposal is listed, and an accepted
  proposal is broadcast to everyone as `proposal_accepted`.
- The room host picks the AI provider when creating a room (`ai_provider`), and
  `GET /api/ai/providers` lists the providers that are configured and healthy. If the
  chosen one fails, generation falls back to the automatic chain.
- Four more cheater powers: `leech` (25 points from every opponent), `blind`
  (victim cannot answer for 10 seconds — the server refuses `submit_answer`),
  `swap` (trade scores with the leader) and `hint` (two wrong options hidden for
  the cheater only). The panel shows all twelve powers with their remaining uses.
- Admin panel: room detail with live players, scores and active effects, kicking a
  player out of a room, per-room announcements, chat freeze and chat clear, a
  sessions tab with per-account session revocation, user search by role with
  pagination, and audit-log paging/filtering.
- `Player::status` on join: a reload no longer launders a mute, a curse or a blind.

### Fixed
- Bans did not touch an already-issued session: `auth_middleware` now rejects a
  session whose account has an active ban, and `POST /api/admin/ban` revokes the
  target's sessions and removes them from live rooms.
- Ban/unban keyed by username never matched, because `bans.identifier` stores the
  user id — both endpoints now resolve a nickname to an id first.
- Role changes kept the old role in the session cache until it expired; the cache
  entry is dropped on role change and on account deletion.
- A cheater power that had no effect still burned a use; the budget is refunded and
  the client is told why via `cheat_no_effect`.
- `POST /api/admin/rooms/close` left attached sockets working; the room is now
  marked closed and every further message is refused.

### Changed
- The Rust backend is a Cargo workspace: `rust-server/` moved to `crates/server/`
  (same crate name, `brainstorm`), shared dependencies live in the root
  `[workspace.dependencies]`, and `xtask/` adds `cargo xtask ci` — the exact
  `fmt --check` + `clippy -D warnings` + `test` gate CI runs. Build artifacts move to
  the repository-root `target/`; scripts, Makefile, Docker and compose files follow.
- The toolchain is pinned in `rust-toolchain.toml` (1.89.0) and CI verifies the pin
  instead of floating on `stable`. The previously declared `rust-version = "1.85"` was
  wrong — `Cargo.lock` already required 1.89 (`uuid 1.29.3`), so the crate could not be
  built on its stated MSRV. See `docs/adr/0001-cargo-workspace.md`.
- `docs/ARCHITECTURE.md` maps every current module to its target crate and states the
  layer rules; `.github/PULL_REQUEST_TEMPLATE.md` and issue templates encode the
  review contract (one topic per PR, tests, changelog, docs).

### Added
- Six game modes, driven by `domain::mode::GameMode` instead of string comparisons:
  `classic` (flat 100), `ffa` (speed-scaled 40…100), `lives` (three lives, last player
  standing ends the round), `blitz` (forced 10-second clock, streak multiplier up to ×2),
  `team` (alternating seats, team totals in `game_over`) and `sandbox` (unranked practice,
  nothing written to the leaderboard, history or XP). `POST /api/rooms` validates the mode
  and lists the accepted values in the error; legacy aliases (`survival`, `teams`,
  `practice`) still work.
- `frontend/src/lib/Icon.svelte`: stroke icons for modes, difficulties, power-ups and
  results. Emoji were the icon set before, and they disappear entirely on systems
  without a colour-emoji font (the room then showed empty boxes instead of «Правильно!»).
- Dev proxy also forwards `/health` and `/readyz`, so the probes answer on the same
  origin the browser uses.
- `scripts/e2e-modes.py`: plays real games over the HTTP + WebSocket API and asserts the
  mode rules — team seating and totals, elimination at zero lives, the forced blitz clock,
  and that a training game leaves `games_played` untouched.
- Roles on the account, not the session: a registration password can be an ordinary
  password or one of the operator-configured role codes (`SECRET_ROLE_CODES`).
  The server owns that policy, and `/admin` (players, rooms, audit log, broadcast, AI
  provider switch, question-cache flush) is closed to everyone else.
- Cheater powers over the existing WebSocket protocol: reveal the correct answer (3),
  freeze the clock for ten seconds (2), steal points from the leader (1), double your
  own score for the round (2). Every power is private to the cheater who spent it.
- Four more cheater powers, all addressed by player name and all private to the
  cheater: `mute` silences a player in chat, `jinx` zeroes their next correct answer,
  `hijack` eliminates them and moves their points to the cheater, and `rewrite`
  replaces the current question. A rejected attempt (unknown victim, wrong phase) costs
  nothing. The victim's client learns what happened, nobody learns who did it.
- In-game chat (`chat_send` → `chat_message`) with a 50-message log, trimmed text, a
  400 ms per-player throttle and `chat_empty` / `chat_too_fast` / `chat_muted` errors.
  Mute is enforced on the server, so it also applies to emoji throws.
- Emoji storms: a fixed server-side palette, `emoji` events broadcast to the room and
  optional targeting, so a client cannot inject arbitrary content.
- `tools/smoke_chat_cheat.py`: drives the real HTTP + WebSocket API with two accounts
  and asserts chat, flood control, the emoji palette, mute, jinx, rewrite and hijack
  (including that a failed attempt does not spend budget).
- Supabase works as a drop-in database: `db.rs` adds `sslmode=require` for hosted hosts
  and disables the prepared-statement cache when the URL points at the transaction
  pooler (`:6543`), which otherwise fails at the first query. `.mcp.json` wires the
  read-only Supabase MCP server; `docs/database/supabase.md` explains the rest.
- «Внезапная смерть» (`sudden`) and «Марафон» (`marathon`) are selectable in the room
  picker, so the UI finally offers all ten modes the backend knows about; the marathon
  round is locked to 30 questions of 20 seconds each.
- Prometheus metrics at `/metrics` (`brainstorm_*`): active sockets, games started per
  mode, answers by correctness, AI generation latency per provider, HTTP duration by
  matched route, and live room count.
- `/settings` page: account summary (role, level, XP, coins) plus room defaults
  (mode, difficulty, question count, answer options, timer) that `room/create`
  pre-fills. Stored in `localStorage` via `$lib/settings`, so they survive reloads and
  work for signed-out hosts too; values are clamped to the ranges the API accepts.
- `/rules` page: every mode with its clock, lives and scoring formula, the three
  power-up cards each player is dealt, and the cheater budget — generated from the
  same numbers as `docs/game-modes.md`.
- `+error.svelte`: a styled 404/500 screen with a way back to the lobby.
- The room page no longer receives `is_cheat` in `players_updated`: the flag is private
  and leaked the cheater's identity. `cheat_state` is the only signal, and it is only
  sent to the cheater.
- The room page tells a missing code apart from a game error: the server now tags the
  WebSocket reply with `code: "room_not_found"`, and the page replaces the waiting
  screen with «Комнаты XXXX нет» instead of showing a share code for a room that never
  existed.

### Changed
- `README.md` rewritten for the stack that actually ships (Rust/axum + SvelteKit +
  PostgreSQL): modes table, verified quick start, environment reference, API/WS summary,
  and an honest note that `app/`, `templates/`, `run.py` are the legacy Flask monolith.
- `docs/game-modes.md` and `docs/rust-backend.md` added: mode formulas and edge cases,
  backend layering, WebSocket game loop and extension recipes.
- «Команды» is playable, so the «скоро» badge and the disabled radio are gone from the
  room-creation picker.

- AI questions through OpenRouter, the default provider: `OPENROUTER_API_KEY` from the
  environment (or `.env`) is picked up at boot, and the question card names the provider
  that wrote the round («ИИ · openrouter»); with no key the room falls back to the offline
  bank and says so.
- CI jobs for the newer stacks: `rust` (`cargo check --all-targets`, `cargo test`) and
  `frontend` (`npm ci`, `svelte-check`, `npm run build`). Nothing compiled them before.
- README section describing the Flask monolith, the Axum server and the SvelteKit client
  side by side, in both languages.
- Power-ups (`double_points`, `freeze_time`, `remove_two_options`): every player gets a
  three-card hand at game start, spends it over the WebSocket protocol and sees private
  events (their own hand, the two crossed-out options) that other players cannot read.
  Scoring moved to `Player::award`, so the "correct answer = 100, doubled = 200" rule is
  unit-tested instead of living in the socket handler.
- «На выживание» works: every player starts with three lives, a wrong answer costs
  one, the third knocks you out (your answers are refused and the room keeps playing
  without you), and the game ends as soon as nobody is left. The final board marks
  who fell. «Команды» is marked as coming soon instead of silently behaving like
  classic.
- «Играть снова» works: a finished room can start another game in place — scores,
  streaks, lives and hands reset, a new question set is generated, everyone stays
  connected. Only the host can do it, and only from the finished screen; a mid-game
  call is refused so the host cannot wipe a score that is still being played for.
- A room now plays exactly the number of questions the host asked for: providers
  routinely answer with ten regardless of the request, so the count is trimmed before
  the first question goes out (`fit_count`, unit-tested).
- `make ws-check` / `scripts/ws-check.py`: two browsers' worth of protocol against a running
  instance — host-only start, per-player hands, doubling, hidden options, and the fact that
  neither a hand nor another player's crossed-out options ever reach the wrong socket.
  With AI disabled it also asserts the exact scores, since then the answers are known.
- `AGENTS.md`: rules for AI agents (atomic steps, `make agent-verify` before claiming
  success, no `unwrap()`, two-strike stop rule, project map for all three stacks).
- `make agent-verify` / `rust-verify` / `frontend-check`: fmt, `cargo check`, clippy with
  `-D warnings`, tests and the frontend build as one gate; CI runs the same checks.
- Community files: `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CHANGELOG.md`.
- `rust-server`: zero compiler and clippy warnings. `AppError` and `ConfigError` keep their
  heavy payloads boxed (sqlx/figment), dead code removed, `tracing-opentelemetry` dropped.
- `rust-server` reads `config/default.toml` with `include_str!`, so the binary no longer
  silently loses `SECRET_KEY` when started outside `rust-server/`.
- Rate limiting is compiled behind the `rate-limit` feature instead of sitting unused:
  keying by `ConnectInfo` is wrong behind Caddy.
- Every branch (`arena/408d4c14-forgebrainstorm`, `arena/993c968d-forgebrainstorm`) is
  merged into `main` and deleted, so the default branch is the only one left.
- CI is one job per concern again: the duplicated `rust`/`frontend` keys made every run
  fail in under a second.

### Fixed
- Profile «Средний счёт» divides total points by games played; it used to show the
  average XP, so the number never matched the game list below it.
- A page reload no longer costs you the game: the room keeps your seat (score, streak,
  lives, elimination, hand) while it is playing or finished, and the socket replays the
  live question or the final board on reconnect. Players who dropped are shown dimmed
  with an «ОФФЛАЙН» badge and their seats are cleared when the next game starts.
- The room header shows the real mode («На выживание», «FFA» …) instead of always
  «Классика»: `room_joined` carries `mode`.
- The final screen says «Никто не дожил до конца» when survival wipes out every player
  and marks each knocked-out player in the board instead of crowning the last one.
- `./forge.sh verify` printed "локальная матрица пройдена" even when lint failed; it now
  stops at the first failing check.
- `scripts/docs-check.sh` walked `node_modules/`, so a local run reported dozens of broken
  links from third-party packages while CI (clean checkout) stayed green.
- Secret scan gate: two false positives (the RFC 6455 sample WebSocket nonce and a test
  fixture that looked like a key) turned the blocking gitleaks step red on every branch.
  Build output is now allowlisted so a local `gitleaks dir .` is usable too.
- Weak example credentials (`ADMIN_SECRET_KEY`, `CHEAT_TESTER_CODE`) in
  `.env.example` and `BUILD.md` replaced with placeholders; `1777` failed production
  validation anyway.
- README badges pointed at the upstream mirror and at a `tests.json` that does not exist.
- GitHub issue forms (bug report, feature request) and a pull request template.
- `.editorconfig` and `.gitattributes` for consistent cross-editor / cross-OS behaviour.
- Signing up with a role code was impossible from the UI: the form refused anything
  shorter than twelve characters before the server ever saw it. The client now only
  checks that the two passwords match and leaves the length rule to the API.
- The player list drew three hearts in every mode; hearts now appear only in the
  life-based modes.
- `/livez` and `/metrics` answered 404 because `Cargo.toml` declared a second
  `[[bin]]` (`brainstorm-server`) that shadowed the real binary.

## [2.0.0] — 2026-10-07

Full, from-scratch refactor into a production-ready, layered application.

### Added
- Layered architecture: `config` → `domain` → `services` → `realtime` / `http_api`,
  with cross-cutting `security`, `validation`, `errors` and `logging_setup`.
- GigaChat integration with JSON-schema structured output, a stricter system prompt,
  meta-option rejection and a built-in offline question bank as fallback.
- Accounts (XP, levels, coins, cosmetics), UGC with a moderation queue, a 12-level
  single-player campaign, achievements, leaderboard and room history.
- Six game modes (Classic, FFA, Team draft, Lives, Co-op, Svoya Igra), adaptive
  difficulty, jokers, hints and question rephrasing.
- Admin panel and tester/cheat mode with a suite of abilities; `/api/cheat/room_stats`.
- PWA (installable, offline shell), health/readiness probes and structured logging.
- Typed settings with production fail-fast validation; no hardcoded secrets.
- Dockerfile, `docker-compose.yml`, Render blueprint, GitHub Actions CI (lint + tests
  on Python 3.10–3.12 + image build).
- Test suite grown to 190 tests; documentation: bilingual `README.md`, `ROADMAP.md`.

### Fixed
- Security: removed hardcoded secret defaults; constant-time key comparison; rate limits
  on activation/auth/AI endpoints; `X-Forwarded-For` only trusted when `TRUST_PROXY=true`.
- Realtime: restored ~22 missing/misnamed client→server event handlers (chat, cheat panel,
  admin panel, restart, presentation mode); consistent `join_room` / `new_question` payloads.
- Logic: re-entrancy guard (`resolved_q`) prevents a question from being resolved twice
  (timer vs. fast answer vs. cheat skip); timer honours the host setting.
- AI: correct 0-based/1-based answer index handling, deduplication and robust JSON parsing.
- Auth: passwords upgraded to PBKDF2-HMAC-SHA256 with legacy-hash migration.

[Unreleased]: https://github.com/geff1778/Brainstorm-test/compare/v2.0.0...HEAD
[2.0.0]: https://github.com/geff1778/Brainstorm-test/releases/tag/v2.0.0
