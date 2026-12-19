#!/usr/bin/env bash
# Compare `untessellator --solid` with the original STEP of each gallery part, from the two STEP texts and the mesh
# alone (tests/gallery/solids.rs; no CAD kernel). Each part's mesh and original come from the gallery cache
# (ci/gallery-extract.sh); it is painted as `untessellator --classic --solid` paints it, with its hint from
# ci/hints.tsv.
#
#   ci/compare-solids.sh                     every gallery part
#   ci/compare-solids.sh 00000079_020 ...    those parts
#   -j N        parts at once (default: half the cores)
#   --tol MM    the pass bar instead of the default (the larger of 1 um and 1e-4 x the part's diagonal)
#   --keep DIR  keep each part's STEP files (input.step, ours; original.step) in DIR/<id>
#   --tsv FILE  one row per part (default out/solid-compare-local.tsv)
#
# Exits 1 when any part fails. Report only: no baseline, not part of ci/check.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
parts=() tol="" tsv="" j="" keep=""
while [ $# -gt 0 ]; do
  case "$1" in
    -j) j="$2"; shift 2 ;;
    -j*) j="${1#-j}"; shift ;;
    --tol) tol="$2"; shift 2 ;;
    --tsv) tsv="$2"; shift 2 ;;
    --keep) keep="$2"; shift 2 ;;
    -h|--help) sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "unknown option $1" >&2; exit 2 ;;
    *) parts+=("$1"); shift ;;
  esac
done
abs() { case "$1" in /*|"") echo "$1" ;; *) echo "$PWD/$1" ;; esac; }
SOLID_COMPARE_PARTS="${parts[*]:-}" SOLID_COMPARE_TOL="$tol" SOLID_COMPARE_TSV="$(abs "$tsv")" \
SOLID_COMPARE_J="$j" SOLID_COMPARE_KEEP="$(abs "$keep")" \
  cargo test --release -q --test gallery solids::compare_solids -- --ignored --nocapture --exact
