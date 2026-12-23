#!/usr/bin/env bash
# A change that should change no output (a refactor, a speed-up), checked: every part painted by the CLI as built
# from <commit> and as built from the working tree, and the files compared byte for byte (the report's "seconds"
# and "memory" aside), with the CPU each took. The parts: testdata/*.stl, the extended set (stls_collection/unannotated/) and
# the gallery's parts as ci/check.sh extracts them (target/gallery; run that once first), each with its hints
# (ci/hints.tsv: tol=; skipped parts left out). One thread per part, as many parts at once as cores.
#
#   ci/equivalence.sh HEAD          the working tree against the last commit
#   ci/equivalence.sh 7a5ec66       ... against any commit
#   EQUIV_ONLY=00000620,gear ci/equivalence.sh HEAD    only parts whose name contains one of these
#   EQUIV_FLAGS=--ng ci/equivalence.sh HEAD            the CLI given these flags too (the NG pipeline; --solid:
#                                                      --allow-invalid given to a build that knows it)
#
# Without --ng the classic pipeline runs: --classic given to each build that knows it (the CLI's default is NG since it
# does; a build from before paints the classic one by default). With --solid, --allow-invalid is given to each build
# that knows it, so that both write every STEP file (a build without it writes the file whatever its checks find).
#
# Ends with "Equivalent" when every file matches; exits 1 listing the parts that differ.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

base="${1:?usage: ci/equivalence.sh <commit>}"
rev=$(git rev-parse --verify "$base^{commit}")
out=target/equivalence
# builds up to 91a191d start solidcraft-cli on --solid: never here, so both builds do the same work
[[ " ${EQUIV_FLAGS:-} " == *" --solid "* ]] && export SOLIDCRAFT_CLI="$PWD/$out/no-solidcraft-cli"
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }

step "build $base ($(git log -1 --format=%h "$rev")) and the working tree"
tree="$out/tree-$rev"
[[ -d "$tree" ]] || git worktree add --detach "$tree" "$rev" >/dev/null
CARGO_TARGET_DIR="$out/target-base" cargo build --quiet --release --bin untessellator --manifest-path "$tree/Cargo.toml"
cargo build --quiet --release --bin untessellator
mkdir -p "$out/bin"
cp "$out/target-base/release/untessellator" "$out/bin/base"
cp target/release/untessellator "$out/bin/work"
git worktree remove --force "$tree"

step "the parts"
# shellcheck source=ci/parts.sh
source ci/parts.sh
list="$out/parts.txt"
parts_list "$list" "${EQUIV_ONLY:-}" "${EQUIV_FLAGS:-}"
echo "$(wc -l < "$list") parts$([[ -d target/gallery ]] || echo ' (no target/gallery: run ci/check.sh once for the gallery)')"

step "paint each with both builds${EQUIV_FLAGS:+ (with $EQUIV_FLAGS)}"
run() { # <binary name>
  local dir="$out/$1" flow=""
  rm -rf "$dir"
  mkdir -p "$dir"
  # the classic pipeline unless --ng is asked: --classic to a build that knows it
  if [[ " ${EQUIV_FLAGS:-} " != *" --ng "* ]] && "$out/bin/$1" --help | grep -q -- '--classic'; then flow="--classic"; fi
  # with --solid, every STEP file written (unchecked under -q, as a build from before): --allow-invalid to a build
  # that knows it
  if [[ " ${EQUIV_FLAGS:-} " == *" --solid "* ]] && "$out/bin/$1" --help | grep -q -- '--allow-invalid'; then flow="$flow --allow-invalid"; fi
  # shellcheck disable=SC2016
  xargs -P "$(nproc)" -I{} sh -c 'IFS="|" read -r f n a <<EOF
{}
EOF
/usr/bin/time -f "%U" -o "$1/$n.cpu" "$2" "$f" -o "$1/$n" -q $a $3 >/dev/null 2>"$1/$n.err" || echo "$n: exit $?" >> "$1/failed"' \
    _ "$dir" "$out/bin/$1" "$flow" < "$list"
}
run base
run work

step "compare"
# the report's time and memory are measured, not painted: left out
strip() { if [[ "$1" == *.json ]]; then sed -E -e 's/"seconds": *[0-9.eE+-]+//' -e '/^  "memory": /d' "$1"; else cat "$1"; fi; }
differ=()
while IFS='|' read -r _ n _; do
  for f in "$out/base/$n"/* "$out/work/$n"/*; do
    rel=${f#"$out"/*/}
    if ! cmp -s <(strip "$out/base/$rel") <(strip "$out/work/$rel") 2>/dev/null; then
      differ+=("$rel")
    fi
  done
done < "$list"
mapfile -t differ < <(printf '%s\n' "${differ[@]}" | sort -u | grep . || true)
cpu() { cat "$out/$1"/*.cpu | awk '{ s += $NF } END { printf "%.1f", s }'; }
a=$(cpu base); b=$(cpu work)
awk -v a="$a" -v b="$b" 'BEGIN { printf "CPU, one thread per part: %.1f s -> %.1f s (%+.1f%%)\n", a, b, 100 * (b - a) / a }'
for d in base work; do [[ -f "$out/$d/failed" ]] && { echo "$d failed on:"; cat "$out/$d/failed"; }; done
if (( ${#differ[@]} )); then
  printf '\n\033[31mNOT EQUIVALENT: %d files differ\033[0m\n' "${#differ[@]}"
  printf '  %s\n' "${differ[@]:0:40}"
  exit 1
fi
printf '\n\033[32mEquivalent\033[0m: every file of %d parts the same\n' "$(wc -l < "$list")"
