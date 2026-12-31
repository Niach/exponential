#!/usr/bin/env bash
# #EXP-2892: scripts/ci/wait-big-run.sh waits for a run that holds memory, not
# for one that only has a big cap, and desktop-touched goes through it.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
slice="$(mktemp -d)"
sleeper=
trap 'rm -rf "$slice"; [ -z "$sleeper" ] || kill "$sleeper" 2>/dev/null || true' EXIT
gib=$((1024 * 1024 * 1024))
echo "anon 0" > "$slice/memory.stat"
fail() { echo "FAIL: $*"; exit 1; }
# scope <name> <memory.max> <anon bytes> <shmem bytes> [pid]
scope() {
  mkdir -p "$slice/$1"
  echo "$2" > "$slice/$1/memory.max"
  printf 'anon %s\nfile %s\nshmem %s\nanon_thp 1\n' "$3" "$((20 * gib))" "$4" > "$slice/$1/memory.stat"
  echo "${5:-}" > "$slice/$1/cgroup.procs"
}
run() { EXP_CI_SLICE_DIR="$slice" EXP_CI_BIG_RUN_WAIT_S="$1" EXP_CI_BIG_RUN_POLL_S=0.1 bash "$root/scripts/ci/wait-big-run.sh" "${2:-0}"; }

# 2026-12-21, mint: two finished runs capped at 16 GiB, kept alive by adb and gpg-agent.
scope run-u201066.scope $((16 * gib)) 3178496 0
scope run-u202537.scope $((16 * gib)) 188416 0
[ -z "$(run 60)" ] || fail "leftover daemons must not hold a job"

# The same memory counts with a 16 GiB cap and with none (a lane job in a session's run).
for cap in $((16 * gib)) max; do
  scope run-big.scope "$cap" $((5 * gib)) $((1 * gib))
  out=$(run 1)
  grep -q "run-big.scope holds 6 GiB" <<< "$out" || fail "cap $cap: waits for the big run: $out"
  grep -q "starting anyway" <<< "$out" || fail "cap $cap: the wait is bounded: $out"
done

# Time already spent at the job's lock counts.
[ "$(run 1800 1800 | wc -l)" -eq 1 ] || fail "a job that waited its 30 min starts at once"

# It starts as soon as the big run is gone.
(sleep 0.5; rm -rf "$slice/run-big.scope") &
out=$(run 60)
wait $!
grep -q "no big run left" <<< "$out" || fail "starts when the run ends: $out"

# CI steps never wait for each other: by name, and by environment for an older runner.
scope run-ci-1-2-3.scope $((8 * gib)) $((7 * gib)) 0
env EXP_CI_JOB=j sleep 60 &
sleeper=$!
scope run-u7.scope $((8 * gib)) $((7 * gib)) 0 "$sleeper"
[ -z "$(run 60)" ] || fail "another CI step must not hold a job"

# No cgroup to read: no wait.
rm "$slice/memory.stat"
scope run-big.scope max $((9 * gib)) 0
[ -z "$(run 60)" ] || fail "no slice, no wait"

grep -q '^bash scripts/ci/wait-big-run.sh "$((${EXP_CI_WARM_WAITED:-0} + SECONDS))"$' "$root/scripts/ci/desktop-touched.sh" && grep -q 'warm-build.sh desktop-touched [0-9]* bash scripts/ci/desktop-touched.sh' "$root/.exponential/ci.json" || fail "desktop-touched waits once it has its lock"
echo "wait-big-run: ok"
