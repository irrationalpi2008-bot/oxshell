#!/usr/bin/env bash
# Sample a running oxshell's CPU and memory.
#   contrib/bench.sh PID [seconds=60]
# CPU% = (utime+stime delta) / wall time; memory from /proc/PID/smaps_rollup
# at the end. Frame counts come from the process itself: start it with
# OXSHELL_STATS=1 and read its stderr (one line every 10 s).
set -euo pipefail
pid=${1:?usage: bench.sh PID [seconds]}
secs=${2:-60}
hz=$(getconf CLK_TCK)

ticks() { # utime + stime (fields 14, 15; the comm field may contain spaces)
  local s
  s=$(cat "/proc/$pid/stat")
  s=${s##*) }
  set -- $s
  echo $(( ${12} + ${13} ))
}

t0=$(ticks); w0=$(date +%s.%N)
sleep "$secs"
t1=$(ticks); w1=$(date +%s.%N)
cpu=$(awk -v d=$((t1 - t0)) -v hz="$hz" -v a="$w0" -v b="$w1" 'BEGIN { printf "%.2f", 100 * d / hz / (b - a) }')
mem=$(awk '/^(Rss|Pss|Anonymous):/ { printf "%s=%.1fMB ", tolower($1), $2 / 1024 }' "/proc/$pid/smaps_rollup" | sed 's/://g')
echo "pid=$pid secs=$secs cpu=${cpu}% $mem"
