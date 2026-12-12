#!/usr/bin/env bash
# The page while working on it: serves web/ at http://localhost:8080 (or the port given), and reloads the open page
# by itself on every change: a change to the page (web/*.js, *.html, *.css) reloads it at once; a change to the Rust
# (crates/, web/wasm/) rebuilds the module first (web/build.sh --dev: no wasm-opt), and a failed build is shown in
# the terminal, the page left as it was. Nothing is installed; the reload is added to the page only as served here.
#
#   web/dev.sh [port]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
exec python3 "$here/dev.py" "${1:-8080}"
