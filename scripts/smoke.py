#!/usr/bin/env python3
"""End-to-end smoke test against a running BrainStorm instance.

Exercises the real HTTP and WebSocket surface: register, log in, create a room,
play a whole game and read the leaderboard. Run after `scripts/up.sh`:

    pip install websockets
    python3 scripts/smoke.py [--base http://localhost:5000]
"""

from __future__ import annotations

import argparse
import asyncio
import json
import random
import string
import sys
import urllib.error
import urllib.request

import websockets

def call(
    base: str,
    path: str,
    payload: dict | None = None,
    cookie: str | None = None,
    csrf: str = "",
):
    data = json.dumps(payload).encode() if payload is not None else None
    headers = {"Content-Type": "application/json"}
    if cookie:
        headers["Cookie"] = cookie
    if csrf:
        headers["X-CSRF-Token"] = csrf
    request = urllib.request.Request(
        base + path, data=data, method="POST" if data else "GET", headers=headers
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            body = response.read().decode()
            return response.status, json.loads(body) if body else {}
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()


def login(base: str) -> str:
    username = "smoke_" + "".join(random.choices(string.ascii_lowercase, k=6))
    password = "smoke-" + "".join(random.choices(string.digits, k=10))
    call(base, "/api/auth/register", {"username": username, "password": password})

    data = json.dumps({"username": username, "password": password}).encode()
    request = urllib.request.Request(
        base + "/api/auth/login", data=data, headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        cookies = response.headers.get_all("Set-Cookie") or []
    if not cookies:
        sys.exit("login returned no session cookie")
    print(f"registered and logged in as {username}")
    return cookies[0].split(";")[0]


def csrf_handshake(base: str, cookie: str) -> tuple[str, str]:
    """Double-submit: take the token, keep the cookie, echo the token in a header."""
    request = urllib.request.Request(
        base + "/api/csrf", headers={"Cookie": cookie}
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        token = json.loads(response.read())["token"]
        cookies = response.headers.get_all("Set-Cookie") or []
    pair = next((c.split(";")[0] for c in cookies if c.startswith("csrf_token=")), "")
    if not pair:
        sys.exit("csrf endpoint did not set its cookie")
    return token, pair


async def play(base: str, cookie: str, csrf: str, topic: str) -> tuple[str, float, str]:
    status, room = call(
        base,
        "/api/rooms",
        {"topic": topic, "mode": "classic", "question_count": 5, "timer_secs": 20, "num_options": 4},
        cookie,
        csrf,
    )
    if status not in (200, 201):
        sys.exit(f"room creation failed: {status} {room}")
    code = room["room"]["code"]

    ws_url = base.replace("http", "ws", 1) + "/ws"
    async with websockets.connect(ws_url, additional_headers={"Cookie": cookie}) as ws:
        await ws.send(json.dumps({"type": "join_room", "data": {"code": code}}))
        while json.loads(await asyncio.wait_for(ws.recv(), 15))["type"] != "room_joined":
            pass

        started = asyncio.get_running_loop().time()
        await ws.send(json.dumps({"type": "start_game", "data": {}}))
        first_question_after = None
        source = ""
        answered = 0
        while True:
            message = json.loads(await asyncio.wait_for(ws.recv(), 90))
            kind = message["type"]
            if kind == "question_emitted":
                if first_question_after is None:
                    first_question_after = asyncio.get_running_loop().time() - started
                    source = message["data"].get("source", "")
                await ws.send(json.dumps({"type": "submit_answer", "data": {"answer_index": 0}}))
                answered += 1
            elif kind == "game_over":
                break

    if not answered:
        sys.exit("no questions were served")
    return code, first_question_after, source


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://localhost:5000")
    args = parser.parse_args()

    status, ready = call(args.base, "/readyz")
    if status != 200:
        sys.exit(f"backend is not ready: {ready}")
    print(f"backend ready: {ready}")

    cookie = login(args.base)
    csrf, csrf_cookie = csrf_handshake(args.base, cookie)

    code, latency, source = asyncio.run(play(args.base, f"{cookie}; {csrf_cookie}", csrf, "Космос"))
    print(f"game 1  room={code}  first question in {latency:.2f}s  source={source}")

    code, latency, source = asyncio.run(play(args.base, f"{cookie}; {csrf_cookie}", csrf, "Космос"))
    print(f"game 2  room={code}  first question in {latency:.2f}s  source={source}")
    if latency > 3:
        sys.exit("repeat topic was not served from the question bank")

    status, board = call(args.base, "/api/leaderboard/top")
    entries = board.get("entries") or board.get("players") or []
    if status != 200 or not entries:
        sys.exit(f"leaderboard is empty: {status} {board}")
    print(f"leaderboard: {len(entries)} entries, top {entries[0].get('username')}")
    print("smoke test passed")


if __name__ == "__main__":
    main()
