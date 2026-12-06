#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# The Zeist engine: Zeist's chess computer from the Zeist chess crate (core/crate), built to WebAssembly by
# core/build-wasm.sh. This script packs the built worker (core/wasm/zeist.js) and zeist_chess.wasm as they are.
source "$(dirname "$0")/../tools/common.sh"

WASM="$ENGINES_DIR/../core/wasm"
for f in zeist.js zeist_chess.wasm SOURCE; do [ -f "$WASM/$f" ] || { log "missing core/wasm/$f: run core/build-wasm.sh"; exit 1; }; done

start_pack
cp "$WASM/zeist.js" "$WASM/zeist_chess.wasm" "$OUT/"
cp "$WASM/SOURCE" "$OUT/SOURCE.txt"
cp "$ENGINES_DIR/../LICENSE" "$OUT/LICENSE.txt"
finish_pack
