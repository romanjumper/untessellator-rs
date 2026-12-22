#!/usr/bin/env bash
# How well the page's seam tracker (web/seam.js) follows the true smooth borders between CAD faces, on request (never
# the gate): dumps the truth (tests/gallery/seams.rs: each part's facets as the page reads them and each facet's true
# face, to target/seam-truth/<set>/; a part dumped before is kept, SEAM_FRESH=1 dumps again), then tracks every border
# (ci/seam-check.mjs, whose head says what is measured). Arguments go to ci/seam-check.mjs:
#   ci/seam-check.sh --name baseline [--fixes] [--sets gallery,private,testdata] [--options '{"...": ...}']
#   ci/seam-check.sh --compare target/seam-check/a.tsv target/seam-check/b.tsv
# The private set is read in place: stls_collection_private/annotated/ where checked out, else the folder
# SEAM_PRIVATE names (another clone's); without either it is skipped. Its dump stays under target/ (never commit it).
set -euo pipefail
cd "$(dirname "$0")/.."

sets="gallery,private,testdata"
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
  case "${args[$i]}" in
    --compare | --summary) exec node ci/seam-check.mjs "$@" ;;
    --sets) sets="${args[$((i + 1))]}" ;;
  esac
done

private="${SEAM_PRIVATE:-$PWD/stls_collection_private/annotated}"
take=()
for s in ${sets//,/ }; do
  case "$s" in
    gallery) ci/gallery-extract.sh > /dev/null ;;
    private)
      if [[ ! -d "$private" ]]; then
        echo "note: no private set ($private; SEAM_PRIVATE names another): skipped"
        continue
      fi ;;
  esac
  echo "== truth: $s"
  SEAM_SET="$s" SEAM_PRIVATE="$private" cargo test --release --quiet --test gallery seam_truth_dump -- --ignored --nocapture 2>&1 | grep -E "^$s:|panicked|error" || true
  take+=("$s")
done
[[ ${#take[@]} -gt 0 ]] || { echo "no set to check"; exit 1; }
joined=$(IFS=,; echo "${take[*]}")
# --sets last: the sets dumped (a private set skipped is left out)
exec node ci/seam-check.mjs "$@" --sets "$joined"
