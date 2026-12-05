# Bots: hybrid opponents

> This document is the bot specification and audit log. Its sections are
> mandatory: `scripts/docs-check.sh` checks for them.

## 1. Purpose and boundaries

A bot is a full seat at the table: it takes a room slot, scores points, appears
in the table, is affected by abilities, and can be shuffled like any player. The
one difference is visible: a bot has no socket and is **always** marked as a bot.

Bots exist for two reasons: so a person does not have to play alone, and so rooms
exercise mechanics under load. A bot **never** pretends to be a human: the "BOT"
label is shown in the player table and the panel, it does not write chat under
someone else's name, and it does not own an account.

## 2. Use cases

1. **The host fills their lobby.** They open a room, press "Bots", choose
   difficulty and count, and add them. Before the game starts the host can change
   each bot's temper, avatar, and name, and remove extras.
2. **The host lets the room fill seats.** With autofill on, the lobby fills to
   the target as people join, never above `max_players`.
3. **Staff enters someone else's room.** `Admin` and `Owner` open any room panel
   under the same contract; a regular player is refused even with the code.
4. **The game runs itself.** Bots answer from their own boards, score points, and
   are affected by abilities; when the room closes, polling stops.
5. **The match ends.** The final table shows bots as separate marked rows;
   human records are not mixed with machines.

A bot never writes chat as a human, never owns an account, never gets a role, and
never imitates a live player — the "BOT" label is always visible.

## 3. Contract

All ten actions are real server calls; nothing is computed locally.

| Action | Request |
| --- | --- |
| list, limits, difficulty and avatar sets | `GET /api/rooms/bots/list?room=CODE` |
| add bots (count, difficulty, temper, avatar, name) | `POST /api/rooms/bots/update` `action=add` |
| change difficulty/temper/name/avatar | `POST /api/rooms/bots/update` `action=configure` |
| remove one | `POST /api/rooms/bots/update` `action=remove` |
| remove all | `POST /api/rooms/bots/update` `action=remove_all` |
| enable/disable autofill | `POST /api/rooms/bots/update` `action=autofill` |
| fill the lobby to the target | `POST /api/rooms/bots/autofill` |
| compatibility: old "call bots" call | `POST /api/rooms/bots` |
| staff: bots into any room | `POST /api/admin/bots` |
| bot statistics | in the `profiles` response and the `bot_report` frame |

Server checks on every action:

* **permissions** — host of their room, `Admin` and `Owner` anywhere; a regular
  player gets `403`. The role comes from the account session, not the request
  body, and `room` is only an address, not an authority;
* **state** — a closed, locked, or finished room refuses (`409`); bots may be
  added only before the game starts;
* **limits** — the room's `max_players` and `MAX_BOTS_PER_ROOM = 20`; refusal is a
  `409` with a reason, never a silent partial add;
* **duplicates** — a name already in the room is rejected (`409`); auto-naming
  picks a free one;
* **validation** — the request is validated before changing the roster: a bad
  difficulty, temper, or avatar gives a `400` naming the field.

Every action returns the same shape (`ok`, `bots`, `seated`, `profiles`,
`autofill`, `added`, `removed`, `max_players`, `max_bots`), and changes are
broadcast in `players_updated` and `bots_changed` frames with a roster version
(`epoch`): the client drops a repeated frame with the same version.

## 4. Data

A bot profile makes its behaviour concrete (`crates/game/src/bots.rs`):

| Field | Meaning | Constraint |
| --- | --- | --- |
| `id` | stable room number | `0..MAX_BOTS_PER_ROOM` |
| `sid` | seat id, `bot:<id>` | unique in the room |
| `name` | name | 1–24 characters, unique in the room |
| `avatar` | avatar token | only from the closed `AVATARS` set |
| `difficulty` | difficulty | `easy`, `medium`, `hard`, `expert` |
| `temper` | temper | `calm`, `fast`, `analyst`, `risky`, `versatile` |
| `skill` | nominal accuracy, % | from difficulty and temper, `10..=95` |
| `hesitation` | share of the timer before answering, % | `8..=95` |
| `wins` / `losses` / `matches` | match statistics | accumulated |
| `accuracy` | mean answer accuracy | computed |
| `mean_wait_secs` | mean time before answering | computed |

