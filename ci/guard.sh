#!/usr/bin/env bash
# Runs a command and stops it when it hangs, never because the machine is busy (ci/check.sh, ci/region-check.sh):
#
#   ci/guard.sh <seconds> <command...>
#
# The command runs in a process group of its own, and the guard reads the CPU time of the whole group (its live
# processes' own, and their children's that they waited for) every few seconds. It stops the group (exit 124, a
# `STALLED:` or `RUNAWAY:` line) when
# - the group has used no CPU for GUARD_STALL seconds of the wall clock (default 300): asleep, deadlocked, waiting on
#   what never comes. Load slows a process, it never stops it: on a machine however busy, the group's CPU moves;
# - the group has used more than <seconds> x the cores in CPU seconds: the most it could use in <seconds> on an idle
#   machine, so a loop that never ends is stopped, and load (which gives the group less CPU, not more) never is.
# A painting part that hangs is stopped first, by the tests' own watchdog (tests/common/work.rs), which names it.
set -uo pipefail
limit=${1:?usage: ci/guard.sh <seconds> <command...>}; shift
stall=${GUARD_STALL:-300}
cores=$(nproc)
tick=$(getconf CLK_TCK)
ceiling=$(( limit * cores * tick )) # in clock ticks, as the CPU is read

set -m # the command gets a process group of its own: its pid
"$@" &
pid=$!
set +m
stop() { # <why>
  echo "$1" >&2
  kill -TERM -- "-$pid" 2>/dev/null
  sleep 5
  kill -KILL -- "-$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  exit 124
}
trap 'kill -TERM -- "-$pid" 2>/dev/null; exit 130' INT TERM

cpu() { # the group's CPU in clock ticks: utime, stime, cutime, cstime of each live process whose group is $pid
  awk -v g="$pid" 'FNR == 1 { s = $0; sub(/^.*\) /, "", s); split(s, f, " ")
    if (f[3] == g) sum += f[12] + f[13] + f[14] + f[15]; nextfile } END { printf "%d\n", sum }' \
    /proc/[0-9]*/stat 2>/dev/null
}

# progress: any change from the last reading (the sum can drop, when a process leaves before its parent has waited
# for it, its children's time going with it); the most it reached: for the ceiling
last=-1 most=0 since=$SECONDS
while kill -0 "$pid" 2>/dev/null; do
  sleep 5 & wait $! 2>/dev/null
  kill -0 "$pid" 2>/dev/null || break
  c=$(cpu)
  if (( c != last )); then last=$c since=$SECONDS; fi
  if (( c > most )); then most=$c; fi
  (( most > ceiling )) && stop "RUNAWAY: $* used more than $(( ceiling / tick )) s of CPU ($limit s x $cores cores): stopped (ci/guard.sh)"
  (( SECONDS - since > stall )) && stop "STALLED: $* used no CPU for $stall s: stopped (ci/guard.sh)"
done
wait "$pid"
