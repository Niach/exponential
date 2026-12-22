#!/usr/bin/env bash
# #EXP-2892: a heavy CI job does not start its build beside a big run of the
# same machine: `bash scripts/ci/wait-big-run.sh [seconds already waited]`
# returns once no other run in the job's slice (mint: expbg.slice) holds 6 GiB
# of process memory (anon + shmem), or 30 min after the job began waiting.
#
# A run counts by what it HOLDS, never by its cap: a finished run whose scope a
# leftover adb or gpg-agent keeps alive holds nothing, and a lane job inside a
# session's run has no cap. CI steps do not count (they would wait for each
# other). Never fails the job: no cgroup to read = no wait. The daemon's cap
# raise follows the same rule (apps/desktop/crates/ci-runner/src/memory.rs).
set -uo pipefail
big=$((6 * 1024 * 1024 * 1024))
max=${EXP_CI_BIG_RUN_WAIT_S:-1800}
poll=${EXP_CI_BIG_RUN_POLL_S:-5}
waited=${1:-0}

own=$(sed -n 's/^0:://p' /proc/self/cgroup 2>/dev/null)
slice=${EXP_CI_SLICE_DIR:-/sys/fs/cgroup$(dirname "${own:-/}")}
[ -r "$slice/memory.stat" ] || exit 0

is_ci_step() {
  local pid
  case "$(basename "$1")" in run-ci-*) return 0 ;; esac
  # A runner older than the run-ci- names, where the job runs without the
  # namespace sandbox. Inside it other scopes' pids read 0, so an older runner's
  # step of 6 GiB counts as a big run there (30 min at most).
  for pid in $(head -n 3 "$1/cgroup.procs" 2>/dev/null); do
    tr '\0' '\n' 2>/dev/null < "/proc/$pid/environ" | grep -q '^EXP_CI_JOB=' && return 0
  done
  return 1
}

big_run() { # prints the first big run's name and size
  local dir held
  for dir in "$slice"/*/; do
    dir=${dir%/}
    [ "$(basename "$dir")" != "$(basename "${own:-/}")" ] || continue
    held=$(awk '$1 == "anon" || $1 == "shmem" { sum += $2 } END { printf "%d", sum }' "$dir/memory.stat" 2>/dev/null)
    if [ "${held:-0}" -ge "$big" ] && ! is_ci_step "$dir"; then
      echo "$(basename "$dir") holds $((held / 1024 / 1024 / 1024)) GiB"
      return 0
    fi
  done
  return 1
}

told=
while who=$(big_run); do
  if [ $((waited + SECONDS)) -ge "$max" ]; then
    echo "a big run is still here ($who): starting anyway, this job waited $(((waited + SECONDS) / 60)) min"
    exit 0
  fi
  [ -n "$told" ] || echo "waiting for a big run to end ($who), until $((max / 60)) min after this job began waiting"
  told=1
  sleep "$poll"
done
[ -z "$told" ] || echo "no big run left after $SECONDS s: starting"
exit 0
