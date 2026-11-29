#!/usr/bin/env bash
# Bring BrainStorm up from any state — fresh sandbox, killed process, stale build.
#
# Everything it needs lives outside the process: the toolchain in .toolchain/,
# configuration in .env, and all game data in Supabase. Re-running it is safe.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TOOLCHAIN="${TOOLCHAIN_DIR:-$ROOT/.toolchain}"
RUN_DIR="$ROOT/.run"
LOG_DIR="$RUN_DIR/logs"
RUST_CHANNEL="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml" 2>/dev/null || echo 1.89.0)"
API_PORT="$(sed -n 's/^PORT=\(.*\)/\1/p' "$ROOT/.env" 2>/dev/null | tail -1)"
API_PORT="${API_PORT:-5000}"
WEB_PORT="${WEB_PORT:-12000}"

export CARGO_HOME="$TOOLCHAIN/cargo"
export RUSTUP_HOME="$TOOLCHAIN/rustup"
export PATH="$CARGO_HOME/bin:$PATH"

log() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m!!!\033[0m %s\n' "$*" >&2; exit 1; }

mkdir -p "$LOG_DIR"

# ── 1. Rust toolchain ────────────────────────────────────────────────────────
if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
	log "installing Rust $RUST_CHANNEL into $TOOLCHAIN"
	mkdir -p "$TOOLCHAIN"
	curl -sSf https://sh.rustup.rs -o "$TOOLCHAIN/rustup-init.sh"
	sh "$TOOLCHAIN/rustup-init.sh" -y --no-default-toolchain --profile minimal >/dev/null
	rustup toolchain install "$RUST_CHANNEL" --profile minimal -c rustfmt -c clippy
	rustup default "$RUST_CHANNEL"
fi
log "cargo $(cargo --version | cut -d' ' -f2)"

# ── 2. Configuration ────────────────────────────────────────────────────────
if [ ! -f "$ROOT/.env" ]; then
	cp "$ROOT/.env.example" "$ROOT/.env"
	log "created .env from .env.example — fill in DATABASE_URL and OPENROUTER_API_KEY"
fi
if ! grep -q '^DATABASE_URL=postgres' "$ROOT/.env"; then
	die ".env has no DATABASE_URL; Supabase credentials are required"
fi

# ── 3. Build (only when sources are newer than the binary) ──────────────────
BINARY="$ROOT/target/debug/brainstorm"
needs_build() {
	[ ! -x "$BINARY" ] && return 0
	[ -n "$(find "$ROOT/crates" "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" \
		-newer "$BINARY" -name '*.rs' -o -newer "$BINARY" -name 'Cargo.toml' \
		-o -newer "$BINARY" -name '*.sql' 2>/dev/null | head -1)" ]
}
if needs_build; then
	log "building backend (log: $LOG_DIR/build.log)"
	if ! cargo build -p brainstorm >"$LOG_DIR/build.log" 2>&1; then
		tail -30 "$LOG_DIR/build.log" >&2
		die "build failed"
	fi
fi

# ── 4. Backend ──────────────────────────────────────────────────────────────
if pgrep -f "target/debug/brainstorm" >/dev/null; then
	log "stopping the running backend"
	pkill -f "target/debug/brainstorm" || true
	sleep 1
fi
log "starting backend on :$API_PORT"
# setsid detaches the process from this terminal's process group, so closing the
# shell (or the runtime killing it) does not take the server down with it.
(cd "$ROOT" && RUST_LOG="${RUST_LOG:-info}" setsid "$BINARY" \
>"$LOG_DIR/server.log" 2>&1 </dev/null &)

for _ in $(seq 1 40); do
	if curl -sf "http://127.0.0.1:$API_PORT/readyz" >/dev/null 2>&1; then break; fi
	sleep 1
done
curl -sf "http://127.0.0.1:$API_PORT/readyz" >/dev/null \
	|| { tail -20 "$LOG_DIR/server.log" >&2; die "backend did not become ready"; }
log "backend ready: $(curl -s "http://127.0.0.1:$API_PORT/readyz")"

# ── 5. Frontend ─────────────────────────────────────────────────────────────
cd "$ROOT/frontend"
if [ ! -d node_modules ]; then
	log "installing frontend dependencies"
	npm install --silent >>"$LOG_DIR/frontend.log" 2>&1
fi
if pgrep -f "vite dev" >/dev/null; then
	log "stopping the running frontend"
	pkill -f "vite dev" || true
	sleep 1
fi
log "starting frontend on :$WEB_PORT"
setsid npx vite dev --port "$WEB_PORT" --host 0.0.0.0 \
>>"$LOG_DIR/frontend.log" 2>&1 </dev/null &
for _ in $(seq 1 30); do
	if curl -sf "http://127.0.0.1:$WEB_PORT/" >/dev/null 2>&1; then break; fi
	sleep 1
done
curl -sf "http://127.0.0.1:$WEB_PORT/" >/dev/null \
	|| { tail -20 "$LOG_DIR/frontend.log" >&2; die "frontend did not start"; }

log "site is up: http://127.0.0.1:$WEB_PORT  (API :$API_PORT)"
log "logs: $LOG_DIR"
