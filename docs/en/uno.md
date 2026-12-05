# UNO

A complete second game mode: server-side engine, rooms, HTTP API, and WASM UI.

| Layer | File |
|---|---|
| Rules, deck, turns | `crates/game/src/uno.rs` |
| Room and serialization | `crates/app/src/uno.rs` |
| HTTP API | `crates/app/src/api/uno.rs` |
| Routes and permissions | `crates/proto/src/lib.rs` (`/api/uno/*`) |
| UI | `crates/frontend/src/uno.rs` |
| Styles | `web/app.css` (`.uno-*`) |

## Rules

- The deck has 108 cards: per colour one `0`, two each of `1–9`, `Skip`,
  `Reverse`, and `DrawTwo`; plus four `Wild` and four `Wild Draw Four`.
- Each player gets 7 cards. The first non-wild card is turned up; wilds at the
  top of the deck go to the bottom.
- A move is legal when the card matches the active colour, matches the top
  card's type, or is wild.
- `Skip` skips the next player; `Reverse` changes direction (with two players it
  acts as `Skip`); `Draw Two` gives the next player 2 cards and skips them;
  `Wild Draw Four` gives 4 cards and skips the next player.
- Wild requires a colour choice. `Wild Draw Four` is legal only when the hand
  has no card of the active colour (`wild_four_requires_no_color = true`).
- After drawing, the turn stays with the player if the drawn card is playable;
  otherwise the turn passes. A playable drawn card may be played or passed.
- A player left with one card must declare UNO. If they do not, any opponent may
  catch them before the next turn starts; the penalty is 2 cards. A missed UNO
  is also caught automatically when the next turn starts.
- The first player to shed all cards wins. The others score penalties by card
  value (numbers face value, actions 20, wilds 50); the winner receives the sum
  of the others' penalties.
- Stacking is disabled. Rules live in `UnoRules`, so a variant can be enabled
  without changing the engine.

## Rooms and permissions

- `POST /api/uno/rooms` creates a table; the creator is seated immediately.
- Capacity is 2–10 players, chosen at creation.
- Joining is allowed only in the `lobby` phase; an already seated player may
  reconnect in any phase.
- Only the host may start, restart, or close the table. If the host leaves, the
  role passes to the next player.
- The client never receives another player's hand: `UnoState::to_value(viewer)`
  returns only the viewer's hand and opponent card counts. The full state with
  all hands is written only to the JSON store and never sent over HTTP.
- Actions are checked against turn order and session identity: a client cannot
  play for another player or alter the deck.

## API

Every mutating call requires the session cookie and `X-CSRF-Token` (double-submit,
see [api/conventions.md](api/conventions.md)). Errors use the usual JSON
`{ "error": { "code", "message" } }`.

| Method | Path | Body | Response |
|---|---|---|---|
| `GET` | `/api/uno/rooms` | — | `{ rooms: [summary] }` |
| `POST` | `/api/uno/rooms` | `{ max_players?: 2..10 }` | `{ ok, code, path }` |
| `GET` | `/api/uno/rooms/:code` | — | table state for the viewer |
| `POST` | `/api/uno/rooms/join` | `{ code }` | table state |
| `POST` | `/api/uno/rooms/leave` | `{ code }` | `{ ok: true }` |
| `POST` | `/api/uno/rooms/start` | `{ code }` | table state |
| `POST` | `/api/uno/rooms/action` | `{ code, action }` | table state |
| `POST` | `/api/uno/rooms/restart` | `{ code }` | new match state |
| `POST` | `/api/uno/rooms/close` | `{ code }` | `{ ok: true }` |

`action` is one of:

```json
{"type":"play","index":0,"color":"red","declare_uno":false}
{"type":"draw"}
{"type":"pass"}
{"type":"declare_uno"}
{"type":"catch","target":42}
```

State contains `phase` (`lobby`/`playing`/`finished`), `current_color`,
`direction` (`1`/`-1`), `current` (player id), `top`, `draw_count`,
`discard_count`, `turn`, `exposed`, `must_play`, `hand` (viewer only), `players`
(id, name, card count, `connected`, `called_uno`, `score`), `rules`, `log`,
`code`, `host`, `max_players`, `closed`, `seated`, `is_host`.

## Storage and restart

- Live tables are mirrored into `var/forgebrain.json` in the `uno_rooms` array
  after every change (create, join, leave, start, move, restart, close). Writes
  are atomic: temporary file plus `rename`.
- On startup the server restores tables from `uno_rooms`. The `connected` flag is
  reset: nobody is online after a restart until they open the table again.
- Finished matches are stored in `uno_matches` (the latest 500).
- A corrupt table record is skipped and the server continues starting.

## UI

- `/uno` is the lobby: open tables and a create button.
- `/uno/:code` is the table: top card, deck, current colour and direction,
  "Your turn" indicator, opponents with card counts and card backs, your hand,
  "Draw card" and "UNO" buttons, colour picker for wilds, and an event log.
- Unplayable cards are dimmed on your turn; the top card is always bright.
- The victory screen shows the result and a "Play again" button for the host.
- Controls work with a mouse and on a phone; cards are buttons with readable
  labels (`red`, `+4`, `colour`, and so on).

## Verification

```bash
cargo test -p forgebrain-game uno
cargo test -p forgebrain-app uno
cargo test -p forgebrain-frontend uno
```

Engine unit tests cover the deck, dealing, move legality, skip/reverse/+2/wild/
+4, drawing, UNO and penalties, completion, 2 and 10 players, leaving and
reconnecting, invalid actions, and state serialization. API tests cover
permissions, editing another player's hand, concurrent moves, and restart.
