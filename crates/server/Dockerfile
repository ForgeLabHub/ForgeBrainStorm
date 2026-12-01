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
COPY xtask/Cargo.toml xtask/Cargo.toml

# Every workspace member's manifest has to be present: cargo resolves the whole
# graph even when it only builds one package.
COPY crates/server/Cargo.toml crates/server/Cargo.toml
COPY crates/app/Cargo.toml crates/app/Cargo.toml
COPY crates/frontend/Cargo.toml crates/frontend/Cargo.toml
COPY crates/game/Cargo.toml crates/game/Cargo.toml
COPY crates/json/Cargo.toml crates/json/Cargo.toml
COPY crates/operator/Cargo.toml crates/operator/Cargo.toml
COPY crates/permissions/Cargo.toml crates/permissions/Cargo.toml
COPY crates/powers/Cargo.toml crates/powers/Cargo.toml
COPY crates/proto/Cargo.toml crates/proto/Cargo.toml
COPY crates/ai/Cargo.toml crates/ai/Cargo.toml
COPY crates/domain/Cargo.toml crates/domain/Cargo.toml
COPY crates/protocol/Cargo.toml crates/protocol/Cargo.toml
COPY crates/storage/Cargo.toml crates/storage/Cargo.toml

# Compile the dependency graph once against stub sources, so edits to the real
# code do not invalidate ~400 crates. Every member needs its stub, including the
# legacy ones: their manifests are workspace members, so cargo expects a target
# for each.
RUN for crate in ai domain protocol storage server app frontend game json \
        operator permissions powers proto; do \
        mkdir -p "crates/$crate/src" && : > "crates/$crate/src/lib.rs"; \
    done \
    && mkdir -p xtask/src \
    && echo "fn main() {}" > xtask/src/main.rs \
    && echo "fn main() {}" > crates/server/src/main.rs \
    && echo "fn main() {}" > crates/app/src/main.rs \
    && mkdir -p crates/server/benches \
    && echo "fn main() {}" > crates/server/benches/performance.rs \
    && cargo build --release -p forgebrain \
    && rm -rf crates/*/src

# The real sources. `COPY` can restore older mtimes, and cargo would then treat
# the stub artifacts as fresh, so drop them before the second build.
COPY crates/app/src/ crates/app/src/
COPY crates/frontend/src/ crates/frontend/src/
COPY crates/game/src/ crates/game/src/
COPY crates/json/src/ crates/json/src/
COPY crates/operator/src/ crates/operator/src/
COPY crates/permissions/src/ crates/permissions/src/
COPY crates/powers/src/ crates/powers/src/
COPY crates/proto/src/ crates/proto/src/
RUN cargo clean --release -p forgebrain && cargo build --release -p forgebrain

# The web client. Built from the same sources in the same image, so the wasm and
# the server always match; no prebuilt artefact is trusted.
RUN rustup target add wasm32-unknown-unknown \
    && cargo build --release -p forgebrain-frontend --target wasm32-unknown-unknown

# ── Runtime ───────────────────────────────────────────────────
FROM debian:bookworm-slim AS runtime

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
