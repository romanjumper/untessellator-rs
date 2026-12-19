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
#   ci/perf.sh HEAD --tier2 cone-sweep  also branch misses and cache misses for these parts (or "all"), one part at a
#                                       time pinned to one core: how the machine took the work (opt-in, unproven)
#   ci/perf.sh HEAD --record cone-sweep also the instructions and cycles per function for these parts (perf record,
#                                       PERF_RECORD_RUNS recordings of each build summed)
#   PERF_ONLY=00000620,gear ci/perf.sh HEAD     only parts whose name contains one of these
#   PERF_FLAGS=--solid ci/perf.sh HEAD          the CLI given these flags too (--solid: SolidCraft never started)
#   PERF_CORE=3 (the core tier 2 and --record are pinned to; default the last), PERF_JOBS=4 (parts at once; default
#   all cores), PERF_FRESH=1 (measure both builds again, not reuse their runs), PERF_REBUILD=1 (build again),
#   PERF_T2_RUNS=5 (tier 2's runs of the base, the work's one fewer, in turns; default 3),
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
# Tier 2 is far noisier: there the base runs PERF_T2_RUNS times and the work once fewer, in turns, the floor the
# base runs' range; instructions flat with cycles and cache misses up is flagged as a layout effect. No real commit
# has shown one here yet.
# Both builds are made alike, from a copy of only the files the build reads (Cargo.toml, Cargo.lock, src/, each
# crate's Cargo.toml and src/) at target/perf/src into target/perf/build, so no path moves the binary's layout.
# Builds, counts and reports stay under target/perf: of each part only its counts and deviation.on, not the painted
# output; the newest PERF_KEEP binaries' builds and runs, older ones removed. One invocation at a time (a lock).
# Without hardware counters (a hosted CI runner) it says so and exits 0. Not a gate: it reports, it fails only when
# it cannot run.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

