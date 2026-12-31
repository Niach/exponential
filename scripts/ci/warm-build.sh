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
# - EXP_CI_WARM_WAITED = the seconds this job waited for the lock.
#
# Folders: ~/.cache/exp-ci/<name>-target and <name>-src (EXP_CI_WARM_DIR).
set -euo pipefail
name=${1:?name}
max=${2:?max GB}
shift 2
base=${EXP_CI_WARM_DIR:-$HOME/.cache/exp-ci}
root="$(git rev-parse --show-toplevel)"
src="$base/$name-src"
export CARGO_TARGET_DIR="$base/$name-target" CARGO_INCREMENTAL=0
mkdir -p "$CARGO_TARGET_DIR" "$src"
exec 9>"$CARGO_TARGET_DIR.lock"
flock 9
export EXP_CI_WARM_WAITED=$SECONDS
if [ "$(du -s --block-size=1G "$CARGO_TARGET_DIR" | cut -f1)" -gt "$max" ]; then
  echo "target over $max GB: starting cold"
  rm -rf "$CARGO_TARGET_DIR"
  mkdir -p "$CARGO_TARGET_DIR"
fi
# No -t: an equal file keeps its time in the copy, a changed one gets now.
# Folders with what an install or a build left are not sources.
rsync -rlpc --delete --delete-excluded --exclude=node_modules --exclude=/apps/desktop/target "$root/" "$src/"
cd "$src"
# Without the lock's descriptor: a process a test leaves behind must not hold it.
"$@" 9>&-
