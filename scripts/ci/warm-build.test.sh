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
export EXP_CI_MEMORY_MAX_FILE="$t/memory.max" # none yet: no limit
unset CARGO_BUILD_JOBS
src="$t/warm/demo-warm-src"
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
$t/warm/demo-warm-target" ] || fail "runs in the copy, with the target: $out"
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
timeout 10 flock "$t/warm/demo-warm-target.lock" true || fail "a leftover process holds the lock"
kill "$(cat "$t/warm/demo-warm-target/pid")" 2>/dev/null || true

# #EXP-3037: a branch from before this script, or with its first version, builds
# into <name>-target (and <name>-src) under that one's lock. Neither may reach us,
# and its running job does not hold ours up.
mkdir -p "$t/warm/demo-target" "$t/warm/demo-src"
echo foreign > "$t/warm/demo-target/foreign"
echo foreign > "$t/warm/demo-src/foreign"
exec 8>"$t/warm/demo-target.lock"
flock 8
out=$(cd "$t/job1" && timeout 20 bash "$here/scripts/ci/warm-build.sh" demo 5 bash -c 'ls "$CARGO_TARGET_DIR" .; echo ours > "$CARGO_TARGET_DIR/ours"' 8>&-) || fail "an old branch's job holds ours up"
[[ "$out" != *foreign* ]] || fail "an old branch's output reaches us: $out"
exec 8>&-
[ "$(ls "$t/warm/demo-target" "$t/warm/demo-src" | grep -c foreign)" = 2 ] && [ ! -e "$t/warm/demo-target/ours" ] || fail "writes into an old branch's folders"

# The disk keeper removes the target while a job waits for the lock: that job and
# the next one get a folder again.
exec 8>"$t/warm/demo-warm-target.lock"
flock 8
(warm "$t/job1" bash -c '[ -d "$CARGO_TARGET_DIR" ]') 8>&- & waiting=$!
# It waits once a second process has the lock file open.
for _ in $(seq 100); do [ "$(find /proc/[0-9]*/fd -lname "$t/warm/demo-warm-target.lock" 2>/dev/null | cut -d/ -f3 | sort -u | wc -l)" -ge 2 ] && break; sleep 0.1; done
rm -rf "$t/warm/demo-warm-target"
exec 8>&-
wait "$waiting" || fail "the target removed while waiting fails the job"
warm "$t/job1" bash -c '[ -d "$CARGO_TARGET_DIR" ] && echo lib > "$CARGO_TARGET_DIR/lib"' || fail "and the next one"

# #EXP-3047: one build job per GiB of the step's limit, 2 at least, never more
# than the cores; no limit (or none to read) leaves cargo's default, and a number
# someone set stays.
jobs_at() { echo "$1" > "$t/memory.max"; warm "$t/job1" bash -c 'echo "jobs=${CARGO_BUILD_JOBS:-default}"' | sed -n 's/^jobs=//p'; }
min() { [ "$1" -le "$2" ] && echo "$1" || echo "$2"; }
[ "$(jobs_at $((8 << 30)))" = "$(min 8 "$(nproc)")" ] || fail "8 GiB: 8 jobs"
[ "$(jobs_at $((1 << 30)))" = 2 ] || fail "a small limit: 2 jobs"
[ "$(jobs_at $((4096 << 30)))" = "$(nproc)" ] || fail "never more jobs than cores"
[ "$(jobs_at max)" = default ] || fail "no limit: cargo's default"
[ "$(CARGO_BUILD_JOBS=3 jobs_at $((8 << 30)))" = 3 ] || fail "a set number of jobs stays"
# The runner raises the limit while the job waits or builds: the number stays.
echo $((4 << 30)) > "$t/memory.max"
out=$(warm "$t/job1" bash -c 'echo $((6 << 30)) > "$EXP_CI_MEMORY_MAX_FILE"; echo "jobs=$CARGO_BUILD_JOBS"' | sed -n 's/^jobs=//p')
[ "$out" = "$(min 4 "$(nproc)")" ] || fail "the limit the step starts with counts: $out"
rm "$t/memory.max"
# A machine without /proc/self/cgroup (the read fails) still builds.
mkdir "$t/bin" && printf '#!/bin/sh\nexit 2\n' > "$t/bin/sed" && chmod +x "$t/bin/sed"
(unset EXP_CI_MEMORY_MAX_FILE; PATH="$t/bin:$PATH" warm "$t/job1" touch "$t/built") && [ -e "$t/built" ] || fail "no cgroup to read must not fail the job"

# Over its limit the target starts cold.
MAX=-1 warm "$t/job1" bash -c '[ ! -e "$CARGO_TARGET_DIR/lib" ]' | grep -q "starting cold" || fail "starts cold over the limit"
echo "warm-build: ok"