usage() { sed -n '2,/^set -euo/p' "$0" | sed -e '$d' -e 's/^# \{0,1\}//'; }
ng=0 classic=0 tier2="" record="" pos=()
while (( $# )); do
  case "$1" in
    --ng) ng=1 ;;
    --classic) classic=1 ;;
    --tier2) tier2="${2:?--tier2 <names|all>}"; shift ;;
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
jobs="${PERF_JOBS:-$(nproc)}"
core="${PERF_CORE:-$(( $(nproc) - 1 ))}"
t2runs="${PERF_T2_RUNS:-3}"
confirm="${PERF_CONFIRM:-2}"
recruns="${PERF_RECORD_RUNS:-20}"
keep="${PERF_KEEP:-8}"
(( t2runs >= 2 )) || { echo "PERF_T2_RUNS: at least 2" >&2; exit 2; }
(( recruns >= 1 && keep >= 1 )) || { echo "PERF_RECORD_RUNS and PERF_KEEP: at least 1" >&2; exit 2; }
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
mkdir -p "$out"
# one invocation at a time: they share the sources, the build, the parts list and the probe's files
exec 9>"$out/lock"
if ! flock -n 9; then echo "another ci/perf.sh is running: waiting for it"; flock 9; fi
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
  bin="$out/bins/$key-$toolkey"
  if [[ ! -x "$bin" || -n "${PERF_REBUILD:-}" ]]; then
    rm -rf "$out/src"
    mkdir -p "$out/src" "$out/bins"
    # -m: every source newer than the last build, so cargo builds this one
    if [[ -n "$1" ]]; then
      cut -d' ' -f2- "$out/sources.txt" | xargs git archive "$1" -- | tar -x -m -C "$out/src"
    else
      cut -d' ' -f2- "$out/sources.txt" | tar -c -f - -T - | tar -x -m -C "$out/src"
    fi
    CARGO_TARGET_DIR="$PWD/$out/build" cargo build --quiet --release --bin untessellator \
      --manifest-path "$out/src/Cargo.toml" >&2
    cp "$out/build/release/untessellator" "$bin.new"
    mv "$bin.new" "$bin"
    awk '/^\[profile\.release\]/ { p = 1; next } /^\[/ { p = 0 } p && NF' "$out/src/Cargo.toml" |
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
mkdir -p "$out/runs"
mkdir -p "$out/runs/$(sha "$bin_base")" "$out/runs/$(sha "$bin_work")"
touch "$out/runs/$(sha "$bin_base")" "$out/runs/$(sha "$bin_work")"
evict() { # <dir> <glob>: all but the newest $keep entries removed
  local old
  # shellcheck disable=SC2012,SC2086
  mapfile -t old < <(cd "$1" && ls -1td -- $2 2>/dev/null | tail -n +$(( keep + 1 )))
  (( ${#old[@]} )) || return 0
  echo "the cache: $(( ${#old[@]} )) older entries of $1 removed (PERF_KEEP=$keep)"
  (cd "$1" && rm -rf -- "${old[@]}" "${old[@]/%/.profile}")
}
evict "$out/bins" '*-*[0-9a-f]'
evict "$out/runs" '*'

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
flowflag() { # <binary> <flow>: the flag that asks a build for that flow; "-" when it has none
  if [[ "$2" == ng ]]; then
    if grep -q -- '--ng' <<<"$("$1" --help)"; then echo --ng; else echo -; fi
  elif grep -q -- '--classic' <<<"$("$1" --help)"; then echo --classic
  else echo ""; fi # a build from before the flag: the classic flow by default
}
tier1_hw=(instructions:u branches:u cycles:u)
tier1_sw=(page-faults context-switches cpu-migrations)
tier2_all=(cycles:u branch-misses:u L1-icache-load-misses:u L1-dcache-load-misses:u LLC-load-misses:u)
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
# each hardware event alone first: whether it counts at all, and its count to check it by in company. Tier 2's
# events only when asked for
lacking=() works=()
declare -A solo=()
probed=("${tier1_hw[@]}")
[[ -n "$tier2" ]] && probed+=("${tier2_all[@]:1}")
for e in "${probed[@]}"; do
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
    # two runs of the probe part: instructions and branches within 1% (they vary by up to a few tenths of a percent
    # from run to run; a full group in this VM read 4% low), cycles and misses within a factor of 2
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
t1+=("${tier1_sw[@]}")
t1_events=$(IFS=,; echo "${t1[*]}")
printf 'counted: %s\n' "${works[*]}"

# tier 2's events in passes, each with instructions to check it by, grown while every count reads as it did alone:
# the machine has few counters
passes=()
if [[ -n "$tier2" ]]; then
  cur=instructions:u
  for e in "${tier2_all[@]}"; do
    has "$e" || continue
    if agrees "$cur,$e"; then cur+=",$e"; continue; fi
    if [[ "$cur" != instructions:u ]]; then
      passes+=("$cur"); cur=instructions:u
      if agrees "$cur,$e"; then cur+=",$e"; continue; fi
    fi
    lacking+=("$e (wrong beside instructions)")
  done
  [[ "$cur" != instructions:u ]] && passes+=("$cur")
  echo "tier 2 in ${#passes[@]} pass(es) on core $core: ${passes[*]}"
fi
(( ${#lacking[@]} )) && printf 'lacking: %s\n' "$(printf '%s, ' "${lacking[@]}" | sed 's/, $//')"

# ---- the runs
machine=$( { grep -m1 'model name' /proc/cpuinfo; uname -r; perf --version; } | sha256sum | cut -c1-8)
rundir() { echo "$out/runs/$(sha "$1")/$machine/$2/run$3"; } # <binary> <flow key> <number>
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
tier1() { # <binary> <dir> <flow flag> [<parts>: the list's by default]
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
tier2_part() { # <binary> <dir> <flow flag> <line>: the passes, pinned, one after another
  local bin="$1" dir="$2" ff="$3" line="$4" f n a k key
  IFS='|' read -r f n a <<<"$line"
  key="$(keyof "$line" "$ff" "${passes[*]}")|core $core"
  if (( reuse )) && cached "$dir/$n.t2key" "$key"; then return; fi
  mkdir -p "$dir"
  for k in "${!passes[@]}"; do
    # shellcheck disable=SC2086
    taskset -c "$core" perf stat -x ';' -o "$dir/$n.t2-$k.perf" -e "${passes[$k]}" -- \
      "$bin" "$f" -o "$dir/t2-$n" -q $a $ff >/dev/null 2>&1 || true
    rm -rf "${dir:?}/t2-$n"
  done
  echo "$key" > "$dir/$n.t2key"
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
(( same )) && wo=$(( 2 + confirm > t2runs ? 2 + confirm : t2runs ))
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
  tier1 "$bin_base" "$b1" "$fb"
  tier1 "$bin_work" "$w" "$fw"
  tier1 "$bin_base" "$b2" "$fb"
  # parts beyond their floor, but not so far that no base difference in the set came near: measured again
  cands="$out/confirm-$flow.txt"; : > "$cands"
  cbase=() cwork=()
  python3 ci/perf-report.py --flow "$flow" --list "$list" --base1 "$b1" --base2 "$b2" --work "$w" --candidates "$cands"
  if [[ -s "$cands" ]] && (( confirm )); then
    step "the $flow flow: $(wc -l < "$cands") parts beyond their floor measured again, $confirm more runs of each build"
    for (( r = 1; r <= confirm; r++ )); do
      cwork+=("$(rundir "$bin_work" "$fkey" $(( wo + 1 + r )))")
      cbase+=("$(rundir "$bin_base" "$fkey" $(( 2 + r )))")
      tier1 "$bin_work" "${cwork[-1]}" "$fw" "$cands"
      tier1 "$bin_base" "${cbase[-1]}" "$fb" "$cands"
    done
  fi
  t2list="$out/tier2-$flow.txt"; : > "$t2list"
  t2base=() t2work=()
  if (( ${#passes[@]} )); then
    filter "$tier2" > "$t2list"
    # far noisier than instructions: the base t2runs times and the work once less, in turns, base first and last
    for (( r = 1; r <= t2runs; r++ )); do
      t2base+=("$(rundir "$bin_base" "$fkey" "$r")")
      (( r < t2runs )) && t2work+=("$(rundir "$bin_work" "$fkey" $(( wo + r )))")
    done
    step "the $flow flow, tier 2: $(wc -l < "$t2list") parts one at a time on core $core" \
      "(base $t2runs times, work $(( t2runs - 1 )))"
    while IFS= read -r line; do
      for (( r = 0; r < t2runs; r++ )); do
        tier2_part "$bin_base" "${t2base[$r]}" "$fb" "$line"
        if (( r + 1 < t2runs )); then tier2_part "$bin_work" "${t2work[$r]}" "$fw" "$line"; fi
      done
    done < "$t2list"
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
    --tier2 "$t2list" --passes "$(joined "${passes[@]}")" --record "$reclist" \
    --t2base "$(joined "${t2base[@]}")" --t2work "$(joined "${t2work[@]}")" \
    --cbase "$(joined "${cbase[@]}")" --cwork "$(joined "${cwork[@]}")" \
    --context "$out/context-$flow.txt" --lacking "$(joined "${lacking[@]}")" \
    --tsv "$out/report-$flow.tsv" | tee "$out/report-$flow.txt"
done
