"""End-to-end smoke test for chat, emoji and the extended cheater powers.

Talks to the real backend over HTTP + WebSocket, so it exercises the same paths
the Svelte client uses. Run with the dev server up:

    python3 tools/smoke_chat_cheat.py [http://localhost:5000]
"""

import asyncio
import json
import os
import pathlib
import subprocess
import sys
import time

import requests
import websockets

BASE = (sys.argv[1] if len(sys.argv) > 1 else "http://localhost:5000").rstrip("/")
WS = BASE.replace("https://", "wss://").replace("http://", "ws://") + "/ws"


def database_url():
    """Operator DSN, so the script can promote accounts it just registered."""
    url = os.environ.get("DATABASE_URL", "")
    if not url:
        env_file = pathlib.Path(__file__).resolve().parent.parent / ".env"
        if env_file.exists():
            for line in env_file.read_text().splitlines():
                if line.startswith("DATABASE_URL="):
                    url = line.split("=", 1)[1].strip().strip('"')
                    break
    return url


def promote(username, role):
    """Grant a hidden role the only way it exists: operator SQL.

    Registration always creates a `player` — no password, username or request
    field can hand out `cheater`/`admin`/`owner` (see docs/roles.md).
    """
    if role not in {"player", "cheater", "admin", "owner"}:
        raise SystemExit(f"refusing unknown role {role!r}")
    url = database_url()
    if not url:
        raise SystemExit("DATABASE_URL is required to promote a smoke-test account")
    statement = "UPDATE users SET role = %s WHERE username = %s"
    try:
        import psycopg
    except ImportError:
        subprocess.run(
            [
                "psql",
                url,
                "-v",
                "ON_ERROR_STOP=1",
                "-q",
                "-c",
                f"UPDATE users SET role = '{role}' WHERE username = '{username}'",
            ],
            check=True,
            capture_output=True,
        )
        return
    with psycopg.connect(url) as connection:
        with connection.cursor() as cursor:
            cursor.execute(statement, (role, username))
            assert cursor.rowcount == 1, f"no such account: {username}"
        connection.commit()


# Enough entropy for the 12-character floor; the role comes from `promote`.
CHEAT_PASSWORD = "cheater-password-1234"
ADMIN_PASSWORD = "admin-password-12345"
STAMP = str(int(time.time()))[-6:]


def register(username, password):
    session = requests.Session()
    response = session.post(
        f"{BASE}/api/auth/register",
        json={"username": username, "password": password},
        timeout=10,
    )
    assert response.status_code == 201, (response.status_code, response.text)
    # The session cookie is `Secure`, so `requests` refuses to send it over
    # plain http; pin it as a header to keep the local smoke test honest.
    session.headers["Cookie"] = cookie_header(session)
    return session


def csrf_token(session):
    """Fetch a CSRF token and pin it the way the browser would.

    The smoke client pins `Cookie` by hand (the session cookie is `Secure`, so
    `requests` will not resend it over plain http), which also means the token
    cookie has to be appended to that same header.
    """
    cached = getattr(session, "_csrf_token", None)
    if cached:
        return cached
    response = session.get(f"{BASE}/api/csrf", timeout=10)
    raw = response.headers.get("set-cookie", "")
    token = ""
    for part in raw.split(";"):
        part = part.strip()
        if part.startswith("csrf_token="):
            token = part.split("=", 1)[1]
            break
    assert token, f"no csrf cookie in {response.status_code}: {raw!r}"
    session.headers["Cookie"] = f"{session.headers.get('Cookie', '')}; csrf_token={token}"
    session._csrf_token = token
    return token


def write(session, path, payload):
    """POST with the double-submit CSRF pair the browser sends on every write."""
    token = csrf_token(session)
    response = session.post(
        f"{BASE}{path}",
        json=payload,
        headers={"X-CSRF-Token": token},
        timeout=10,
    )
    assert not (response.status_code == 403 and "csrf" in response.text.lower()), (
        f"csrf rejected: {response.text}"
    )
    return response


def create_room(session, topic="Космос", mode="classic"):
    response = write(
        session,
        "/api/rooms",
        {"topic": topic, "mode": mode, "question_count": 3, "timer_secs": 60},
    )
    assert response.status_code in (200, 201), (response.status_code, response.text)
    body = response.json()
    return body.get("code") or body.get("room", {}).get("code")


