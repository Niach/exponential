#!/bin/sh
# The lanes' own targets (`lane.sh --own-target`, own-target.sh): where they
# live, their marker, the sweep's rules, and that the sweep runs below the
# disk floor without a lane slot (`bun run test:lanes`). Everything lives in
# a private root: the sweep root, the lock root, the manifests, the
# worktrees. Nothing of the machine is read but /proc.
set -u
# The shared-target guard (target-guard.test.sh) stays off the machine's real target.
export LANE_TARGET_GUARD=0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-own-target-test.XXXXXX")
pids=
trap 'for p in $pids; do kill "$p" 2>/dev/null; done; rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

export EXP_OWN_TARGET_ROOT="$root/targets" EXP_LANE_LOCK_ROOT="$root/locks" \
  EXP_SESSION_MANIFEST_DIR="$root/manifests" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state"
export LANE_QUEUE=0 LANE_MEMORY_WAIT=0 LANE_MEMORY_MAX=0 LANE_LIGHT_MEMORY_MAX=0
unset LANE_LOG EXP_OWN_TARGET_IDLE_HOURS
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"; chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep"
mkdir -p "$root/locks" "$root/manifests" "$root/wt"
. "$here/own-target.sh"

# A worktree (a git checkout of its own) for lane.sh to run in.
wt="$root/wt/exp-session-test"
git init -q "$wt" 2>/dev/null