Names come from a palette, then get a number when exhausted. Two bots in one
room never share a name: auto-naming skips occupied ones, and add/change reject a
duplicate. An avatar is a short letter token in a ring, not an emoji: an emoji
turns into an empty box where there is no colour font, and the avatar is the
first thing a player looks at.

**Tempers.** Temper changes timing and accuracy:

| Temper | Accuracy | Question spread | Timing | Willingness to guess |
| --- | --- | --- | --- | --- |
| `calm` | +4% | ±6 | later (+18%) | low |
| `fast` | −8% | ±16 | earlier (−26%) | high |
| `analyst` | +6% | ±5 | later (+12%) | lowest |
| `risky` | −12% | ±26 | earlier (−8%) | highest |
| `versatile` | 0% | ±14 | 0 | medium |

**Difficulties.** Measured on 2000 questions with an honest solver (the bot has
no answer key):

| Difficulty | Accuracy centre | Measured | Pause (share of timer) |
| --- | --- | --- | --- |
| `easy` | 40% | 55% | 68% |
| `medium` | 62% | 70% | 50% |
| `hard` | 80% | 85% | 33% |
| `expert` | 92% | 92% | 24% |

The expert is strong but not unbeatable: `MAX_SKILL = 95`, and it guesses on an
unfamiliar question. At `medium`, tempers produce `calm` 72%, `analyst` 73%,
`fast` 67%, `risky` 64% — temper moves the same difficulty, not only timing.

All randomness comes from the room `seed` and the bot `id`; clocks and the system
RNG are not read, so a rematch is reproducible.

**Solver and honesty.** A bot never receives `correct_index`, hidden question
fields, or hidden answers before a legal reveal. `Session::bot_choice` builds a
`BotView` from the question text and options **on the bot's own board**, and
`Bot::decide` works only with that view — there is no branch that reads the key.
The bot "recognises" an option through its knowledge table (which can be
confidently wrong), compares its certainty with a seeded roll, and only then
presses the recognised option or guesses.

**Delays.** A delay is the round second at which the bot presses:
`Bot::answer_at` returns `1..timer-1`, so a bot never answers before the question
appears or after the buzzer. State is not kept in timers: the room asks
`bots_ready_to_answer` once a second, and the answer goes through the same
`Session::answer` as a human's. There are no per-bot background tasks; an answer
after the round ends is rejected by the rules. Blindness is enforced before the
press: a blinded bot is not given a tick, and `answer` still returns `Blinded`.

## 5. Permissions and abuse protection

A bot **does not get** `correct_index`, hidden question fields, or hidden answers
before a legal reveal. This is a property of the code, not a convention:
`Session::bot_choice` builds `BotView` from the question text and options on the
bot's own board, and `Bot::decide` works only with that view. There is no branch
that reads the key.

The decision is made as follows:

1. the bot "recognises" each option through its knowledge table (`KNOWLEDGE`) —
   its memory, not the answer key, and it can be confidently wrong;
2. its certainty on this question is compared with a seeded roll;
3. if it recognised the option and is brave enough, it presses it; otherwise it
   guesses among the available options.

So "read the correct answer and add a delay" is technically impossible, and the
honest test `a_honest_full_match_rates_each_difficulty` compares the decision
with the key **from outside** — only the test knows the correct answer.

## 6. Dependencies

The bot lives entirely in the engine (`crates/game`), so the rules are the same
for HTTP, WebSocket, and the room tick:

* `forgebrain-game::bots` — profile, tempers, difficulties, solver, avatars, name
  palette, deterministic seed mixing;
* `forgebrain-game::Session` — seating, change, removal, statistics,
  `bot_choice`/`bot_decision`, `bots_ready_to_answer`;