def admin_call(session, path, payload=None):
    if payload is None:
        return session.get(f"{BASE}/api/admin{path}", timeout=10)
    return write(session, f"/api/admin{path}", payload)


def cookie_header(session):
    return "; ".join(f"{name}={value}" for name, value in session.cookies.items())


class Peer:
    def __init__(self, name, session):
        self.name = name
        self.session = session
        self.ws = None
        self.events = []
        self.powers = {}

    async def connect(self):
        self.ws = await websockets.connect(
            WS, additional_headers={"Cookie": cookie_header(self.session)}
        )
        asyncio.create_task(self._pump())

    async def _pump(self):
        try:
            async for raw in self.ws:
                event = json.loads(raw)
                if event.get("type") == "cheat_state":
                    self.powers = event["data"]["powers"]
                self.events.append(event)
        except Exception:
            pass

    async def send(self, kind, data=None):
        await self.ws.send(json.dumps({"type": kind, "data": data or {}}))

    async def wait_score(self, minimum, timeout=15):
        """Wait until this player's score reaches `minimum`."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            for event in list(self.events):
                if event.get("type") != "players_updated":
                    continue
                for player in event["data"]["players"]:
                    if player["name"] == self.name and player["score"] >= minimum:
                        return player["score"]
            await asyncio.sleep(0.05)
        raise AssertionError(f"{self.name}: score never reached {minimum}")

    async def wait_for(self, kind, timeout=15):
        deadline = time.time() + timeout
        while time.time() < deadline:
            for event in self.events:
                if event.get("type") == kind:
                    self.events.remove(event)
                    return event.get("data") or {}
            await asyncio.sleep(0.05)
        raise AssertionError(f"{self.name}: no '{kind}' event; got {self.events[-5:]}")


    async def wait_exact(self, predicate, timeout=15):
        """Return the first event whose payload satisfies `predicate`."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            for event in list(self.events):
                if predicate(event):
                    self.events.remove(event)
                    return event.get("data") or {}
            await asyncio.sleep(0.05)
        raise AssertionError(f"{self.name}: no matching event; got {self.events[-5:]}")

    async def silence_for(self, duration, kind):
        """Assert that nothing of `kind` arrives within `duration` seconds."""
        deadline = time.time() + duration
        while time.time() < deadline:
            for event in list(self.events):
                if event.get("type") == kind:
                    raise AssertionError(f"{self.name}: unexpected '{kind}': {event}")
            await asyncio.sleep(0.05)

    async def join(self, code, timeout=15):
        await self.send("join_room", {"code": code})
        await self.wait_for("room_joined", timeout=timeout)

    async def leave(self):
        """Leave the room and reconnect: leaving ends the socket by design."""
        await self.send("leave_room")
        await asyncio.sleep(0.3)
        try:
            await self.ws.close()
        except Exception:
            pass
        self.events.clear()
        await self.connect()


