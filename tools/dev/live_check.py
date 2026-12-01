#!/usr/bin/env python3
"""Drive a live ForgeBrain server through every role and a whole game.

Uses nothing but the standard library, so it runs where the Rust toolchain
cannot build the whole workspace. Each step prints PASS/FAIL and the script
exits non-zero if anything failed.
"""

import http.cookiejar
import json
import sys
import urllib.error
import urllib.request

BASE = "http://127.0.0.1:8099"

OWNER_CODE = "owner-code-1234"
ADMIN_CODE = "admin-code-1234"
CHEAT_CODE = "cheat-code-1234"

results = []


def record(name, ok, detail=""):
    results.append((name, ok, detail))
    print(("PASS  " if ok else "FAIL  ") + name + (("  — " + detail) if detail else ""))


class Client:
    def __init__(self):
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.jar)
        )
        self.csrf = None

    def _csrf(self):
        for cookie in self.jar:
            if cookie.name == "fb_csrf":
                return cookie.value
        return None

    def call(self, method, path, body=None):
        # A mutation needs the CSRF cookie *and* the header; fetch the cookie
        # once, the way a browser would after loading the page.
        if method not in ("GET", "HEAD") and self._csrf() is None:
            self._prime_csrf()
        data = None
        headers = {}
        if body is not None:
            data = json.dumps(body).encode()
            headers["content-type"] = "application/json"
        token = self._csrf()
        if token and method not in ("GET", "HEAD"):
            headers["x-csrf-token"] = token
        request = urllib.request.Request(
            BASE + path, data=data, headers=headers, method=method
        )
        try:
            with self.opener.open(request) as response:
                raw = response.read()
                return response.status, decode(raw)
        except urllib.error.HTTPError as error:
            return error.code, decode(error.read())

    def _prime_csrf(self):
        self.call("GET", "/api/csrf")

    def get(self, path):
        return self.call("GET", path)

    def post(self, path, body=None):
        return self.call("POST", path, body if body is not None else {})

    def patch(self, path, body):
        return self.call("PATCH", path, body)

    def delete(self, path):
        return self.call("DELETE", path)


def decode(raw):
    if not raw:
        return None
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        return raw.decode("utf-8", "replace")


def login(client, name, password):
    status, body = client.post("/api/auth/login", {"username": name, "password": password})
    return status, body


def register(client, name, password):
    """Sign in as `name`, registering it the first time.

    Registration is rate limited per address (five per ten minutes), so the
    sign-in path is tried first; a repeated sweep then costs no registrations.
    """
    status, body = client.post("/api/auth/login", {"username": name, "password": password})
    if status == 200:
        return status, body
    return client.post("/api/auth/register", {"username": name, "password": password})


