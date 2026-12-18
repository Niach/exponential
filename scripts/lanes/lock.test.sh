#!/bin/sh
# EXP-1393: the lane lock rules, end to end (`bun run test:lanes`).
set -u
# The shared-target guard (target-guard.test.sh) stays off the machine's real target.
export LANE_TARGET_GUARD=0
here=$(cd "$(dirname "$0")" && pwd)
. "$here/lock.sh"
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-lane-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
# The machine config must not leak into the checks (mint says heavy=2).
export XDG_CONFIG_HOME="$root/config"
# Nor may the checks write the machine's queue log.
export XDG_STATE_HOME="$root/state"
unset LANE_LOG
# Every lock dir and the waiter registry live under the private root: the
# machine's live lanes and /tmp/exp-lane-waiters are never read or written.
export EXP_LANE_LOCK_ROOT="$root"
# #EXP-1996: nor may a lane.sh run here sweep the machine's shared cargo
# target: its sweep goes to a CLI that does nothing (sweep.test.sh has the
# sweep's own checks).
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"
chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep"
# #EXP-2092: a variable set for ONE call of a lock.sh function goes in a
# subshell, `(VAR=x; fn …)`, never `VAR=x fn …`: before a FUNCTION, sh keeps
# the assignment afterwards, and macOS's sh (bash 3.2) exports it to every
# later lane.sh too.
# #EXP-2150: nor does the machine's own free disk decide a check.
export LANE_MIN_FREE_GB=0
# #EXP-2354: nor its own free memory (the memory checks below set their own).
export LANE_MEMORY_WAIT=0 LANE_MEMORY_MAX=0 LANE_LIGHT_MEMORY_MAX=0
# Two device lanes, as on mint; the Mac's shared slot has its own checks below.
export EXP_LANE_DEVICES_SHARED=0
# #EXP-2582: these are the lock rules alone; queue.test.sh checks the queue.
export LANE_QUEUE=0
# --own-target writes its target and marker under a private root, and the
# session manifest it lists them in is a private one (own-target.test.sh has
# the sweep's own checks).
export EXP_OWN_TARGET_ROOT="$root/own-targets" EXP_SESSION_MANIFEST_DIR="$root/manifests"
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

# Our own lock: taken, then released.
take_lock "$root/own" me
[ "$(lock_owner "$root/own")" = me ] && ok "take_lock writes the owner" || no "take_lock writes the owner"
release_lock "$root/own" me && [ ! -e "$root/own" ] && ok "release_lock frees our own lock" || no "release_lock frees our own lock"

# A foreign-owned lock survives a release attempt (the 2026-10-24 incident).
mkdir "$root/foreign" && echo "ios-agent 1761349980" > "$root/foreign/owner"
if release_lock "$root/foreign" android-agent 2>/dev/null; then no "release_lock refuses a foreign lock"; else ok "release_lock refuses a foreign lock"; fi
[ "$(lock_owner "$root/foreign")" = ios-agent ] && ok "the foreign lock survives" || no "the foreign lock survives"

# A prefix of the owner is not the owner.
if release_lock "$root/foreign" ios 2>/dev/null; then no "release_lock matches the whole owner word"; else ok "release_lock matches the whole owner word"; fi

# A lock still being taken (no owner file yet) is nobody's to release.
mkdir "$root/taking"
if release_lock "$root/taking" me 2>/dev/null; then no "release_lock refuses an ownerless lock"; else ok "release_lock refuses an ownerless lock"; fi
[ -d "$root/taking" ] && ok "the ownerless lock survives" || no "the ownerless lock survives"

# Nothing to release = success.
release_lock "$root/absent" me && ok "release_lock on no lock is a no-op" || no "release_lock on no lock is a no-op"

# A stale ownerless dir is reclaimed by take_lock; an owned one never is.
LANE_LOCK_STALE_SECONDS=0 LANE_LOCK_POLL_SECONDS=0
touch -t 202001010000 "$root/taking"
take_lock "$root/taking" me && [ "$(lock_owner "$root/taking")" = me ] && ok "take_lock reclaims a stale ownerless dir" || no "take_lock reclaims a stale ownerless dir"
LANE_LOCK_STALE_SECONDS=300 LANE_LOCK_POLL_SECONDS=30

# The owner write never clobbers: a second writer into a taken dir loses.
mkdir "$root/raced" && echo "first 1" > "$root/raced/owner"
if (set -C; echo "second 2" > "$root/raced/owner") 2>/dev/null; then no "the owner write is noclobber"; else ok "the owner write is noclobber"; fi
grep -q 'set -C; echo' "$here/lock.sh" && ok "take_lock writes the owner with noclobber" || no "take_lock writes the owner with noclobber"

# An owner is one word (a spaced one could never release its own lock).
if take_lock "$root/spaced" "my lane" 2>/dev/null; then no "take_lock refuses a spaced owner"; else ok "take_lock refuses a spaced owner"; fi
[ ! -e "$root/spaced" ] && ok "a refused owner takes nothing" || no "a refused owner takes nothing"

# A prefix-sharing owner is not the owner (review-12 vs review-1225).
mkdir "$root/pr" && echo "review-1225 1" > "$root/pr/owner"
if release_lock "$root/pr" review-12 2>/dev/null; then no "release_lock refuses a prefix-sharing owner"; else ok "release_lock refuses a prefix-sharing owner"; fi

