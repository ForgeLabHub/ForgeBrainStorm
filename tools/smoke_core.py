#!/usr/bin/env python3
"""End-to-end smoke test for the ForgeBrain runtime.

Boots nothing: point it at a running server. It walks the paths a browser takes —
log in, register, create a room, fetch the web client, join over a WebSocket, start
a round, answer, chat, get refused where a refusal is expected — and exits non-zero
if any of them misbehave.

    python3 tools/smoke_core.py --base http://localhost:8787
    python3 tools/smoke_core.py --base https://quiz.example.com --owner-password …

The server must have been started with a known owner password for the login
check, or with no owner password at all (then the first boot prints one and this
script skips that check).
"""
from __future__ import annotations

import argparse
import base64
import http.cookiejar
import json
import os
import socket
import struct
import sys
import urllib.error
import urllib.parse
import urllib.request

FAILURES: list[str] = []


def check(name: str, condition: bool, detail: str = "") -> None:
    print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail else ""))
    if not condition:
        FAILURES.append(name)


class Session:
    """A browser session: one cookie jar, CSRF header attached automatically."""

    def __init__(self, base: str) -> None:
        self.base = base
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.jar)
        )

    def csrf(self) -> str:
        return next((c.value for c in self.jar if c.name == "fb_csrf"), "")

    def req(self, path: str, method: str = "GET", body=None, csrf: bool = True):
        data = json.dumps(body).encode() if body is not None else None
        request = urllib.request.Request(self.base + path, data=data, method=method)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        if csrf and self.csrf():
            request.add_header("X-CSRF-Token", self.csrf())
        try:
            response = self.opener.open(request)
            return response.status, json.loads(response.read() or b"null")
        except urllib.error.HTTPError as error:
            raw = error.read()
            try:
                return error.code, json.loads(raw or b"null")
            except ValueError:
                return error.code, {"raw": raw.decode(errors="replace")}

    def fetch(self, path: str):
        response = self.opener.open(self.base + path)
        return response.headers.get("content-type", ""), response.read()