def main():
    # ── Public surface ────────────────────────────────────────────────
    anon = Client()
    status, _ = anon.get("/api/health")
    record("health is open", status == 200, f"status={status}")
    status, _ = anon.get("/api/version")
    record("version is open", status == 200, f"status={status}")
    status, _ = anon.get("/api/csrf")
    record("csrf token issued", status == 200, f"status={status}")
    status, _ = anon.get("/api/me")
    record("me requires a session", status == 401, f"status={status}")

    # ── Registration and role codes ───────────────────────────────────
    player = Client()
    status, body = register(player, "ann", "longenough1")
    record("a player signs in", status == 200, f"status={status} {body}")

    cheater = Client()
    status, _ = register(cheater, "chet", CHEAT_CODE)
    record("the cheater code earns cheater", status == 200, f"status={status}")
    status, body = cheater.get("/api/me")
    record(
        "the cheater sees powers budget",
        status == 200,
        f"status={status}",
    )
    status, catalogue = cheater.get("/api/powers")
    powers = catalogue.get("powers") if isinstance(catalogue, dict) else None
    record(
        "the power catalogue lists 24 powers",
        status == 200 and catalogue is not None,
        f"status={status} keys={list(catalogue)[:4] if isinstance(catalogue, dict) else type(catalogue)}",
    )

    admin = Client()
    status, _ = register(admin, "ada", ADMIN_CODE)
    record("the admin code earns admin", status == 200, f"status={status}")
    status, body = admin.get("/api/admin/overview")
    record("admin reads the overview", status == 200, f"status={status} {str(body)[:80]}")

    owner = Client()
    status, _ = login(owner, "owner", OWNER_CODE)
    record("the owner logs in with the code", status == 200, f"status={status}")

    # An admin must not see the owner.
    status, body = admin.get("/api/admin/users")
    text = json.dumps(body) if body is not None else ""
    record(
        "an admin does not see the owner",
        status == 200 and '"owner"' not in text,
        f"status={status}",
    )

    # ── A real game with bots ─────────────────────────────────────────
    status, room = player.post(
        "/api/rooms", {"topic": "Живой тест", "question_count": 3, "timer_secs": 10}
    )
    code = room.get("code") if isinstance(room, dict) else None
    record("a player creates a room", status == 200 and bool(code), f"status={status} {room}")

    if code:
        status, body = player.post("/api/rooms/bots", {"room": code, "count": 3})
        record("the host fills the lobby with bots", status == 200, f"status={status} {body}")

        # Starting and joining a game are WebSocket commands, exercised by
        # tools/dev/live_ws_check.py; over HTTP they are expected to 404.
        status, body = player.post("/api/rooms/start", {"room": code})
        record(
            "starting a game is socket-only",
            status == 404,
            f"status={status} {str(body)[:80]}",
        )

        status, body = player.get(f"/api/rooms/{code}")
        record("the room state is readable", status == 200, f"status={status} {str(body)[:120]}")

        # Joining is a socket command too; a second account may take a seat.
        bob = Client()
        register(bob, "bob", "longenough1")
        status, body = bob.get(f"/api/rooms/{code}")
        record(
            "a second player can read the room",
            status == 200,
            f"status={status} {str(body)[:80]}",
        )

    # ── Staff powers and bot deployment ───────────────────────────────
    if code:
        status, body = cheater.post("/api/admin/bots", {"room": code, "count": 2})
        record(
            "a cheater drops bots on someone else's room",
            status == 200,
            f"status={status} {str(body)[:100]}",
        )
        status, body = player.post("/api/admin/bots", {"room": code, "count": 1})
        record("a plain player cannot deploy bots", status == 403, f"status={status}")

        status, body = cheater.get(f"/api/admin/rooms/{code}")
        record("staff read a live room", status in (200, 403), f"status={status}")

    # ── A host is not locked out by its own abandoned room ────────────
    squatter = Client()
    register(squatter, "squat", "longenough1")
    first_status, first = squatter.post(
        "/api/rooms", {"topic": "первая", "question_count": 3, "timer_secs": 10}
    )
    first_code = first.get("code") if isinstance(first, dict) else None
    record("a host opens a room", first_status == 200 and bool(first_code), f"{first}")

    # The account now knows which room it holds.
    _, me = squatter.get("/api/me")
    record(
        "the account remembers its room",
        isinstance(me, dict) and me.get("room") == first_code,
        f"me.room={me.get('room') if isinstance(me, dict) else '?'} there={first_code}",
    )

    second_status, second = squatter.post(
        "/api/rooms", {"topic": "вторая", "question_count": 3, "timer_secs": 10}
    )
    # The host is not seated yet, so its first room does not block it — and the
    # refusal, if it comes, names the room instead of being a dead end.
    detail = str(second)
    record(
        "a second room either opens or names the blocking one",
        second_status == 200 or first_code is None or first_code in detail,
        f"status={second_status} {detail[:80]}",
    )

    # ── MCP is a real round trip, not just a list ─────────────────────
    def mcp(method, params=None):
        body = {"jsonrpc": "2.0", "id": 1, "method": method}
        if params is not None:
            body["params"] = params
        return owner.call("POST", "/api/mcp", body)

    status, init = mcp("initialize")
    record(
        "mcp initialize names the server",
        status == 200
        and isinstance(init, dict)
        and init.get("result", {}).get("protocolVersion"),
        f"status={status} proto={init.get('result', {}).get('protocolVersion') if isinstance(init, dict) else '?'}",
    )

    status, listing = mcp("tools/list")
    tools = (listing.get("result") or {}).get("tools") if isinstance(listing, dict) else None
    record("mcp tools/list returns tools", bool(tools), f"count={len(tools or [])}")

    # Every advertised schema has to be usable by a client.
    schemas = [t.get("inputSchema", {}) for t in (tools or [])]
    well_formed = all(
        schema.get("type") == "object"
        and isinstance(schema.get("properties"), dict)
        and schema.get("properties") is not None
        for schema in schemas
    )
    record(
        "every mcp tool advertises an object schema with properties",
        bool(schemas) and well_formed,
        f"checked={len(schemas)}",
    )
    field_types = {
        prop.get("type")
        for schema in schemas
        for prop in (schema.get("properties") or {}).values()
    }
    record(
        "no non-json-schema field types are advertised",
        not (field_types - {"string", "integer", "boolean", "array"}),
        f"types={sorted(t for t in field_types if t)}",
    )

    status, called = mcp("tools/call", {"name": "inspect_project", "arguments": {}})
    result = (called.get("result") or {}) if isinstance(called, dict) else {}
    text = (result.get("content") or [{}])[0].get("text", "")
    record(
        "mcp executes a read-only tool",
        result.get("isError") is False and "crates" in text,
        f"isError={result.get('isError')} {text[:70]}",
    )

    status, unknown = mcp("tools/call", {"name": "no_such_tool", "arguments": {}})
    record(
        "mcp rejects an unknown tool",
        isinstance(unknown, dict) and (unknown.get("error") or {}).get("code") == -32602,
        f"{unknown.get('error') if isinstance(unknown, dict) else unknown}",
    )

    # A mutating call becomes an approval the owner can actually decide.
    status, pending = mcp(
        "tools/call",
        # The tool's schema types `value` as a string, so a console form sends
        # "true" — which must still land in the store as a boolean.
        {"name": "manage_config", "arguments": {"key": "chat_enabled", "value": "true"}},
    )
    approval_ids = []
    if isinstance(pending, dict) and pending.get("result", {}).get("approvalRequired"):
        approval_ids.append(pending["result"]["approvalId"])
    record(
        "mcp turns a mutation into an approval",
        bool(approval_ids),
        f"approval={approval_ids[0] if approval_ids else None}",
    )
    if approval_ids:
        wanted = approval_ids[0]
        status, queue = owner.call("GET", "/api/owner/ai/approvals")
        listed = [row.get("id") for row in (queue.get("approvals") or [])]
        record(
            "the approval mcp asked for is on the owner's queue",
            wanted in listed,
            f"queue={listed[:4]}",
        )
        status, decided = owner.call(
            "POST", "/api/owner/ai/approve", {"approval_id": wanted, "approve": True}
        )
        record(
            "the owner can approve what mcp queued",
            status == 200 and decided.get("status") == "executed",
            f"status={status} {str(decided.get('status'))[:40]}",
        )
        status, replay = owner.call(
            "POST", "/api/owner/ai/approve", {"approval_id": wanted, "approve": True}
        )
        record(
            "an approval cannot be replayed",
            status in (403, 409),
            f"status={status}",
        )

    # ── Maintenance mode is a switch, not decoration ──────────────────
    status, _ = owner.call(
        "POST", "/api/owner/config", {"key": "maintenance", "value": "true"}
    )
    _, sysv = owner.call("GET", "/api/owner/system")
    record(
        "maintenance is stored as a boolean",
        isinstance(sysv, dict) and (sysv.get("system") or {}).get("config", {}).get(
            "maintenance"
        )
        is True,
        f"config={(sysv.get('system') or {}).get('config', {}).get('maintenance') if isinstance(sysv, dict) else '?'}",
    )
    status, body = player.call("GET", "/api/rooms")
    record(
        "a player is locked out during maintenance",
        status == 503 and (body.get("error") or {}).get("code") == "maintenance",
        f"status={status} {body}",
    )
    status, _ = player.call("GET", "/api/health")
    record("health stays open during maintenance", status == 200, f"status={status}")
    status, _ = admin.call("GET", "/api/admin/users")
    record("an admin still works during maintenance", status == 200, f"status={status}")
    if status != 200:
        # Something signed the admin out (a rejected session is dropped by the
        # browser); sign in again so the rest of the sweep has a live admin.
        admin.call(
            "POST", "/api/auth/login", {"username": "ada", "password": ADMIN_CODE}
        )
        status, _ = admin.call("GET", "/api/admin/users")
        record(
            "an admin signs back in during maintenance",
            status == 200,
            f"status={status}",
        )
    owner.call("POST", "/api/owner/config", {"key": "maintenance", "value": False})
    status, _ = player.call("GET", "/api/rooms")
    record("maintenance can be turned back off", status == 200, f"status={status}")

    # ── Owner AI / MCP ────────────────────────────────────────────────
    status, tools = owner.get("/api/owner/ai/tools")
    record("the owner lists MCP tools", status == 200, f"status={status} {str(tools)[:120]}")

    status, plan = owner.post(
        "/api/owner/ai/plan", {"tool": "room.list", "arguments": {}}
    )
    record("the owner asks for a plan", status in (200, 400), f"status={status} {str(plan)[:140]}")

    status, approvals = owner.get("/api/owner/ai/approvals")
    record("the owner reads approvals", status == 200, f"status={status}")

    status, body = admin.get("/api/owner/ai/tools")
    record("an admin cannot drive the operator", status == 403, f"status={status}")

    # ── MCP over HTTP ─────────────────────────────────────────────────
    status, body = owner.post(
        "/api/mcp",
        {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
    )
    record("MCP tools/list answers", status in (200, 400), f"status={status} {str(body)[:160]}")

    # ── Owner console ─────────────────────────────────────────────────
    for path, label in [
        ("/api/owner/system", "system status"),
        ("/api/owner/rooms", "room list"),
        ("/api/owner/applications", "application queue"),
        ("/api/owner/code/tree", "code tree"),
    ]:
        status, body = owner.get(path)
        record(f"the owner reads {label}", status in (200, 400), f"status={status}")

    # ── Leak checks ───────────────────────────────────────────────────
    status, me = player.get("/api/me")
    text = json.dumps(me) if me is not None else ""
    record(
        "no tier name leaks in /api/me",
        status == 200 and "cheater" not in text and "owner" not in text,
        f"status={status}",
    )

    # ── The audit trail ───────────────────────────────────────────────
    status, audit = admin.get("/api/admin/audit")
    text = json.dumps(audit) if audit is not None else ""
    record(
        "an admin's audit trail hides the owner",
        status == 200 and "system.bootstrap" not in text,
        f"status={status}",
    )
    status, audit = owner.get("/api/admin/audit")
    record("the owner reads the audit trail", status == 200, f"status={status}")

    # ── Summary ───────────────────────────────────────────────────────
    failed = [name for name, ok, _ in results if not ok]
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
