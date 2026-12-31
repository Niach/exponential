#!/bin/sh
# #EXP-2883: lane.sh's shared-target guard (target-guard.sh). Part 1 needs
# only git: when it touches, when it does not, the marker. Part 2 builds one
# tiny crate in two worktrees on one shared target through lane.sh and fails
# when the second worktree's run gets the first one's build (needs cargo;
# EXP_TARGET_GUARD_CARGO=0 skips it). Everything lives in a private root.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-target-guard-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

export EXP_OWN_TARGET_ROOT="$root/targets" EXP_LANE_LOCK_ROOT="$root/locks" \
  EXP_SESSION_MANIFEST_DIR="$root/manifests" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state"
export LANE_QUEUE=0 LANE_MEMORY_WAIT=0 LANE_MEMORY_MAX=0 LANE_LIGHT_MEMORY_MAX=0 LANE_FREE_GB=999
unset LANE_LOG LANE_TARGET_GUARD
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"; chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep"
mkdir -p "$root/locks" "$root/manifests"
. "$here/target-guard.sh"

# Two checkouts with the same workspace crate `probe`, differing in one line.
checkout() {
  mkdir -p "$1/probe/src"
  printf '[workspace]\nmembers = ["probe"]\nresolver = "2"\n' > "$1/Cargo.toml"
  printf '[package]\nname = "probe"\nversion = "0.1.0"\nedition = "2021"\n' > "$1/probe/Cargo.toml"
  printf 'fn main() { println!("%s"); }\n' "$2" > "$1/probe/src/main.rs"
  git init -q "$1" && (cd "$1" && git add -A && git -c user.email=t@t -c user.name=t commit -qm init)
  # An old checkout: its files predate whatever builds next.
  (cd "$1" && git ls-files -z | xargs -0 touch -c -d '2000-01-01 00:00' --)
}
a="$root/wt/a"
b="$root/wt/b"
checkout "$a" from-a
checkout "$b" from-b
target="$root/shared-target"
mkdir -p "$target"
mtime() { date -r "$1" +%Y; }

# ── 1. The guard's decisions (no cargo) ──
target_guard_stale "$target" "$a" >/dev/null && ok "no marker: not trusted" || no "no marker: not trusted"
target_guard_begin "$target" "$a" 2>/dev/null
[ "$(mtime "$a/probe/src/main.rs")" != 2000 ] && ok "first run touches the checkout" || no "first run touches the checkout"
[ "$(head -n 1 "$target.lane-worktree")" = "$a" ] && ok "the marker names it" || no "the marker names it"
target_guard_end "$target"
touch -c -d '2000-01-01 00:00' "$a/probe/src/main.rs"
target_guard_stale "$target" "$a" >/dev/null && no "same worktree, nothing built since: trusted" || ok "same worktree, nothing built since: trusted"
target_guard_begin "$target" "$a" 2>/dev/null
[ "$(mtime "$a/probe/src/main.rs")" = 2000 ] && ok "a repeat run touches nothing" || no "a repeat run touches nothing"
target_guard_end "$target"
mkdir -p "$target/debug/.fingerprint/probe-0"
sleep 1
echo x > "$target/debug/.fingerprint/probe-0/bin-probe"
why=$(target_guard_stale "$target" "$a") && ok "a build outside the lanes since: not trusted ($why)" || no "a build outside the lanes since: not trusted"
target_guard_end "$target"
why=$(target_guard_stale "$target" "$b") && ok "another worktree: not trusted ($why)" || no "another worktree: not trusted"

# This shell held the guard's lock (fd 8) for the calls above.
exec 8>&-
unset EXP_TARGET_GUARD_HELD

# lane.sh guards a heavy job on the shared target; light, --own-target and
# LANE_TARGET_GUARD=0 do not.
rm -f "$target.lane-worktree"
(cd "$b" && CARGO_TARGET_DIR="$target" "$here/lane.sh" heavy tgtest -- true 2>/dev/null)
[ "$(head -n 1 "$target.lane-worktree" 2>/dev/null)" = "$b" ] && ok "lane.sh heavy marks the shared target" || no "lane.sh heavy marks the shared target"
rm -f "$target.lane-worktree"
(cd "$b" && CARGO_TARGET_DIR="$target" "$here/lane.sh" light tgtest -- true 2>/dev/null)
(cd "$b" && CARGO_TARGET_DIR="$target" LANE_TARGET_GUARD=0 "$here/lane.sh" heavy tgtest -- true 2>/dev/null)
(cd "$b" && CARGO_TARGET_DIR="$target" "$here/lane.sh" heavy tgtest --own-target -- true 2>/dev/null)
# A lane job inside a guarded one (same target) does not wait for its parent.
(cd "$b" && CARGO_TARGET_DIR="$target" timeout 60 "$here/lane.sh" heavy tgtest -- \
  sh -c "CARGO_TARGET_DIR='$target' '$here/lane.sh' android tgtest2 -- true" 2>/dev/null) \
  && ok "a nested lane job on the same target runs" || no "a nested lane job on the same target runs"