class WS:
    """Just enough WebSocket to talk to this server: masked frames, text only."""

    def __init__(self, session: Session) -> None:
        parts = urllib.parse.urlparse(session.base)
        self.host = parts.hostname
        self.port = parts.port or (443 if parts.scheme == "https" else 80)
        self.sock = socket.create_connection((self.host, self.port), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        cookie = "; ".join(f"{c.name}={c.value}" for c in session.jar)
        self.sock.sendall(
            (
                f"GET /ws HTTP/1.1\r\nHost: {self.host}:{self.port}\r\n"
                f"Upgrade: websocket\r\nConnection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                f"Origin: {session.base}\r\nCookie: {cookie}\r\n\r\n"
            ).encode()
        )
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise RuntimeError("connection closed during the handshake")
            head += chunk
        status = head.split(b"\r\n", 1)[0]
        if b"101" not in status:
            raise RuntimeError(f"handshake refused: {status!r}")
        self.buffer = head.split(b"\r\n\r\n", 1)[1]
        self.seen: list[str] = []

    def send(self, payload, opcode: int = 0x1) -> None:
        data = payload.encode() if isinstance(payload, str) else payload
        mask = os.urandom(4)
        masked = bytes(byte ^ mask[i % 4] for i, byte in enumerate(data))
        header = bytes([0x80 | opcode])
        length = len(data)
        if length < 126:
            header += bytes([0x80 | length])
        elif length < 65536:
            header += bytes([0x80 | 126]) + struct.pack("!H", length)
        else:
            header += bytes([0x80 | 127]) + struct.pack("!Q", length)
        self.sock.sendall(header + mask + masked)

    def _need(self, count: int) -> None:
        while len(self.buffer) < count:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("connection closed")
            self.buffer += chunk

    def recv(self):
        while True:
            self._need(2)
            opcode, length, offset = self.buffer[0] & 0x0F, self.buffer[1] & 0x7F, 2
            if length == 126:
                self._need(4)
                length, offset = struct.unpack("!H", self.buffer[2:4])[0], 4
            elif length == 127:
                self._need(10)
                length, offset = struct.unpack("!Q", self.buffer[2:10])[0], 10
            self._need(offset + length)
            payload = self.buffer[offset : offset + length]
            self.buffer = self.buffer[offset + length :]
            if opcode == 0x1:
                frame = json.loads(payload)
                self.seen.append(frame.get("type"))
                return frame
            if opcode == 0x8:
                raise RuntimeError(f"server closed the socket: {payload!r}")
            if opcode == 0x9:
                self.send(payload, opcode=0xA)

    def until(self, kind: str, limit: int = 80):
        for _ in range(limit):
            frame = self.recv()
            if frame.get("type") == kind:
                return frame
        raise AssertionError(f"no {kind} in {self.seen}")

    def close(self) -> None:
        try:
            self.send(b"", opcode=0x8)
        finally:
            self.sock.close()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="http://localhost:8787")
    parser.add_argument("--owner-user", default="owner")
    parser.add_argument("--owner-password", default=os.environ.get("FORGEBRAIN_OWNER_CODE"))
    args = parser.parse_args()
    base = args.base.rstrip("/")

    # ── HTTP: accounts and rooms ──────────────────────────────────────────
    host = Session(base)
    if args.owner_password:
        status, _ = host.req(
            "/api/auth/login",
            "POST",
            {"username": args.owner_user, "password": args.owner_password},
        )
        check("the owner can log in", status == 200, str(status))
    else:
        print("SKIP owner login (no --owner-password)")

    player = Session(base)
    username = f"smoke{os.urandom(3).hex()}"
    status, _ = player.req(
        "/api/auth/register",
        "POST",
        {"username": username, "password": "longenough1"},
        csrf=False,
    )
    check("a player can register", status == 200, str(status))

    status, body = player.req("/api/rooms", "POST", {"mode": "classic", "topic": "code"})
    code = (body or {}).get("code", "")
    check("creating a room returns a six-character code", status == 200 and len(code) == 6, f"{status} {body}")
    check("room codes avoid ambiguous glyphs", not set(code) & set("IO01"), code)

    status, _ = player.req(f"/api/rooms/{code}")
    check("the room is readable by its code", status == 200, str(status))
    status, _ = player.req("/api/rooms", "POST", {"mode": "classic"})
    check(
        "an abandoned room does not lock the host out of a new one",
        status == 200,
        str(status),
    )
    status, _ = Session(base).req("/api/rooms", "POST", {"mode": "classic"}, csrf=False)
    check("a guest cannot create a room", status == 401, str(status))

    # ── The web client the server serves ──────────────────────────────────
    for path, expected, minimum in [
        ("/app.css", "text/css", 1000),
        ("/boot.js", "javascript", 1000),
        ("/wasm/forgebrain_frontend.wasm", "application/wasm", 100_000),
    ]:
        content_type, data = player.fetch(path)
        check(
            f"{path} is served ({len(data)} bytes)",
            expected in content_type and len(data) >= minimum,
            content_type,
        )

    # ── WebSocket: a whole round ──────────────────────────────────────────
    ws = WS(player)
    ws.send(json.dumps({"type": "join_room", "data": {"code": code}}))
    joined = ws.until("room_joined")
    check("the host joins over the socket", joined["data"]["code"] == code)
    status, _ = player.req("/api/rooms", "POST", {"mode": "classic"})
    check("a present host cannot open a second room", status == 409, str(status))

    if args.owner_password:
        status, body = host.req(f"/api/admin/rooms/{code}")
        check(
            "staff can inspect the joined room",
            status == 200 and len(body.get("players", [])) == 1,
            str(status),
        )

    ws.send(json.dumps({"type": "start_game"}))
    question = ws.until("question_emitted").get("data", {})
    check("starting the game broadcasts a question", "question" in question, str(list(question))[:60])
    options = question.get("question", {}).get("options", [])
    check("the board has 2–6 options", 2 <= len(options) <= 6, str(len(options)))
    check("the question carries a clock", isinstance(question.get("time_remaining"), int))

    ws.send(json.dumps({"type": "submit_answer", "data": {"answer_index": 0}}))
    answered = ws.until("player_answered").get("data", {})
    check(
        "an answer is scored",
        answered.get("correct") is not None or "slot" in answered,
        str(answered)[:80],
    )

    ws.send(json.dumps({"type": "chat_send", "data": {"text": "привет из смоук-теста"}}))
    chat = ws.until("chat")
    check("chat reaches the room", "привет" in chat["data"]["text"])

    # ── Refusals happen where they should ─────────────────────────────────
    guest = WS(Session(base))
    guest.send(json.dumps({"type": "start_game"}))
    refused = guest.until("error").get("data", {})
    check("an anonymous socket cannot start a game", refused.get("code") == "no_room", str(refused))

    guest.send(json.dumps({"type": "join_room", "data": {"code": code}}))
    guest.until("room_joined")
    guest.send(json.dumps({"type": "cheat_power", "data": {"power": "peek"}}))
    denied = guest.until("error").get("data", {})
    check(
        "a player without power.use is denied",
        denied.get("code") in ("forbidden", "no_permission"),
        str(denied),
    )

    ws.send(json.dumps({"type": "leave_room"}))
    ws.until("room_left")
    check("leaving is acknowledged", True)

    for socket_ in (ws, guest):
        socket_.close()

    print()
    if FAILURES:
        print(f"{len(FAILURES)} FAILED: {FAILURES}")
        return 1
    print("all smoke checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