* `crates/app/pump.rs` — the only place that ever submits an answer, through
  `Session::answer`;
* `crates/app/src/api/game.rs` — HTTP contract for the panel;
* `crates/frontend` — panel and table labels.

There are no reverse dependencies: the engine knows nothing about HTTP, sockets,
or UI.

## 7. Configuration

| What | Where | Value |
| --- | --- | --- |
| bots per room | `bots::MAX_BOTS_PER_ROOM` | 20 |
| accuracy bounds | `bots::MIN_SKILL` / `MAX_SKILL` | 10 / 95 |
| seat limit | `SessionSettings::max_players` | 1–100, set by the host |
| bots per request | `MAX_BOTS_PER_REQUEST` | 20 |
| autofill | `Room::autofill_bots` | off by default |
| avatar set | `bots::AVATARS` | 12 tokens, closed list |
| seed | `Session::seed` | from the room, deterministic |

## 8. Build and debugging

```bash
cargo test -p forgebrain-game --lib bots    # profile, solver, honesty
cargo test -p forgebrain-game --lib         # sessions, matches, abilities
cargo test -p forgebrain-app  --lib         # HTTP contract and permissions
cargo test -p forgebrain-frontend --lib     # panel and all actions
./scripts/docs-check.sh                      # 11 sections in this file
```

Live stand: start the binary with `FORGEBRAIN_*_CODE`, open a room, call bots via
`POST /api/rooms/bots/update`, and wait for the match. The `players_updated`,
`bots_changed`, and `bot_report` frames are visible in the browser console.

## 9. Tests

Behaviour, not reasoning, is checked:

* **honesty** — `the_decision_never_sees_the_answer_key`,
  `a_hidden_option_is_never_pressed`,
  `an_unknown_question_is_a_guess_not_a_free_answer`;
* **difficulties and tempers** — `a_honest_full_match_rates_each_difficulty`
  (55/70/85/92% and temper spread), `difficulty_changes_accuracy_over_many_questions`,
  `tempers_spread_timing_around_the_same_difficulty`;
* **delays** — `a_bot_never_answers_at_the_buzzer_or_before_the_question`,
  `bots_do_not_share_a_clock_so_someone_still_answers`;
* **one board** — `a_bot_answers_on_its_own_board` (the slot is read from the
  seat board);
* **blindness** — `a_blinded_bot_misses_the_window_and_returns` (the window is
  missed and the answer is still rejected by the rules);
* **profile** — `a_seated_bot_is_marked_but_otherwise_a_player`,
  `profiles_carry_no_hidden_field`, `avatars_are_from_the_safe_set`,
  `names_stay_unique_past_the_palette`;
* **panel** — `every_interactive_control_has_a_dispatchable_action` (every button
  has a handler), host/player/admin permissions checked with live requests
  (`403` for a stranger, `409` for a duplicate name or a full room, `400` for an
  unknown difficulty/avatar, `404` for a foreign code);
* **limits** — seating up to `max_players` and refusing the next bot.

## 10. Observability

* `bots_changed{epoch}` — the roster changed; the version drops duplicates;
* `bot_report{sid, accuracy, mean_wait_secs, matches, wins, losses}` — staff only;
  bot numbers are not public;
* `players_updated` carries `is_bot`, `avatar`, `difficulty`, and `temper` for
  every seat;
* `game_over` marks each table row with `bot: true` and the profile;
* audit writes `room.bots.<action>` with the room and added/removed bots;
* a permission refusal is written as `api.denied`, like any privileged call.

## 11. Limitations and readiness

| Item | State |
| --- | --- |
| a bot read `correct_index` (could "know" the answer) | **FIXED** — decisions use only `BotView` |
| a bot answer was not mapped to its board (`option_order`) | **FIXED** — `bot_choice` reads the seat board |
| `RevealTo` went to the whole room | **FIXED** — `Audience::Player` |
