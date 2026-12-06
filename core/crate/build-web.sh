#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds the crate for the web into OUT: zeist_chess.wasm, the UCI worker (zeist.js), the rules interface (rules.js)
# and SOURCE, which names the revision it was built from.   sh build-web.sh OUT
set -e
OUT=${1:?usage: build-web.sh OUT}
HERE=$(cd "$(dirname "$0")" && pwd)
export PATH="$(dirname "$(rustup which rustc)"):$PATH"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/private/tmp/zeist-chess-build}
cargo build --offline --release --lib --target wasm32-unknown-unknown --manifest-path "$HERE/Cargo.toml"
mkdir -p "$OUT"
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/zeist_chess.wasm" "$HERE/web/zeist.js" "$HERE/web/rules.js" "$OUT/"
{
	echo "The Zeist chess rules and computer, built from the zeist_chess crate."
	echo "Revision of the last change to the crate: $(git -C "$HERE" log -1 --format=%H -- "$HERE")"
	echo "Files: zeist_chess.wasm zeist.js rules.js"
	echo "Author: Amrith. License: AGPL-3.0-or-later."
} > "$OUT/SOURCE"
