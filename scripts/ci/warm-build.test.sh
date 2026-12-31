#!/usr/bin/env bash
# #EXP-3033: scripts/ci/warm-build.sh gives cargo one source folder across
# checkouts: equal files keep their time, changed, new and deleted ones show.
set -euo pipefail
here="$(cd "$(dirname "$0")/../.." && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
fail() { echo "FAIL: $*"; exit 1; }
export EXP_CI_WARM_DIR="$t/warm"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
src="$t/warm/demo-src"
warm() { (cd "$1" && shift && bash "$here/scripts/ci/warm-build.sh" demo "${MAX:-5}" "$@"); }

git init -q "$t/repo"
mkdir -p "$t/repo/crate/src"
echo one > "$t/repo/crate/src/a.rs"
echo two > "$t/repo/crate/src/b.rs"
echo gone > "$t/repo/crate/src/c.rs"
git -C "$t/repo" add -A && git -C "$t/repo" commit -qm one
git -C "$t/repo" worktree add -q "$t/job1" -b one
(cd "$t/repo" && echo changed > crate/src/b.rs && rm crate/src/c.rs && echo new > crate/src/d.rs && git add -A && git commit -qm two)
git -C "$t/repo" worktree add -q "$t/job2" -b two

out=$(warm "$t/job1" bash -c 'pwd; echo "$CARGO_TARGET_DIR"; echo lib > "$CARGO_TARGET_DIR/lib"; echo stray > crate/src/generated.rs')
[ "$out" = "$src
$t/warm/demo-target" ] || fail "runs in the copy, with the target: $out"
touch -d '2020-01-01' "$src"/crate/src/*.rs

out=$(warm "$t/job2" bash -c 'cat crate/src/b.rs crate/src/d.rs; git log -1 --format=%s; git status --porcelain; cat "$CARGO_TARGET_DIR/lib"')
[ "$out" = "changed
new
two
lib" ] || fail "the second checkout's sources and git, a clean tree, the first one's target: $out"
[ ! -e "$src/crate/src/c.rs" ] && [ ! -e "$src/crate/src/generated.rs" ] || fail "a deleted or stray file stays"
[ "$(stat -c %Y "$src/crate/src/a.rs")" = "$(date -d '2020-01-01' +%s)" ] || fail "an equal file must keep its time"
[ "$(stat -c %Y "$src/crate/src/b.rs")" -gt "$(date -d '2021-01-01' +%s)" ] || fail "a changed file must be new"

# Back to the first checkout: b is an older commit's text, and still new to cargo.
touch -d '2020-01-01' "$src"/crate/src/*.rs
warm "$t/job1" true
[ "$(cat "$src/crate/src/b.rs")" = two ] && [ "$(stat -c %Y "$src/crate/src/b.rs")" -gt "$(date -d '2021-01-01' +%s)" ] || fail "going back is a change too"

# The command's failure is the job's; a process it leaves behind does not keep the lock.
! warm "$t/job1" false || fail "a failing command must fail"
warm "$t/job1" bash -c 'sleep 20 >/dev/null 2>&1 & echo $! > "$CARGO_TARGET_DIR/pid"'
timeout 10 flock "$t/warm/demo-target.lock" true || fail "a leftover process holds the lock"
kill "$(cat "$t/warm/demo-target/pid")" 2>/dev/null || true

# Over its limit the target starts cold.
MAX=-1 warm "$t/job1" bash -c '[ ! -e "$CARGO_TARGET_DIR/lib" ]' | grep -q "starting cold" || fail "starts cold over the limit"
echo "warm-build: ok"
