#!/usr/bin/env bash
# Build the WebAssembly client into web/wasm/.
#
# The client is a `cdylib` whose only dependencies are the std-only crates
# (json, permissions, powers, operator, game, proto, frontend). The root
# workspace also lists the legacy, crates.io-dependent crates, so a plain
# `cargo build -p forgebrain-frontend` from the root resolves the whole graph
# and fails on an offline machine. This script builds from a throwaway
# workspace containing only the crates the client needs, then copies the
# artefact to the path the server serves.
#
#   ./tools/dev/build_web.sh            # release build
#   PROFILE=debug ./tools/dev/build_web.sh
#
# Requires the wasm32-unknown-unknown std target (see rust-toolchain.toml).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PROFILE="${PROFILE:-release}"
TARGET="wasm32-unknown-unknown"
CRATES=(json permissions powers operator game proto frontend)
BUILD="${BUILD_DIR:-$ROOT/target/webbuild}"

rm -rf "$BUILD"
mkdir -p "$BUILD/crates" "$ROOT/web/wasm"
for crate in "${CRATES[@]}"; do
  cp -r "$ROOT/crates/$crate" "$BUILD/crates/"
done
# `include_str!("../../../web/public/icons/…")` resolves from
# `crates/frontend/src`, so the icon set must sit at the same relative depth.
cp -r "$ROOT/web" "$BUILD/web"

{
  echo '[workspace]'
  echo 'resolver = "2"'
  members=""
  for crate in "${CRATES[@]}"; do members="$members \"crates/$crate\","; done
  echo "members = [$members]"
  echo '[workspace.package]'
  echo 'version = "0.1.0"'
  echo 'edition = "2021"'
  echo 'rust-version = "1.89"'
  echo 'license = "MIT"'
} > "$BUILD/Cargo.toml"

flags=(--offline --target "$TARGET" -p forgebrain-frontend)
[ "$PROFILE" = "release" ] && flags+=(--release)
# The repository's .cargo/config.toml pins `target-dir`, and cargo resolves it
# relative to the config file, so the throwaway workspace would write into the
# root target/. Point it at the scratch tree instead.
(cd "$BUILD" && CARGO_TARGET_DIR="$BUILD/target" cargo build "${flags[@]}")

artefact="$BUILD/target/$TARGET/$PROFILE/forgebrain_frontend.wasm"
cp "$artefact" "$ROOT/web/wasm/forgebrain_frontend.wasm"
echo "web/wasm/forgebrain_frontend.wasm: $(wc -c < "$ROOT/web/wasm/forgebrain_frontend.wasm") bytes"
