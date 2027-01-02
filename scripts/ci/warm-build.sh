#!/usr/bin/env bash
# #EXP-3033: runs a CI job's cargo command so that it reuses the last run's build.
#
#   bash scripts/ci/warm-build.sh <name> <max GB> <command...>
#
# A job's checkout has a folder of its own (…/ci/jobs/<job id>). Cargo takes a
# workspace crate in another folder for another crate, so with one warm target
# every run still compiled all of ours again, and kept each run's copy until the
# target was over its limit and started cold. So the checkout is copied to ONE
# folder per <name> and the command runs there: rsync compares contents and
# leaves an equal file untouched, a changed one gets a new time, and cargo
# compiles exactly what differs from the last run (whichever branch that was).
#
# - One run at a time per <name> (flock); the target and the copy belong
#   together, so nothing else may build into that target.
# - The target starts cold above <max GB>.
# - The command sees the checkout's own git: `.git` is copied with it.
# - Cargo runs one job per GiB of the step's memory limit, not one per core
#   (#EXP-3047: 17 to 23 links at once filled 8 GiB and the kernel killed one).
#   Every desktop-touched test built on mint, 2027-01-02: 8 jobs peak at 6.4 GiB,
#   16 at 9.0, 32 above 13.5; `ui`'s tests alone are one rustc of 6.2 GiB. A warm
#   build takes as long with 8 as with 32, a cold one takes longer.
# - EXP_CI_WARM_WAITED = the seconds this job waited for the lock.
#
# Folders: ~/.cache/exp-ci/<name>-warm-target and <name>-warm-src (EXP_CI_WARM_DIR).
# Not <name>-target (#EXP-3037): branches from before this script build into that
# one straight from their checkout. Cargo names a workspace crate by its place in
# the workspace, so it then reused another branch's crate here: a check failed on
# code its commit does not have, and could as well have passed on it. A PR's CI
# runs its own commit's script, so old branches keep writing there. If what a
# target holds ever stops fitting what an older script puts there, rename both
# again. .github/runners/linux/disk-keeper.sh finds the targets by content, trims
# them, and removes one no job has written to for a week.
set -euo pipefail
name=${1:?name}
max=${2:?max GB}
shift 2
base=${EXP_CI_WARM_DIR:-$HOME/.cache/exp-ci}
root="$(git rev-parse --show-toplevel)"
src="$base/$name-warm-src"
export CARGO_TARGET_DIR="$base/$name-warm-target" CARGO_INCREMENTAL=0
# The limit the step starts with, so this is read before anything else runs: the
# runner may raise it once (crates/ci-runner/src/memory.rs) and takes that back
# when the machine fills up. No limit to read = cargo's own default.
limit_file=${EXP_CI_MEMORY_MAX_FILE:-/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup 2>/dev/null || true)/memory.max}
limit=$(cat "$limit_file" 2>/dev/null || true)
if [ -z "${CARGO_BUILD_JOBS:-}" ] && [[ "$limit" =~ ^[0-9]+$ ]]; then
  jobs=$((limit >> 30)) cores=$(nproc)
  [ "$jobs" -ge 2 ] || jobs=2
  [ "$jobs" -le "$cores" ] || jobs=$cores
  export CARGO_BUILD_JOBS=$jobs
  echo "$jobs build jobs for $((limit >> 20)) MiB"
fi
mkdir -p "$CARGO_TARGET_DIR" "$src"
exec 9>"$CARGO_TARGET_DIR.lock"
flock 9
# Again: the disk keeper may have removed it while this job waited.
mkdir -p "$CARGO_TARGET_DIR"
export EXP_CI_WARM_WAITED=$SECONDS
if [ "$(du -s --block-size=1G "$CARGO_TARGET_DIR" | cut -f1)" -gt "$max" ]; then
  echo "target over $max GB: starting cold"
  rm -rf "$CARGO_TARGET_DIR"
  mkdir -p "$CARGO_TARGET_DIR"
fi
# In use, for the disk keeper: a run with nothing to compile writes nothing.
touch "$CARGO_TARGET_DIR"
# No -t: an equal file keeps its time in the copy, a changed one gets now.
# Folders with what an install or a build left are not sources.
rsync -rlpc --delete --delete-excluded --exclude=node_modules --exclude=/apps/desktop/target "$root/" "$src/"
cd "$src"
# Without the lock's descriptor: a process a test leaves behind must not hold it.
"$@" 9>&-
