# shellcheck shell=bash
# The parts ci/equivalence.sh and ci/perf.sh run the CLI on, sourced by both: testdata/*.stl, the extended set
# (stls_collection/unannotated/) and the gallery's parts as ci/check.sh extracts them (target/gallery), each with the
# CLI flags its hints give (ci/hints.tsv: tol=; skipped parts left out). Run from the repository's root.
#
#   parts_list <list> <only> <flags>
#
# writes <list>, one part a line: <file>|<name>|<flags>, its hints' flags then <flags>. <only>: comma-separated, only
# parts whose name contains one of these (empty: all).

parts_hint() { # the CLI flags a part's hints give
  awk -F'\t' -v p="$1" '$1 == p { sub(/#.*/, "", $2); print $2 }' ci/hints.tsv |
    tr ' ' '\n' | sed -n -e 's/^tol=\(.*\)/--tol \1/p' | tr '\n' ' '
}
parts_skipped() { grep -qw skip <<<"$(awk -F'\t' -v p="$1" '$1 == p { sub(/#.*/, "", $2); print $2 }' ci/hints.tsv)"; }

parts_list() { # <list> <only> <flags>
  local list="$1" only_="$2" flags="$3" f s set_ d
  : > "$list"
  parts_add() { # <file> <name> <hint name>
    parts_skipped "$3" && return
    if [[ -n "$only_" ]]; then
      local o hit=0 only
      IFS=',' read -ra only <<<"$only_"
      for o in "${only[@]}"; do [[ "$2" == *"$o"* ]] && hit=1; done
      (( hit )) || return 0
    fi
    printf '%s|%s|%s\n' "$1" "$2" "$(parts_hint "$3")$flags" >> "$list"
  }
  for f in testdata/*.stl; do s=$(basename "$f" .stl); parts_add "$f" "t-$s" "$s"; done
  for f in stls_collection/unannotated/*/*.stl stls_collection/unannotated/*/*.ctm; do
    [[ -f "$f" ]] || continue
    set_=$(basename "$(dirname "$f")"); s=$(basename "$f"); s=${s%.*}; parts_add "$f" "x-$s" "$set_/$s"
  done
  for d in target/gallery/*/; do
    [[ -f "$d/input.stl" ]] || continue
    s=$(basename "$d"); parts_add "$d/input.stl" "$s" "$s"
  done
}
