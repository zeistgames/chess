#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds core/crate for the web into core/wasm: zeist_chess.wasm, the rules interface (rules.js, which core/rules.js
# loads) and Zeist's computer as a UCI worker (zeist.js, for engines/zeist). The built files are committed, so the app
# and the site need no Rust. Needs rustup with the wasm32-unknown-unknown target. The build is reproducible: run it
# again and git shows no change.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
CRATE="$HERE/crate"
OUT="$HERE/wasm"
export PATH="$(dirname "$(rustup which rustc)"):$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(mktemp -d)}"
# Paths in the binary name the crate as /crate, never this machine's folders.
export RUSTFLAGS="--remap-path-prefix=$CRATE=/crate --remap-path-prefix=$HOME=/home"
cargo build --offline --release --lib --target wasm32-unknown-unknown --manifest-path "$CRATE/Cargo.toml"
mkdir -p "$OUT"
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/zeist_chess.wasm" "$CRATE/web/rules.js" "$CRATE/web/zeist.js" "$OUT/"
{
  echo "Source: core/crate in the public repository https://github.com/zeistgames/chess, whose LICENSE holds the full AGPL-3.0 text."
  echo "Built by core/build-wasm.sh from core/crate with $(rustc --version)."
  sed -n 's/^Revision: /Crate revision: /p' "$CRATE/SOURCE"
  echo "Files: zeist_chess.wasm rules.js zeist.js"
  echo "Author: Amrith. License: AGPL-3.0-or-later."
} > "$OUT/SOURCE"
if strings "$OUT/zeist_chess.wasm" | grep -q -E "$HOME|/Users/|\.cargo/registry"; then echo "zeist_chess.wasm names a local path" >&2; exit 1; fi
echo "Built core/wasm."
