#!/bin/sh
# EXP-1393: run one command inside a lane: take the lane's lock, run, release
# it through release_lock (only ever our own), whatever the exit.
#
#   scripts/lanes/lane.sh <ios|android|heavy|light> <owner> [--own-target] -- <command...>
#   scripts/lanes/lane.sh heavy my-session -- bun run ios:test
#   scripts/lanes/lane.sh light my-session -- bun run typecheck
#   scripts/lanes/lane.sh heavy my-session --own-target -- cargo test -p ui settings_bench
#   scripts/lanes/lane.sh status     # holders (owner, session, pid, held for) + waiters
#
# --own-target: the command builds into a target of THIS checkout's own
# instead of the machine-wide CARGO_TARGET_DIR. Use it only for what must be
# this checkout's code: pixel benches, captures, perf runs (cargo check and
# plain tests stay on the shared target, under the shared-target guard).
# Cargo leaves a path crate's directory out of its artifact hash, so two
# worktrees' `ui` crates share one artifact in a shared target, and a build
# can count the OTHER worktree's artifact as fresh (README.md); on the shared
# target the guard (target-guard.sh, #EXP-2883) touches this checkout's
# files whenever another worktree may have built there since.
# The target lives OUTSIDE the checkout, under one sweepable root:
# ${XDG_CACHE_HOME:-~/.cache}/exp-targets/<16 hex of the worktree path>/
# (EXP_OWN_TARGET_ROOT overrides; `own-target.sh dir` prints it), with a
# marker `exp-target` (worktree, owner, session, last use, this run's pid).
# The disk keeper sweeps it once its session has ended or it sat idle for
# EXP_OWN_TARGET_IDLE_HOURS (4), never while a lane run works in that
# worktree (own-target.sh). Before, each checkout kept its own 6-30 GB
# apps/desktop/target forever (2026-12-15: mint under the 30 GB floor).
#
# On a Mac the ios and android lanes are ONE slot (lock.sh lane_devices_shared):
# an emulator with gradle beside xcodebuild + a simulator took swap from 4 to
# 16 GB on 2026-12-16. Mint keeps both.
#
# #EXP-2570: light = 3 slots for short jobs (tsc, bun/vitest tests, small
# scripts), each capped at LANE_LIGHT_MEMORY_MAX (4G); heavy = 1 slot for
# cargo, gradle, xcodebuild and captures. The light lane refuses a command
# that names a heavy tool (exit 2; LANE_LIGHT_CHECK=0 skips the check).

set -u
here=$(cd "$(dirname "$0")" && pwd)
. "$here/lock.sh"
. "$here/sweep.sh"
. "$here/queue.sh"
. "$here/own-target.sh"
. "$here/target-guard.sh"
. "$here/session-env.sh"

