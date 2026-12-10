#!/usr/bin/env bash
# Builds the page's WebAssembly module and fetches three.js into web/vendor (once): web/wasm (the core and export crates) for wasm32-unknown-unknown, made smaller
# by wasm-opt when it is installed, into web/pkg/untessellator_web.wasm. Then serve web/ over HTTP (a worker and its
# module cannot load from file://), e.g. (or open web/dist/untessellator.html, the one-file page, from disk):
#
#   web/build.sh && python3 -m http.server -d web 8080      # then open http://localhost:8080
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cargo build --release --target wasm32-unknown-unknown --manifest-path "$here/wasm/Cargo.toml"
mkdir -p "$here/pkg"
built="$here/wasm/target/wasm32-unknown-unknown/release/untessellator_web.wasm"
if command -v wasm-opt > /dev/null; then
  wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$built" -o "$here/pkg/untessellator_web.wasm"
else
  cp "$built" "$here/pkg/untessellator_web.wasm"
fi
# three.js, once, beside the page (it needs no CDN when served)
three="https://cdn.jsdelivr.net/npm/three@0.160.0"
for f in build/three.module.js examples/jsm/controls/OrbitControls.js examples/jsm/loaders/GLTFLoader.js examples/jsm/loaders/STLLoader.js examples/jsm/utils/BufferGeometryUtils.js; do
  out="$here/vendor/three/$f"
  if [ ! -s "$out" ]; then
    mkdir -p "$(dirname "$out")"
    curl -fsSL "$three/$f" -o "$out"
  fi
done
echo "built $here/pkg/untessellator_web.wasm ($(wc -c < "$here/pkg/untessellator_web.wasm") bytes)"
# the one-file page: everything inside one HTML file, opened from disk
python3 "$here/bundle.py"
