#!/usr/bin/env bash
# Two builds compared by the work they do: every part painted by the CLI as built from <base> and from the working
# tree (or <work>, a second commit), once per part under `perf stat`, user-space instructions the primary measure,
# cycles and CPU time secondary ones. CPU time does not reproduce on a shared machine; instruction counts mostly do,
# to a few parts per million. The parts are ci/equivalence.sh's (ci/parts.sh), each with its hints; both flows by
# default.
#
#   ci/perf.sh HEAD                     the working tree against the last commit, classic and NG flow
#   ci/perf.sh 3c49aeb bcd96da          one commit against another (the second stands in for the working tree)
#   ci/perf.sh HEAD --ng                only the NG flow (--classic: only the classic one)
#   ci/perf.sh HEAD --record cone-sweep also the instructions and cycles per function for these parts (perf record,
#                                       PERF_RECORD_RUNS recordings of each build summed)
#   PERF_ONLY=00000620,gear ci/perf.sh HEAD     only parts whose name contains one of these
#   PERF_FLAGS=--solid ci/perf.sh HEAD          the CLI given these flags too (--solid: SolidCraft never started,
#                                               --allow-invalid given to a build that knows it)
#   PERF_CORE=3 (the core --record and the probe are pinned to; default the last), PERF_JOBS=4 (parts at once; default
#   all cores), PERF_FRESH=1 (measure both builds again, not reuse their runs), PERF_REBUILD=1 (build again),
#   PERF_CONFIRM=3 (the more runs of each build for a part that looks changed; default 2, 0 for none),
#   PERF_RECORD_RUNS=10 (--record's recordings per build and event; default 20), PERF_PERIOD=1000003 (their sample
#   period; default from the kernel's sample-rate limit), PERF_KEEP=4 (binaries whose builds and runs are kept;
#   default 8)
#
# Runs belong to a binary: run1, run2, ... per flow, flags and machine. The base needs two (the base against itself
# is the noise floor), the work one; both reuse what was measured before, and when both builds are the same binary
# the work takes runs the base does not use. A part counts as changed only beyond three times the noise floor (its
# own spread, floored by the set's). Totals and the changed parts count only parts fully on their surfaces in the
# base's own report for that flow (deviation.on, shown as 100.0%).
# Some parts' counts switch between paths from run to run, so two base runs that agree prove little: a part beyond
# its floor, but within 3x the largest base difference in the set, is run PERF_CONFIRM more times on each build and
# changed only when every work run lies beyond every base run.
# Both builds are made alike, from a copy of only the files the build reads (Cargo.toml, Cargo.lock, src/, each
# crate's Cargo.toml and src/), so no path moves the binary's layout. The copy, the build, the binaries and the runs
# are kept outside every clone, shared by all on this machine: ${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/perf.
# Of each part only its counts and deviation.on, not the painted output; the newest PERF_KEEP binaries and their
# runs, older ones removed. One invocation at a time on the machine (a lock there). The reports: target/perf.
# Without hardware counters (a hosted CI runner) it says so and exits 0. Not a gate: it reports, it fails only when
# it cannot run.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

usage() { sed -n '2,/^set -euo/p' "$0" | sed -e '$d' -e 's/^# \{0,1\}//'; }
ng=0 classic=0 record="" pos=()
while (( $# )); do
  case "$1" in
    --ng) ng=1 ;;
    --classic) classic=1 ;;
    --record) record="${2:?--record <names>}"; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "unknown option $1" >&2; usage >&2; exit 2 ;;
    *) pos+=("$1") ;;
  esac
  shift
