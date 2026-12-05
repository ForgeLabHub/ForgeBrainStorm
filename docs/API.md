> **Legacy reference.** This file documents the retired Flask/Socket.IO stack.
> The current runtime is `crates/app`; its endpoints and conventions live in
> [runtime.md](runtime.md), [uno.md](uno.md) and [api/conventions.md](api/conventions.md).

# ForgeBrainStorm API Documentation

Complete API reference for ForgeBrainStorm backend.

**Base URL**: `http://localhost:3000` (development)  
**Version**: 1.0.0  
**Last Updated**: 2026-01-28

## Table of Contents

- [Authentication](#authentication)
- [Rooms](#rooms)
- [Bots](#bots)
- [Leaderboard](#leaderboard)
- [Profile](#profile)
- [AI](#ai)
- [Admin](#admin)
- [Health](#health)
- [WebSocket](#websocket)
- [Error Handling](#error-handling)

---

## Authentication

All authentication is cookie-based using session tokens.

### POST /api/auth/register

Register a new user account.

**Request Body:**
```json
{
  "username": "string",
  "password": "string"
}
```

**Validation:**
- `username`: 2-20 characters
- `password`: 12-128 characters

**Response:**
```json
{
  "ok": true,
  "user": {
    "username": "string",
    "xp": 0,
    "coins": 0,
    "games_played": 0,
    "wins": 0,
    "total_score": 0,
    "level": 1,
    "role": "player"
  }
}
```

**Status Codes:**
- `201 Created` - User registered successfully
- `400 Bad Request` - Validation error
- `409 Conflict` - Username already exists

**Example:**
```bash
curl -X POST http://localhost:3000/api/auth/register \
  -H "Content-Type: application/json" \
  -d '{"username": "testuser", "password": "securepassword123"}'
```

---

### POST /api/auth/login

Login to existing account.

**Request Body:**
```json
{
  "username": "string",
  "password": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "user": {
    "username": "string",
    "xp": 100,
    "coins": 50,
    "games_played": 10,
    "wins": 5,
    "total_score": 1000,
    "level": 2,
    "role": "player"
  }
}
```

**Status Codes:**
- `200 OK` - Login successful
- `401 Unauthorized` - Invalid credentials

**Example:**
```bash
curl -X POST http://localhost:3000/api/auth/login \
  -H "Content-Type: application/json" \
  -d '{"username": "testuser", "password": "securepassword123"}'
```

---

### POST /api/auth/logout

Logout current session.

**Authentication:** Required

**Response:**
```json
{
  "ok": true
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/auth/logout \
  -H "Cookie: session_token=abc123"
```

---

### GET /api/auth/me

Get current user information.

**Authentication:** Required

**Response:**
```json
{
  "ok": true,
  "logged_in": true,
  "user": {
    "username": "string",
    "xp": 100,
    "coins": 50,
    "games_played": 10,
    "wins": 5,
    "total_score": 1000,
    "level": 2,
    "role": "player"
  }
}
```

**Status Codes:**
- `200 OK` - User information retrieved
- `401 Unauthorized` - Not authenticated

**Example:**
```bash
curl http://localhost:3000/api/auth/me \
  -H "Cookie: session_token=abc123"
```

---

## Rooms

Room management and lifecycle.

### GET /api/rooms

List all available public rooms.

**Authentication:** Not required

**Response:**
```json
{
  "ok": true,
  "rooms": [
    {
      "code": "ABC123",
      "host": "username",
      "mode": "classic",
      "topic": "General Knowledge",
      "players": 5,
      "max_players": 30,
      "state": "waiting"
    }
  ]
}
```

**Example:**
```bash
curl http://localhost:3000/api/rooms
```

---

### POST /api/rooms

Create a new game room.

**Authentication:** Required

**Request Body:**
```json
{
  "topic": "string (optional, max 60 chars)",
  "mode": "string (optional, default: classic)",
  "difficulty": "string (optional, default: medium)",
  "max_players": "number (optional, default: 30)",
  "question_count": "number (optional, default: 10)",
  "num_options": "number (optional, default: 4)",
  "timer_secs": "number (optional, default: 30)",
  "ai_provider": "string (optional)"
}
```

**Available Modes:**
- `classic` - Standard quiz mode
- `blitz` - Fast-paced mode
- `team` - Team-based gameplay
- `survival` - Elimination mode
- `coop` - Cooperative mode
- `jeopardy` - Jeopardy-style
- `marathon` - Extended gameplay
- `sprint` - Speed challenge
- `practice` - Practice mode
- `custom` - Custom rules

**Response:**
```json
{
  "ok": true,
  "room": {
    "code": "ABC123",
    "host": "username",
    "mode": "classic",
    "topic": "General Knowledge"
  }
}
```

**Status Codes:**
- `201 Created` - Room created successfully
- `400 Bad Request` - Validation error
- `401 Unauthorized` - Not authenticated

**Example:**
```bash
curl -X POST http://localhost:3000/api/rooms \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=abc123" \
  -d '{"topic": "Science", "mode": "classic", "max_players": 10}'
```

---

### GET /api/rooms/:code

Get room details by code.

**Authentication:** Not required

**Parameters:**
- `code` (path) - Room code (6 characters)

**Response:**
```json
{
  "ok": true,
  "room": {
    "code": "ABC123",
    "host": "username",
    "mode": "classic",
    "topic": "General Knowledge",
    "players": 5,
    "max_players": 30,
    "state": "waiting",
    "settings": {
      "difficulty": "medium",
      "question_count": 10,
      "num_options": 4,
      "timer_secs": 30
    }
  }
}
```

**Status Codes:**
- `200 OK` - Room found
- `404 Not Found` - Room not found

**Example:**
```bash
curl http://localhost:3000/api/rooms/ABC123
```

---

## Bots

The bot panel. Every action is a real server call; the roster is never computed
on the client. A bot is a normal seat that is **always labelled** — it never
poses as a person, never writes chat as a human and never holds a role.

**Who may manage:** the room's host, and `Admin`/`Owner` in any room. The role is
read from the stored session, never from the body; `room` is only an address.
A player in the room may read the roster but not change it.

**Errors** use the standard envelope `{"error": {"code", "message"}}`:
`403` not allowed, `404` unknown room or bot, `409` closed/locked/finished room,
duplicate name or no free seat, `400` a field failed validation (message names it).

### GET /api/rooms/bots/list?room=CODE

**Authentication:** required.

```json
{
  "ok": true,
  "room": "NE5YHK",
  "bots": [
    {
      "id": 0, "sid": "bot:0", "name": "Ада", "avatar": "B",
      "difficulty": "expert", "difficulty_title": "Эксперт",
      "temper": "analyst", "temper_title": "Аналитик",
      "skill": 90, "hesitation": 28,
      "wins": 5, "losses": 7, "matches": 12,
      "accuracy": 71, "mean_wait_secs": 6, "bot": true
    }
  ],
  "count": 1, "seated": 4, "max_players": 8, "max_bots": 20,
  "can_manage": true, "autofill": false, "lock": false, "closed": false,
  "phase": "lobby",
  "difficulties": [{"id": "easy", "title": "Лёгкий", "accuracy": 40, "hesitation": 68}],
  "tempers": [{"id": "calm", "title": "Спокойный"}],
  "avatars": ["A", "B", "C"]
}
```

`accuracy`, `mean_wait_secs`, `wins`, `losses`, `matches`, `skill` and
`hesitation` are omitted for a caller who cannot manage the room: a rival sees
the same row a human would.

### POST /api/rooms/bots/update

One contract, `action` is the verb.

| `action` | Fields | Effect |
| --- | --- | --- |
| `add` | `count` (1–20), `difficulty`, `temper`, `avatar`, `name` | seat new bots; `name`/`avatar` only with `count=1` |
| `configure` | `bot` (sid), any of `name`, `difficulty`, `temper`, `avatar` | change one bot; only the sent fields change |
| `remove` | `bot` (sid) | remove one bot |
| `remove_all` | — | remove every bot |
| `autofill` | `on` (bool) | switch auto top-up on/off |

```bash
curl -X POST http://localhost:3000/api/rooms/bots/update \
  -H "Content-Type: application/json" -H "x-csrf-token: $TOKEN" -b cookies \
  -d '{"room":"NE5YHK","action":"add","count":2,"difficulty":"hard","temper":"calm"}'
```

Response: `ok`, `added` (seat ids), `removed`, `bots`, `seated`, `autofill`,
`profiles` (the full roster, same shape as the list).

### POST /api/rooms/bots/autofill

Top the lobby up to `target` seats with bots. Refused with `409` when
auto-fill is off for the room. Never exceeds `max_players` or the 20-bot cap.

```bash
curl -X POST http://localhost:3000/api/rooms/bots/autofill \
  -H "Content-Type: application/json" -H "x-csrf-token: $TOKEN" -b cookies \
  -d '{"room":"NE5YHK","target":6}'
```

**WebSocket sync:** every change is broadcast as `players_updated` plus
`bots_changed` carrying `epoch`; a client drops a frame whose epoch it already
has. Staff also receive `bot_report` after each reveal with that bot's live
numbers (never public).

---

## Leaderboard

Global leaderboard and player rankings.

### GET /api/leaderboard/top

Get top players leaderboard.

**Authentication:** Not required

**Query Parameters:**
- `limit` (optional) - Number of players to return (default: 50, max: 200)

**Response:**
```json
{
  "ok": true,
  "players": [
    {
      "user_id": 1,
      "username": "player1",
      "total_score": 5000,
      "games_played": 50,
      "wins": 30,
      "rank": 1,
      "last_seen": "2026-01-28T10:00:00Z"
    }
  ]
}
```

**Example:**
```bash
curl "http://localhost:3000/api/leaderboard/top?limit=10"
```

---

### GET /api/leaderboard/rank/:username

Get specific player's rank.

**Authentication:** Not required

**Parameters:**
- `username` (path) - Player username

**Response:**
```json
{
  "ok": true,
  "player": {
    "user_id": 1,
    "username": "player1",
    "total_score": 5000,
    "games_played": 50,
    "wins": 30,
    "rank": 1
  }
}
```

**Status Codes:**
- `200 OK` - Player found
- `404 Not Found` - Player not found

**Example:**
```bash
curl http://localhost:3000/api/leaderboard/rank/player1
```

---

## Profile

User profile and game history.

### GET /api/profile/games

Get current user's game history.

**Authentication:** Required

**Query Parameters:**
- `limit` (optional) - Number of games to return (default: 10, max: 50)

**Response:**
```json
{
  "ok": true,
  "games": [
    {
      "room_code": "ABC123",
      "topic": "Science",
      "mode": "classic",
      "score": 100,
      "place": 1,
      "players": 5,
      "duration_secs": 300,
      "played_at": "2026-01-28T10:00:00Z"
    }
  ]
}
```

**Example:**
```bash
curl "http://localhost:3000/api/profile/games?limit=20" \
  -H "Cookie: session_token=abc123"
```

---

## AI

AI-powered question generation.

### GET /api/ai/providers

List available AI providers.

**Authentication:** Required

**Response:**
```json
{
  "ok": true,
  "providers": ["openai", "anthropic", "local"]
}
```

**Example:**
```bash
curl http://localhost:3000/api/ai/providers \
  -H "Cookie: session_token=abc123"
```

---

### POST /api/ai/generate

Generate quiz questions using AI.

**Authentication:** Required

**Request Body:**
```json
{
  "topic": "string (required, 1-200 chars)",
  "count": "number (optional, default: 10, max: 30)",
  "difficulty": "string (optional, default: medium)",
  "num_options": "number (optional, default: 4, min: 2, max: 6)"
}
```

**Response:**
```json
{
  "ok": true,
  "provider": "openai",
  "tokens_used": 1500,
  "latency_ms": 2500,
  "questions": [
    {
      "question": "What is the capital of France?",
      "options": ["London", "Paris", "Berlin", "Madrid"],
      "correct_index": 1,
      "explanation": "Paris is the capital and most populous city of France.",
      "hint": "Known as the City of Light",
      "difficulty": "medium",
      "category": "Geography"
    }
  ]
}
```

**Status Codes:**
- `200 OK` - Questions generated successfully
- `400 Bad Request` - Validation error
- `401 Unauthorized` - Not authenticated
- `503 Service Unavailable` - AI provider unavailable

**Example:**
```bash
curl -X POST http://localhost:3000/api/ai/generate \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=abc123" \
  -d '{"topic": "World History", "count": 5, "difficulty": "hard"}'
```

---

## Admin

Administrative endpoints. All admin routes require `admin` role.

### GET /api/admin/stats

Get system statistics.

**Authentication:** Admin required

**Response:**
```json
{
  "ok": true,
  "stats": {
    "total_users": 1000,
    "total_rooms": 50,
    "active_rooms": 10,
    "total_games": 5000,
    "active_sessions": 250
  }
}
```

**Example:**
```bash
curl http://localhost:3000/api/admin/stats \
  -H "Cookie: session_token=admin_token"
```

---

### GET /api/admin/users

List all users.

**Authentication:** Admin required

**Query Parameters:**
- `limit` (optional) - Number of users (default: 50)
- `offset` (optional) - Pagination offset

**Response:**
```json
{
  "ok": true,
  "users": [
    {
      "id": 1,
      "username": "player1",
      "role": "player",
      "created_at": "2026-01-01T00:00:00Z",
      "last_seen": "2026-01-28T10:00:00Z",
      "games_played": 50,
      "wins": 30
    }
  ],
  "total": 1000
}
```

**Example:**
```bash
curl "http://localhost:3000/api/admin/users?limit=100&offset=0" \
  -H "Cookie: session_token=admin_token"
```

---

### POST /api/admin/users/role

Update user role.

**Authentication:** Admin required

**Request Body:**
```json
{
  "username": "string",
  "role": "player | admin | cheater"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "Role updated successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/users/role \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"username": "player1", "role": "admin"}'
```

---

### POST /api/admin/ban

Ban a user.

**Authentication:** Admin required

**Request Body:**
```json
{
  "username": "string",
  "reason": "string",
  "duration_hours": "number (optional)"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "User banned successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/ban \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"username": "baduser", "reason": "Cheating", "duration_hours": 24}'
```

---

### POST /api/admin/unban

Unban a user.

**Authentication:** Admin required

**Request Body:**
```json
{
  "username": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "User unbanned successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/unban \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"username": "baduser"}'
```

---

### GET /api/admin/bans

List all active bans.

**Authentication:** Admin required

**Response:**
```json
{
  "ok": true,
  "bans": [
    {
      "user_id": 1,
      "username": "baduser",
      "reason": "Cheating",
      "banned_at": "2026-01-28T10:00:00Z",
      "expires_at": "2026-01-29T10:00:00Z"
    }
  ]
}
```

**Example:**
```bash
curl http://localhost:3000/api/admin/bans \
  -H "Cookie: session_token=admin_token"
```

---

### GET /api/admin/rooms

List all rooms.

**Authentication:** Admin required

**Response:**
```json
{
  "ok": true,
  "rooms": [
    {
      "code": "ABC123",
      "host": "username",
      "mode": "classic",
      "topic": "Science",
      "players": 5,
      "max_players": 30,
      "state": "playing",
      "created_at": "2026-01-28T10:00:00Z"
    }
  ]
}
```

**Example:**
```bash
curl http://localhost:3000/api/admin/rooms \
  -H "Cookie: session_token=admin_token"
```

---

### POST /api/admin/rooms/close

Close a room.

**Authentication:** Admin required

**Request Body:**
```json
{
  "code": "string",
  "reason": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "Room closed successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/rooms/close \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"code": "ABC123", "reason": "Maintenance"}'
```

---

### POST /api/admin/rooms/kick

Kick player from room.

**Authentication:** Admin required

**Request Body:**
```json
{
  "code": "string",
  "username": "string",
  "reason": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "Player kicked successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/rooms/kick \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"code": "ABC123", "username": "player1", "reason": "Disruptive behavior"}'
```

---

### POST /api/admin/rooms/announce

Send announcement to room.

**Authentication:** Admin required

**Request Body:**
```json
{
  "code": "string",
  "message": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "Announcement sent successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/rooms/announce \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"code": "ABC123", "message": "Server maintenance in 5 minutes"}'
```

---

### GET /api/admin/audit_log

Get audit log entries.

**Authentication:** Admin required

**Query Parameters:**
- `limit` (optional) - Number of entries (default: 50)
- `offset` (optional) - Pagination offset

**Response:**
```json
{
  "ok": true,
  "entries": [
    {
      "id": 1,
      "action": "user_banned",
      "actor_id": 1,
      "actor_username": "admin",
      "target_id": 2,
      "target_username": "baduser",
      "details": {"reason": "Cheating"},
      "created_at": "2026-01-28T10:00:00Z"
    }
  ],
  "total": 500
}
```

**Example:**
```bash
curl "http://localhost:3000/api/admin/audit_log?limit=100" \
  -H "Cookie: session_token=admin_token"
```

---

### GET /api/admin/ai

Get AI provider status.

**Authentication:** Admin required

**Response:**
```json
{
  "ok": true,
  "providers": [
    {
      "name": "openai",
      "status": "active",
      "requests_today": 150,
      "tokens_used": 50000,
      "avg_latency_ms": 2500,
      "error_rate": 0.02
    }
  ]
}
```

**Example:**
```bash
curl http://localhost:3000/api/admin/ai \
  -H "Cookie: session_token=admin_token"
```

---

### POST /api/admin/ai/switch

Switch default AI provider.

**Authentication:** Admin required

**Request Body:**
```json
{
  "provider": "string"
}
```

**Response:**
```json
{
  "ok": true,
  "message": "Default provider switched successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/ai/switch \
  -H "Content-Type: application/json" \
  -H "Cookie: session_token=admin_token" \
  -d '{"provider": "anthropic"}'
```

---

### POST /api/admin/ai/cache/clear

Clear AI cache.

**Authentication:** Admin required

**Response:**
```json
{
  "ok": true,
  "message": "AI cache cleared successfully"
}
```

**Example:**
```bash
curl -X POST http://localhost:3000/api/admin/ai/cache/clear \
  -H "Cookie: session_token=admin_token"
```

---

## Health

System health and monitoring endpoints.

### GET /healthz

Liveness probe - checks if server is alive.

**Authentication:** Not required

**Response:**
```json
{
  "status": "alive"
}
```

**Status Codes:**
- `200 OK` - Server is alive
- `503 Service Unavailable` - Server is not responding

**Example:**
```bash
curl http://localhost:3000/healthz
```

---

### GET /readyz

Readiness probe - checks if server is ready to accept traffic.

**Authentication:** Not required

**Response:**
```json
{
  "status": "ready"
}
```

**Status Codes:**
- `200 OK` - Server is ready
- `503 Service Unavailable` - Server is not ready

**Example:**
```bash
curl http://localhost:3000/readyz
```

---

### GET /health

Detailed health check with component status.

**Authentication:** Not required

**Response:**
```json
{
  "status": "healthy",
  "timestamp": "2026-01-28T10:00:00Z",
  "uptime_seconds": 86400,
  "version": "1.0.0",
  "components": {
    "database": "healthy",
    "websocket": "healthy",
    "ai_provider": "healthy"
  },
  "metrics": {
    "active_connections": 150,
    "active_rooms": 10,
    "memory_usage_mb": 256,
    "cpu_usage_percent": 15.5
  }
}
```

**Example:**
```bash
curl http://localhost:3000/health
```

---

### GET /metrics

Prometheus-compatible metrics endpoint.

**Authentication:** Not required

**Response:** (Plain text format)
```
# HELP forgebrainstorm_active_connections Number of active WebSocket connections
# TYPE forgebrainstorm_active_connections gauge
forgebrainstorm_active_connections 150

# HELP forgebrainstorm_active_rooms Number of active game rooms
# TYPE forgebrainstorm_active_rooms gauge
forgebrainstorm_active_rooms 10

# HELP forgebrainstorm_memory_usage_mb Memory usage in megabytes
# TYPE forgebrainstorm_memory_usage_mb gauge
forgebrainstorm_memory_usage_mb 256
```

**Example:**
```bash
curl http://localhost:3000/metrics
```

---

### GET /sandbox/status

Sandbox lifecycle status.

**Authentication:** Not required

**Response:**
```json
{
  "status": "running",
  "uptime_seconds": 86400,
  "restart_count": 0,
  "last_restart": null,
  "health_status": "healthy"
}
```

**Example:**
```bash
curl http://localhost:3000/sandbox/status
```

---

### GET /sandbox/watchdog

Watchdog process statistics.

**Authentication:** Not required

**Response:**
```json
{
  "is_running": true,
  "check_interval_seconds": 30,
  "last_check": "2026-01-28T10:00:00Z",
  "checks_total": 2880,
  "failures_detected": 0
}
```

**Example:**
```bash
curl http://localhost:3000/sandbox/watchdog
```

---

## WebSocket

Real-time game communication.

### WebSocket /ws

Connect to WebSocket for real-time gameplay.

**Authentication:** Required (session cookie)

**Connection:**
```javascript
const ws = new WebSocket('ws://localhost:3000/ws');
```

**Message Format:**
All messages follow the format:
```json
{
  "type": "message_type",
  "data": { ... }
}
```

#### Client → Server Messages

**join_room**
```json
{
  "type": "join_room",
  "data": {
    "code": "ABC123"
  }
}
```

**start_game**
```json
{
  "type": "start_game",
  "data": {}
}
```

**submit_answer**
```json
{
  "type": "submit_answer",
  "data": {
    "answer_index": 2,
    "question_id": 1
  }
}
```

**use_power_up**
```json
{
  "type": "use_power_up",
  "data": {
    "power_up": "double_points"
  }
}
```

**use_cheat_power**
```json
{
  "type": "use_cheat_power",
  "data": {
    "power": "peek"
  }
}
```

**chat_send**
```json
{
  "type": "chat_send",
  "data": {
    "text": "Hello everyone!"
  }
}
```

#### Server → Client Messages

**room_joined**
```json
{
  "type": "room_joined",
  "data": {
    "code": "ABC123",
    "host": "username",
    "players": [
      {"username": "player1", "score": 0},
      {"username": "player2", "score": 0}
    ],
    "settings": {
      "topic": "Science",
      "mode": "classic"
    }
  }
}
```

**player_joined**
```json
{
  "type": "player_joined",
  "data": {
    "username": "newplayer"
  }
}
```

**player_left**
```json
{
  "type": "player_left",
  "data": {
    "username": "player1"
  }
}
```

**game_started**
```json
{
  "type": "game_started",
  "data": {
    "total_questions": 10,
    "timer_seconds": 30
  }
}
```

**question_emitted**
```json
{
  "type": "question_emitted",
  "data": {
    "question_id": 1,
    "question": "What is 2+2?",
    "options": ["3", "4", "5", "6"],
    "timer_seconds": 30
  }
}
```

**answer_result**
```json
{
  "type": "answer_result",
  "data": {
    "correct": true,
    "points": 100,
    "streak": 3,
    "leaderboard": [
      {"username": "player1", "score": 300},
      {"username": "player2", "score": 200}
    ]
  }
}
```

**power_ups**
```json
{
  "type": "power_ups",
  "data": {
    "items": ["double_points", "freeze_time", "remove_two_options"]
  }
}
```

**chat_message**
```json
{
  "type": "chat_message",
  "data": {
    "username": "player1",
    "text": "Good game!",
    "timestamp": "2026-01-28T10:00:00Z"
  }
}
```

**game_over**
```json
{
  "type": "game_over",
  "data": {
    "final_leaderboard": [
      {"username": "player1", "score": 1000, "place": 1},
      {"username": "player2", "score": 800, "place": 2}
    ],
    "winner": "player1"
  }
}
```

**error**
```json
{
  "type": "error",
  "data": {
    "code": "room_not_found",
    "message": "Room does not exist"
  }
}
```

---

## Error Handling

All API errors follow a consistent format:

```json
{
  "error": {
    "code": "error_code",
    "message": "Human-readable error message",
    "details": {}
  }
}
```

### Common Error Codes

| Code | HTTP Status | Description |
|------|-------------|-------------|
| `validation_error` | 400 | Request validation failed |
| `unauthorized` | 401 | Authentication required |
| `forbidden` | 403 | Insufficient permissions |
| `not_found` | 404 | Resource not found |
| `conflict` | 409 | Resource already exists |
| `rate_limited` | 429 | Too many requests |
| `internal_error` | 500 | Internal server error |
| `ai_unavailable` | 503 | AI provider unavailable |

### Error Response Example

```json
{
  "error": {
    "code": "validation_error",
    "message": "Invalid input",
    "details": {
      "field": "username",
      "message": "Username must be 2-20 characters"
    }
  }
}
```

---

## Rate Limiting

API endpoints are rate-limited to prevent abuse:

- **Authentication endpoints**: 10 requests per minute per IP
- **Regular endpoints**: 100 requests per minute per user
- **AI generation**: 10 requests per minute per user

Rate limit headers are included in responses:
```
X-RateLimit-Limit: 100
X-RateLimit-Remaining: 95
X-RateLimit-Reset: 1643371200
```

---

## Authentication

All protected endpoints require authentication via session cookie.

**Cookie Name:** `session_token`

**Session Duration:** 24 hours (configurable)

**Security Features:**
- HttpOnly flag
- Secure flag (HTTPS only in production)
- SameSite=Strict

---

## CORS

Cross-Origin Resource Sharing is configured to allow:
- Development: `http://localhost:5173` (Vite dev server)
- Production: Configured via environment variable

---

## WebSocket Authentication

WebSocket connections require the same session cookie as HTTP requests.

**Connection Example:**
```javascript
const ws = new WebSocket('ws://localhost:3000/ws', {
  headers: {
    'Cookie': 'session_token=abc123'
  }
});
```

---

## Versioning

API versioning is handled via URL path:
- Current version: `/api/v1/...`
- Legacy endpoints: `/api/...` (deprecated)

---

## Changelog

### v1.0.0 (2026-01-28)
- Initial API release
- Authentication system
- Room management
- Leaderboard
- AI question generation
- Admin panel
- Health monitoring
- WebSocket real-time gameplay

---

## Support

For API issues or questions:
- GitHub Issues: https://github.com/ForgeLabHub/ForgeBrainStorm/issues
- Documentation: https://github.com/ForgeLabHub/ForgeBrainStorm/wiki

---

*This documentation is auto-generated from the API implementation. Last updated: 2026-01-28*