# #EXP-1844: who holds each lane, for how long, and who waits.
lane_status() {
  now=$(date +%s)
  for lane in ios android heavy light; do
    if [ "$lane" = android ] && lane_devices_shared; then echo "android: shares the ios slot (a Mac)"; continue; fi
    slots=$(lane_slots "$lane")
    k=1
    while [ "$k" -le "$slots" ]; do
      if [ "$k" -eq 1 ]; then d=$(lane_lock_dir "$lane"); else d=$(lane_slot_dir "$lane" "$k"); fi
      if [ -d "$d" ]; then
        note=
        lock_holder_dead "$d" && note=" [holder gone: the next waiter takes over]"
        lock_overdue "$d" && note=" [past the max hold of $(lane_age "$(lane_max_hold "$d")"): the next waiter ends its job and takes over]"
        echo "$lane slot $k: $(lock_describe "$d")$note"
      else
        echo "$lane slot $k: free"
      fi
      k=$((k + 1))
    done
  done
  waiting=0
  for f in "$(lane_waiters_dir)"/*; do
    [ -f "$f" ] || continue
    # "<owner> <since> <pid> <session> <lock dir name>"
    read -r w_owner w_since w_pid w_session w_dir _ < "$f" || continue
    if ! ps -p "$w_pid" >/dev/null 2>&1; then rm -f "$f"; continue; fi
    [ "$waiting" -eq 0 ] && echo "waiting:"
    waiting=1
    echo "  $w_dir: $w_owner (session $w_session, pid $w_pid) for $(lane_age $((now - w_since)))"
  done
  [ "$waiting" -eq 0 ] && echo "waiting: nobody"
  # #EXP-2582: the device job queue's own view (queue.sh).
  if q_status_cli=$(lane_queue_cli); then
    echo "queue:"
    "$q_status_cli" lane status 2>/dev/null | sed 's/^/  /'
  fi
  echo "log: $(lane_log_file)"
  return 0
}

if [ "${1:-}" = status ]; then
  lane_status
  exit 0
fi

own_target=
if [ $# -ge 3 ] && [ "$3" = "--own-target" ]; then
  own_target=1
  a=$1; b=$2; shift 3; set -- "$a" "$b" "$@"
fi
[ $# -ge 4 ] && [ "$3" = "--" ] || { echo "usage: $0 <ios|android|heavy|light> <owner> [--own-target] -- <command...>" >&2; exit 2; }
lane=$1
dir=$(lane_lock_dir "$lane") || exit 2
owner=$2
shift 3

# #EXP-2570: the light lane is for short, small jobs. A command naming a
# heavy tool (every word of it, `sh -c` strings included) belongs on the
# heavy lane: refused before it waits for anything.
lane_heavy_word() {
  for _lw in $*; do
    # A binary, by its name wherever it lives.
    case "${_lw##*/}" in
      cargo | cargo-* | rustc | gradle | gradlew | xcodebuild | xcrun | fastlane | tuist | emulator | capture.sh)
        echo "${_lw##*/}"; return 0 ;;
    esac
    # A package script (`bun run android`), by the whole word: a path such as
    # apps/android/… stays light.
    case "$_lw" in
      shots | capture:views | ios | ios:test | android | build:android | build:desktop | test:desktop | dev:desktop)
        echo "$_lw"; return 0 ;;
    esac
  done
  return 1
}
if [ "$lane" = light ] && [ "${LANE_LIGHT_CHECK:-1}" != 0 ]; then
  if heavy_word=$(set -f; lane_heavy_word "$@"); then
    echo "lane.sh: light: '$heavy_word' is a heavy job: run it on the heavy lane (scripts/lanes/lane.sh heavy $owner -- …)" >&2
    exit 2
  fi
fi

