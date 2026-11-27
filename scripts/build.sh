#!/usr/bin/env bash
# Build the Linux CLI + shared library into dist/.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
# The upstream rust-toolchain.toml pins a Windows target; override it.
export RUSTUP_TOOLCHAIN=stable

if ! command -v cargo >/dev/null; then
  echo "cargo not found. Install Rust: https://rustup.rs" >&2
  exit 1
fi

cargo build --release --manifest-path "$ROOT/Cargo.toml" -p dsee-cli -p dsee-ffi

mkdir -p "$ROOT/dist/bin" "$ROOT/dist/lib" "$ROOT/dist/include"
install -m 755 "$ROOT/target/release/dseehx" "$ROOT/dist/bin/dseehx"
install -m 755 "$ROOT/target/release/libdseehx.so" "$ROOT/dist/lib/libdseehx.so"
install -m 644 "$ROOT/include/dseehx.h" "$ROOT/dist/include/dseehx.h"
command -v ffmpeg >/dev/null || echo "note: ffmpeg is not on PATH (needed at runtime)" >&2
echo "built:"
ls -lh "$ROOT/dist/bin/dseehx" "$ROOT/dist/lib/libdseehx.so"
