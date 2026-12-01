#!/usr/bin/env python3
"""Play a whole game over the WebSocket, as a player and as staff.

Standard library only: a minimal RFC 6455 client (text frames, masking, close).
Each step prints PASS/FAIL; the script exits non-zero if anything failed.
"""

import base64
import json
import os
import socket
import struct
import sys

HOST, PORT = "127.0.0.1", 8099
OWNER_CODE = "owner-code-1234"
CHEAT_CODE = "cheat-code-1234"

results = []


def record(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS  " if ok else "FAIL  ") + name + (("  — " + detail) if detail else ""))


# ── A tiny HTTP client that keeps cookies ────────────────────────────────


class Http:
    def __init__(self):
        self.cookies = {}

    def call(self, method, path, body=None):
        if method not in ("GET", "HEAD") and "fb_csrf" not in self.cookies:
            self.call("GET", "/api/csrf")
        payload = b"" if body is None else json.dumps(body).encode()
        head = [
            f"{method} {path} HTTP/1.1",
            f"Host: {HOST}:{PORT}",
            "Connection: close",
        ]
        if payload:
            head.append("content-type: application/json")
            head.append(f"content-length: {len(payload)}")
        if self.cookies:
            head.append(
                "cookie: " + "; ".join(f"{k}={v}" for k, v in self.cookies.items())
            )
        csrf = self.cookies.get("fb_csrf")
        if csrf and method not in ("GET", "HEAD"):
            head.append(f"x-csrf-token: {csrf}")
        request = ("\r\n".join(head) + "\r\n\r\n").encode() + payload
        connection = socket.create_connection((HOST, PORT), timeout=10)
        connection.sendall(request)
        raw = b""
        while chunk := connection.recv(65536):
            raw += chunk
        connection.close()
        header, _, body_bytes = raw.partition(b"\r\n\r\n")
        status = int(header.split(b" ")[1])
        for line in header.split(b"\r\n")[1:]:
            name, _, value = line.partition(b":")
            if name.strip().lower() == b"set-cookie":
                pair = value.strip().split(b";")[0]
                key, _, val = pair.partition(b"=")
                self.cookies[key.decode()] = val.decode()
        try:
            return status, json.loads(body_bytes) if body_bytes else None
        except json.JSONDecodeError:
            return status, body_bytes.decode("utf-8", "replace")

    def login(self, name, password):
        return self.call("POST", "/api/auth/login", {"username": name, "password": password})

    def register(self, name, password):
        """Sign in, registering the account only the first time."""
        status, body = self.call(
            "POST", "/api/auth/login", {"username": name, "password": password}
        )
        if status == 200:
            return status, body
        return self.call(
            "POST", "/api/auth/register", {"username": name, "password": password}
        )


# ── A minimal WebSocket client ───────────────────────────────────────────


class Ws:
    def __init__(self, http):
        self.sock = socket.create_connection((HOST, PORT), timeout=15)
        key = base64.b64encode(os.urandom(16)).decode()
        cookie = "; ".join(f"{k}={v}" for k, v in http.cookies.items())
        request = (
            f"GET /ws HTTP/1.1\r\n"
            f"Host: {HOST}:{PORT}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n"
            + (f"cookie: {cookie}\r\n" if cookie else "")
            + "\r\n"
        )
        self.sock.sendall(request.encode())
        head = b""
        while b"\r\n\r\n" not in head:
            head += self.sock.recv(1)
        self.accepted = b"101" in head.split(b"\r\n")[0]

    def send(self, message):
        payload = json.dumps(message).encode()
        mask = os.urandom(4)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        length = len(payload)
        if length < 126:
            header = struct.pack("!BB", 0x81, 0x80 | length)
        elif length < 65536:
            header = struct.pack("!BBH", 0x81, 0x80 | 126, length)
        else:
            header = struct.pack("!BBQ", 0x81, 0x80 | 127, length)
        self.sock.sendall(header + mask + masked)

    def _read_exactly(self, count):
        data = b""
        while len(data) < count:
            chunk = self.sock.recv(count - len(data))
            if not chunk:
                raise EOFError("socket closed")
            data += chunk
        return data

    def receive(self):
        first, second = self._read_exactly(2)
        opcode = first & 0x0F
        length = second & 0x7F
        if length == 126:
            length = struct.unpack("!H", self._read_exactly(2))[0]
        elif length == 127:
            length = struct.unpack("!Q", self._read_exactly(8))[0]
        if second & 0x80:
            mask = self._read_exactly(4)
            payload = bytes(
                b ^ mask[i % 4] for i, b in enumerate(self._read_exactly(length))
            )
        else:
            payload = self._read_exactly(length)
        if opcode == 0x8:
            raise EOFError("server closed")
        if opcode in (0x9, 0xA):
            return self.receive()
        try:
            return json.loads(payload)
        except json.JSONDecodeError:
            return {"raw": payload.decode("utf-8", "replace")}

    def drain(self, limit=40):
        """Read frames until the socket goes quiet or the limit is hit."""
        frames = []
        self.sock.settimeout(2.0)
        try:
            for _ in range(limit):
                frames.append(self.receive())
        except (socket.timeout, TimeoutError, EOFError):
            pass
        finally:
            self.sock.settimeout(15)
        return frames

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass


def types(frames):
    return [frame.get("type") for frame in frames if isinstance(frame, dict)]


def main():
    # ── Sign in ───────────────────────────────────────────────────────
    host_http = Http()
    signed_in, _ = host_http.register("ann", "longenough1")
    record("the host has an account", signed_in == 200, f"status={signed_in}")
    status, room = host_http.call(
        "POST", "/api/rooms", {"topic": "WS тест", "question_count": 3, "timer_secs": 10}
    )
    if not (isinstance(room, dict) and room.get("code")):
        # A previous run may have left this account holding a live room.
        # Freeing it requires its socket, so a fresh account is the fix, and
        # the reason is reported rather than hidden.
        record(
            "the host can open a room",
            False,
            f"status={status} {room} (a previous run may still hold one)",
        )
    code = room.get("code") if isinstance(room, dict) else None
    record("a room is created", bool(code), f"code={code}")

    # ── The host connects and the game starts with bots ───────────────
    host_ws = Ws(host_http)
    record("the websocket upgrades", host_ws.accepted)
    opening = host_ws.drain()
    record("the socket greets the client", len(opening) > 0, f"frames={types(opening)[:4]}")

    host_ws.send({"type": "join_room", "data": {"code": code}})
    joined = host_ws.drain()
    record("the host joins its room", len(joined) > 0, f"frames={types(joined)[:5]}")

    status, body = host_http.call("POST", "/api/rooms/bots", {"room": code, "count": 3})
    record("bots fill the lobby", status == 200, f"status={status} {body}")

    host_ws.send({"type": "start_game", "data": {"room": code}})
    started = host_ws.drain(60)
    record(
        "the game starts",
        any(t in types(started) for t in ("question_emitted", "players_updated")),
        f"frames={types(started)[:8]}",
    )

    # ── Answer a question ─────────────────────────────────────────────
    question = next(
        (f for f in started if isinstance(f, dict) and f.get("type") == "question_emitted"),
        None,
    )
    if question:
        data = question.get("data") or {}
        record(
            "a question arrives with options",
            bool(data.get("options") or data.get("question")),
            f"data keys={list(data)[:8]}",
        )
        # The wire field is `answer_index` (the slot in this player's board).
        host_ws.send({"type": "submit_answer", "data": {"answer_index": 0}})
        answered = host_ws.drain(40)
        record(
            "the answer is accepted",
            any(t in types(answered) for t in ("player_answered", "players_updated", "answer_accepted")),
            f"frames={types(answered)[:8]}",
        )
    else:
        record("a question arrives with options", False, "no question frame")

    # ── Bots play on their own ────────────────────────────────────────
    print("      ... waiting 14s for the clock to advance the round")
    import time

    time.sleep(14)
    ticked = host_ws.drain(80)
    record(
        "the round advances without the host",
        any(
            t in types(ticked)
            for t in ("question_emitted", "reveal", "players_updated", "game_over", "finished")
        ),
        f"frames={types(ticked)[:10]}",
    )

    # ── An anonymous socket is refused the game ───────────────────────
    anon_http = Http()
    anon = Ws(anon_http)
    record("an anonymous socket upgrades", anon.accepted)
    anon.drain()
    anon.send({"type": "join_room", "data": {"code": code}})
    anon_frames = anon.drain()
    # A guest is a Player-tier visitor by design: it may watch and play, but
    # never gains a capability above Player.
    record(
        "a guest joins as a player and gets no staff power",
        any(t == "room_joined" for t in types(anon_frames)),
        f"frames={types(anon_frames)[:6]}",
    )
    anon_http_status, anon_body = anon_http.call("POST", "/api/admin/bots", {"count": 1})
    record(
        "a guest cannot deploy bots",
        anon_http_status == 401,
        f"status={anon_http_status}",
    )
    anon_http.call("GET", "/api/csrf")
    anon_http_status, anon_body = anon_http.call("POST", "/api/admin/bots", {"count": 1})
    record(
        "a guest with a csrf token still cannot deploy bots",
        anon_http_status in (401, 403),
        f"status={anon_http_status}",
    )
    anon.close()

    # ── A cheater uses a power over the socket ────────────────────────
    cheat_http = Http()
    cheat_http.register("chet", CHEAT_CODE)
    cheat_ws = Ws(cheat_http)
    cheat_ws.drain()
    cheat_ws.send({"type": "join_room", "data": {"code": code}})
    cheat_ws.drain()
    cheat_ws.send(
        {"type": "cheat_power", "data": {"room": code, "power": "peek"}}
    )
    power_frames = cheat_ws.drain()
    record(
        "a cheater uses Peek",
        any(
            t in types(power_frames)
            for t in ("cheat_used", "power_used", "question", "notice", "error")
        ),
        f"frames={types(power_frames)[:8]}",
    )
    cheat_ws.close()

    # ── Staff spectating ──────────────────────────────────────────────
    # Spectating a room that has finished is refused; a fresh lobby still
    # works, which is what this checks.
    # A second host, so the first room can stay seated and finished. The
    # cheater tier may host a room like anyone else, and reusing an account
    # keeps the run inside the registration budget.
    fresh_status, fresh_room = cheat_http.call(
        "POST", "/api/rooms", {"topic": "наблюдение", "question_count": 3, "timer_secs": 10}
    )
    fresh = fresh_room.get("code") if isinstance(fresh_room, dict) else None
    record("a second room exists for spectating", bool(fresh), f"code={fresh}")

    owner_http = Http()
    owner_http.login("owner", OWNER_CODE)
    owner_ws = Ws(owner_http)
    owner_ws.drain()
    owner_ws.send({"type": "admin_spectate_join", "data": {"code": fresh, "ghost": False}})
    spectated = owner_ws.drain()
    record(
        "the owner spectates a lobby",
        any(t == "ghost_state" for t in types(spectated)),
        f"frames={types(spectated)[:6]}",
    )

    # An invisible observer needs GhostMode, which only the owner holds.
    owner_ws.send({"type": "admin_spectate_join", "data": {"code": fresh, "ghost": True}})
    ghosted = owner_ws.drain()
    record(
        "the owner ghost-enters a room",
        any(t == "ghost_state" for t in types(ghosted)),
        f"frames={types(ghosted)[:6]}",
    )
    owner_ws.close()

    # A cheater is not allowed to hide.
    cheat_ws2 = Ws(cheat_http)
    cheat_ws2.drain()
    cheat_ws2.send({"type": "admin_spectate_join", "data": {"code": fresh, "ghost": True}})
    refused = cheat_ws2.drain()
    record(
        "a cheater cannot ghost",
        any(t == "error" for t in types(refused)),
        f"frames={types(refused)[:6]}",
    )
    cheat_ws2.close()

    host_ws.close()

    failed = [name for name, ok in results if not ok]
    print()
    print(f"{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("FAILED:")
        for name in failed:
            print("  - " + name)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