# Traps first: release_lock only frees our own lock, so an interrupt while
# waiting leaves the holder's lock alone, and none lands between the take
# and the trap. #FEED-306: whatever ends this run (the command's own end, a
# signal, an orphaned caller, a waiter ending an overdue holder) ends the
# command's whole process tree with it: a lane job never outlives its lane.sh.
watchdog=
orphan_watch=
job=
queue_cli=
queue_job=
lane_end_job() {
  [ -n "$job" ] || return 0
  lane_end_tree "$job" "$LANE_KILL_GRACE_SECONDS" || echo "lane.sh: $lane: part of the command (pid $job) did not end" >&2
  wait "$job" 2>/dev/null
  job=
}
ot_dir=
tg_target=
# Set when a lane job this one runs in holds the target's guard.
tg_nested=
se_run=
trap '[ -n "$ot_dir" ] && own_target_mark "$ot_dir" "$ot_top" "$owner" - 2>/dev/null; [ -n "$watchdog" ] && kill "$watchdog" 2>/dev/null; [ -n "$orphan_watch" ] && kill "$orphan_watch" 2>/dev/null; lane_end_job; [ -n "$tg_target" ] && target_guard_end "$tg_target"; lane_wait_end; [ -n "$se_run" ] && rm -rf "$se_run"; session_manifest_remove lane "$$" 2>/dev/null; [ -n "$queue_cli" ] && "$queue_cli" lane release --job "$queue_job" >/dev/null 2>&1; release_lock "$dir" "$owner" 2>/dev/null' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
# This shell lives for the whole run: a waiter takes over only once it is gone.
LANE_LOCK_PID=$$
lock_owner_ok "$owner" || exit 2
# #FEED-306: a session's lane job goes with the session. Its manifest lists
# this lane.sh (the daemon ends its tree at the session's teardown, on macOS
# too); the caller (the session's shell) gone = orphaned: reparented to pid 1
# when a session's turn is stopped (2026-11-24: a build ran on for hours).
. "$here/session-manifest.sh"
session_manifest_add lane "$$" 2>/dev/null
# --own-target: the target and its marker before any wait, so the sweep sees
# this run (lane_pid) from the start; listed in the session's manifest when
# this run creates it (#EXP-2150: the daemon deletes it at the session's end).
if [ -n "$own_target" ]; then
  ot_top=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "lane.sh: --own-target needs a git checkout" >&2; exit 2; }
  ot_path=$(own_target_dir "$ot_top")
  ot_new=
  [ -e "$ot_path" ] || ot_new=1
  own_target_mark "$ot_path" "$ot_top" "$owner" "$$" || { echo "lane.sh: --own-target: cannot write $ot_path" >&2; exit 2; }
  ot_dir=$ot_path
  [ -n "$ot_new" ] && session_manifest_add dir "$ot_dir" 2>/dev/null
  CARGO_TARGET_DIR=$ot_dir
  export CARGO_TARGET_DIR
fi
lane_parent=$PPID
lane_orphaned() {
  [ "$lane_parent" -gt 1 ] 2>/dev/null || return 1
  [ "$(ps -o ppid= -p $$ 2>/dev/null | tr -d ' ')" != "$lane_parent" ]
}
# #EXP-2354: no heavy or emulator job starts while the machine is short of
# memory (2026-12-03: mint ran out, swap full): before taking a slot, wait
# while MemAvailable is under LANE_MIN_AVAILABLE_GB (8 GiB), saying why.
# LANE_MEMORY_WAIT=0 skips the wait; no /proc/meminfo (macOS) = none.
lane_mem_available_gb() {
  LC_ALL=C awk '/^MemAvailable:/ { printf "%.1f", $2 / 1048576; exit }' "${LANE_MEMINFO:-/proc/meminfo}" 2>/dev/null
}
# #EXP-2570: a light job waits for its own cap (LANE_LIGHT_MIN_AVAILABLE_GB, 4).
if [ "${LANE_MEMORY_WAIT:-1}" != 0 ] && [ "$lane" != ios ]; then
  if [ "$lane" = light ]; then min_avail=${LANE_LIGHT_MIN_AVAILABLE_GB:-4}; else min_avail=${LANE_MIN_AVAILABLE_GB:-8}; fi
  mem_said=
  mem_waited=0
  while :; do
    avail=$(lane_mem_available_gb)
    [ -n "$avail" ] || break
    LC_ALL=C awk -v a="$avail" -v m="$min_avail" 'BEGIN { exit !(a < m) }' || break
    if lane_orphaned; then
      echo "lane.sh: $lane: the caller (pid $lane_parent) is gone; not waiting any longer" >&2
      exit 129
    fi
    # Said at once, then every 10 minutes of waiting.
    if [ -z "$mem_said" ] || [ "$mem_waited" -ge 600 ]; then
      echo "lane.sh: $lane: waiting for memory: $avail GB available, below $min_avail GB ($([ "$lane" = light ] && echo LANE_LIGHT_MIN_AVAILABLE_GB || echo LANE_MIN_AVAILABLE_GB); LANE_MEMORY_WAIT=0 skips)" >&2
      [ -z "$mem_said" ] && lane_log "$(lane_lock_dir "$lane")" "wait-memory owner=$owner session=$(lane_session) available=${avail}GB"
      mem_said=1
      mem_waited=0
    fi
    poll=${LANE_MEMORY_POLL_SECONDS:-30}
    sleep "$poll"
    mem_waited=$((mem_waited + poll))
  done
  [ -n "$mem_said" ] && echo "lane.sh: $lane: $avail GB of memory available: going on" >&2