done
(( ${#pos[@]} == 1 || ${#pos[@]} == 2 )) || { usage >&2; exit 2; }
flows=()
(( classic || !ng )) && flows+=(classic)
(( ng || !classic )) && flows+=(ng)
out=target/perf
# the builds and the runs, shared by every clone on this machine (outside them all, as the gate's work records)
cache="${UNTESSELLATOR_CACHE:-$HOME/.cache/untessellator}/perf"
jobs="${PERF_JOBS:-$(nproc)}"
core="${PERF_CORE:-$(( $(nproc) - 1 ))}"
confirm="${PERF_CONFIRM:-2}"
recruns="${PERF_RECORD_RUNS:-20}"
keep="${PERF_KEEP:-8}"
(( recruns >= 1 && keep >= 1 )) || { echo "PERF_RECORD_RUNS and PERF_KEEP: at least 1" >&2; exit 2; }
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
mkdir -p "$out" "$cache"
# one invocation at a time on the machine, from any clone: they share the sources' copy, the build and the runs
exec 9>"$cache/lock"
if ! flock -n 9; then echo "another ci/perf.sh is running (this clone or another): waiting for it"; flock 9; fi
# builds up to 91a191d start solidcraft-cli on --solid, and perf counts children: never here
[[ " ${PERF_FLAGS:-} " == *" --solid "* ]] && export SOLIDCRAFT_CLI="$PWD/$out/no-solidcraft-cli"

# ---- counters: none on most hosted runners or containers; then nothing to measure
value() { # <perf csv> <event>: its count, or "" when not counted
  awk -F';' -v e="$2" '$3 == e && $1 ~ /^[0-9.]+$/ { print $1 }' "$1" 2>/dev/null
}
why="" err=""
rm -f "$out/counters.csv"
if ! command -v perf >/dev/null; then why="no perf on the PATH"
elif ! err=$(perf stat -x ';' -o "$out/counters.csv" -e instructions:u -- true 2>&1 >/dev/null) \
  || [[ -z "$(value "$out/counters.csv" instructions:u)" ]]; then
  err=$( { echo "$err"; grep -v '^#' "$out/counters.csv" 2>/dev/null | cut -d';' -f1; } | awk 'NF { print; exit }' || true)
  why="perf counts no user-space instructions: ${err:-no count}"
  why+="; perf_event_paranoid $(cat /proc/sys/kernel/perf_event_paranoid 2>/dev/null || echo '?')"
fi
if [[ -n "$why" ]]; then
  echo "No hardware counters here ($why): nothing measured."
  exit 0
fi
load() { cut -d' ' -f1-3 /proc/loadavg; }
load_start=$(load)

# ---- the builds, both alike: the files they read copied to one path, built into one target dir
toolkey=$( { rustc -vV; cargo -V; echo "${RUSTFLAGS:-}"; } | sha256sum | cut -c1-12)
# what `cargo build --bin untessellator` reads: a doc, a test or a stray file neither rebuilds nor enters the copy
srcs='(Cargo\.(toml|lock)|build\.rs|rust-toolchain(\.toml)?|\.cargo/.+|src/.+|crates/[^/]+/(Cargo\.toml|build\.rs|src/.+))'
sources() { # <commit, or "" for the working tree>: "<blob id> <path>" per file the build reads, sorted
  local f
  if [[ -n "$1" ]]; then
    git ls-tree -r --format='%(objectname) %(path)' "$1" | grep -E "^[0-9a-f]+ $srcs\$" | sort -k2
  else # untracked files included; ids computed, nothing written to .git
    git ls-files -co --exclude-standard | grep -E "^$srcs\$" | sort -u |
      while IFS= read -r f; do [[ -f "$f" ]] && echo "$f"; done > "$out/files.txt"
    paste -d' ' <(git hash-object --stdin-paths < "$out/files.txt") "$out/files.txt"
  fi
}
build() { # <commit, or "" for the working tree>: the binary's path
  local key bin
  sources "$1" > "$out/sources.txt"
  key=$(sha256sum < "$out/sources.txt" | cut -c1-16)
  bin="$cache/bins/$key-$toolkey"
  if [[ ! -x "$bin" || -n "${PERF_REBUILD:-}" ]]; then
    rm -rf "$cache/src"
    mkdir -p "$cache/src" "$cache/bins"
    # -m: every source newer than the last build, so cargo builds this one
    if [[ -n "$1" ]]; then
      cut -d' ' -f2- "$out/sources.txt" | xargs git archive "$1" -- | tar -x -m -C "$cache/src"
    else
      cut -d' ' -f2- "$out/sources.txt" | tar -c -f - -T - | tar -x -m -C "$cache/src"
    fi
    CARGO_TARGET_DIR="$cache/build" cargo build --quiet --release --bin untessellator \
      --manifest-path "$cache/src/Cargo.toml" >&2
    cp "$cache/build/release/untessellator" "$bin.new"
    mv "$bin.new" "$bin"
    awk '/^\[profile\.release\]/ { p = 1; next } /^\[/ { p = 0 } p && NF' "$cache/src/Cargo.toml" |
      paste -sd' ' > "$bin.profile"
  fi
  touch "$bin" "$bin.profile"
  echo "$bin"
}
describe() { # <commit, or "">
  if [[ -n "$1" ]]; then git log -1 --format='%h %s' "$1"
  elif [[ -z "$(git status --porcelain)" ]]; then echo "working tree, the same as HEAD $(git log -1 --format=%h)"
  else echo "working tree: HEAD $(git log -1 --format=%h) and its changes"; fi
}
base_rev="${pos[0]}" work_rev="${pos[1]:-}"
git rev-parse --verify "$base_rev^{commit}" >/dev/null
[[ -z "$work_rev" ]] || git rev-parse --verify "$work_rev^{commit}" >/dev/null
step "build $(describe "$base_rev") and $(describe "$work_rev")"
bin_base=$(build "$base_rev")
bin_work=$(build "$work_rev")
sha() { sha256sum "$1" | cut -c1-16; }
same=0
[[ "$(sha "$bin_base")" == "$(sha "$bin_work")" ]] && { same=1; echo "the two builds are the same binary ($(sha "$bin_base"))"; }

# ---- the cache: the newest $keep binaries' builds and runs
mkdir -p "$cache/runs/$(sha "$bin_base")" "$cache/runs/$(sha "$bin_work")"
touch "$cache/runs/$(sha "$bin_base")" "$cache/runs/$(sha "$bin_work")"
evict() { # <dir> <glob>: all but the newest $keep entries removed
  local old
  # shellcheck disable=SC2012,SC2086
  mapfile -t old < <(cd "$1" && ls -1td -- $2 2>/dev/null | tail -n +$(( keep + 1 )))
  (( ${#old[@]} )) || return 0
  echo "the cache: $(( ${#old[@]} )) older entries of $1 removed (PERF_KEEP=$keep)"
  (cd "$1" && rm -rf -- "${old[@]}" "${old[@]/%/.profile}")
}
evict "$cache/bins" '*-*[0-9a-f]'
evict "$cache/runs" '*'

# ---- the parts
step "the parts"
# shellcheck source=ci/parts.sh
source ci/parts.sh
list="$out/parts.txt"
parts_list "$list" "${PERF_ONLY:-}" "${PERF_FLAGS:-}"
echo "$(wc -l < "$list") parts$([[ -d target/gallery ]] || echo ' (no target/gallery: run ci/check.sh once for the gallery)')"
(( $(wc -l < "$list") )) || { echo "no parts to measure"; exit 1; }
filter() { # <names|all>: the lines of the list whose name contains one of them
  local o
  if [[ "$1" == all ]]; then cat "$list"; return; fi
  IFS=',' read -ra o <<<"$1"
  awk -F'|' -v o="$(printf '%s\n' "${o[@]}")" 'BEGIN { n = split(o, w, "\n") }
    { for (i = 1; i <= n; i++) if (w[i] != "" && index($2, w[i])) { print; next } }' "$list"
}

# ---- what this machine counts: each event probed once, on one part
flowflag() { # <binary> <flow>: the flag that asks a build for that flow; "-" when it has none. With --solid in
  # PERF_FLAGS, --allow-invalid too to a build that knows it: every STEP file written, unchecked under -q, as a build
  # from before the flag writes it
  local help ff; help=$("$1" --help)
  if [[ "$2" == ng ]]; then
    if grep -q -- '--ng' <<<"$help"; then ff=--ng; else echo -; return; fi
  elif grep -q -- '--classic' <<<"$help"; then ff=--classic
  else ff=""; fi # a build from before the flag: the classic flow by default
  if [[ " ${PERF_FLAGS:-} " == *" --solid "* ]] && grep -q -- '--allow-invalid' <<<"$help"; then ff="${ff:+$ff }--allow-invalid"; fi
  echo "$ff"
}
hw=(instructions:u branches:u cycles:u)
sw=(page-faults context-switches cpu-migrations)
# the probe: a small test part that paints in a second or two whatever the filter, else the list's first
if [[ -f testdata/cone-sweep.stl ]]; then
  probe_line="testdata/cone-sweep.stl|t-cone-sweep|$(parts_hint cone-sweep)${PERF_FLAGS:-}"
else probe_line=$(head -1 "$list"); fi
probe() { # <events, comma-separated>: perf's csv of one run of the probe part
  local f n a pf
  IFS='|' read -r f n a <<<"$probe_line"
  pf=$(flowflag "$bin_work" "${flows[0]}"); [[ "$pf" == - ]] && pf=""
  # shellcheck disable=SC2086
  taskset -c "$core" perf stat -x ';' -o "$out/probe.csv" -e "$1" -- \
    "$bin_work" "$f" -o "$out/probe" -q $a $pf >/dev/null 2>&1 || true
  rm -rf "$out/probe"
  cat "$out/probe.csv"
}
step "the counters (probed on $(cut -d'|' -f2 <<<"$probe_line"))"
# each hardware event alone first: whether it counts at all, and its count to check it by in company
lacking=() works=()
declare -A solo=()
for e in "${hw[@]}"; do
  probe "$e" > "$out/probe-solo.csv"
  v=$(awk -F';' -v e="$e" '$3 == e { print $1 }' "$out/probe-solo.csv")
  if [[ -z "$v" || "$v" == "<not supported>" ]]; then lacking+=("$e (not supported)")
  elif [[ ! "$v" =~ ^[0-9.]+$ ]]; then lacking+=("$e ($v)")
  elif [[ "$e" != instructions:u ]] &&
    awk -v v="$v" -v i="${solo[instructions:u]:-0}" 'BEGIN { exit !(v == 0 && i > 1e7) }'; then
    lacking+=("$e (reads 0 on a run of ${solo[instructions:u]} instructions)")
  else works+=("$e"); solo[$e]=$v; fi
done
has() { [[ -n "${solo[$1]:-}" ]]; }
has instructions:u || { echo "No user-space instruction counter here: nothing measured."; exit 0; }
agrees() { # <events>: whether, counted together, each reads what it read alone. Perf's "percent running" is not
  # enough: a virtual machine's counters can read wrong in a full group while perf says they ran all the time
  local e v
  probe "$1" > "$out/probe-group.csv"
  for e in ${1//,/ }; do
    v=$(value "$out/probe-group.csv" "$e")
    [[ -n "$v" ]] || return 1
    awk -F';' -v e="$e" '$3 == e && $5 + 0 < 100 { bad = 1 } END { exit bad }' "$out/probe-group.csv" || return 1
    # two runs of the probe part: instructions and branches within 1% (a full group in this VM read 4% low), cycles
    # within a factor of 2
    awk -v v="$v" -v s="${solo[$e]}" -v e="$e" 'BEGIN { r = v / s
      exit !(e == "instructions:u" || e == "branches:u" ? r > 0.99 && r < 1.01 : r > 0.5 && r < 2) }' || return 1
  done
}
t1=(instructions:u)
for e in branches:u cycles:u; do
  has "$e" || continue
  if agrees "$(IFS=,; echo "${t1[*]}"),$e"; then t1+=("$e")
  else lacking+=("$e (wrong beside $(IFS=,; echo "${t1[*]}"))"); fi
done
t1+=("${sw[@]}")
t1_events=$(IFS=,; echo "${t1[*]}")
printf 'counted: %s\n' "${works[*]}"
(( ${#lacking[@]} )) && printf 'lacking: %s\n' "$(printf '%s, ' "${lacking[@]}" | sed 's/, $//')"

# ---- the runs
machine=$( { grep -m1 'model name' /proc/cpuinfo; uname -r; perf --version; } | sha256sum | cut -c1-8)
rundir() { echo "$cache/runs/$(sha "$1")/$machine/$2/run$3"; } # <binary> <flow key> <number>
keyof() { # <line> <flow flag> <events>: what a cached count must have been measured with
  local f; f=$(cut -d'|' -f1 <<<"$1"); printf '%s|%s|%s|%s' "$1" "$2" "$(stat -c %s "$f")" "$3"
}
cached() { [[ -f "$1" && "$(cat "$1")" == "$2" ]]; } # <key file> <key>
# a part's run is one file, <part>.perf: perf's counts, then "#status", "#time" (/usr/bin/time's line), "#on" (its
# report's deviation.on) and "#key" (what it was measured with); small files take a block each
measured() { # <perf file> <key>: measured with that key, and every event counted now among its counts
  local e
  [[ -f "$1" ]] && grep -qxF "#key $2" "$1" || return 1
  for e in ${t1_events//,/ }; do [[ -n "$(value "$1" "$e")" ]] || return 1; done
}
reuse=$(( ${PERF_FRESH:-0} ? 0 : 1 ))
counts() { # <binary> <dir> <flow flag> [<parts>: the list's by default]. A run's key ends in "tier1", as when this
  # script had a second tier, so runs measured then stay valid
  local bin="$1" dir="$2" ff="$3" todo="$2/.todo" parts="${4:-$list}" line n
  mkdir -p "$dir"
  : > "$todo"
  while IFS= read -r line; do
    n=$(cut -d'|' -f2 <<<"$line")
    if (( reuse )) && measured "$dir/$n.perf" "$(keyof "$line" "$ff" tier1)"; then continue; fi
    rm -rf "${dir:?}/$n" "$dir/$n.perf"
    echo "$line" >> "$todo"
  done < "$parts"
  echo "  $(sha "$bin") $(basename "$dir"): $(wc -l < "$todo") to run, $(( $(wc -l < "$parts") - $(wc -l < "$todo") )) reused"
  # /usr/bin/time inside perf: the CLI's own peak memory, faults and switches (outside, it would be perf's). Of the
  # painted output only deviation.on is kept
  # shellcheck disable=SC2016
  xargs -P "$jobs" -I{} sh -c 'IFS="|" read -r f n a <<EOF
{}
EOF
perf stat -x ";" -o "$1/$n.perf" -e "$4" -- /usr/bin/time -f "%M %e %U %S %F %R %c %w" -o "$1/$n.time" \
  "$2" "$f" -o "$1/$n" -q $a $3 >/dev/null 2>"$1/$n.err"; s=$?
{ echo "#status $s"; echo "#time $(tail -n 1 "$1/$n.time")"; echo "#on $(python3 ci/perf-report.py --harvest "$1/$n")"; } >> "$1/$n.perf"
rm -rf "${1:?}/$n" "$1/$n.time"; [ -s "$1/$n.err" ] || rm -f "$1/$n.err"' _ "$dir" "$bin" "$ff" "$t1_events" < "$todo"
  while IFS= read -r line; do
    n=$(cut -d'|' -f2 <<<"$line"); echo "#key $(keyof "$line" "$ff" tier1)" >> "$dir/$n.perf"
  done < "$todo"
}
# a sample period the kernel's sample-rate limit never throttles (a throttled record drops samples unevenly): at
# about 4e9 events a second, half that rate. A virtual machine's limit is often lowered (2000 a second here), so
# few samples a recording: $recruns recordings, summed
rate=$(cat /proc/sys/kernel/perf_event_max_sample_rate 2>/dev/null || echo 1000)
period="${PERF_PERIOD:-$(( 8000000000 / (rate > 0 ? rate : 1000) + 1 ))}"
record_part() { # <binary> <dir> <flow flag> <line>: per-function counts of instructions and cycles
  local bin="$1" dir="$2" ff="$3" line="$4" f n a e r key
  IFS='|' read -r f n a <<<"$line"
  mkdir -p "$dir"
  for e in instructions:u cycles:u; do
    has "$e" || continue
    key="$(keyof "$line" "$ff" "$e")|period $period|runs $recruns|core $core"
    if (( reuse )) && cached "$dir/$n.${e%%:*}.reckey" "$key"; then continue; fi
    : > "$dir/$n.${e%%:*}.all"
    for (( r = 1; r <= recruns; r++ )); do
      # shellcheck disable=SC2086
      taskset -c "$core" perf record -q -e "$e" -c "$period" -o "$dir/$n.rec.data" -- \
        "$bin" "$f" -o "$dir/rec-$n" -q $a $ff >/dev/null 2>&1 || true
      perf report -i "$dir/$n.rec.data" --stdio --no-children --sort sym -F period,sym -q \
        --field-separator=';' 2>/dev/null >> "$dir/$n.${e%%:*}.all" || true
      rm -rf "${dir:?}/rec-$n" "$dir/$n.rec.data" "$dir/$n.rec.data.old"
    done
    # the recordings summed per symbol
    awk '!/^#/ && (i = index($0, ";")) { s[substr($0, i + 1)] += substr($0, 1, i - 1) }
      END { for (k in s) printf "%.0f;%s\n", s[k], k }' "$dir/$n.${e%%:*}.all" > "$dir/$n.${e%%:*}.rec"
    rm -f "$dir/$n.${e%%:*}.all"
    echo "$period" > "$dir/$n.${e%%:*}.period"
    echo "$key" > "$dir/$n.${e%%:*}.reckey"
  done
}

context() { # the report's context lines
  local b
  echo "machine      $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ //'), $(nproc) cores$(grep -q hypervisor /proc/cpuinfo && echo ', a virtual machine')"
  echo "kernel       $(uname -r); $(perf --version); $(rustc -V)"
  for b in base work; do
    local rev bin; if [[ $b == base ]]; then rev="$base_rev" bin="$bin_base"; else rev="$work_rev" bin="$bin_work"; fi
    echo "$b         $(describe "$rev")"
    echo "             binary $(sha "$bin") ($(stat -c %s "$bin") bytes), release profile: $(cat "$bin.profile")"
  done
  echo "load average $load_start at the start, $(load) at the end ($(nproc) cores)"
}

# the runs each side takes, by number: the base 1 and 2, then its confirmations; the work 1, then its
# confirmations. The same binary on both sides: the work's after every run the base may take
wo=0
(( same )) && wo=$(( 2 + confirm ))
joined() { local IFS='|'; echo "$*"; }
for flow in "${flows[@]}"; do
  fb=$(flowflag "$bin_base" "$flow") fw=$(flowflag "$bin_work" "$flow")
  if [[ "$fb" == - || "$fw" == - ]]; then step "the $flow flow: a build without it, skipped"; continue; fi
  fkey="$flow${PERF_FLAGS:+-$(printf %s "$PERF_FLAGS" | sha256sum | cut -c1-8)}"
  # what an older version of this script left in these binaries' folders (not run<N>): removed
  for b in "$bin_base" "$bin_work"; do
    d=$(dirname "$(rundir "$b" "$fkey" 1)")
    [[ -d "$d" ]] && find "$d" -mindepth 1 -maxdepth 1 ! -name 'run[0-9]*' -exec rm -rf {} +
  done
  b1=$(rundir "$bin_base" "$fkey" 1) b2=$(rundir "$bin_base" "$fkey" 2) w=$(rundir "$bin_work" "$fkey" $(( wo + 1 )))
  step "the $flow flow: each part under perf stat (the base's runs 1 and 2, the work's run $(( wo + 1 )); $jobs at once)"
  counts "$bin_base" "$b1" "$fb"
  counts "$bin_work" "$w" "$fw"
  counts "$bin_base" "$b2" "$fb"
  # parts beyond their floor, but not so far that no base difference in the set came near: measured again
  cands="$out/confirm-$flow.txt"; : > "$cands"
  cbase=() cwork=()
  python3 ci/perf-report.py --flow "$flow" --list "$list" --base1 "$b1" --base2 "$b2" --work "$w" --candidates "$cands"
  if [[ -s "$cands" ]] && (( confirm )); then
    step "the $flow flow: $(wc -l < "$cands") parts beyond their floor measured again, $confirm more runs of each build"
    for (( r = 1; r <= confirm; r++ )); do
      cwork+=("$(rundir "$bin_work" "$fkey" $(( wo + 1 + r )))")
      cbase+=("$(rundir "$bin_base" "$fkey" $(( 2 + r )))")
      counts "$bin_work" "${cwork[-1]}" "$fw" "$cands"
      counts "$bin_base" "${cbase[-1]}" "$fb" "$cands"
    done
  fi
  reclist="$out/record-$flow.txt"; : > "$reclist"
  if [[ -n "$record" ]]; then
    filter "$record" > "$reclist"
    step "the $flow flow: per function, $(wc -l < "$reclist") parts, $recruns recordings of each build"
    while IFS= read -r line; do
      record_part "$bin_base" "$b1" "$fb" "$line"
      record_part "$bin_work" "$w" "$fw" "$line"
    done < "$reclist"
  fi
  step "the $flow flow: report"
  context > "$out/context-$flow.txt"
  python3 ci/perf-report.py --flow "$flow" --list "$list" --base1 "$b1" --base2 "$b2" --work "$w" \
    --record "$reclist" \
    --cbase "$(joined "${cbase[@]}")" --cwork "$(joined "${cwork[@]}")" \
    --context "$out/context-$flow.txt" --lacking "$(joined "${lacking[@]}")" \
    --tsv "$out/report-$flow.tsv" | tee "$out/report-$flow.txt"
done