async def extended_powers():
    """Exercise every power added in this iteration over the real protocol.

    Two cheaters and one plain player are needed: some powers attack another
    player (`curse`, `decoy`) or are absorbed by a rival (`shield`), and a team
    room is required for `portal`.
    """
    stamp = f"{STAMP}x"
    mag = Peer(f"mag_{stamp}", register(f"mag_{stamp}", CHEAT_PASSWORD))
    promote(mag.name, "cheater")
    rival = Peer(f"rival_{stamp}", register(f"rival_{stamp}", CHEAT_PASSWORD))
    promote(rival.name, "cheater")
    guest = Peer(f"guest_{stamp}", register(f"guest_{stamp}", "player-password-1234"))
    print(f"extended accounts: {mag.name}, {rival.name}, {guest.name}")

    peers = (mag, rival, guest)
    for peer in peers:
        await peer.connect()

    # --- room A: team mode, one question, defensive and disruptive powers ---
    code = create_room(mag.session, mode="team")
    for peer in peers:
        await peer.join(code)
    await mag.send("start_game")
    for peer in peers:
        await peer.wait_for("question_emitted", timeout=60)
    print(f"team room {code}: question emitted")

    # peek first: chaos shuffles the guest's screen and the answers have to be
    # translated back, which is only provable against a known correct index.
    await mag.send("cheat_power", {"power": "peek"})
    canonical = (await mag.wait_for("cheat_reveal"))["correct_index"]

    await mag.send("cheat_power", {"power": "shield"})
    shield = await mag.wait_for("effect_applied")
    assert shield["kind"] == "shield" and shield["seconds"] > 0, shield
    print(f"shield ok: active for {shield['seconds']} s")

    await rival.send("cheat_power", {"power": "curse", "target": mag.name})
    blocked = await mag.wait_for("shield_blocked")
    assert blocked["by"] == rival.name and blocked["power"] == "curse", blocked
    print("shield absorbed the rival's curse")

    # An absorbed power is still spent, so the same caster cannot retry at
    # once: the next curse comes from the other cheater.
    await mag.send("cheat_power", {"power": "curse", "target": guest.name})
    cursed = await guest.wait_for("cursed")
    assert cursed["by"] == mag.name, cursed
    print(f"curse ok: {cursed['seconds']} s of halved streak bonus")

    await mag.send("cheat_power", {"power": "chaos"})
    shuffled = await guest.wait_for("options_shuffled")
    order = shuffled["order"]
    assert sorted(order) == [0, 1, 2, 3], shuffled
    display_of_correct = order.index(canonical)
    await guest.send("submit_answer", {"answer_index": display_of_correct})
    await guest.wait_score(1)
    print(f"chaos ok: guest order {order}, answered display {display_of_correct} → scored")

    await mag.send("cheat_power", {"power": "overclock"})
    overclock = await mag.wait_exact(
        lambda event: event.get("type") == "effect_applied"
        and event["data"].get("kind") == "overclock"
    )
    assert overclock["seconds"] > 0, overclock
    print(f"overclock ok: {overclock['seconds']} s")

    # Drop older announcements first: the check is about *this* power.
    await asyncio.sleep(0.3)
    guest.events.clear()
    await mag.send("cheat_power", {"power": "phantom"})
    phantom = await mag.wait_exact(
        lambda event: event.get("type") == "effect_applied"
        and event["data"].get("kind") == "phantom"
    )
    assert phantom["seconds"] > 0, phantom
    # The one power that must stay quiet: announcing it would defeat it.
    await guest.silence_for(0.6, "cheat_used")
    print("phantom ok: applied and never announced")

    await mag.send("cheat_power", {"power": "portal"})
    moved = await mag.wait_for("team_changed")
    assert moved["player"] == mag.name, moved
    print(f"portal ok: team {moved['team']} ({moved['team_name']})")

    await rival.send("cheat_power", {"power": "decoy"})
    decoy = await rival.wait_for("decoy_sent")
    assert decoy["subject"] != rival.name, decoy
    # The fake has to be indistinguishable from a real use: no marker in the
    # payload, the announced player is the scapegoat, and only the caster is
    # told (through `decoy_sent`) that nothing happened.
    seen = await guest.wait_exact(
        lambda event: event.get("type") == "cheat_used"
        and event["data"].get("player") == decoy["subject"]
        and event["data"].get("power") == decoy["power"]
    )
    assert "decoy" not in seen, seen
    print(f"decoy ok: room saw «{seen['power']}» from {seen['player']}, no marker")

    for peer in peers:
        await peer.leave()

    # --- room B: classic, rewards that need a live question ------------------
    code = create_room(mag.session, mode="classic")
    for peer in peers:
        await peer.join(code)
    await mag.send("start_game")
    prompts = {}
    for peer in peers:
        prompts[peer.name] = await peer.wait_for("question_emitted", timeout=60)
    print(f"classic room {code}: question emitted")

    # A new room means a new question, so the correct index has to be re-read.
    await mag.send("cheat_power", {"power": "peek"})
    canonical = (await mag.wait_for("cheat_reveal"))["correct_index"]

    # `reroll` rewrites the canonical list and re-emits the question, so the
    # assertion is on the new option order every player receives.
    before = list(prompts[rival.name]["question"]["options"])
    await mag.send("cheat_power", {"power": "reroll"})
    rerolled = await rival.wait_for("question_emitted")
    after = list(rerolled["question"]["options"])
    assert sorted(rerolled["question"]["options"]) == sorted(before), (before, after)
    assert after != before, (before, after)
    print(f"reroll ok: options now {after}")

    # Reroll permutes the canonical list, so the correct index moved with it.
    await mag.send("cheat_power", {"power": "peek"})
    canonical = (await mag.wait_for("cheat_reveal"))["correct_index"]

    # rewind: a wrong answer is undone, then the same question pays out.
    # `question_result` only fires once everyone has answered, so the proof
    # here is the `rewound` event followed by a score.
    wrong = next(index for index in range(4) if index != canonical)
    await mag.send("submit_answer", {"answer_index": wrong})
    await asyncio.sleep(0.4)
    await mag.send("cheat_power", {"power": "rewind"})
    rewound = await mag.wait_for("rewound")
    assert rewound["answer_open"] is True, rewound
    print("rewind ok: wrong answer undone")

    await mag.send("submit_answer", {"answer_index": canonical})
    await mag.wait_score(1)
    print("rewind ok: second answer scored")

    # magnet: another player's correct answer pays the caster.
    await mag.send("cheat_power", {"power": "magnet"})
    magnet = await mag.wait_exact(
        lambda event: event.get("type") == "effect_applied"
        and event["data"].get("kind") == "magnet"
    )
    assert magnet["seconds"] > 0, magnet
    await rival.send("cheat_power", {"power": "peek"})
    rival_canonical = (await rival.wait_for("cheat_reveal"))["correct_index"]
    await rival.send("submit_answer", {"answer_index": rival_canonical})
    paid = await mag.wait_for("magnet_paid")
    assert paid["points"] > 0, paid
    print(f"magnet ok: +{paid['points']} from {paid['from']}")

    # nova: points for the caster, everyone else blinded. It needs a live
    # question, so it comes before the room is drained of questions.
    await mag.send("cheat_power", {"power": "nova"})
    nova = await mag.wait_for("nova_fired")
    assert nova["points"] > 0 and nova["blinded"] >= 1, nova
    blinded = await guest.wait_for("blinded")
    assert blinded["seconds"] >= 1, blinded
    print(f"nova ok: +{nova['points']} points, {nova['blinded']} blinded")

    for peer in peers:
        await peer.leave()

    # --- room C: crown pays only when the caster is behind -------------------
    code = create_room(mag.session, mode="classic")
    for peer in (mag, rival):
        await peer.join(code)
    await mag.send("start_game")
    await mag.wait_for("question_emitted", timeout=60)
    await rival.wait_for("question_emitted", timeout=60)
    print(f"crown room {code}: question emitted")

    await rival.send("cheat_power", {"power": "peek"})
    rival_canonical = (await rival.wait_for("cheat_reveal"))["correct_index"]
    await rival.send("submit_answer", {"answer_index": rival_canonical})
    await rival.wait_score(1)

    # The crown only pays a caster who is behind, so the first question is
    # spent giving the rival a lead nobody can tie.
    await mag.send("cheat_power", {"power": "peek"})
    mag_canonical = (await mag.wait_for("cheat_reveal"))["correct_index"]
    await mag.send("submit_answer", {"answer_index": (mag_canonical + 1) % 4})
    next_question = await mag.wait_for("question_emitted")
    print(f"crown: rival leads, next question {next_question['index']}")

    await mag.send("cheat_power", {"power": "crown"})
    armed = await mag.wait_exact(
        lambda event: event.get("type") == "cheat_used"
        and event["data"].get("power") == "crown"
    )
    assert armed["player"] == mag.name, armed
    await mag.send("cheat_power", {"power": "peek"})
    mag_canonical = (await mag.wait_for("cheat_reveal"))["correct_index"]
    await mag.send("submit_answer", {"answer_index": mag_canonical})
    crown = await mag.wait_for("crown_paid")
    assert crown["points"] > 0, crown
    print(f"crown ok: +{crown['points']} while behind")