fi
# #EXP-2150: no heavy or emulator job on a nearly full disk: a cold build takes
# 15-20 GB, and a full disk takes every session and the desktop with it.
# LANE_MIN_FREE_GB: 30 on Linux and macOS (2026-12-05: the MacBook hit
# 1.9 GB free with ios lanes still starting; #EXP-2518: the disk keeper's
# floor), 0 (= no refusal) elsewhere;
# every lane, ios included.
lane_free_gb() {
  if [ -n "${LANE_FREE_GB:-}" ]; then echo "$LANE_FREE_GB"; return; fi
  df_dir=${CARGO_TARGET_DIR:-$PWD}
  while [ ! -d "$df_dir" ] && [ "$df_dir" != / ] && [ "$df_dir" != . ]; do df_dir=$(dirname "$df_dir"); done
  df -Pk "$df_dir" 2>/dev/null | awk 'NR == 2 { printf "%d", $4 / 1048576 }'
}
min_free=${LANE_MIN_FREE_GB:-}
if [ -z "$min_free" ]; then
  case "$(uname -s)" in
    Linux) min_free=30 ;;
    Darwin) min_free=30 ;;
    *) min_free=0 ;;
  esac
fi
# Below the floor, first the cleanup-only sweep of ended and idle own targets
# (own-target.sh; never this run's, never one a lane works in): it needs no
# slot, so it runs before the queue or a lock could refuse this run, and the
# floor checks below measure what it gave back.
lane_floor_sweep() {
  [ "$min_free" -gt 0 ] 2>/dev/null || return 0
  free=$(lane_free_gb)
  [ -n "$free" ] && [ "$free" -lt "$min_free" ] || return 0
  own_target_sweep | sed 's/^/lane.sh: /' >&2
}
lane_floor_sweep
# #EXP-2582: the device job queue first (queue.sh): it orders the jobs and
# wakes a waiting session on its grant; the lock below is still taken.
if queue_cli=$(lane_queue_cli); then
  queue_job="$owner-$$"
  lane_queue_take "$queue_cli" "$lane" "$queue_job" "$owner"
  queue_rc=$?
  [ "$queue_rc" -eq 75 ] && exit 75
  [ "$queue_rc" -eq 0 ] || queue_cli=
else
  queue_cli=
fi
slots=$(lane_slots "$lane")
# Any free slot of the lane (lane_slots; slot 1 = lane_lock_dir); `dir`
# names the one we hold, so the EXIT trap releases exactly that one.
# #EXP-1844: a busy lane names its holders once per change of holders.
seen=
while :; do
  k=1
  holders=
  while [ "$k" -le "$slots" ]; do
    if [ "$k" -eq 1 ]; then dir=$(lane_lock_dir "$lane"); else dir=$(lane_slot_dir "$lane" "$k"); fi
    try_take_lock "$dir" "$owner" "$(lane_lock_dir "$lane")" && break 2
    holders="$holders${holders:+; }$(lock_describe "$dir")"
    k=$((k + 1))
  done
  if lane_orphaned; then
    echo "lane.sh: $lane: the caller (pid $lane_parent) is gone; not waiting any longer" >&2
    exit 129
  fi
  lane_wait_begin "$(lane_lock_dir "$lane")" "$owner"
  if [ "$holders" != "$seen" ]; then
    seen=$holders
    echo "lane.sh: $lane lane busy: $holders; waiting (scripts/lanes/lane.sh status)" >&2
  fi
  sleep "$LANE_LOCK_POLL_SECONDS"
