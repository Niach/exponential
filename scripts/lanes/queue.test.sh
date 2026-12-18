#!/bin/sh
# #EXP-2582: lane.sh as a thin client of the device job queue (queue.sh),
# against a stand-in `exponential lane` (the queue's own rules are
# packages/eagent fixtures/lanes.json, replayed in TS and Rust).
set -u
# The shared-target guard (target-guard.test.sh) stays off the machine's real target.
export LANE_TARGET_GUARD=0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-lane-queue-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
export XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state" EXP_LANE_LOCK_ROOT="$root"
unset LANE_LOG
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"
chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep" LANE_MIN_FREE_GB=0 LANE_MEMORY_WAIT=0 LANE_MEMORY_MAX=0 LANE_LIGHT_MEMORY_MAX=0
export LANE_LOCK_POLL_SECONDS=1 EXP_MCP_SESSION_ID=11111111-2222-4333-8444-555555555555
fails=0
check() {
  if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: expected [$3], got [$2]"; fails=$((fails + 1)); fi
}
# The stand-in: `ask` queues (exit 10) unless $root/grant-now exists, `state`
# grants on its second call, every call is logged.
cat > "$root/exponential" <<'CLI'
#!/bin/sh
root=$(dirname "$0")
echo "$*" >> "$root/calls"
case "$1 $2" in
  "lane status") echo "heavy slot 1: free"; exit 0 ;;
  "lane ask")
    [ -f "$root/refuse" ] && { echo "refused disk"; exit 75; }
    [ -f "$root/grant-now" ] && { echo "granted 1"; exit 0; }
    echo "queued 1"; exit 10 ;;
  "lane state")
    n=$(cat "$root/polls" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$root/polls"
    [ "$n" -ge 2 ] && { echo "holding 1"; exit 0; }
    echo "waiting 1"; exit 10 ;;
  "lane release") exit 0 ;;
esac
exit 2
CLI
chmod +x "$root/exponential"
export LANE_QUEUE_CLI="$root/exponential"

# Queued, then granted on a later state: the command runs, the job is
# released, and the ask named the session in full.
out=$(sh "$here/lane.sh" heavy tester -- echo ran 2>"$root/err")
check "a queued job runs once the queue grants it" "$out" "ran"
grep -q "number 1 in the device queue" "$root/err"; check "the wait is said" "$?" 0
check "the wait is said once" "$(grep -c "in the device queue" "$root/err")" 1
grep -q "^lane ask heavy --job tester-[0-9]* --owner tester --pid [0-9]* --session $EXP_MCP_SESSION_ID$" "$root/calls"; check "the ask names the job, its pid and the full session" "$?" 0
grep -q "^lane release --job tester-" "$root/calls"; check "the job is released at the end" "$?" 0
[ -d "$root/exp-perf-heavy-1" ]; check "the lock went with the run" "$?" 1

# Granted at the ask: no wait at all.
: > "$root/calls"; rm -f "$root/polls"; touch "$root/grant-now"
out=$(sh "$here/lane.sh" light tester -- echo ran 2>"$root/err")
check "a free slot runs at once" "$out" "ran"
grep -q "^lane state" "$root/calls"; check "no state poll after a grant" "$?" 1
rm -f "$root/grant-now"

# Under the disk floor the queue refuses: exit 75, the command never runs.
touch "$root/refuse"
out=$(sh "$here/lane.sh" heavy tester -- echo ran 2>"$root/err"); rc=$?
check "a refused ask exits 75" "$rc" 75
check "a refused command never runs" "$out" ""
rm -f "$root/refuse"

# LANE_QUEUE=0 = the locks alone.
: > "$root/calls"
out=$(LANE_QUEUE=0 sh "$here/lane.sh" heavy tester -- echo ran 2>/dev/null)
check "LANE_QUEUE=0 runs on the locks alone" "$out" "ran"
check "LANE_QUEUE=0 never asks the queue" "$(grep -c '^lane ask' "$root/calls")" 0

[ "$fails" -eq 0 ] && echo "queue.test.sh: all passed" || { echo "queue.test.sh: $fails failed"; exit 1; }
