# Game modes

Current runtime: `crates/game` (rules) and `crates/app` (rooms and WebSocket).
UNO is a separate mode with its own engine, see [uno.md](uno.md).

## Quiz

A mode is `Mode` in `crates/game/src/lib.rs`, not a string. The host creates a
room: topic, difficulty, mode, number of questions (5–30), number of options
(2–6), timer (10–120 s). Questions come from an AI provider, or from the offline
bank when it is unavailable.

All players receive one question at the same time and may answer once. `speed`
is the fraction of time left: `1.0` means instant, `0.0` means the last second.
The server keeps time. After the question there is a pause with the correct
answer and an explanation; `game_over` is sent to everyone with the final table.

Points for a correct answer:

```
points = base + round(base * speed_weight * speed) + 20 * min(streak - 1, 5)
```

`base` and `speed_weight` come from the mode; the power-up multiplier is applied
to the sum. A wrong answer resets the streak and costs a life in life modes.

| Mode | Code | Lives | Timer | `base` | `speed_weight` |
|---|---|---|---|---|---|
| Classic | `classic` | — | 20 s | 100 | 0.4 |
| Survival | `lives` | 3 | 20 s | 100 | 0.4 |
| Blitz | `blitz` | — | 10 s | 60 | 1.0 |
| Teams | `teams` | — | 20 s | 100 | 0.4 |
| Solo | `solo` | — | 20 s | 100 | 0.4 |
| Marathon | `marathon` | — | 25 s | 140 | 0.2 |
| Sudden death | `survival` | 3 | 20 s | 100 | 0.4 |
| Duel | `duel` | — | 10 s | 60 | 1.0 |
| Co-op | `coop` | — | 20 s | 100 | 0.4 |
| Chaos | `chaos` | 3 | 12 s | 120 | 0.5 |

Team modes (`teams`, `coop`) split players into two sides; `coop` has one shared
side. `lives`, `survival`, and `chaos` grant three lives; an eliminated player
becomes a spectator. Exact formulas and edge cases live in the unit tests in
`crates/game/src/lib.rs`.

## UNO

Classic UNO for 2–10 players: 108 cards, 7 in hand, skip/reverse/+2/wild/+4,
colour choice, UNO and penalties. Rooms, API, storage, and UI are described in
[uno.md](uno.md).

## Choosing a game

Navigation has two independent sections: "Lobby" (quiz) and "UNO". Rooms, state,
and matches never overlap; both games share the session and CSRF token.