done
# #EXP-1844: past the lane's max hold, tell the holder (this run) that the
# next waiter may take the slot; #FEED-306: that waiter ends this run first.
max_hold=$(lane_max_hold "$dir")
if [ "${max_hold:-0}" -gt 0 ] 2>/dev/null; then
  (
    trap 'kill "$sleeper" 2>/dev/null; exit 0' TERM
    sleep "$max_hold" &
    sleeper=$!
    wait "$sleeper"
    if [ "$(lock_field "$dir" 3)" = "$LANE_LOCK_PID" ]; then
      echo "lane.sh: $lane: '$owner' has held $(basename "$dir") for $(lane_age "$max_hold") (LANE_MAX_HOLD_SECONDS): the next waiter ends this command and takes the slot over" >&2
      lane_log "$dir" "overrun owner=$owner session=$(lane_session) pid=$LANE_LOCK_PID held=${max_hold}s"
    fi
  ) >/dev/null &
  watchdog=$!
fi
[ -n "$own_target" ] && echo "lane.sh: building into $CARGO_TARGET_DIR (own target of $ot_top; swept when idle, scripts/lanes/own-target.sh)" >&2
# #EXP-2883 (target-guard.sh): on the shared cargo target, this checkout's
# workspace crates, never another worktree's build of them. Every lane but
# light (it runs no cargo) and --own-target (a target of this checkout's own).
if [ "$lane" != light ] && [ -z "$own_target" ] && [ -n "${CARGO_TARGET_DIR:-}" ] && [ "${LANE_TARGET_GUARD:-1}" != 0 ] \
  && tg_top=$(git rev-parse --show-toplevel 2>/dev/null); then
  [ "${EXP_TARGET_GUARD_HELD:-}" = "$(target_guard_real "$CARGO_TARGET_DIR")" ] && tg_nested=1
  target_guard_begin "$CARGO_TARGET_DIR" "$tg_top"
  tg_target=$CARGO_TARGET_DIR
fi
# #EXP-1865: the slot is ours; before its build, sweep stale output from the
# shared cargo target if its disk is low (under the guard's lock: never beside
# another lane's job, #EXP-2995; a no-op otherwise; sweep.sh finds
# a CLI that knows `sweep-target` and says so when there is none). Never a
# failure.
if [ -z "$own_target" ] && [ -n "${CARGO_TARGET_DIR:-}" ] && [ "$lane" != light ] && [ -z "$tg_nested" ]; then
  lane_sweep "$CARGO_TARGET_DIR"
