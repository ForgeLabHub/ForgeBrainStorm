# Multi-stage build for the ForgeBrain runtime (crates/app).
#
# Build from the repository root — the crate is a member of a Cargo workspace:
#   docker build -f crates/server/Dockerfile -t forgebrain .
#
# The runtime binary is `forgebrain`; it speaks HTTP + WebSocket on $PORT and
# serves the web client from $FORGEBRAIN_ROOT/web.

# ── Builder ───────────────────────────────────────────────────
# Keep in sync with rust-toolchain.toml (CI fails the build if they drift).
FROM rust:1.89-slim AS builder

WORKDIR /build
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./

# Every workspace member's manifest has to be present: cargo resolves the whole
# graph even when it only builds one package, and a member's path dependencies
# have to be readable too. The lockfile then matches exactly as committed, so no
# re-resolution (and no registry round-trip) is needed.
#
# `ai`, `domain`, `protocol` and `storage` are workspace members even though this
# image never compiles them: cargo loads every member manifest before it decides
# what to build, and omitting one fails with "failed to load manifest for
# workspace member". `crates/server` is *not* here — it is excluded from the
# workspace (see ARCHITECTURE.md), so cargo never looks at it.
COPY crates/ai/Cargo.toml crates/ai/Cargo.toml
COPY crates/domain/Cargo.toml crates/domain/Cargo.toml
COPY crates/protocol/Cargo.toml crates/protocol/Cargo.toml
COPY crates/storage/Cargo.toml crates/storage/Cargo.toml
COPY crates/app/Cargo.toml crates/app/Cargo.toml
COPY crates/frontend/Cargo.toml crates/frontend/Cargo.toml
COPY crates/game/Cargo.toml crates/game/Cargo.toml
COPY crates/json/Cargo.toml crates/json/Cargo.toml
COPY crates/operator/Cargo.toml crates/operator/Cargo.toml
COPY crates/permissions/Cargo.toml crates/permissions/Cargo.toml
COPY crates/powers/Cargo.toml crates/powers/Cargo.toml
COPY crates/proto/Cargo.toml crates/proto/Cargo.toml
COPY xtask/Cargo.toml xtask/Cargo.toml

# Warm the registry so a change to the runtime code does not re-download ~400
# crates. `cargo fetch --locked` reads the lockfile and downloads what *all*
# workspace members need, including the ones this image never compiles — which is
# what makes the line below sufficient once the real sources arrive.
#
# Deliberately not `cargo build` here. Building the binary from stubs would
# compile `crates/app` and its siblings against the empty `lib.rs` files, and
# those artefacts are then reused for the real sources (see the mtime note on
# the final build step). Nothing between here and the final step compiles the
# runtime crates.
RUN set -eu; \
    for crate in ai domain protocol storage app frontend game json \
        operator permissions powers proto; do \
        mkdir -p "crates/$crate/src" && : > "crates/$crate/src/lib.rs"; \
        if [ "$crate" = app ]; then \
            echo "fn main() {}" > "crates/$crate/src/main.rs"; \
        fi; \
    done; \
    mkdir -p xtask/src; \
    echo "fn main() {}" > xtask/src/main.rs; \
    cargo fetch --locked

# The wasm client embeds the power icons from `web/public/icons/` with
# `include_str!`, so those files must exist before the frontend is compiled.
COPY web/ web/

# The real sources for the runtime. The legacy crates keep their stubs, so a
# cargo `--bin forgebrain` build never pulls their (heavy, unused) dependencies.
COPY crates/app/src/ crates/app/src/
COPY crates/frontend/src/ crates/frontend/src/
COPY crates/game/src/ crates/game/src/
COPY crates/json/src/ crates/json/src/
COPY crates/operator/src/ crates/operator/src/
COPY crates/permissions/src/ crates/permissions/src/
COPY crates/powers/src/ crates/powers/src/
COPY crates/proto/src/ crates/proto/src/
# `COPY` restores each file's original mtime from the checkout, which is *older*
# than the stub artefacts created above. Cargo compares mtimes, concludes the
# real sources are older than the artefacts built from the stubs, and links a
# stub `forgebrain` — the build says "Finished" in 0.01 s and every import is
# unresolved at link time. Cleaning is not enough: the fresh mtimes are what
# makes cargo recompile. Verified both ways in a scratch copy.
RUN find crates -name '*.rs' -exec touch {} + \
    && cargo clean --release -p forgebrain-app \
    && cargo build --release --bin forgebrain

# The web client. Built from the same sources in the same image, so the wasm and
# the server always match; no prebuilt artefact is trusted.
RUN rustup target add wasm32-unknown-unknown \
    && cargo build --release -p forgebrain-frontend --target wasm32-unknown-unknown

# ── Runtime ───────────────────────────────────────────────────
# The runtime libc has to match the builder's. `rust:1.89-slim` is built on
# trixie (glibc 2.41), so bookworm's 2.36 cannot load the binary at all:
# "version `GLIBC_2.39' not found". Keep this tag in step with the builder.
FROM debian:trixie-slim AS runtime

ENV FORGEBRAIN_PORT=8080 \
    FORGEBRAIN_ROOT=/srv/forgebrain

# Run unprivileged: the process only needs to write its state file.
RUN useradd --create-home --shell /usr/sbin/nologin forgebrain \
    && mkdir -p /srv/forgebrain/var /srv/forgebrain/web \
    && chown -R forgebrain:forgebrain /srv/forgebrain

COPY --from=builder /build/target/release/forgebrain /usr/local/bin/forgebrain
# The static client: hand-written CSS/JS straight from the tree, and the wasm
# built above. Both come out of this one image, so they cannot disagree.
COPY web/app.css web/boot.js /srv/forgebrain/web/
COPY web/public /srv/forgebrain/web/public
COPY --from=builder \
    /build/target/wasm32-unknown-unknown/release/forgebrain_frontend.wasm \
    /srv/forgebrain/web/wasm/forgebrain_frontend.wasm

WORKDIR /srv/forgebrain
USER forgebrain
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD forgebrain --health-check

CMD ["forgebrain"]
