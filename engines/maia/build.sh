#!/usr/bin/env bash
# Maia-3 as a UCI worker: the Maia platform's ONNX export of Maia-3, run with a
# pinned onnxruntime-web (WASM backend, one thread), with the Zeist chess rules
# (core/wasm/zeist_chess.wasm, built by core/build-wasm.sh) for legal moves.
# Nothing is compiled here: the rest is fetched, pinned by sha256, and copied.
source "$(dirname "$0")/../tools/common.sh"

WASM="$ENGINES_DIR/../core/wasm"
for f in zeist_chess.wasm SOURCE; do [ -f "$WASM/$f" ] || { log "missing core/wasm/$f: run core/build-wasm.sh"; exit 1; }; done

PLATFORM="https://raw.githubusercontent.com/CSSLab/maia-platform-frontend/8b91abf4646788ed53edd471a37c20b8d8c94d94"
fetch "$PLATFORM/public/maia3/maia3_simplified.onnx" 405bf76c15727dad8728b352c06a8f3c1b80fb2760e8d666b32485c63d75b856 "$WORK/maia3_simplified.onnx"
fetch "$PLATFORM/LICENSE" 3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986 "$WORK/LICENSE-maia-platform.txt"
fetch "https://raw.githubusercontent.com/CSSLab/maia3/1e13597c42d4858b7cfd7cfdae01e297263364b2/LICENSE" 8486a10c4393cee1c25392769ddd3b2d6c242d6ec7928e1414efff7dfb2f07ef "$WORK/LICENSE-maia3.txt"
fetch "https://registry.npmjs.org/onnxruntime-web/-/onnxruntime-web-1.23.0.tgz" 7e0074d9319fdef002bcf28ef73eb119dd6302083fa0395ec560cb4e5ca0970b "$WORK/ort.tgz"
fetch "https://raw.githubusercontent.com/microsoft/onnxruntime/v1.23.0/LICENSE" 2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c "$WORK/LICENSE-onnxruntime.txt"

rm -rf "$WORK/ort" && mkdir -p "$WORK/ort"
tar xzf "$WORK/ort.tgz" -C "$WORK/ort"

start_pack
mkdir -p "$OUT/ort"
cp "$SRC_DIR/worker.js" "$OUT/worker.js"
cp "$WORK/maia3_simplified.onnx" "$OUT/"
cp "$WASM/zeist_chess.wasm" "$OUT/"
cp "$WASM/SOURCE" "$OUT/SOURCE-zeist-chess.txt"
cp "$ENGINES_DIR/../LICENSE" "$OUT/LICENSE.txt"
for f in ort.wasm.min.js ort-wasm-simd-threaded.mjs ort-wasm-simd-threaded.wasm; do
  cp "$WORK/ort/package/dist/$f" "$OUT/ort/$f"
done
cp "$WORK/LICENSE-onnxruntime.txt" "$WORK/LICENSE-maia3.txt" "$WORK/LICENSE-maia-platform.txt" "$OUT/"
finish_pack