# A dead holder (an ended session) is taken over; a live one, a pid-less one
# and one on another host never are (the 2026-11-08 30bda336 incident).
host=$(lane_lock_host)
sh -c 'exit 0' & deadpid=$!; wait "$deadpid"
mkdir "$root/dead" && echo "gone 1 $deadpid $host" > "$root/dead/owner"
LANE_LOCK_POLL_SECONDS=0
(LANE_LOCK_PID=$$; take_lock "$root/dead" me 2>/dev/null) && [ "$(lock_owner "$root/dead")" = me ] && ok "take_lock takes over a dead holder's lock" || no "take_lock takes over a dead holder's lock"
[ "$(cut -d' ' -f3 "$root/dead/owner")" = "$$" ] && ok "the owner file records the holder's pid" || no "the owner file records the holder's pid"
[ "$(cut -d' ' -f4 "$root/dead/owner")" = "$host" ] && ok "the owner file records the host" || no "the owner file records the host"
[ ! -e "$root/dead.takeover" ] && ok "the takeover mutex is gone" || no "the takeover mutex is gone"
mkdir "$root/live" && echo "alive 1 $$ $host" > "$root/live/owner"
lock_holder_dead "$root/live" && no "a live holder is not dead" || ok "a live holder is not dead"
mkdir "$root/nopid" && echo "old 1" > "$root/nopid/owner"
lock_holder_dead "$root/nopid" && no "a pid-less lock is never taken over" || ok "a pid-less lock is never taken over"
mkdir "$root/dash" && echo "hand 1 - $host" > "$root/dash/owner"
lock_holder_dead "$root/dash" && no "a lock taken without LANE_LOCK_PID is never taken over" || ok "a lock taken without LANE_LOCK_PID is never taken over"
mkdir "$root/remote" && echo "far 1 $deadpid other-host" > "$root/remote/owner"
lock_holder_dead "$root/remote" && no "another host's lock is never taken over" || ok "another host's lock is never taken over"
mkdir "$root/busy" "$root/busy.takeover" && echo "gone 1 $deadpid $host" > "$root/busy/owner"
lock_take_over "$root/busy" 2>/dev/null; [ -d "$root/busy" ] && ok "a held takeover mutex blocks a second taker" || no "a held takeover mutex blocks a second taker"
LANE_LOCK_POLL_SECONDS=30

# lane.sh: runs inside the lock, releases after, keeps the command's exit.
held=$("$here/lane.sh" heavy me -- sh -c 'cat "$EXP_LANE_LOCK_ROOT/exp-perf-heavy-1/owner"' | cut -d' ' -f1)
[ "$held" = me ] && ok "lane.sh runs with the lane lock held" || no "lane.sh runs with the lane lock held"
pid=$("$here/lane.sh" heavy me -- sh -c 'cut -d" " -f3 "$EXP_LANE_LOCK_ROOT/exp-perf-heavy-1/owner"')
case "$pid" in '' | *[!0-9]*) no "lane.sh records its pid" ;; *) ok "lane.sh records its pid" ;; esac
[ ! -e "$root/exp-perf-heavy-1" ] && ok "lane.sh releases the lane lock" || no "lane.sh releases the lane lock"
"$here/lane.sh" ios me -- sh -c 'exit 7'
[ $? -eq 7 ] && ok "lane.sh keeps the command's exit status" || no "lane.sh keeps the command's exit status"

# lane.sh never frees a lock someone else took mid-run.
"$here/lane.sh" android me -- sh -c 'echo "other 1" > "$EXP_LANE_LOCK_ROOT/exp-android-emu-1/owner"' 2>/dev/null
[ "$(lock_owner "$root/exp-android-emu-1")" = other ] && ok "lane.sh leaves a lock it no longer owns" || no "lane.sh leaves a lock it no longer owns"


