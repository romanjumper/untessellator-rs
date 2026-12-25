#!/usr/bin/env bash
# Builds the page's WebAssembly module and fetches three.js into web/vendor (once): web/wasm (the core and export crates) for wasm32-unknown-unknown, made smaller
# by wasm-opt when it is installed, into web/pkg/untessellator_web.wasm. Then serve web/ over HTTP (a worker and its
# module cannot load from file://), e.g. (or open web/dist/untessellator.html, the one-file page, from disk):
#
#   web/build.sh && python3 -m http.server -d web 8080      # then open http://localhost:8080
#
# Also the debug module (pkg/untessellator_web_debug.wasm: the steps feature, for the page's step-by-step debugger).
#
# --dev: the module only, quickly (no wasm-opt, no one-file page): what web/dev.sh rebuilds with.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
dev=0
[[ "${1:-}" == "--dev" ]] && dev=1
cargo build --release --target wasm32-unknown-unknown --manifest-path "$here/wasm/Cargo.toml"
mkdir -p "$here/pkg"
built="$here/wasm/target/wasm32-unknown-unknown/release/untessellator_web.wasm"
if [[ $dev == 0 ]] && command -v wasm-opt > /dev/null; then
  wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$built" -o "$here/pkg/untessellator_web.wasm"
else
  cp "$built" "$here/pkg/untessellator_web.wasm"
fi
# the debug build (the steps feature: the painting recorded decision by decision for the page's debugger), in a target
# directory of its own so the two builds do not undo each other; the page loads it only when it debugs
cargo build --release --target wasm32-unknown-unknown --manifest-path "$here/wasm/Cargo.toml" --features steps --target-dir "$here/wasm/target-debug"
built_debug="$here/wasm/target-debug/wasm32-unknown-unknown/release/untessellator_web.wasm"
if [[ $dev == 0 ]] && command -v wasm-opt > /dev/null; then
  wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals "$built_debug" -o "$here/pkg/untessellator_web_debug.wasm"
else
  cp "$built_debug" "$here/pkg/untessellator_web_debug.wasm"
fi
# the start screen's sample part, beside the module (pkg/ is not tracked: testdata/ keeps the one copy)
cp "$here/../testdata/SampleBracket.stl" "$here/pkg/SampleBracket.stl"
# three.js, once, beside the page (it needs no CDN when served)
three="https://cdn.jsdelivr.net/npm/three@0.160.0"
for f in build/three.module.js examples/jsm/controls/OrbitControls.js examples/jsm/loaders/GLTFLoader.js examples/jsm/loaders/STLLoader.js examples/jsm/utils/BufferGeometryUtils.js examples/jsm/lines/LineSegments2.js examples/jsm/lines/LineSegmentsGeometry.js examples/jsm/lines/LineMaterial.js; do
  out="$here/vendor/three/$f"
  if [ ! -s "$out" ]; then
    mkdir -p "$(dirname "$out")"
    curl -fsSL "$three/$f" -o "$out"
  fi
done
# what was built, shown on the page: whose build it is (a release's, master's, or a local one), the release tag
# (UNTESSELLATOR_TAG, or the tag on the commit), the version, the commit and its date, whether the tree had changes
python3 "$here/build_info.py" "$here/pkg/build.json"
echo "built $here/pkg/untessellator_web.wasm ($(wc -c < "$here/pkg/untessellator_web.wasm") bytes)"
# the one-file page: everything inside one HTML file, opened from disk
[[ $dev == 1 ]] || python3 "$here/bundle.py"