# #EXP-2995: what the disk keeper left to the lanes is trimmed before the next
# job's command, once, holding the target's lock, never by a job inside another.
printf '#!/bin/sh\n(exec 9<"$2.lane-guard.lock"; flock -n 9) && held=no || held=yes\necho "trim $1 $2 held=$held" >> "%s/trims"\n' "$root" > "$root/keeper"
: > "$target.trim-wanted"
(cd "$b" && CARGO_TARGET_DIR="$target" LANE_DISK_KEEPER="$root/keeper" "$here/lane.sh" heavy tgtest -- \
  sh -c "echo job >> '$root/trims'; : > '$target.trim-wanted'; CARGO_TARGET_DIR='$target' '$here/lane.sh' android tgtest2 -- true" 2>/dev/null)
[ "$(cat "$root/trims")" = "trim --trim-target $target held=yes
job" ] && ok "a lane job trims before its command, not inside it" || no "a lane job trims before its command, not inside it ($(cat "$root/trims"))"
rm -f "$target.trim-wanted"
# A target reached through a link is the same target: one lock, one marker.
ln -s "$target" "$root/link-target"
: > "$target.trim-wanted"; : > "$root/trims"
(cd "$b" && CARGO_TARGET_DIR="$root/link-target" LANE_DISK_KEEPER="$root/keeper" timeout 60 "$here/lane.sh" heavy tgtest -- \
  sh -c "(exec 9<'$target.lane-guard.lock'; flock -n 9) && echo free >> '$root/trims'; CARGO_TARGET_DIR='$target' '$here/lane.sh' android tgtest2 -- echo nested >> '$root/trims'" 2>/dev/null)
[ "$(cat "$root/trims")" = "trim --trim-target $target held=yes
nested" ] && [ ! -e "$root/link-target.lane-guard.lock" ] && [ ! -e "$root/link-target.lane-worktree" ] && ok "a job through a link holds the real target's lock" || no "a job through a link holds the real target's lock ($(cat "$root/trims"))"
rm -f "$target.lane-worktree"
[ ! -e "$target.lane-worktree" ] && ok "light, LANE_TARGET_GUARD=0 and --own-target leave it alone" || no "light, LANE_TARGET_GUARD=0 and --own-target leave it alone"

# ── 2. Two worktrees, one crate, one shared target (cargo) ──
if [ "${EXP_TARGET_GUARD_CARGO:-1}" = 0 ] || ! command -v cargo >/dev/null 2>&1; then
  echo "ok - # SKIP two-worktree build (no cargo or EXP_TARGET_GUARD_CARGO=0)"
else
  cargo_target="$root/cargo-target"
  run() { (cd "$1" && CARGO_TARGET_DIR="$cargo_target" CARGO_INCREMENTAL=0 "$here/lane.sh" heavy tgtest -- cargo run -q --offline 2>"$root/err") ; }
  checkout "$root/wt/c" from-c
  checkout "$root/wt/d" from-d
  out=$(run "$root/wt/c")
  [ "$out" = from-c ] && ok "first worktree runs its own code" || { no "first worktree runs its own code (got '$out')"; cat "$root/err"; }
  # Without the guard, the older checkout's run is the risk this guards
  # against (informational: it depends on cargo's freshness rules).
  bare=$(cd "$root/wt/d" && CARGO_TARGET_DIR="$cargo_target" CARGO_INCREMENTAL=0 cargo run -q --offline 2>/dev/null)
  echo "# without the guard the second worktree printed '$bare'"
  (cd "$root/wt/c" && git ls-files -z | xargs -0 touch -c -d '2000-01-01 00:00' --)
  (cd "$root/wt/d" && git ls-files -z | xargs -0 touch -c -d '2000-01-01 00:00' --)
  out=$(run "$root/wt/c")
  [ "$out" = from-c ] && ok "back to back: the first worktree gets its own build back" || no "back to back: the first worktree gets its own build back (got '$out')"
  out=$(run "$root/wt/d")
  [ "$out" = from-d ] && ok "back to back: the second worktree gets its own build" || no "back to back: the second worktree gets its own build (got '$out')"
fi

[ "$fails" -eq 0 ] && echo "target-guard: all ok" || echo "target-guard: $fails failed"
exit "$fails"