# Slots (exp-lane-slots `heavy=2`): two lane.sh runs hold the heavy lane at
# once, each its own slot dir, both released after; the default stays 1.
[ "$(lane_slots heavy)" = 1 ] && ok "a lane has one slot by default" || no "a lane has one slot by default"
printf 'heavy=2\n' > "$root/exp-lane-slots"
[ "$(lane_slots heavy)" = 2 ] && ok "exp-lane-slots raises a lane's slots" || no "exp-lane-slots raises a lane's slots"
[ "$(lane_slots ios)" = 1 ] && ok "other lanes keep one slot" || no "other lanes keep one slot"
"$here/lane.sh" heavy first -- sh -c 'touch "$EXP_LANE_LOCK_ROOT/first-in"; sleep 3' &
firstpid=$!
i=0; while [ ! -e "$root/first-in" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
second=$(LANE_LOCK_POLL_SECONDS=30 "$here/lane.sh" heavy second -- sh -c 'cut -d" " -f1 "$EXP_LANE_LOCK_ROOT/exp-perf-heavy-1/owner"; cut -d" " -f1 "$EXP_LANE_LOCK_ROOT/exp-perf-heavy-2/owner"' | tr '\n' ' ')
[ "$second" = "first second " ] && ok "a second run takes the free slot while the first holds slot 1" || no "a second run takes the free slot while the first holds slot 1 (got '$second')"
[ ! -e "$root/exp-perf-heavy-2" ] && ok "the second run releases its slot" || no "the second run releases its slot"
wait "$firstpid"
[ ! -e "$root/exp-perf-heavy-1" ] && ok "the first run releases slot 1" || no "the first run releases slot 1"
rm -f "$root/exp-lane-slots" "$root/first-in"


# --own-target: the command sees THIS checkout's own target (under the sweep
# root, never inside the checkout) as CARGO_TARGET_DIR, whatever the machine
# exports; without it, the shared one.
top=$(git -C "$here" rev-parse --show-toplevel)
seen=$(CARGO_TARGET_DIR=/shared/target "$here/lane.sh" heavy me --own-target -- sh -c 'echo "$CARGO_TARGET_DIR"' 2>/dev/null)
[ "$seen" = "$(sh "$here/own-target.sh" dir "$top")" ] && [ "${seen#"$root/own-targets/"}" != "$seen" ] && ok "--own-target builds into this checkout's target under the sweep root" || no "--own-target builds into this checkout's target under the sweep root (got '$seen')"
seen=$(CARGO_TARGET_DIR=/shared/target "$here/lane.sh" heavy me -- sh -c 'echo "$CARGO_TARGET_DIR"')
[ "$seen" = /shared/target ] && ok "without --own-target the shared target stays" || no "without --own-target the shared target stays (got '$seen')"
[ ! -e "$root/exp-perf-heavy-1" ] && ok "--own-target still releases the lane" || no "--own-target still releases the lane"


# The machine config (survives a reboot) sets slots too; the lock-root file
# still overrides it.
mkdir -p "$XDG_CONFIG_HOME/exponential" && printf 'heavy=3\n' > "$XDG_CONFIG_HOME/exponential/lane-slots"
[ "$(lane_slots heavy)" = 3 ] && ok "the machine config sets a lane's slots" || no "the machine config sets a lane's slots"
printf 'heavy=1\n' > "$root/exp-lane-slots"
[ "$(lane_slots heavy)" = 1 ] && ok "the lock-root file overrides the machine config" || no "the lock-root file overrides the machine config"
rm -f "$root/exp-lane-slots" "$XDG_CONFIG_HOME/exponential/lane-slots"


# #EXP-1844: who holds a lane, for how long, and a max hold for heavy.
log="$root/state/exponential/lanes.log"
now=$(date +%s)
(EXP_MCP_SESSION_ID=abcdef12-3456-7890-abcd-ef1234567890; LANE_LOCK_PID=$$; take_lock "$root/exp-perf-heavy-1" me)
[ "$(lock_field "$root/exp-perf-heavy-1" 5)" = abcdef12 ] && ok "the owner file records the session" || no "the owner file records the session"
grep -q "exp-perf-heavy-1 take owner=me session=abcdef12 pid=$$ waited=0s" "$log" && ok "a take is logged" || no "a take is logged"
(LANE_LOCK_PID=$$; release_lock "$root/exp-perf-heavy-1" me)
grep -q "exp-perf-heavy-1 release owner=me .* held=[0-9]*s" "$log" && ok "a release is logged with its hold time" || no "a release is logged with its hold time"

mkdir "$root/described" && echo "other $((now - 125)) $$ $host sess1234" > "$root/described/owner"
d=$(lock_describe "$root/described")
[ "$d" = "held by other (session sess1234, pid $$) for 2m" ] && ok "a busy lock names owner, session, pid and age" || no "a busy lock names owner, session, pid and age (got '$d')"

# A stand-in for another run's lane.sh (only its name counts) with a child:
# `fake_holder <pidfile>` starts one and records its pid; its child's pid
# lands in <pidfile>.child.
mkdir -p "$root/fake"
printf 'sleep 300 &\necho $! > "$1.child"\nwait\n' > "$root/fake/lane.sh"
fake_holder() {
  sh "$root/fake/lane.sh" "$1" &
  echo $! > "$1"
  i=0; while [ ! -s "$1.child" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
}
running() { st=$(ps -o stat= -p "$1" 2>/dev/null); case "$st" in '' | Z*) return 1 ;; esac; }

# A live heavy holder past LANE_MAX_HOLD_SECONDS hands its slot to the next
# waiter, and the overrun holder can no longer release the new holder's lock.
# #FEED-306: the waiter ENDS the holder and its whole tree first.
fake_holder "$root/slow.pid"
slowpid=$(cat "$root/slow.pid"); slowchild=$(cat "$root/slow.pid.child")
mkdir "$root/exp-perf-heavy-1" && echo "slow $((now - 100)) $slowpid $host sess0001" > "$root/exp-perf-heavy-1/owner"
out=$(LANE_MAX_HOLD_SECONDS=60 LANE_LOCK_POLL_SECONDS=0 LANE_KILL_GRACE_SECONDS=5 "$here/lane.sh" heavy fast -- sh -c 'cut -d" " -f1 "$EXP_LANE_LOCK_ROOT/exp-perf-heavy-1/owner"' 2>/dev/null)
[ "$out" = fast ] && ok "an overdue heavy holder hands its slot to the waiter" || no "an overdue heavy holder hands its slot to the waiter (got '$out')"
wait "$slowpid" 2>/dev/null
if running "$slowpid" || running "$slowchild"; then no "the overdue holder and its job are ended before the handover"; else ok "the overdue holder and its job are ended before the handover"; fi
grep -q "exp-perf-heavy-1 end owner=slow session=sess0001 pid=$slowpid held=[0-9]*s reason=overdue to=fast" "$log" && ok "ending the overdue job is logged" || no "ending the overdue job is logged"
grep -q "exp-perf-heavy-1 handover owner=slow session=sess0001 pid=$slowpid held=[0-9]*s reason=overdue to=fast" "$log" && ok "a handover is logged with the old holder's hold" || no "a handover is logged with the old holder's hold"
# #EXP-2570: a holder that took the lock by hand (no lane.sh) is held to the
# cap too: what runs under its pid is ended, the pid itself (a person's
# shell) never, and the lock is revoked.
mkdir -p "$root/hand"
printf 'sleep 300 &\necho $! > "$1"\nwhile :; do sleep 1; done\n' > "$root/hand/holder.sh"
rm -f "$root/hand.child"
sh "$root/hand/holder.sh" "$root/hand.child" &
handpid=$!
i=0; while [ ! -s "$root/hand.child" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
handchild=$(cat "$root/hand.child")
mkdir "$root/exp-perf-heavy-1" && echo "hand $((now - 100)) $handpid $host sess0010" > "$root/exp-perf-heavy-1/owner"
(LANE_MAX_HOLD_SECONDS=60; LANE_KILL_GRACE_SECONDS=5; LANE_LOCK_PID=$$; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null) && [ "$(lock_owner "$root/exp-perf-heavy-1")" = fast ] && ok "an overdue hand-held lock is revoked and taken" || no "an overdue hand-held lock is revoked and taken"
i=0; while running "$handchild" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
running "$handchild" && no "the hand-held holder's job is ended" || ok "the hand-held holder's job is ended"
running "$handpid" && ok "the hand-held holder's own process is never ended" || no "the hand-held holder's own process is never ended"
grep -q "exp-perf-heavy-1 end owner=hand session=sess0010 pid=$handpid held=[0-9]*s reason=overdue to=fast scope=children" "$log" && ok "ending a hand-held job is logged" || no "ending a hand-held job is logged"
grep -q "exp-perf-heavy-1 revoke owner=hand .* why=hand-held" "$log" && ok "a revoked hand-held lock is logged" || no "a revoked hand-held lock is logged"
kill "$handpid" 2>/dev/null; wait "$handpid" 2>/dev/null
rm -rf "$root/exp-perf-heavy-1"
# One taken without a pid has nothing to end: revoked past the cap.
mkdir "$root/exp-perf-heavy-1" && echo "nopid $((now - 100)) - $host sess0011" > "$root/exp-perf-heavy-1/owner"
(LANE_MAX_HOLD_SECONDS=60; LANE_LOCK_PID=$$; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null) && [ "$(lock_owner "$root/exp-perf-heavy-1")" = fast ] && ok "an overdue pid-less lock is revoked" || no "an overdue pid-less lock is revoked"
grep -q "exp-perf-heavy-1 revoke owner=nopid .* why=no-pid" "$log" && ok "a revoked pid-less lock is logged" || no "a revoked pid-less lock is logged"
rm -rf "$root/exp-perf-heavy-1"
(LANE_MAX_HOLD_SECONDS=600; mkdir "$root/exp-perf-heavy-1" && echo "nopid $((now - 100)) - $host sess0011" > "$root/exp-perf-heavy-1/owner"; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null) && no "a pid-less lock within the cap stays" || ok "a pid-less lock within the cap stays"
rm -rf "$root/exp-perf-heavy-1"
# A holder pid the waiter itself runs under (here: this test's shell) is
# never touched: the handover is refused, the slot stays.
mkdir "$root/exp-perf-heavy-1" && echo "slow $((now - 100)) $$ $host sess0001" > "$root/exp-perf-heavy-1/owner"
if (LANE_MAX_HOLD_SECONDS=60; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null); then no "an overdue holder the waiter runs under keeps its slot"; else ok "an overdue holder the waiter runs under keeps its slot"; fi
[ "$(lock_owner "$root/exp-perf-heavy-1")" = slow ] && ok "the refused handover leaves the lock" || no "the refused handover leaves the lock"
grep -q "exp-perf-heavy-1 handover-refused owner=slow .* why=waiter-inside" "$log" && ok "a refused handover is logged" || no "a refused handover is logged"
# One that survives TERM and KILL (KILL refused: another user's) keeps it too.
fake_holder "$root/stuck.pid"
stuckpid=$(cat "$root/stuck.pid")
echo "stuck $((now - 100)) $stuckpid $host sess0009" > "$root/exp-perf-heavy-1/owner"
if (kill() { return 0; }; lane_any_alive() { return 0; }; LANE_MAX_HOLD_SECONDS=60; LANE_KILL_GRACE_SECONDS=0; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null); then no "a holder that does not end keeps its slot"; else ok "a holder that does not end keeps its slot"; fi
[ "$(lock_owner "$root/exp-perf-heavy-1")" = stuck ] && ok "never two heavy jobs: the survivor's lock stays" || no "never two heavy jobs: the survivor's lock stays"
grep -q "handover-refused owner=stuck .* why=still-running" "$log" && ok "a survivor's refusal is logged" || no "a survivor's refusal is logged"
kill "$stuckpid" "$(cat "$root/stuck.pid.child")" 2>/dev/null; wait "$stuckpid" 2>/dev/null
rm -rf "$root/exp-perf-heavy-1"
mkdir "$root/exp-perf-heavy-1" && echo "slow $((now - 100)) $$ $host sess0001" > "$root/exp-perf-heavy-1/owner"
if (LANE_MAX_HOLD_SECONDS=0; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null); then no "LANE_MAX_HOLD_SECONDS=0 never hands over"; else ok "LANE_MAX_HOLD_SECONDS=0 never hands over"; fi
if (LANE_MAX_HOLD_SECONDS=600; try_take_lock "$root/exp-perf-heavy-1" fast 2>/dev/null); then no "a heavy holder within its max hold keeps the slot"; else ok "a heavy holder within its max hold keeps the slot"; fi
rm -rf "$root/exp-perf-heavy-1"
mkdir "$root/exp-ios-sim-1" && echo "sim $((now - 100000)) $$ $host sess0002" > "$root/exp-ios-sim-1/owner"
if (LANE_MAX_HOLD_SECONDS=60; try_take_lock "$root/exp-ios-sim-1" fast 2>/dev/null); then no "a device lane is never handed over"; else ok "a device lane is never handed over"; fi
rm -rf "$root/exp-ios-sim-1"
mkdir "$root/handed" && echo "me $now 1 $host -" > "$root/handed/owner"
if (LANE_LOCK_PID=$$; release_lock "$root/handed" me 2>/dev/null); then no "a handed-over holder never frees the new holder's lock"; else ok "a handed-over holder never frees the new holder's lock"; fi

# The holder is warned at its deadline; with nobody waiting its command
# runs to the end.
err=$(LANE_MAX_HOLD_SECONDS=1 "$here/lane.sh" heavy long -- sh -c 'sleep 2; echo done' 2>&1)
case "$err" in *"the next waiter ends this command"*done*) ok "the holder is warned at the max hold and keeps running" ;; *) no "the holder is warned at the max hold and keeps running (got '$err')" ;; esac
grep -q "exp-perf-heavy-1 overrun owner=long .* held=1s" "$log" && ok "an overrun is logged" || no "an overrun is logged"
[ ! -e "$root/exp-perf-heavy-1" ] && ok "an overrun holder still releases its slot" || no "an overrun holder still releases its slot"