# 1. Where it lives.
d=$(own_target_dir "$wt")
case "$d" in "$root/targets/"*) ;; *) d=bad ;; esac
[ "${#d}" -eq $((${#root} + 9 + 16)) ] && printf '%s\n' "${d##*/}" | grep -Eqx '[0-9a-f]{16}' && ok "a worktree's target is <root>/<16 hex>" || no "a worktree's target is <root>/<16 hex> ($d)"
[ "$(own_target_dir "$wt")" = "$d" ] && [ "$(own_target_dir "$wt-2")" != "$d" ] && ok "one dir per worktree, stable" || no "one dir per worktree, stable"
[ "$(cd "$wt" && sh "$here/own-target.sh" dir)" = "$d" ] && ok "own-target.sh dir prints this checkout's" || no "own-target.sh dir prints this checkout's"

# 2. lane.sh --own-target: builds there, marks it, and the run shows as live.
sid=abcdef12-0000-4000-8000-000000000000
seen=$(cd "$wt" && EXP_MCP_SESSION_ID=$sid CARGO_TARGET_DIR=/shared "$here/lane.sh" heavy otest --own-target -- \
  sh -c 'echo "$CARGO_TARGET_DIR"; sed -n "s/^lane_pid=//p" "$CARGO_TARGET_DIR/exp-target"' 2>/dev/null)
tdir=$(printf '%s\n' "$seen" | sed -n 1p)
lpid=$(printf '%s\n' "$seen" | sed -n 2p)
[ "$tdir" = "$d" ] && ok "lane.sh --own-target builds into the worktree's dir under the root" || no "lane.sh --own-target builds into the worktree's dir under the root ($tdir)"
case "$lpid" in '' | - | *[!0-9]*) no "the marker names the running lane.sh ($lpid)" ;; *) ok "the marker names the running lane.sh" ;; esac
m="$d/exp-target"
[ "$(own_target_field "$m" worktree)" = "$wt" ] && [ "$(own_target_field "$m" owner)" = otest ] \
  && [ "$(own_target_field "$m" session)" = "$sid" ] && [ "$(own_target_field "$m" session_from)" = env ] \
  && ok "the marker holds worktree, owner and session" || no "the marker holds worktree, owner and session ($(cat "$m"))"
last=$(own_target_field "$m" last_use)
[ "$(own_target_field "$m" lane_pid)" = - ] && [ $(( $(date +%s) - last )) -lt 60 ] && ok "at the run's end: no lane_pid, last_use now" || no "at the run's end: no lane_pid, last_use now ($(cat "$m"))"
grep -qxF "$(printf 'dir\t%s' "$d")" "$root/manifests/$sid" && ok "a new target is listed in the session's manifest" || no "a new target is listed in the session's manifest"
[ ! -e "$wt/apps/desktop/target" ] && ok "nothing in the checkout" || no "nothing in the checkout"
[ ! -e "$root/locks/exp-perf-heavy-1" ] && ok "the lane is released" || no "the lane is released"
s=$(EXP_MCP_SESSION_ID= EXP_SESSION_ID= own_target_session exp-session-1234abcd)
[ "$s" = "1234abcd owner" ] && ok "the session from an owner that names one" || no "the session from an owner that names one ($s)"
s=$(EXP_MCP_SESSION_ID= EXP_SESSION_ID= own_target_session danny)
[ "$s" = "- -" ] && ok "no session from any other owner" || no "no session from any other owner ($s)"

# 3. The sweep's rules. mk <name> <worktree> <last_use ago s> <session> <from> <lane_pid>
mk() {
  mkdir -p "$root/targets/$1/debug"
  echo x > "$root/targets/$1/debug/blob"
  printf 'worktree=%s\nowner=t\nsession=%s\nsession_from=%s\nlast_use=%s\nlane_pid=%s\n' \
    "$2" "$4" "$5" $(( $(date +%s) - $3 )) "$6" > "$root/targets/$1/exp-target"
}
H=3600
setup() {
  rm -rf "$root/targets"
  mkdir -p "$root/wt/a" "$root/wt/b" "$root/wt/c" "$root/wt/d" "$root/wt/e" "$root/wt/f" "$root/wt/h"
  mk aaaaaaaaaaaaaaa1 "$root/wt/a" $((5 * H)) - - -                 # idle 5 h -> goes
  mk aaaaaaaaaaaaaaa2 "$root/wt/b" 60 - - -                         # used a minute ago -> stays
  mk aaaaaaaaaaaaaaa3 "$root/wt/c" $((5 * H)) - - "$live"           # idle, its lane.sh runs -> stays
  mk aaaaaaaaaaaaaaa4 "$root/wt/d" $((5 * H)) - - -                 # idle, a lane holder works in wt/d -> stays
  mk aaaaaaaaaaaaaaa5 "$root/wt/e" 60 eeeeeeee-0000 env -           # fresh, session ended -> goes
  mk aaaaaaaaaaaaaaa6 "$root/wt/f" 60 ffffffff-0000 env -           # fresh, session has a manifest -> stays
  mk aaaaaaaaaaaaaaa7 "$root/wt/gone" 60 - - -                      # worktree gone -> goes
  mk aaaaaaaaaaaaaaa8 "$root/wt/h" $((5 * H)) - - -                 # idle, a process works in it -> stays
  mk aaaaaaaaaaaaaaa9 "$root/wt/b" 60 99999999-0000 owner -         # owner-named session: never "ended" -> stays
  mkdir -p "$root/targets/bbbbbbbbbbbbbbb1/debug"                   # no marker -> stays
  mkdir -p "$root/targets/not-a-target"                             # not ours -> stays
  printf 'worktree=/nope\nlast_use=0\n' > "$root/targets/not-a-target/exp-target"
}
sleep 300 & live=$!; pids="$pids $live"
mkdir -p "$root/wt/d"; (cd "$root/wt/d" && exec sleep 300) & holder=$!; pids="$pids $holder"
mkdir -p "$root/locks/exp-perf-heavy-1"
echo "someone $(date +%s) $holder $(hostname | cut -d. -f1) 00000000" > "$root/locks/exp-perf-heavy-1/owner"
: > "$root/manifests/ffffffff-0000-4000-8000-000000000000"
mkdir -p "$root/outside"; echo keep > "$root/outside/file"
setup
(cd "$root/targets/aaaaaaaaaaaaaaa8/debug" && exec sleep 300) & inside=$!; pids="$pids $inside"
sleep 0.3

out=$(sh "$here/own-target.sh" sweep --dry-run)
[ "$(ls "$root/targets" | wc -l | tr -d ' ')" = 11 ] && ok "a dry run deletes nothing" || no "a dry run deletes nothing"
printf '%s\n' "$out" | grep -q "would remove .* $root/targets/aaaaaaaaaaaaaaa1 (idle for 300 min)" && ok "a dry run names an idle target and why" || no "a dry run names an idle target and why ($out)"

out=$(sh "$here/own-target.sh" sweep)
gone() { [ ! -e "$root/targets/$1" ] && ok "$2" || no "$2 ($out)"; }
kept() { [ -d "$root/targets/$1" ] && ok "$2" || no "$2 ($out)"; }
gone aaaaaaaaaaaaaaa1 "a target idle for over 4 h goes"
kept aaaaaaaaaaaaaaa2 "a target used a minute ago stays"
kept aaaaaaaaaaaaaaa3 "an idle target whose lane.sh still runs stays"
kept aaaaaaaaaaaaaaa4 "an idle target stays while a lane lock holder works in its worktree"
gone aaaaaaaaaaaaaaa5 "a fresh target of an ended session goes"
kept aaaaaaaaaaaaaaa6 "a fresh target of a session with a manifest stays"
gone aaaaaaaaaaaaaaa7 "a target whose worktree is gone goes"
kept aaaaaaaaaaaaaaa8 "an idle target a process works in stays"
kept aaaaaaaaaaaaaaa9 "an owner-named session is never taken as ended"
kept bbbbbbbbbbbbbbb1 "a dir without a marker stays"
kept not-a-target "a dir not named like one stays"
[ "$(cat "$root/outside/file")" = keep ] && ok "nothing outside the root is touched" || no "nothing outside the root is touched"
[ -z "$(ls -a "$root/targets" | grep '^\.gone-')" ] && ok "no half-removed dir is left" || no "no half-removed dir is left"
printf '%s\n' "$out" | grep -q "removed .* $root/targets/aaaaaaaaaaaaaaa5 (session eeeeeeee-0000 ended)" && ok "each removal is said with its reason" || no "each removal is said with its reason ($out)"
[ -d "$root/locks/exp-perf-heavy-1" ] && ok "the lane lock is untouched" || no "the lane lock is untouched"

# The idle time is configurable; a value that is no number is the default.
setup
EXP_OWN_TARGET_IDLE_HOURS=10 sh "$here/own-target.sh" sweep >/dev/null
kept aaaaaaaaaaaaaaa1 "EXP_OWN_TARGET_IDLE_HOURS=10 keeps a target idle for 5 h"
EXP_OWN_TARGET_IDLE_HOURS=soon sh "$here/own-target.sh" sweep >/dev/null
gone aaaaaaaaaaaaaaa1 "EXP_OWN_TARGET_IDLE_HOURS that is no number = 4 h"

# The race: a lane.sh marks a target between the verdict and the move. The
# test hook stands in for it, rewriting the marker in the moved dir.
only1() { for n in 2 3 4 5 6 7 8 9; do rm -rf "$root/targets/aaaaaaaaaaaaaaa$n"; done; rm -rf "$root/targets/bbbbbbbbbbbbbbb1" "$root/targets/not-a-target"; }
setup; only1
out=$(EXP_OWN_TARGET_TEST_AFTER_MOVE="sed -i 's/^lane_pid=.*/lane_pid=$live/' \"\$1/exp-target\"" sh "$here/own-target.sh" sweep)
kept aaaaaaaaaaaaaaa1 "a target whose lane.sh started after the verdict is moved back and kept"
[ -z "$(ls -a "$root/targets" | grep '^\.gone-')" ] && ok "and nothing is left as .gone-*" || no "and nothing is left as .gone-* ($out)"
[ -f "$root/targets/aaaaaaaaaaaaaaa1/debug/blob" ] && ok "its build output is intact" || no "its build output is intact"
setup; only1
out=$(EXP_OWN_TARGET_TEST_AFTER_MOVE="sed -i 's/^last_use=.*/last_use=$(date +%s)/' \"\$1/exp-target\"" sh "$here/own-target.sh" sweep)
kept aaaaaaaaaaaaaaa1 "a target used after the verdict is moved back and kept"
setup; only1
out=$(EXP_OWN_TARGET_TEST_AFTER_MOVE="sed -i 's/^lane_pid=.*/lane_pid=$live/' \"\$1/exp-target\"; mkdir -p $root/targets/aaaaaaaaaaaaaaa1" sh "$here/own-target.sh" sweep)
g=$(ls -a "$root/targets" | grep '^\.gone-' | head -n 1)
[ -n "$g" ] && [ -f "$root/targets/$g/debug/blob" ] && ok "path recreated meanwhile: the moved dir is kept as .gone-*" || no "path recreated meanwhile: the moved dir is kept as .gone-* ($out)"
sh "$here/own-target.sh" sweep >/dev/null
[ -d "$root/targets/$g" ] && ok "a .gone-* dir stays while its lane.sh runs" || no "a .gone-* dir stays while its lane.sh runs"
sed -i 's/^lane_pid=.*/lane_pid=-/' "$root/targets/$g/exp-target"
sh "$here/own-target.sh" sweep >/dev/null
[ ! -e "$root/targets/$g" ] && ok "and goes once its run is over" || no "and goes once its run is over"

# 4. Below the floor: the sweep needs no slot. Every lane slot is held by a
# live process and the disk reads 0 GB free: the cleanup-only path still runs.
setup
for l in exp-ios-sim-1 exp-android-emu-1 exp-light-1 exp-light-2 exp-light-3; do
  mkdir -p "$root/locks/$l"
  echo "someone $(date +%s) $live $(hostname | cut -d. -f1) 00000000" > "$root/locks/$l/owner"
done
out=$(LANE_FREE_GB=0 LANE_MIN_FREE_GB=30 sh "$here/own-target.sh" sweep); rc=$?
[ "$rc" -eq 0 ] && [ ! -e "$root/targets/aaaaaaaaaaaaaaa1" ] && ok "own-target.sh sweep runs with every slot held and the disk under the floor" || no "own-target.sh sweep runs with every slot held and the disk under the floor ($rc: $out)"
# lane.sh under the floor: sweeps the own targets BEFORE it waits for a slot
# or refuses, then refuses (exit 75) because the disk is still low.
setup
rm -rf "$root/locks/exp-light-1" "$root/locks/exp-light-2" "$root/locks/exp-light-3"
err=$(LANE_FREE_GB=0 LANE_MIN_FREE_GB=30 "$here/lane.sh" light floor -- true 2>&1); rc=$?
[ "$rc" -eq 75 ] && ok "lane.sh still refuses a job under the floor" || no "lane.sh still refuses a job under the floor ($rc: $err)"
[ ! -e "$root/targets/aaaaaaaaaaaaaaa1" ] && kept aaaaaaaaaaaaaaa3 "lane.sh under the floor sweeps idle own targets first, never a live one"
printf '%s\n' "$err" | grep -q "lane.sh: own-target: removed" && ok "lane.sh says what the floor sweep removed" || no "lane.sh says what the floor sweep removed ($err)"
# The keeper and the sweep never ask for a lane, the queue or a session.
for f in "$here/own-target.sh" "$here/../../.github/runners/linux/disk-keeper.sh" "$here/../../.github/runners/mac/disk-keeper.sh"; do
  if grep -nE 'lane\.sh (heavy|light|ios|android)|take_lock|try_take_lock|lane ask|sessions_send|exponential (lane|run|session)' "$f" | grep -v '^[0-9]*:#' | grep -q .; then
    no "${f#"$here/"} never takes a lane slot, the queue or a session"
  else
    ok "${f#"$here/"} never takes a lane slot, the queue or a session"
  fi
done

[ "$fails" -eq 0 ] && echo "all own-target checks passed" || { echo "$fails own-target check(s) failed"; exit 1; }
