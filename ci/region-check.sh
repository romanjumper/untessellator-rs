#!/usr/bin/env bash
# The regions' check (experimental; crates/untessellator-core/src/painting.rs): the surfaces the facets lie on, nothing
# painted, scored against every gallery part's original STEP faces (tests/gallery/regions.rs: faces recalled, by kind
# and area, the area the competition partitions right, noise, parameter errors), against ci/region/gallery-baseline.tsv
# and the work recorded in the work cache (tests/common/work.rs, ci/work.sh: outside the clone). Not part of ci/check.sh.
#
#   ci/region-check.sh               its unit tests, then every gallery part; fails on anything worse than the baseline
#   ci/region-check.sh --update      regenerate the baseline (an intended change only, see AGENTS.md); the work is
#                                    checked as in any run, and over a limit nothing is written (not the baseline)
#   ci/region-check.sh --update-work record the work even over its limits, marked accepted: only for a slowdown the
#                                    user approved
#   GALLERY_ONLY=<id>,<id> ci/region-check.sh    some parts (never writes a baseline)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mREGION CHECK FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

update=0 update_work=0
for a in "$@"; do
  case $a in
    --update) update=1 ;;
    --update-work) update_work=1 ;;
    *) sed -n '2,14p' "$0"; exit 2 ;;
  esac
done
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)
[[ $update_work == 1 ]] && extra+=(UPDATE_WORK=1)
# shellcheck source=ci/work.sh
source ci/work.sh
work_env

step "the regions' unit tests"
ci/guard.sh 300 cargo test -q --release -p untessellator-core --lib region || fail "unit tests"

ci/gallery-extract.sh || fail "the gallery parts (see above)"

step "the gallery's regions against ci/region/gallery-baseline.tsv"
env "${extra[@]}" ci/guard.sh 1800 cargo test -q --release --test gallery -- --ignored --nocapture --exact \
  regions::regions_against_the_baseline || fail "the regions (see above)"

printf '\n\033[32mRegion check passed\033[0m\n'