# A waiter names the holder's session, is logged and listed by `status`.
mkdir "$root/exp-perf-heavy-1" && echo "busy $((now - 300)) $$ $host sess0003" > "$root/exp-perf-heavy-1/owner"
EXP_MCP_SESSION_ID=waiter99 LANE_LOCK_POLL_SECONDS=1 "$here/lane.sh" heavy queued -- true 2>"$root/waiter.err" &
waiter=$!
i=0; while ! grep -q waiting "$root/waiter.err" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
grep -q "heavy lane busy: held by busy (session sess0003, pid $$) for 5m" "$root/waiter.err" && ok "a waiter is told who holds the lane and for how long" || no "a waiter is told who holds the lane and for how long ($(cat "$root/waiter.err"))"
status=$("$here/lane.sh" status)
echo "$status" | grep -q "^heavy slot 1: held by busy (session sess0003, pid $$) for 5m" && ok "status prints the holder" || no "status prints the holder ($status)"
echo "$status" | grep -q "exp-perf-heavy-1: queued (session waiter99, pid [0-9]*) for" && ok "status prints the waiters" || no "status prints the waiters ($status)"
echo "$status" | grep -q "^ios slot 1: free" && ok "status prints a free lane" || no "status prints a free lane"
grep -q "exp-perf-heavy-1 wait owner=queued session=waiter99 .* holder=busy holder_session=sess0003" "$log" && ok "a wait is logged with the holder" || no "a wait is logged with the holder"
# #EXP-2092: the 60 s max hold of the checks above must not reach this waiter
# (it did on macOS: the 5 min holder counted as overdue).
grep -q "handover-refused owner=busy " "$log" && no "a check's max hold never reaches a later run" || ok "a check's max hold never reaches a later run"
rm -rf "$root/exp-perf-heavy-1"
wait "$waiter"
grep -q "take owner=queued session=waiter99 pid=[0-9]* waited=[0-9]*s" "$log" && ok "the waiter's take is logged with its wait" || no "the waiter's take is logged with its wait"
[ -z "$(ls "$root/exp-lane-waiters" 2>/dev/null)" ] && ok "a waiter that got its slot leaves the queue" || no "a waiter that got its slot leaves the queue"

