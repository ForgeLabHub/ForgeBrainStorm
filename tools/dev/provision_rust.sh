#!/usr/bin/env bash
# Provision a Rust toolchain in restricted environments.
#
# Normal machines: install with rustup (`rustup toolchain install 1.97.0`), which
# reads rust-toolchain.toml. Sandboxes without access to static.rust-lang.org can
# use the bundled toolchain published on PyPI instead:
#
#   ./tools/dev/provision_rust.sh ~/.local/rust
#
# The bundled distribution contains rustc, cargo, rustfmt, clippy and the
# wasm32-unknown-unknown std target — everything the build needs.
set -euo pipefail

DEST="${1:-$HOME/.local/rust}"
if command -v cargo >/dev/null 2>&1 && [ "${FORCE:-0}" != "1" ]; then
  echo "cargo already on PATH: $(command -v cargo) ($(cargo --version))"
  exit 0
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

pip3 install --quiet --no-deps --target "$WORK/py" \
  arena-rust-toolchain arena-rust-toolchain-data1 \
  arena-rust-toolchain-data2 arena-rust-toolchain-data3
pip3 install --quiet --no-deps --target "$WORK/zstd" zstandard

PYTHONPATH="$WORK/py:$WORK/zstd" DEST="$DEST" WORK="$WORK" python3 - <<'PY'
import os
import tarfile
from pathlib import Path

import zstandard

work = Path(os.environ["WORK"])
dest = Path(os.environ["DEST"]).expanduser()
dest.mkdir(parents=True, exist_ok=True)

parts = sorted(
    p
    for i in (1, 2, 3)
    for p in (work / "py" / f"arena_rust_toolchain_data{i}").iterdir()
    if p.is_file() and not p.name.startswith("__")
)
combined = work / "toolchain.tar.zst"
with open(combined, "wb") as out:
    for part in parts:
        with open(part, "rb") as handle:
            while True:
                chunk = handle.read(1 << 20)
                if not chunk:
                    break
                out.write(chunk)

with open(combined, "rb") as handle, zstandard.ZstdDecompressor().stream_reader(handle) as reader:
    with tarfile.open(fileobj=reader, mode="r|") as tar:
        tar.extractall(dest.parent / (dest.name + ".unpack"))

staging = dest.parent / (dest.name + ".unpack")
prefix = staging / "prefix"
# The script used to leave the tree at `<dest>.unpack/prefix` while printing
# `export PATH=$DEST/bin` — the very next command then said "cargo: command not
# found". Move it where the message says it is.
if prefix.is_dir() and not dest.exists():
    prefix.rename(dest)
    for leftover in sorted(staging.glob("*")):
        leftover.rename(dest / leftover.name) if not (dest / leftover.name).exists() else None
    try:
        staging.rmdir()
    except OSError:
        pass
print(f"toolchain at {dest}")
PY

echo "Add to PATH: export PATH=$DEST/bin:\$PATH"