fi
# #EXP-2150: a private target this job creates goes with its session (the
# daemon deletes what the manifest lists). Only one that is not there yet:
# an existing dir is someone else's until they list it.
if [ -n "${CARGO_TARGET_DIR:-}" ] && [ ! -e "$CARGO_TARGET_DIR" ]; then
  case "$CARGO_TARGET_DIR" in
    "$HOME"/.cache/exp-*/* | "${TMPDIR:-/tmp}"/* | /tmp/* | */apps/*/target)
      session_manifest_add dir "$CARGO_TARGET_DIR" 2>/dev/null ;;
  esac
fi
if [ "$min_free" -gt 0 ] 2>/dev/null; then
  lane_floor_sweep
  free=$(lane_free_gb)
  if [ -n "$free" ] && [ "$free" -lt "$min_free" ]; then
    echo "lane.sh: $lane: REFUSED: $free GB free, below $min_free GB (LANE_MIN_FREE_GB). Delete the targets this session no longer needs, then run again." >&2
    lane_log "$dir" "refused-disk owner=$owner session=$(lane_session) free=${free}GB"
    exit 75
  fi
fi
# PERF-4: a lane's build is the machine's background work: nice 19 and, on
# Linux, idle IO, so the desktop keeps its cores and disk while it runs
# (.github/runners/README.md "Desktop first"). Not exec'd: the lock holder
# above must outlive the command. #FEED-306: started in the background (its
# stdin kept: fd 3) so a signal reaches this shell's traps at once instead
# of after the command, and `job` names the tree the EXIT trap ends.
# 2026-12-05 (#EXP-2351): a heavy or android job runs in a capped scope of
# its own: `systemd-run --user --scope -p MemoryMax=$LANE_MEMORY_MAX` (16G
# by default on Linux; 0 = none), unless lane.sh already runs in a session's
# run scope (#EXP-2510, below): then the job stays in the run. Never wrap a
# lane job in systemd-run yourself.
# #EXP-2570: a light job's scope is capped at LANE_LIGHT_MEMORY_MAX (4G).
if [ "$lane" = light ]; then lane_mem_max=${LANE_LIGHT_MEMORY_MAX:-}; else lane_mem_max=${LANE_MEMORY_MAX:-}; fi
if [ -z "$lane_mem_max" ]; then
  if [ "$(uname -s)" != Linux ]; then lane_mem_max=0
  elif [ "$lane" = light ]; then lane_mem_max=4G
  else lane_mem_max=16G; fi
fi
# 2026-12-18 (session-env.sh): every job starts without the person's display,
# session bus, audio and eDE variables, with a private XDG_RUNTIME_DIR on
# Linux; set here, inside the systemd-run below (it needs the bus itself).
# EXP_LANE names the lane: apps/web/vitest.config.ts asks for it (#EXP-2979).
se_unset=
for n in $(session_env_names | sort -u); do se_unset="$se_unset -u $n"; done
se_run=$(session_env_runtime_dir) || { echo "lane.sh: no private XDG_RUNTIME_DIR for the job" >&2; exit 1; }
if [ -n "$se_run" ]; then
  # shellcheck disable=SC2086
  set -- env $se_unset XDG_RUNTIME_DIR="$se_run" EXP_LANE="$lane" "$@"
else
  # shellcheck disable=SC2086
  set -- env -u XDG_RUNTIME_DIR $se_unset EXP_LANE="$lane" "$@"
fi
# #EXP-2510: a caller inside a session's run (its cgroup is a run scope,
# `…/expbg.slice/run-exp-<session>-….scope`) keeps the job in that scope: a
# sibling scope was flagged as an escape, sat outside the run's own cap and
# outlived the session's end until a sweep found it. systemd cannot put a
# unit under a scope, so there is no scope to nest: the run's cap holds it and
# the run's end stops it. Callers outside a run (a terminal, CI) keep theirs.
lane_in_run_scope() {
  sed -n 's/^0:://p' "${LANE_CGROUP_FILE:-/proc/self/cgroup}" 2>/dev/null \
    | grep -q '/expbg\.slice/run-exp-[^/]*\.scope\(/\|$\)'
}
if [ "$lane" != ios ] && [ "$lane_mem_max" != 0 ] && lane_in_run_scope; then
  lane_log "$dir" "in-run owner=$owner session=$(lane_session)"
elif [ "$lane" != ios ] && [ "$lane_mem_max" != 0 ] && command -v systemd-run >/dev/null 2>&1 \
  && systemd-run --user --scope --quiet --collect true >/dev/null 2>&1; then
  set -- systemd-run --user --scope --quiet --collect -p "MemoryMax=$lane_mem_max" -- "$@"
fi
exec 3<&0
if command -v ionice >/dev/null 2>&1; then
  nice -n 19 ionice -c 3 "$@" <&3 3<&- 8>&- &
else
  nice -n 19 "$@" <&3 3<&- 8>&- &
fi
job=$!
exec 3<&-
# #FEED-306: the caller gone (a stopped turn's shell) = this run goes too.
(
  trap 'kill "$sleeper" 2>/dev/null; exit 0' TERM
  while :; do
    sleep "${LANE_ORPHAN_POLL_SECONDS:-5}" &
    sleeper=$!
    wait "$sleeper"
    if lane_orphaned; then
      lane_log "$dir" "orphaned owner=$owner session=$(lane_session) pid=$LANE_LOCK_PID parent=$lane_parent"
      kill -TERM "$LANE_LOCK_PID" 2>/dev/null
      exit 0
    fi
  done
) >/dev/null 2>&1 8>&- &
orphan_watch=$!
wait "$job"
status=$?
job=
exit "$status"