# #EXP-2055: first come, first served. A freed slot goes to the oldest live
# waiter, whatever each waiter's poll interval (before, the fastest poller won:
# on 2026-11-22 fe3191d5 waited 85 min while later waiters took the slot).
reg="$root/exp-lane-waiters"
registered() {
  i=0; while ! grep -qs "^$1 " "$reg"/* && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
  grep -qs "^$1 " "$reg"/*
}
sleep 120 & holdpid=$!
now=$(date +%s)
mkdir "$root/exp-perf-heavy-1" && echo "busy $now $holdpid $host sess0004" > "$root/exp-perf-heavy-1/owner"
: > "$root/order"
LANE_LOCK_POLL_SECONDS=2 "$here/lane.sh" heavy wa -- sh -c 'echo wa >> "$EXP_LANE_LOCK_ROOT/order"; sleep 1' 2>/dev/null & pa=$!
registered wa
LANE_LOCK_POLL_SECONDS=1 "$here/lane.sh" heavy wb -- sh -c 'echo wb >> "$EXP_LANE_LOCK_ROOT/order"; sleep 1' 2>/dev/null & pb=$!
registered wb
LANE_LOCK_POLL_SECONDS=0.2 "$here/lane.sh" heavy wc -- sh -c 'echo wc >> "$EXP_LANE_LOCK_ROOT/order"; sleep 1' 2>/dev/null & pc=$!
registered wc && ok "three waiters are queued" || no "three waiters are queued"
rm -rf "$root/exp-perf-heavy-1"
wait "$pa" "$pb" "$pc"
order=$(tr '\n' ' ' < "$root/order")
[ "$order" = "wa wb wc " ] && ok "three waiters take the slot in the order they came" || no "three waiters take the slot in the order they came (got '$order')"

# The overdue handover goes to the oldest live waiter too: the holder turns
# overdue (60 s max hold) about 4 s after both waiters queued.
fake_holder "$root/slow5.pid"
now=$(date +%s)
mkdir "$root/exp-perf-heavy-1" && echo "slow $((now - 56)) $(cat "$root/slow5.pid") $host sess0005" > "$root/exp-perf-heavy-1/owner"
: > "$root/order"
LANE_MAX_HOLD_SECONDS=60 LANE_LOCK_POLL_SECONDS=2 "$here/lane.sh" heavy old -- sh -c 'echo old >> "$EXP_LANE_LOCK_ROOT/order"; sleep 1' 2>/dev/null & pa=$!
registered old
LANE_MAX_HOLD_SECONDS=60 LANE_LOCK_POLL_SECONDS=0.2 "$here/lane.sh" heavy new -- sh -c 'echo new >> "$EXP_LANE_LOCK_ROOT/order"' 2>/dev/null & pb=$!
registered new
wait "$pa" "$pb"
order=$(tr '\n' ' ' < "$root/order")
[ "$order" = "old new " ] && ok "the overdue handover goes to the oldest waiter" || no "the overdue handover goes to the oldest waiter (got '$order')"
grep -q "handover owner=slow session=sess0005 .* to=old" "$log" && ok "the handover names the oldest waiter" || no "the handover names the oldest waiter"

# A dead waiter's entry (its run was killed) is skipped and pruned; so is a
# live pid's entry that stopped polling (a take_lock interrupted in a shell).
mkdir -p "$reg"
sh -c 'exit 0' & deadwaiter=$!; wait "$deadwaiter"
echo "ghost $((now - 600)) $deadwaiter sessdead exp-perf-heavy-1 1000000000 1" > "$reg/exp-perf-heavy-1.$deadwaiter"
echo "idle $((now - 600)) $holdpid sessidle exp-perf-heavy-1 1000000000 1" > "$reg/exp-perf-heavy-1.$holdpid"
touch -t 202001010000 "$reg/exp-perf-heavy-1.$holdpid"
out=$(LANE_LOCK_POLL_SECONDS=0.2 "$here/lane.sh" heavy alive -- echo took 2>/dev/null)
[ "$out" = took ] && ok "a dead or stopped waiter never blocks the slot" || no "a dead or stopped waiter never blocks the slot (got '$out')"
[ ! -e "$reg/exp-perf-heavy-1.$deadwaiter" ] && ok "a dead waiter's entry is pruned" || no "a dead waiter's entry is pruned"
rm -f "$reg/exp-perf-heavy-1.$holdpid"

# An owner that already holds a slot queues behind everyone else (c595e3c9's
# second job took the slot while its first still held one): heavy=2, slot 1
# held by `same`, slot 2 frees; `same`'s second run came first but `other`
# gets the slot.
printf 'heavy=2\n' > "$root/exp-lane-slots"
mkdir "$root/exp-perf-heavy-1" "$root/exp-perf-heavy-2"
echo "same $now $holdpid $host sess0006" > "$root/exp-perf-heavy-1/owner"
echo "busy $now $holdpid $host sess0007" > "$root/exp-perf-heavy-2/owner"
: > "$root/order"
LANE_LOCK_POLL_SECONDS=0.2 "$here/lane.sh" heavy same -- sh -c 'echo same >> "$EXP_LANE_LOCK_ROOT/order"' 2>/dev/null & pa=$!
registered same
LANE_LOCK_POLL_SECONDS=2 "$here/lane.sh" heavy other -- sh -c 'echo other >> "$EXP_LANE_LOCK_ROOT/order"; sleep 1' 2>/dev/null & pb=$!
registered other
rm -rf "$root/exp-perf-heavy-2"
wait "$pb"
order=$(head -n 1 "$root/order")
[ "$order" = other ] && ok "an owner already holding a slot queues behind the others" || no "an owner already holding a slot queues behind the others (got '$order')"
rm -rf "$root/exp-perf-heavy-1"
wait "$pa"
rm -f "$root/exp-lane-slots"
kill "$holdpid" 2>/dev/null; wait "$holdpid" 2>/dev/null

# #FEED-306 end to end: a REAL lane.sh holder past its max hold. The waiter
# ends its job (the whole tree) before its own command runs: never two.
LANE_MAX_HOLD_SECONDS=1 LANE_KILL_GRACE_SECONDS=5 "$here/lane.sh" heavy overrun -- sh -c 'echo $$ > "$EXP_LANE_LOCK_ROOT/overrun.job"; sleep 300 & echo $! > "$EXP_LANE_LOCK_ROOT/overrun.child"; wait' 2>/dev/null &
overrun=$!
i=0; while [ ! -s "$root/overrun.child" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
job=$(cat "$root/overrun.job"); child=$(cat "$root/overrun.child")
out=$(LANE_MAX_HOLD_SECONDS=1 LANE_LOCK_POLL_SECONDS=0.2 LANE_KILL_GRACE_SECONDS=5 "$here/lane.sh" heavy next -- sh -c "ps -o stat= -p $job -p $child | grep -v '^Z' | grep -c . ; true" 2>/dev/null)
wait "$overrun"
[ "$out" = 0 ] && ok "an overdue lane job is ended before the next one starts" || no "an overdue lane job is ended before the next one starts (still running: '$out')"
if running "$job" || running "$child" || running "$overrun"; then no "nothing of the overdue run is left"; else ok "nothing of the overdue run is left"; fi
[ ! -e "$root/exp-perf-heavy-1" ] && ok "both runs released the slot" || no "both runs released the slot"

# #FEED-306: a session's lane job goes with the session. A stopped turn's
# shell dies and leaves lane.sh to pid 1: it notices and ends its job.
rm -f "$root/orphan.job"
sh -c "LANE_ORPHAN_POLL_SECONDS=0.5 '$here/lane.sh' heavy orphan -- sh -c 'echo \$\$ > \"$root/orphan.job\"; sleep 300' 2>/dev/null & echo \$! > '$root/orphan.lane'; wait" &
caller=$!
i=0; while [ ! -s "$root/orphan.job" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
lanepid=$(cat "$root/orphan.lane"); job=$(cat "$root/orphan.job")
kill -KILL "$caller"; wait "$caller" 2>/dev/null
i=0; while { running "$lanepid" || running "$job"; } && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
if running "$job"; then no "an orphaned lane.sh ends its job"; else ok "an orphaned lane.sh ends its job"; fi
if running "$lanepid"; then no "an orphaned lane.sh exits"; else ok "an orphaned lane.sh exits"; fi
[ ! -e "$root/exp-perf-heavy-1" ] && ok "an orphaned run releases its slot" || no "an orphaned run releases its slot"
grep -q "exp-perf-heavy-1 orphaned owner=orphan .* pid=$lanepid" "$log" && ok "an orphaned run is logged" || no "an orphaned run is logged"

# The session's teardown: lane.sh lists itself in the session manifest while
# it runs (the daemon ends that tree when the session ends), drops the line
# at its end, and a TERM to it (the teardown's) ends the job's whole tree.
export EXP_SESSION_MANIFEST_DIR="$root/manifests"
sess=feed0306-0000-4000-8000-000000000306
rm -f "$root/td.job" "$root/td.child"
EXP_MCP_SESSION_ID=$sess "$here/lane.sh" heavy teardown -- sh -c 'echo $$ > "$EXP_LANE_LOCK_ROOT/td.job"; sleep 300 & echo $! > "$EXP_LANE_LOCK_ROOT/td.child"; wait' 2>/dev/null &
tdlane=$!
i=0; while [ ! -s "$root/td.child" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
grep -qx "$(printf 'lane\t%s' "$tdlane")" "$root/manifests/$sess" && ok "a running lane.sh is listed in its session's manifest" || no "a running lane.sh is listed in its session's manifest ($(cat "$root/manifests/$sess" 2>/dev/null))"
job=$(cat "$root/td.job"); child=$(cat "$root/td.child")
kill -TERM "$tdlane"; wait "$tdlane"
[ $? -eq 143 ] && ok "a TERM ends lane.sh at once" || no "a TERM ends lane.sh at once"
if running "$job" || running "$child"; then no "a TERM to lane.sh ends its job's whole tree"; else ok "a TERM to lane.sh ends its job's whole tree"; fi
grep -q "$(printf 'lane\t%s' "$tdlane")" "$root/manifests/$sess" 2>/dev/null && no "lane.sh drops its manifest line at its end" || ok "lane.sh drops its manifest line at its end"
[ ! -e "$root/exp-perf-heavy-1" ] && ok "a terminated run releases its slot" || no "a terminated run releases its slot"
unset EXP_SESSION_MANIFEST_DIR

# #EXP-2150: a heavy or emulator job is refused on a nearly full disk, before
# the command, and the slot is freed; the simulator lane never is.
# A lock root of its own: the checks above leave hand-taken locks behind.
EXP_LANE_LOCK_ROOT="$root/disk"
mkdir -p "$EXP_LANE_LOCK_ROOT"
disk_lane() { ( LANE_MIN_FREE_GB=$1; LANE_FREE_GB=$2; export LANE_MIN_FREE_GB LANE_FREE_GB; "$here/lane.sh" "$3" disk -- touch "$root/disk.ran" 2>"$root/disk.err" ); }
for l in heavy android; do
  rm -f "$root/disk.ran"
  disk_lane 30 29 "$l"; rc=$?
  [ "$rc" -eq 75 ] && [ ! -e "$root/disk.ran" ] && grep -q "REFUSED: 29 GB free, below 30 GB" "$root/disk.err" && ok "$l: refused below the floor" || no "$l: refused below the floor (rc $rc)"
  [ ! -d "$(lane_lock_dir "$l")" ] && ok "$l: a refused job frees its slot" || no "$l: a refused job frees its slot"
  disk_lane 30 30 "$l"; rc=$?
  [ "$rc" -eq 0 ] && [ -e "$root/disk.ran" ] && ok "$l: runs at the floor" || no "$l: runs at the floor (rc $rc)"
done
rm -f "$root/disk.ran"; ! disk_lane 30 1 ios && [ ! -e "$root/disk.ran" ] && ok "ios: refused on a full disk too" || no "ios: refused on a full disk too"
rm -f "$root/disk.ran"; disk_lane 0 1 heavy && [ -e "$root/disk.ran" ] && ok "LANE_MIN_FREE_GB=0: never refused" || no "LANE_MIN_FREE_GB=0: never refused"

# #EXP-2354: a heavy or emulator job waits while the machine is short of
# memory, says why, and starts by itself once there is room; the simulator
# lane and LANE_MEMORY_WAIT=0 never wait.
EXP_LANE_LOCK_ROOT="$root/memory"
mkdir -p "$EXP_LANE_LOCK_ROOT"
meminfo() { printf 'MemTotal:       65536000 kB\nMemAvailable:   %s kB\n' "$1" > "$root/meminfo"; }
mem_lane() { ( LANE_MEMORY_WAIT=$1; LANE_MEMINFO="$root/meminfo"; LANE_MEMORY_POLL_SECONDS=1; export LANE_MEMORY_WAIT LANE_MEMINFO LANE_MEMORY_POLL_SECONDS; "$here/lane.sh" "$2" mem -- touch "$root/mem.ran" 2>"$root/mem.err" ); }
for l in heavy android; do
  rm -f "$root/mem.ran"
  meminfo 5452595
  mem_lane 1 "$l" &
  mem_pid=$!
  sleep 3
  [ ! -e "$root/mem.ran" ] && grep -q "waiting for memory: 5.2 GB available, below 8 GB" "$root/mem.err" && ok "$l: waits below 8 GB, saying why" || no "$l: waits below 8 GB, saying why ($(cat "$root/mem.err"))"
  [ ! -d "$(lane_lock_dir "$l")" ] && ok "$l: a job waiting for memory holds no slot" || no "$l: a job waiting for memory holds no slot"
  meminfo 9437184
  wait "$mem_pid"; rc=$?
  [ "$rc" -eq 0 ] && [ -e "$root/mem.ran" ] && ok "$l: starts by itself once there is room" || no "$l: starts by itself once there is room (rc $rc)"
done
meminfo 1048576
rm -f "$root/mem.ran"; mem_lane 1 ios && [ -e "$root/mem.ran" ] && ok "ios: never waits for memory" || no "ios: never waits for memory"
rm -f "$root/mem.ran"; mem_lane 0 heavy && [ -e "$root/mem.ran" ] && ok "LANE_MEMORY_WAIT=0: never waits" || no "LANE_MEMORY_WAIT=0: never waits"
rm -f "$root/mem.ran"; ( LANE_MIN_AVAILABLE_GB=0.5; export LANE_MIN_AVAILABLE_GB; mem_lane 1 heavy ) && [ -e "$root/mem.ran" ] && ok "LANE_MIN_AVAILABLE_GB lowers the floor" || no "LANE_MIN_AVAILABLE_GB lowers the floor"

# #EXP-2150: a private target the job creates is listed for its session; one
# that exists already (someone else's) and the shared target are not.
mkdir -p "$root/mine/target-there" "$root/home"
for t in "$root/mine/new-target" "$root/mine/target-there" "$root/home/.cache/exp-abcd1234/target" "$root/home/.cache/other/target"; do
  ( EXP_SESSION_MANIFEST_DIR="$root/manifests"; EXP_MCP_SESSION_ID=tgt; HOME="$root/home"; CARGO_TARGET_DIR=$t; TMPDIR="$root/mine"
    export EXP_SESSION_MANIFEST_DIR EXP_MCP_SESSION_ID HOME CARGO_TARGET_DIR TMPDIR
    "$here/lane.sh" heavy tgt -- true 2>/dev/null )
done
m=$(cat "$root/manifests/tgt" 2>/dev/null)
case "$m" in *"dir	$root/home/.cache/exp-abcd1234/target"*) ok "a private target is listed in the session's manifest" ;; *) no "a private target is listed in the session's manifest ($m)" ;; esac
case "$m" in *target-there*) no "an existing target is not listed" ;; *) ok "an existing target is not listed" ;; esac

# #EXP-2570: the light lane: 3 slots by default, a 5 s poll, the 45 min cap,
# short jobs only.
(unset LANE_LOCK_POLL_SECONDS; . "$here/lock.sh"; [ "$LANE_LOCK_POLL_SECONDS" = 5 ]) && ok "waiters poll every 5 s by default" || no "waiters poll every 5 s by default"
EXP_LANE_LOCK_ROOT="$root/light"
mkdir -p "$EXP_LANE_LOCK_ROOT"
[ "$(lane_slots light)" = 3 ] && ok "the light lane has 3 slots by default" || no "the light lane has 3 slots by default"
[ "$(lane_slots heavy)" = 1 ] && ok "the heavy lane keeps 1 slot" || no "the heavy lane keeps 1 slot"
printf 'light=2\n' > "$EXP_LANE_LOCK_ROOT/exp-lane-slots"
[ "$(lane_slots light)" = 2 ] && ok "exp-lane-slots sets the light slots" || no "exp-lane-slots sets the light slots"
rm -f "$EXP_LANE_LOCK_ROOT/exp-lane-slots"
[ "$(lane_max_hold "$EXP_LANE_LOCK_ROOT/exp-light-2")" = "$LANE_MAX_HOLD_SECONDS" ] && ok "the light lane has the max hold" || no "the light lane has the max hold"
held=$(LANE_LOCK_POLL_SECONDS=30 "$here/lane.sh" light me -- sh -c 'ls "$EXP_LANE_LOCK_ROOT"' 2>/dev/null | grep -c '^exp-light-')
[ "$held" = 1 ] && ok "lane.sh light runs with a light slot held" || no "lane.sh light runs with a light slot held (got '$held')"
for n in 1 2 3; do
  "$here/lane.sh" light "l$n" -- sh -c "touch \"\$EXP_LANE_LOCK_ROOT/in$n\"; sleep 3" 2>/dev/null &
done
i=0; while [ "$(ls "$EXP_LANE_LOCK_ROOT" | grep -c '^in')" -lt 3 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
[ "$(ls "$EXP_LANE_LOCK_ROOT" | grep -c '^in')" = 3 ] && ok "three light jobs run at once" || no "three light jobs run at once"
[ -d "$EXP_LANE_LOCK_ROOT/exp-light-3" ] && [ ! -e "$EXP_LANE_LOCK_ROOT/exp-light-4" ] && ok "each in its own slot" || no "each in its own slot"
wait
[ -z "$(ls -d "$EXP_LANE_LOCK_ROOT"/exp-light-* 2>/dev/null)" ] && ok "the light jobs release their slots" || no "the light jobs release their slots"
for c in "cargo test -p ui" "sh -c ./gradlew" "bun run android" "bun run shots -- --platform ios" "/usr/bin/xcodebuild build"; do
  # shellcheck disable=SC2086
  "$here/lane.sh" light me -- $c 2>"$root/light.err"; rc=$?
  [ "$rc" -eq 2 ] && grep -q "is a heavy job: run it on the heavy lane" "$root/light.err" && ok "light refuses '$c'" || no "light refuses '$c' (rc $rc)"
done
out=$("$here/lane.sh" light me -- sh -c 'echo apps/android/x' 2>/dev/null)
[ "$out" = apps/android/x ] && ok "a path naming android stays light" || no "a path naming android stays light (got '$out')"
out=$(LANE_LIGHT_CHECK=0 "$here/lane.sh" light me -- sh -c 'echo cargo' 2>/dev/null)
[ "$out" = cargo ] && ok "LANE_LIGHT_CHECK=0 skips the check" || no "LANE_LIGHT_CHECK=0 skips the check"
meminfo 3145728
rm -f "$root/mem.ran"; mem_lane 1 light &
mem_pid=$!
sleep 2
[ ! -e "$root/mem.ran" ] && grep -q "waiting for memory: 3.0 GB available, below 4 GB (LANE_LIGHT_MIN_AVAILABLE_GB" "$root/mem.err" && ok "light: waits below 4 GB" || no "light: waits below 4 GB ($(cat "$root/mem.err"))"
meminfo 5452595
wait "$mem_pid" && [ -e "$root/mem.ran" ] && ok "light: runs from 4 GB on (where heavy waits)" || no "light: runs from 4 GB on"

# Gradle daemons don't outlive their session (#EXP-1844): an idle timeout
# well under the 3 h default.
grep -q '^org.gradle.daemon.idletimeout=1800000$' "$here/../../apps/android/gradle.properties" && ok "gradle daemons stop after 30 idle minutes" || no "gradle daemons stop after 30 idle minutes"

# A Mac runs the emulator and the simulator in ONE slot (2026-12-16: both at
# once took swap from 4 to 16 GB); mint keeps two.
export EXP_LANE_LOCK_ROOT="$root/devices"
mkdir -p "$EXP_LANE_LOCK_ROOT"
dv="$EXP_LANE_LOCK_ROOT"
[ "$(EXP_LANE_DEVICES_SHARED=1 lane_lock_dir android)" = "$(lane_lock_dir ios)" ] \
  && ok "shared: android takes the ios slot" || no "shared: android takes the ios slot"
[ "$(lane_lock_dir android)" = "$dv/exp-android-emu-1" ] && ok "unshared: android keeps its own slot" || no "unshared: android keeps its own slot"
if [ "$(uname -s)" = Darwin ]; then
  (unset EXP_LANE_DEVICES_SHARED; lane_devices_shared) && ok "a Mac shares the device slot by default" || no "a Mac shares the device slot by default"
else
  (unset EXP_LANE_DEVICES_SHARED; lane_devices_shared) && no "Linux keeps two device lanes by default" || ok "Linux keeps two device lanes by default"
fi
mkdir "$dv/exp-ios-sim-1" && echo "sim $(date +%s) $$ $(lane_lock_host) sess0003" > "$dv/exp-ios-sim-1/owner"
EXP_LANE_DEVICES_SHARED=1 LANE_LOCK_POLL_SECONDS=1 "$here/lane.sh" android emu -- sh -c 'echo ran > "$1"' _ "$root/emu.ran" 2>"$root/emu.err" &
emu=$!
i=0; while ! grep -q waiting "$root/emu.err" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
grep -q "ios lane busy\|android lane busy" "$root/emu.err" && [ ! -f "$root/emu.ran" ] \
  && ok "shared: an android job waits while an ios job holds the slot" || no "shared: an android job waits while an ios job holds the slot ($(cat "$root/emu.err"))"
rm -rf "$dv/exp-ios-sim-1"
wait "$emu"
[ -f "$root/emu.ran" ] && [ ! -d "$dv/exp-ios-sim-1" ] && ok "shared: android runs once the slot is free and frees it" || no "shared: android runs once the slot is free and frees it"
EXP_LANE_DEVICES_SHARED=1 "$here/lane.sh" status 2>/dev/null | grep -q "^android: shares the ios slot" && ok "status says android shares the ios slot" || no "status says android shares the ios slot"

[ "$fails" -eq 0 ] && echo "all lane lock checks passed" || { echo "$fails lane lock check(s) failed"; exit 1; }