async def main():
    cheater = Peer(f"cheat_{STAMP}", register(f"cheat_{STAMP}", CHEAT_PASSWORD))
    promote(cheater.name, "cheater")
    victim = Peer(f"player_{STAMP}", register(f"player_{STAMP}", "player-password-1234"))
    print(f"accounts: {cheater.name} (cheater), {victim.name}")

    code = create_room(cheater.session)
    print(f"room: {code}")

    await cheater.connect()
    await victim.connect()
    await cheater.send("join_room", {"code": code})
    joined = await cheater.wait_for("room_joined")
    assert joined["is_host"] is True
    await victim.send("join_room", {"code": code})
    await victim.wait_for("room_joined")
    print("both joined")

    await cheater.send("start_game")
    question = await cheater.wait_for("question_emitted", timeout=60)
    await victim.wait_for("question_emitted", timeout=60)
    print(f"question: {question['question']['question'][:50]!r}")

    # --- peek, then put points on the table ------------------------------
    # Leech and swap need somebody with a score, and the victim is the only
    # other player, so this comes before the curses that zero their answers.
    await cheater.wait_for("cheat_state")
    await cheater.send("cheat_power", {"power": "peek"})
    reveal = await cheater.wait_for("cheat_reveal")
    await victim.send("submit_answer", {"answer_index": reveal["correct_index"]})
    score = await victim.wait_score(1)
    print(f"peek ok: correct index {reveal['correct_index']}, victim at {score} points")

    # --- leech: 25 from every other player -------------------------------
    await cheater.send("cheat_power", {"power": "leech"})
    leeched = await cheater.wait_for("cheat_used")
    assert leeched["power"] == "leech" and leeched["points"] > 0, leeched
    print(f"leech ok: {leeched['points']} points from {leeched['victims']} players")

    # --- swap: trade places with the leader ------------------------------
    await cheater.send("cheat_power", {"power": "swap"})
    swapped = await cheater.wait_for("cheat_used")
    assert swapped["power"] == "swap", swapped
    assert swapped["to"] > swapped["from"], swapped
    print(f"swap ok: {swapped['from']} -> {swapped['to']} points")

    # --- chat -------------------------------------------------------------
    await victim.send("chat_send", {"text": "  привет   всем  "})
    chat = await cheater.wait_for("chat_message")
    assert chat["text"] == "привет всем", chat
    assert chat["from"] == victim.name, chat
    print(f"chat ok: {chat['from']}: {chat['text']}")

    # flood control: two messages back to back
    await victim.send("chat_send", {"text": "ещё"})
    error = await victim.wait_for("error")
    assert error["code"] == "chat_too_fast", error
    print("flood control ok")

    # --- emoji ------------------------------------------------------------
    await asyncio.sleep(0.5)  # the 400 ms gap between two messages is per player
    await victim.send("emoji", {"emoji": "🔥", "target": cheater.name})
    throw = await cheater.wait_for("emoji")
    assert throw["emoji"] == "🔥", throw
    print(f"emoji ok: {throw['from']} -> {throw['target']}")

    await asyncio.sleep(0.5)
    await victim.send("emoji", {"emoji": "💥"})
    error = await victim.wait_for("error")
    assert error["code"] == "emoji_not_allowed", error
    print("emoji palette enforced")

    # --- cheater powers ---------------------------------------------------
    await cheater.send("cheat_power", {"power": "mute", "target": victim.name})
    muted = await victim.wait_for("muted")
    assert muted["by"] == cheater.name, muted
    print("mute ok")

    await victim.send("chat_send", {"text": "мне можно?"})
    error = await victim.wait_for("error")
    assert error["code"] == "chat_muted", error
    print("muted player is silenced")

    # a repeated mute must not burn a second use
    await cheater.wait_for("cheat_state")
    before = cheater.powers["mute"]
    await cheater.send("cheat_power", {"power": "mute", "target": victim.name})
    error = await cheater.wait_for("error")
    assert error["code"] == "cheat_no_effect", error
    await cheater.wait_for("cheat_state")
    assert cheater.powers["mute"] == before, (before, cheater.powers)
    print("no-op power refunded")

    await cheater.send("cheat_power", {"power": "jinx", "target": victim.name})
    await victim.wait_for("jinxed")
    print("jinx ok")

    await cheater.send(
        "cheat_power",
        {
            "power": "rewrite",
            "payload": {
                "question": "Кто здесь читер?",
                "options": ["Я", "Ты", "Он"],
                "correct_index": 0,
            },
        },
    )
    rewritten = await victim.wait_for("question_emitted")
    assert rewritten["question"]["question"] == "Кто здесь читер?", rewritten
    print("rewrite ok")

    # --- blind: the victim cannot answer while it lasts -------------------
    await cheater.send("cheat_power", {"power": "blind", "target": victim.name})
    blinded = await victim.wait_for("blinded")
    assert blinded["seconds"] >= 1, blinded
    await victim.send("submit_answer", {"answer_index": 0})
    error = await victim.wait_for("error")
    assert error["code"] == "blinded", error
    print(f"blind ok: {blinded['seconds']} s, answer refused")

    # --- hint: two wrong options disappear for the cheater only -----------
    await cheater.send("cheat_power", {"power": "hint"})
    hidden = await cheater.wait_for("options_hidden")
    assert len(hidden["indexes"]) == 2, hidden
    print(f"hint ok: options {hidden['indexes']} hidden")

    # a mistyped victim must not burn the budget
    await cheater.wait_for("cheat_state")
    before = cheater.powers["hijack"]
    await cheater.send("cheat_power", {"power": "hijack", "target": "нет-такого"})
    error = await cheater.wait_for("error")
    assert error["code"] == "cheat_no_target", error
    print("unknown victim rejected")

    await cheater.send("cheat_power", {"power": "hijack", "target": victim.name})
    hijacked = await victim.wait_for("hijacked")
    assert hijacked["by"] == cheater.name, hijacked
    await asyncio.sleep(0.3)
    after = cheater.powers["hijack"]
    assert before == 1 and after == 0, (before, after)
    print(f"hijack ok: {hijacked['points']} points taken")

    # --- admin panel ------------------------------------------------------
    admin = register(f"admin_{STAMP}", ADMIN_PASSWORD)
    promote(f"admin_{STAMP}", "admin")
    detail = admin_call(admin, f"/rooms/detail?code={code}")
    assert detail.status_code == 200, (detail.status_code, detail.text)
    detail = detail.json()
    assert detail["code"] == code and len(detail["players"]) >= 1, detail
    print(f"admin room detail ok: {len(detail['players'])} players, {detail['state']}")

    announce = admin_call(admin, "/rooms/announce", {"code": code, "message": "тест объявления"})
    assert announce.status_code == 200, announce.text
    await cheater.wait_for("announcement")
    print("admin room announcement ok")

    locked = admin_call(admin, "/rooms/chat_lock", {"code": code, "locked": True})
    assert locked.status_code == 200, locked.text
    await asyncio.sleep(0.3)
    await cheater.send("chat_send", {"text": "а теперь?"})
    error = await cheater.wait_for("error")
    assert error["code"] == "chat_locked", error
    unlocked = admin_call(admin, "/rooms/chat_lock", {"code": code, "locked": False})
    assert unlocked.status_code == 200, unlocked.text
    print("chat lock ok: message refused while frozen")

    cleared = admin_call(admin, "/rooms/chat_clear", {"code": code})
    assert cleared.status_code == 200, cleared.text
    await cheater.wait_for("chat_cleared")
    print("chat clear ok")

    kick = admin_call(admin, "/rooms/kick", {"code": code, "username": victim.name})
    assert kick.status_code == 200, kick.text
    await victim.wait_for("kicked")
    detail = admin_call(admin, f"/rooms/detail?code={code}").json()
    assert all(player["name"] != victim.name for player in detail["players"]), detail
    print("kick ok: player removed from the room")

    # --- ban: the ban must reach an already-open session ------------------
    ban = admin_call(admin, "/ban", {"identifier": victim.name, "reason": "smoke test"})
    assert ban.status_code == 200, ban.text
    assert ban.json()["sessions_revoked"] >= 1, ban.json()
    blocked = victim.session.get(f"{BASE}/api/profile/games", timeout=10)
    assert blocked.status_code in (401, 403), (blocked.status_code, blocked.text)
    print("ban ok: existing session rejected")

    unban = admin_call(admin, "/unban", {"identifier": victim.name})
    assert unban.status_code == 200, unban.text
    print("unban ok")

    print("\n--- extended powers ---")
    await extended_powers()

    print("\nALL CHECKS PASSED")


if __name__ == "__main__":
    asyncio.run(main())
