# #EXP-2883: a lane job on the SHARED cargo target builds this checkout's
# code, never another worktree's. Cargo leaves a path crate's directory out
# of its artifact hash, so the same workspace crate in two worktrees maps to
# ONE artifact in a shared target, and cargo judges it by mtime: when this
# worktree's files are older than what another worktree built last, cargo
# takes the other checkout's build as fresh (2026-12-17: `uicore-model` and
# `ede-protocol` came from other checkouts; a run that still compiles PASSES
# against the wrong code).
#
# The guard (lane.sh, every lane but light, unless --own-target):
# - one guarded job per shared target at a time (flock on
#   `<target>.lane-guard.lock`, held for the whole job; no flock = no wait;
#   a lane job inside a guarded one runs under its parent's lock);
# - the marker `<target>.lane-worktree` names the worktree whose lane job
#   built there last;
# - another worktree in the marker, no marker, or any fingerprint written
#   since the marker (a build outside the lanes) = this checkout's tracked
#   files are touched first: cargo rebuilds the workspace crates from THIS
#   checkout (registry crates stay built);
# - the marker is rewritten before the job and its mtime renewed after it;
# - #EXP-2995: nothing trims the target while a job holds that lock (cargo's own
#   locks are free between a job's steps). What the disk keeper left for that
#   reason (`<target>.trim-wanted`) this job trims before its command.
# Sourced by lane.sh; POSIX sh.

# The target's real path. The lock and both markers sit beside it, where the disk
# keeper and the app's sweep look for them: a target reached through a link is
# the same target (mint: erechner.cargo-target -> easy-bizz.cargo-target).
target_guard_real() {
  mkdir -p "$(dirname "$1")" 2>/dev/null
  if [ -d "$1" ]; then
    (CDPATH= cd -- "$1" && pwd -P)
  else
    _tg_dir=$(CDPATH= cd -- "$(dirname "$1")" 2>/dev/null && pwd -P) && echo "${_tg_dir%/}/$(basename "$1")" || echo "$1"
  fi
}

target_guard_marker() { echo "$1.lane-worktree"; }

# Why `$1` (a target) cannot be trusted for checkout `$2`, or nothing.
target_guard_stale() {
  _tg_marker=$(target_guard_marker "$1")
  if [ ! -f "$_tg_marker" ]; then
    echo "no lane job has marked it yet"
    return 0
  fi
  _tg_last=$(head -n 1 "$_tg_marker" 2>/dev/null)
  if [ "$_tg_last" != "$2" ]; then
    echo "another worktree built there last ($_tg_last)"
    return 0
  fi
  # A build outside the lanes (any worktree) since this checkout's last run.
  # Fingerprints sit at <target>[/<triple>]/<profile>/.fingerprint/<unit>/<file>.
  _tg_newer=$(find "$1" -maxdepth 5 \( -name deps -o -name build -o -name incremental -o -name examples \) -prune -o -path '*/.fingerprint/*' -type f -newer "$_tg_marker" -print 2>/dev/null | head -n 1)
  if [ -n "$_tg_newer" ]; then
    echo "it was built outside this checkout's lane runs since its last one"
    return 0
  fi
  return 1
}

# Every tracked file of checkout `$1` gets the current mtime.
target_guard_touch() {
  (cd "$1" && git ls-files -z | xargs -0 touch -c -h -- 2>/dev/null)
  return 0
}

# The trim the disk keeper left to the lanes, holding the lock (Linux: the
# keeper's own script). Never a failure.
target_guard_trim() {
  [ -e "$1.trim-wanted" ] || return 0
  _tg_keeper=${LANE_DISK_KEEPER:-$here/../../.github/runners/linux/disk-keeper.sh}
  if [ -f "$_tg_keeper" ]; then
    echo "lane.sh: trimming the shared target $1 first (over its size cap or low disk, #EXP-2995)" >&2
    CARGO_TARGET_DIR=$1 bash "$_tg_keeper" --trim-target "$1" >&2 8>&-
  fi
  rm -f "$1.trim-wanted"
  return 0
}

# Before the job: lock (fd 8, kept by the caller), trim, check, touch, mark.
target_guard_begin() {
  _tg_target=$(target_guard_real "$1")
  _tg_top=$2
  # A lane job started inside a guarded one (another lane, same target)
  # would wait for its own parent: the parent holds the lock already.
  if [ "${EXP_TARGET_GUARD_HELD:-}" = "$_tg_target" ]; then
    :
  elif command -v flock >/dev/null 2>&1 && exec 8>"$_tg_target.lane-guard.lock"; then
    if ! flock -n 8; then
      echo "lane.sh: waiting for another lane job on the shared target $_tg_target (#EXP-2883)" >&2
      flock 8
    fi
    target_guard_trim "$_tg_target"
  fi
  if _tg_why=$(target_guard_stale "$_tg_target" "$_tg_top"); then
    echo "lane.sh: the shared target $_tg_target: $_tg_why; touching this checkout's files so cargo builds its own workspace crates (#EXP-2883)" >&2
    target_guard_touch "$_tg_top"
  fi
  printf '%s\n' "$_tg_top" > "$(target_guard_marker "$_tg_target")"
  EXP_TARGET_GUARD_HELD=$_tg_target
  export EXP_TARGET_GUARD_HELD
}

# After the job: this job's own fingerprints are not "outside" builds.
target_guard_end() {
  touch "$(target_guard_marker "$(target_guard_real "$1")")" 2>/dev/null
  return 0
}
