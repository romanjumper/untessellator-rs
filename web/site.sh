#!/usr/bin/env bash
# The site GitHub Pages serves (or any static host): the page and what it loads, plus the one-file page to download,
# into the folder given (default web/site). Runs web/build.sh first. Paths in the page are relative, so the site may
# live under any path (a project's Pages site is at https://<owner>.github.io/<repository>/).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${1:-$here/site}"
"$here/build.sh"
mkdir -p "$out/pkg" "$out/vendor"
# the page's scripts and modules by pattern (the debugger and its debug module included), so a new one needs no edit here
cp "$here/index.html" "$here"/*.js "$here/style.css" "$out/"
cp "$here"/pkg/*.wasm "$here/pkg/build.json" "$here/pkg/SampleBracket.stl" "$out/pkg/"
cp -r "$here/vendor/three" "$out/vendor/"
cp "$here/dist/untessellator.html" "$out/untessellator.html"
# no Jekyll on the files as they are
touch "$out/.nojekyll"
echo "site in $out"
