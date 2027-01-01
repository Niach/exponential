#!/bin/bash
# The Mint's disk keeper: a systemd user timer (every 15 minutes,
# install-disk-keeper.sh) that keeps free disk above the minimum across every
# session, the two CI runners and the local stacks. The Linux twin of
# ../mac/disk-keeper.sh.
# 2026-11-12: free disk fell from 241 GB (11-08) to 9.5 GB: 107 GB of Docker
# build cache the weekly prune never matched, ~80 GB of per-session cargo
# targets outside their worktrees (~/.cache/<x>-target, /tmp/<x>/target-*:
# nothing removes them when the session ends), the shared CARGO_TARGET_DIR's
# debug test binaries (0.8 GB per `ui` test build) and a 43 GB runner sccache.
#
#   disk-keeper.sh            below DISK_KEEPER_TARGET_GB clean stale build output until above it
#   disk-keeper.sh --dry-run  list what a cleanup would delete, delete nothing
#   disk-keeper.sh --urgent   the disk falls fast (disk-watch.sh): only the steps that
#                             free much at once, 0a and 0d, beside a running keeper
#   disk-keeper.sh --trim-target <target>  only that shared target, by the same caps;
#                             the caller holds its `<target>.lane-guard.lock` (lane.sh)
#
# Every run, whatever the free space (the CI caps, 2026-12-13: mint fell under
# the 30 GB lane floor with 74 GB in the runner's git caches, 27 GB of them the
# pre-cutover GitHub mirror nobody fetched since 12-09, and 57 GB in one day of
# ARC's CI target):
#   0a. what ended CI jobs left (#EXP-3018): the runner's own temp entries
#      `/tmp/exp-ci-<pid>-<n>` and `/tmp/ecode-<pid>-<n>-<what>` whose process is
#      gone, unchanged for 10 minutes (2026-12-31: 6 GB of half-sent packs), and job
#      checkouts ~/.cache/exponential-ci/jobs/<id> no process works in and nothing
#      wrote to for an hour (a runner that was killed never removed them).
#   0. the CI runner's git caches (~/.cache/exponential-ci/{mirrors,ecode}/*.git)
#      nothing fetched into for DISK_KEEPER_CI_CACHE_DAYS (3); a CI job's cargo
#      target (any cargo target one or two levels under ~/.cache/*-ci/: a
#      CACHEDIR.TAG cargo wrote or a .rustc_info.json, so ~/.cache/exp-ci/
#      desktop-touched-target too) over DISK_KEEPER_CI_TARGET_GB (25), whole,
#      while no process works in it (the next job rebuilds it). The same for one
#      nothing wrote to for DISK_KEEPER_CI_TARGET_DAYS (7): a job that got a new
#      folder leaves its old one behind (#EXP-3037).
#   0c. SIZE CAPS, oldest output first (2026-12-15: 87 GB in exponential's shared
#      target, 50 GB in the CI git caches, 25 GB in exp-ci's target that the
#      `*-ci/target` glob never saw; age rules alone let each grow without bound):
#      - the CI caches together (those git caches + those CI cargo targets) at
#        DISK_KEEPER_CI_CAP_GB (50), by trimming only the CI cargo targets'
#        artifacts (below), least recently written first. A git cache is NEVER
#        removed by size (2026-12-15: the cap took the 22 GB hosted-repo cache
#        fetched 2 h before and every CI job re-cloned it); the age rule above
#        takes stale ones. Still over with nothing left to trim, it logs
#        `cap: CI caches still over cap: N GB in git caches in use`.
#        #ARC-57 (2026-12-29: the cap trimmed desktop-touched-target under the job
#        building in it): a CI target whose job holds its `<target>.lock`, or that
#        a process works in, is left out whole; each artifact goes only under that
#        lock, so a job that starts after the list was made keeps its output too.
#        Targets left that way are named in the `still over cap` line;
#      - each shared target (CARGO_TARGET_DIR, every <repos>/<org>/<repo>.cargo-target)
#        at DISK_KEEPER_SHARED_CAP_GB (45);
#      - the lanes' own targets together (EXP_OWN_TARGET_ROOT, ~/.cache/exp-targets)
#        at DISK_KEEPER_OWN_CAP_GB (40): the idle sweep (0b) leaves a running
#        session's target alone, and one grew to 28 GB (2026-12-15: the root went
#        from 18 to 33 GB in 15 minutes). A target whose marker's lane_pid still
#        runs counts as held, like a profile a build holds;
#      - under pressure (less than DISK_KEEPER_PRESSURE_GB, 45, free) the smaller
#        DISK_KEEPER_CI_PRESSURE_CAP_GB (25), DISK_KEEPER_SHARED_PRESSURE_CAP_GB (25)
#        and DISK_KEEPER_OWN_PRESSURE_CAP_GB (20).
#      A cargo artifact is one unit of a profile's `deps/` or `examples/`, a
#      `build/` unit (`<crate>-<hash>/` or `<crate>/<hash>/`) or an `incremental/`
#      session, aged by its newest file; none written in the last
#      DISK_KEEPER_CAP_MIN_AGE_MIN (30) minutes goes, no profile is touched while a
#      build holds its .cargo-lock/.cargo-build-lock/.cargo-artifact-lock.
#      #EXP-2995 (2026-12-29: three lane runs lost crates their next step needed):
#      cargo's locks are free while a job's tests run and between two of its cargo
#      commands. A lane job holds its target's `<target>.lane-guard.lock` for its
#      whole run (scripts/lanes/target-guard.sh), so a shared target is trimmed only
#      under that lock, artifact by artifact: a lane job that starts meanwhile waits
#      for one removal and keeps the rest. A target left that way gets the marker
#      `<target>.trim-wanted`, and the next lane job on it trims it (--trim-target)
#      before its command, holding the lock: back-to-back jobs never starve the cap.
#   0b. the lanes' own targets (`lane.sh --own-target`, ~/.cache/exp-targets/<hash>):
#      `own-target.sh sweep` removes each one whose session ended or that sat idle
#      for EXP_OWN_TARGET_IDLE_HOURS (4), never while a lane run works in its
#      worktree (scripts/lanes/own-target.sh). 2026-12-15: per-worktree targets
#      of 6-30 GB each took mint under the 30 GB floor. The keeper is a timer of
#      its own: it never takes a lane slot, asks the lane queue or starts a session,
#      so the floor that refuses those never refuses it.
#   0d. PRESSURE SWEEP (2026-12-15: mint fell from 76 to 55 GB free in 30 minutes,
#      on its way to the 30 GB floor): below DISK_KEEPER_PRESSURE_SWEEP_GB (80) free,
#      whole build targets go, the one whose newest file is oldest first, until
#      DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB (100) is free or none is left. Candidates
#      (cargo targets only: a CACHEDIR.TAG cargo wrote, .rustc_info.json or an own
#      target's marker): every own target `~/.cache/exp-targets/<16 hex>`, every
#      worktree's `<repos>/*/*.worktrees/*/apps/desktop/target` and `…/*/target`, and
#      every cargo target inside `~/.cache/exp-<8 hex>[-…]` (session rigs), whatever
#      its name, up to four levels down (#EXP-3018: 99 GB sat in one session's
#      `<name>-target` dirs that the old `/target` rule never saw). LIVE, never touched: its
#      marker's lane_pid runs; a process has its cwd or an open fd in it; a
#      process's CARGO_TARGET_DIR names it (or a dir in it); a build holds one of
#      its profile locks; anything in it was written in the last
#      DISK_KEEPER_PRESSURE_SWEEP_FRESH_MIN (30) minutes. Each goes to `.gone-*`
#      beside it first, then rm; logged with its size and owner. Never source, the
#      shared `*.cargo-target` (the caps own those), Docker or anything else.
# Deletes ONLY regenerable build output, each step only while free space is still low:
#   1. Docker build cache above 20 GB, dangling images, then ANONYMOUS volumes
#      (64-hex names) no container uses, created over an hour ago (#EXP-2570: 702
#      of them held 111 GB on 2026-12-07); never a named volume, never a container
#   2. scratch cargo targets OUTSIDE any worktree (a dir whose CACHEDIR.TAG cargo wrote,
#      in ~/.cache, /tmp or one level below either): whole, when nothing
#      wrote to it for two days and no process has it open or as its cwd;
#      then (#EXP-2570) whole session dirs `~/.cache/exp-<8 hex>[-…]` of sessions
#      that look ended: nothing written for 7 days, no process has it open or as
#      its cwd, no running process carries that session (EXP_MCP_SESSION_ID), no
#      session manifest and no `exp-session-<id>` worktree of it is left. The
#      daemon's teardown removes an ended session's cargo targets there; the rest
#      (rig scripts, logs, captures) was never cleaned: 323 dirs on 2026-12-07.
#      Any other name under ~/.cache (exp-2069, exp-GEN-6…) is left alone.
#   3. cargo `deps` files (every profile) and `incremental/` dirs older than a day,
#      and (cargo's per-unit build-dir layout, `build/<crate>/<hash>/`, where a
#      newer toolchain keeps what `deps` held) every hash dir of a crate past its
#      newest DISK_KEEPER_BUILD_KEEP (2) that nothing touched for
#      DISK_KEEPER_BUILD_HASH_MIN (120) minutes: the remaining scratch targets,
#      idle worktrees' `target*` dirs, then the shared targets, CARGO_TARGET_DIR and
#      every `<repos>/<org>/<repo>.cargo-target` (a profile only while no build
#      holds its `.cargo-lock`). 2026-12-14: arc's and erechner's shared targets
#      grew by 74 + 59 GB in a day, all of it in `build/<crate>/<hash>/` (one
#      hash per worktree and feature set; arc-mobile-ffi alone 17 GB), which the
#      deps-only clean never saw, and only Niach/exponential's target was known.
#   4. the CI runners' work dirs (`/tmp/runner-N/work/**/target`): deps files older
#      than a day and `incremental/`, only while the runner runs no job (their
#      job hooks, job-cleanup.sh, empty both between jobs)
#   5. Gradle: build-cache entries older than a day, idle worktrees' Android `build/` dirs
#   6. /tmp scratch: the user's top-level /tmp entries nothing wrote to for a day
#      and no process has open (capture stacks, test dirs, logs)
#   7. idle worktrees' `node_modules`
#   8. lane AVDs (`exp*`, never another AVD) nothing wrote to for two days and no
#      emulator runs, then cargo git checkouts unused for three days
# NEVER swept: ~/.local/share (XDG_DATA_HOME). eDE keeps app wrappers' profiles
# there (arcos/wrapper-homes/<sha256(key)>: an app's login, kept
# across spaces and restarts; docs/spec/app-wrappers.md 17.2); only the wrapper's
# uninstall deletes one.
# A worktree is LIVE (never touched) when it is locked, holds a `.git` index.lock,
# is some process's cwd, has a file written in the last day (build output aside),
# or has anything uncommitted. Inside an idle worktree only git-ignored paths go.
#
# Log: ~/.local/state/exponential/disk-keeper.log (every removal). Warnings go to
# that log AND, at most once an hour, one desktop notification (notify-send).
# Env: DISK_KEEPER_TARGET_GB (80: clean until this much is free), DISK_KEEPER_MIN_GB
# (60: warn below it after cleaning), DISK_KEEPER_REPOS (~/Exponential/repos),
# DISK_KEEPER_RUNNERS (exp-runners-runner-1-1 exp-runners-runner-2-1), CARGO_TARGET_DIR
# (default: <repos>/Niach/exponential.cargo-target when it exists), DISK_KEEPER_TMP
# (/tmp), DISK_KEEPER_SESSION_DAYS (7), EXP_SESSION_MANIFEST_DIR (the manifests),
# DISK_KEEPER_CI_CACHE_DAYS (3), DISK_KEEPER_CI_TARGET_DAYS (7), DISK_KEEPER_CI_TARGET_GB (25), DISK_KEEPER_CI_CAP_GB (50),
# DISK_KEEPER_SHARED_CAP_GB (45), DISK_KEEPER_PRESSURE_GB (45), DISK_KEEPER_CI_PRESSURE_CAP_GB (25),
# DISK_KEEPER_SHARED_PRESSURE_CAP_GB (25), DISK_KEEPER_OWN_CAP_GB (40), DISK_KEEPER_OWN_PRESSURE_CAP_GB (20),
# DISK_KEEPER_CAP_MIN_AGE_MIN (30), DISK_KEEPER_PRESSURE_SWEEP_GB (80),
# DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB (100), DISK_KEEPER_PRESSURE_SWEEP_FRESH_MIN (30) (caps in GB, decimals
# allowed), EXP_OWN_TARGET_IDLE_HOURS (4),
# EXP_OWN_TARGET_ROOT (~/.cache/exp-targets), EXP_LANE_LOCK_ROOT (/tmp: the lane locks).
set -uo pipefail

TARGET_GB="${DISK_KEEPER_TARGET_GB:-80}"
MIN_GB="${DISK_KEEPER_MIN_GB:-60}"
REPOS="${DISK_KEEPER_REPOS:-$HOME/Exponential/repos}"
RUNNERS="${DISK_KEEPER_RUNNERS:-exp-runners-runner-1-1 exp-runners-runner-2-1}"
SHARED_TARGET="${CARGO_TARGET_DIR:-$REPOS/Niach/exponential.cargo-target}"
TMP_ROOT="${DISK_KEEPER_TMP:-/tmp}"
SESSION_DAYS="${DISK_KEEPER_SESSION_DAYS:-7}"
CI_CACHE_DAYS="${DISK_KEEPER_CI_CACHE_DAYS:-3}"
CI_TARGET_DAYS="${DISK_KEEPER_CI_TARGET_DAYS:-7}"
CI_TARGET_GB="${DISK_KEEPER_CI_TARGET_GB:-25}"
BUILD_KEEP="${DISK_KEEPER_BUILD_KEEP:-2}"
BUILD_HASH_MIN="${DISK_KEEPER_BUILD_HASH_MIN:-120}"
CI_CAP_GB="${DISK_KEEPER_CI_CAP_GB:-50}"
SHARED_CAP_GB="${DISK_KEEPER_SHARED_CAP_GB:-45}"
PRESSURE_GB="${DISK_KEEPER_PRESSURE_GB:-45}"
CI_PRESSURE_CAP_GB="${DISK_KEEPER_CI_PRESSURE_CAP_GB:-25}"
SHARED_PRESSURE_CAP_GB="${DISK_KEEPER_SHARED_PRESSURE_CAP_GB:-25}"
OWN_CAP_GB="${DISK_KEEPER_OWN_CAP_GB:-40}"
OWN_PRESSURE_CAP_GB="${DISK_KEEPER_OWN_PRESSURE_CAP_GB:-20}"
SWEEP_GB="${DISK_KEEPER_PRESSURE_SWEEP_GB:-80}"
SWEEP_UNTIL_GB="${DISK_KEEPER_PRESSURE_SWEEP_UNTIL_GB:-100}"
SWEEP_FRESH_MIN="${DISK_KEEPER_PRESSURE_SWEEP_FRESH_MIN:-30}"
OWN_ROOT="${EXP_OWN_TARGET_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/exp-targets}"
CAP_MIN_AGE_MIN="${DISK_KEEPER_CAP_MIN_AGE_MIN:-30}"
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/exponential"
LOG="$LOG_DIR/disk-keeper.log"
ME="$(id -un)"
MODE=clean
TRIM=""
URGENT=""
case "${1:-}" in
  "") ;;
  --dry-run) MODE=dry-run ;;
  --urgent) URGENT=1 ;;
  --trim-target)
    TRIM="$(realpath -- "${2:-}" 2>/dev/null)"
    [ -d "$TRIM" ] || { echo "usage: $0 --trim-target <target>" >&2; exit 2; } ;;
  -h|--help) sed -n '2,/^set -uo/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "usage: $0 [--dry-run | --urgent | --trim-target <target>]" >&2; exit 2 ;;
esac
[ "$(uname -s)" = "Linux" ] || { echo "disk-keeper: Linux only" >&2; exit 0; }

mkdir -p "$LOG_DIR"
# One run at a time: a slow du on a full disk must not stack up runs. (A lane
# job's trim has its target's own lock: the running keeper leaves that target.)
# (An urgent run has its own: the timer's may be minutes into a du.)
LOCK="$LOG_DIR/disk-keeper${URGENT:+-urgent}.lock"
if [ -z "$TRIM" ]; then
  if ! mkdir "$LOCK" 2>/dev/null; then
    if [ -n "$(find "$LOCK" -maxdepth 0 -mmin +60 2>/dev/null)" ]; then rm -rf "$LOCK"; mkdir "$LOCK"; else exit 0; fi
  fi
  trap 'rm -rf "$LOCK"' EXIT
fi

log() {
  local line
  line="$(date '+%Y-%m-%d %H:%M:%S') $*"
  if [ "$MODE" = "dry-run" ]; then echo "$line"; else echo "$line" >> "$LOG"; fi
}
warn() {
  log "WARN $1"
  [ "$MODE" = "dry-run" ] && return 0
  local stamp="$LOG_DIR/disk-keeper.warned${3:+.$3}"
  if [ -z "$(find "$stamp" -maxdepth 0 -mmin -60 2>/dev/null)" ]; then
    touch "$stamp"
    notify-send -u critical "${2:-Disk low}" "$1" >/dev/null 2>&1 || true
  fi
}

# #EXP-2352: the background slices must be capped, or one runaway (a CI
# gradle, an agent's rig) takes the whole machine: 2026-12-03 08:31 UTC mint
# ran out of memory everywhere with expci.slice still at `max` (its unit was
# installed before the caps; README "Desktop first" has the install line).
uncapped_slices() {
  local dir name
  for dir in /sys/fs/cgroup/expci.slice "/sys/fs/cgroup/user.slice/user-$(id -u).slice/user@$(id -u).service/expbg.slice"; do
    [ -r "$dir/memory.max" ] || continue
    name="$(basename "$dir")"
    [ "$(cat "$dir/memory.max")" = max ] && [ "$(cat "$dir/memory.high")" = max ] && printf '%s ' "$name"
  done
}

free_gb() { df -Pk "$HOME" | awk 'NR == 2 { printf "%d", $4 / 1048576 }'; }
low() { [ "$MODE" = "dry-run" ] || [ "$(free_gb)" -lt "$TARGET_GB" ]; }
kb_of() { du -sk "$@" 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }'; }
human() { awk -v k="$1" 'BEGIN { if (k >= 1048576) printf "%.1f GB", k / 1048576; else printf "%d MB", k / 1024 }'; }

# Delete whole paths (dirs or files).
remove() {
  local path kb
  for path in "$@"; do
    [ -e "$path" ] || continue
    kb="$(kb_of "$path")"
    if [ "$MODE" = "dry-run" ]; then log "would delete $(human "$kb") $path"; else rm -rf "$path" && log "deleted $(human "$kb") $path"; fi
  done
}
# Delete the files under $1 older than a day (one log line for the lot).
remove_old_files() {
  local dir="$1" kb
  [ -d "$dir" ] || return 0
  kb="$(find "$dir" -type f -mtime +0 -printf '%k\n' 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }')"
  [ "${kb:-0}" -gt 1024 ] || return 0
  if [ "$MODE" = "dry-run" ]; then log "would delete $(human "$kb") of files older than a day in $dir"; else
    find "$dir" -type f -mtime +0 -delete 2>/dev/null
    log "deleted $(human "$kb") of files older than a day in $dir"
  fi
}
# A build holds this profile: any process has its .cargo-lock open.
# (newer cargo also takes .cargo-build-lock / .cargo-artifact-lock).
building() {
  local l
  for l in "$1/.cargo-lock" "$1/.cargo-build-lock" "$1/.cargo-artifact-lock"; do
    [ -e "$l" ] && fuser -s "$l" 2>/dev/null && return 0
  done
  return 1
}
# cargo's per-unit layout (`build/<crate>/<16 hex>/`): per crate, the hash dirs
# past the newest BUILD_KEEP that nothing touched for BUILD_HASH_MIN minutes.
clean_build_hashes() {
  local b="$1" c h kb n
  [ -d "$b" ] || return 0
  while IFS= read -r -d '' c; do
    n=0
    while IFS= read -r h; do
      n=$((n + 1))
      [ "$n" -le "$BUILD_KEEP" ] && continue
      [ -n "$(find "$h" -mmin -"$BUILD_HASH_MIN" -print -quit 2>/dev/null)" ] && continue
      remove "$h"
    done < <(find "$c" -mindepth 1 -maxdepth 1 -type d -regextype posix-extended -regex '.*/[0-9a-f]{16}' -printf '%T@ %p\n' 2>/dev/null | sort -rn | cut -d' ' -f2-)
  done < <(find "$b" -mindepth 1 -maxdepth 1 -type d -print0 2>/dev/null)
}
# The stale part of one cargo target dir: every profile's (debug, release,
# <triple>/<profile>) deps files and incremental dirs older than a day,
# skipping a profile while a build holds its .cargo-lock.
clean_cargo_target() {
  local t="$1" p sub
  [ -d "$t" ] || return 0
  # A profile: a dir holding `deps` (the classic layout) or `.cargo-lock` (the
  # per-unit layout has no `deps` at the profile level).
  while IFS= read -r -d '' p; do
    if building "$p"; then log "skipped $p: a build holds its .cargo-lock"; continue; fi
    remove_old_files "$p/deps"
    clean_build_hashes "$p/build"
    [ -d "$p/incremental" ] || continue
    while IFS= read -r -d '' sub; do remove "$sub"; done \
      < <(find "$p/incremental" -mindepth 1 -maxdepth 1 -mtime +0 -print0 2>/dev/null)
    low || return 0
  done < <(find "$t" -mindepth 2 -maxdepth 3 \( -type d -name deps -o -type f -name .cargo-lock \) -printf '%h\0' 2>/dev/null | sort -zu)
}

# 0. The CI caps, every run (see the header): nothing else bounds what CI jobs
# leave behind, and a cache that grows by a job a day never goes stale.
# Anything under $1 is some process's cwd or open file (checked per path, before
# the full OPEN scan below exists).
# #EXP-2377: also a process RUNNING a program from it (a cargo test binary:
# no cwd or open fd there), and a job's own `<dir>.lock` held open (a CI job
# flocks it for its whole length, between its test binaries too).
busy_now() {
  local p
  [ -e "$1.lock" ] && fuser -s "$1.lock" 2>/dev/null && return 0
  [ -e "$1.lane-guard.lock" ] && fuser -s "$1.lane-guard.lock" 2>/dev/null && return 0
  for p in /proc/[0-9]*; do
    case "$(readlink "$p/cwd" 2>/dev/null)/" in "$1"/*) return 0 ;; esac
    case "$(readlink "$p/exe" 2>/dev/null)" in "$1"/*) return 0 ;; esac
    ls -l "$p/fd" 2>/dev/null | grep -qF -- " -> $1/" && return 0
  done
  return 1
}
# with_job_lock <target> <command…>: runs it while holding the job's own
# `<target>.lock` (the lock busy_now looks at), 75 and nothing run when a job
# holds it. A job that comes meanwhile waits for the command. No lock file = no
# job ever took one: the command just runs. (#ARC-57)
# #EXP-2995: the same for `<target>.lane-guard.lock`, a lane job's; under
# --trim-target the caller holds it already.
with_job_lock() {
  local t="$1"
  shift
  [ -e "$t.lock" ] || { with_lane_lock "$t" "$@"; return; }
  ( flock -n 9 || exit 75; with_lane_lock "$t" "$@" ) 9<"$t.lock"
}
with_lane_lock() {
  local t="$1"
  shift
  if [ "$t" = "$TRIM" ] || [ ! -e "$t.lane-guard.lock" ]; then "$@"; return; fi
  ( flock -n 7 || exit 75; "$@" ) 7<"$t.lane-guard.lock"
}
# A shared target a lane job works in: left alone, the next lane job on it trims
# it before its command (target-guard.sh reads the marker).
leave_to_lane() {
  log "$1: skipped $2: a lane job works in it; the next one trims it first"
  [ "$MODE" = dry-run ] || : > "$2.trim-wanted"
}
# The CI jobs' cargo targets: a dir one or two levels under ~/.cache/*-ci/
# holding a CACHEDIR.TAG cargo wrote or cargo's .rustc_info.json (exp-ci's
# desktop-touched-target has no tag), NUL-separated.
ci_targets() {
  local ci f
  for ci in "$HOME"/.cache/*-ci; do
    [ -d "$ci" ] && [ ! -L "$ci" ] || continue
    while IFS= read -r -d '' f; do
      case "$f" in */CACHEDIR.TAG) grep -qs 'created by cargo' "$f" || continue ;; esac
      printf '%s\0' "${f%/*}"
    done < <(find "$ci" -mindepth 2 -maxdepth 3 -type f \( -name CACHEDIR.TAG -o -name .rustc_info.json \) -user "$ME" -print0 2>/dev/null)
  done | sort -zu
}
ci_caps() {
  local d kb recent
  while IFS= read -r -d '' d; do
    find "$d" -mtime -"$CI_CACHE_DAYS" -print -quit 2>/dev/null | grep -q . && continue
    busy_now "$d" && continue
    remove "$d"
  done < <(find "$HOME/.cache/exponential-ci/mirrors" "$HOME/.cache/exponential-ci/ecode" -mindepth 1 -maxdepth 1 -type d -name '*.git' -user "$ME" -print0 2>/dev/null)
  while IFS= read -r -d '' d; do
    kb="$(kb_of "$d")"
    if [ "$kb" -le $((CI_TARGET_GB * 1048576)) ]; then
      # A search that failed found nothing out: the target stays.
      recent="$(find "$d" -mtime -"$CI_TARGET_DAYS" -print -quit 2>/dev/null)" || continue
      [ -z "$recent" ] || continue
    fi
    if busy_now "$d"; then log "skipped CI target $d ($(human "$kb")): a job works in it"; continue; fi
    with_job_lock "$d" remove "$d"
    [ $? -eq 75 ] && log "skipped CI target $d ($(human "$kb")): a job works in it"
  done < <(ci_targets)
}
# 0a. What ended CI jobs left (see the header).
ci_leftovers() {
  local e n pid
  while IFS= read -r -d '' e; do
    n="${e##*/}"
    [[ "$n" =~ ^exp-ci-([0-9]+)-[0-9]+$ || "$n" =~ ^ecode-([0-9]+)-[0-9]+-.+$ ]] || continue
    pid="${BASH_REMATCH[1]}"
    [ -d "/proc/$pid" ] && continue
    remove "$e"
  done < <(find "$TMP_ROOT" -mindepth 1 -maxdepth 1 -user "$ME" \( -name 'exp-ci-*' -o -name 'ecode-*' \) -mmin +10 -print0 2>/dev/null)
  while IFS= read -r -d '' e; do
    [ -n "$(find "$e" -mmin -60 -print -quit 2>/dev/null)" ] && continue
    busy_now "$e" && continue
    remove "$e"
  done < <(find "$HOME/.cache/exponential-ci/jobs" -mindepth 1 -maxdepth 1 -type d -user "$ME" -print0 2>/dev/null)
}

# 0b. The lanes' own targets, every run (see the header). The installed copy
# sits beside this script; a run from the checkout finds the repo's.
own_target_script() {
  local d
  d="$(cd "$(dirname "$0")" && pwd)"
  for f in "$d/own-target.sh" "$d/../../../scripts/lanes/own-target.sh"; do
    [ -f "$f" ] && { echo "$f"; return 0; }
  done
  return 1
}
own_sweep() {
  local ot line
  if ot="$(own_target_script)"; then
    while IFS= read -r line; do
      case "$line" in "own-target: keeps "*) [ "$MODE" = "dry-run" ] && log "$line" ;; "") ;; *) log "$line" ;; esac
    done < <(sh "$ot" sweep $([ "$MODE" = "dry-run" ] && echo --dry-run) 2>&1)
  else
    log "WARN own-target.sh not found beside $0: own targets not swept (re-run install-disk-keeper.sh)"
  fi
}

# 0c. The size caps (see the header), every run, oldest output first.
gb_kb() { awk -v g="$1" 'BEGIN { printf "%d", g * 1048576 }'; }
# A cargo target's profiles (classic `deps` or the per-unit layout's lock), NUL-separated.
profiles_of() {
  find "$1" -mindepth 2 -maxdepth 3 \( -type d -name deps -o -type f -name .cargo-lock \) -printf '%h\0' 2>/dev/null | sort -zu
}
# One line per artifact of <target>'s free profiles: "<newest mtime>\t<kb>\t<target>\t<path>",
# nothing written in the last CAP_MIN_AGE_MIN minutes, no profile a build holds.
cargo_units() {
  local t="$1" p cutoff
  cutoff=$(( $(date +%s) - CAP_MIN_AGE_MIN * 60 ))
  while IFS= read -r -d '' p; do
    if building "$p"; then log "cap: skipped $p: a build holds its lock" >&2; continue; fi
    find "$p/deps" "$p/examples" "$p/build" "$p/incremental" -type f -printf '%T@\t%k\t%p\n' 2>/dev/null \
      | awk -F'\t' -v p="$p" -v target="$t" -v cutoff="$cutoff" '
        {
          rel = substr($3, length(p) + 2); n = split(rel, a, "/"); u = ""
          if (n < 2) next
          if (a[1] == "build" && n >= 4 && a[3] ~ /^[0-9a-f]{16}$/) u = p "/build/" a[2] "/" a[3]
          else u = p "/" a[1] "/" a[2]
          if (!(u in t) || $1 > t[u]) t[u] = $1
          k[u] += $2
        }
        END { for (u in t) if (t[u] < cutoff) printf "%d\t%d\t%s\t%s\n", t[u], k[u], target, u }'
  done < <(profiles_of "$t")
}
# The own targets' artifacts (cargo_units), none of a target whose marker's
# lane_pid still runs (a lane run works in it: held, like a build's lock).
own_units() {
  local t lp st
  while IFS= read -r -d '' t; do
    lp="$(sed -n 's/^lane_pid=//p' "$t/exp-target" 2>/dev/null | head -n 1)"
    case "$lp" in '' | - | *[!0-9]*) ;; *)
      st="$(ps -o stat= -p "$lp" 2>/dev/null)"
      case "$st" in '' | Z*) ;; *) log "cap: skipped $t: its lane run (pid $lp) works in it" >&2; continue ;; esac ;;
    esac
    cargo_units "$t"
  done < <(find "$OWN_ROOT" -mindepth 1 -maxdepth 1 -type d -regextype posix-extended -regex '.*/[0-9a-f]{16}' -print0 2>/dev/null)
}
# The CI targets the size cap leaves to their jobs this run, newline-separated.
CI_HELD=""
ci_held() { case $'\n'"$CI_HELD" in *$'\n'"$1"$'\n'*) return 0 ;; esac; return 1; }
hold_ci() { CI_HELD="$CI_HELD$1"$'\n'; log "cap: skipped CI target $1: a job works in it"; }
# cap_pool <label> <cap kb> <total kb> [<still over: what holds the rest> [ci]]:
# removes the units on stdin, oldest first, until the total is under the cap;
# still over with nothing left to trim = said (with the 4th argument).
# `ci` / `shared`: each unit goes under its target's job lock; a target whose job
# holds it by now (the list is older) is left for the next run / the lane job.
cap_pool() {
  local label="$1" cap="$2" total="$3" rest="${4:-}" ci="${5:-}" ts kb t path n=0 freed=0
  if [ "$total" -le "$cap" ]; then return 0; fi
  log "cap: $label $(human "$total") over $(human "$cap"): oldest output first"
  while IFS=$'\t' read -r ts kb t path; do
    [ "$total" -le "$cap" ] && break
    [ -e "$path" ] || continue
    if [ "$ci" = shared ]; then
      with_job_lock "$t" remove "$path"
      if [ $? -eq 75 ]; then leave_to_lane cap "$t"; rest="a lane job works in it"; break; fi
    elif [ -n "$ci" ]; then
      ci_held "$t" && continue
      with_job_lock "$t" remove "$path"
      if [ $? -eq 75 ]; then hold_ci "$t"; continue; fi
    else
      remove "$path"
    fi
    total=$((total - kb)); freed=$((freed + kb)); n=$((n + 1))
  done < <(sort -n)
  log "cap: $label $([ "$MODE" = dry-run ] && echo "would free" || echo freed) $(human "$freed") in $n artifacts, now $(human "$total")"
  if [ "$ci" = ci ] && [ -n "$CI_HELD" ]; then
    rest="${rest:+$rest; }targets in use, left for the next run: $(printf '%s' "$CI_HELD" | paste -sd ' ')"
  fi
  [ "$total" -gt "$cap" ] && log "cap: $label still over cap${rest:+: $rest}"
  return 0
}
size_caps() {
  local ci_cap shared_cap own_cap free t total
  free="$(free_gb)"
  ci_cap="$(gb_kb "$CI_CAP_GB")"; shared_cap="$(gb_kb "$SHARED_CAP_GB")"; own_cap="$(gb_kb "$OWN_CAP_GB")"
  if [ "$free" -lt "$PRESSURE_GB" ]; then
    ci_cap="$(gb_kb "$CI_PRESSURE_CAP_GB")"; shared_cap="$(gb_kb "$SHARED_PRESSURE_CAP_GB")"; own_cap="$(gb_kb "$OWN_PRESSURE_CAP_GB")"
    log "cap: ${free} GB free, under ${PRESSURE_GB} GB: pressure caps"
  fi
  if [ -n "$TRIM" ]; then cap_shared "$TRIM" "$shared_cap"; return; fi
  # The CI caches, one pool.
  local -a pool=()
  while IFS= read -r -d '' t; do pool+=("$t"); done < <(
    find "$HOME/.cache/exponential-ci/mirrors" "$HOME/.cache/exponential-ci/ecode" -mindepth 1 -maxdepth 1 -type d -name '*.git' -user "$ME" -print0 2>/dev/null
    ci_targets)
  if [ "${#pool[@]}" -gt 0 ]; then
    total="$(kb_of "${pool[@]}")"
    if [ "$total" -gt "$ci_cap" ]; then
      # Only the CI cargo targets' artifacts: a git cache is never removed by
      # size (2026-12-15: the cap took the 22 GB hosted-repo cache fetched 2 h
      # before, every job re-cloned it); the age rule (step 0) takes stale ones.
      local git_kb=0
      [ -d "$HOME/.cache/exponential-ci" ] && git_kb="$(find "$HOME/.cache/exponential-ci/mirrors" "$HOME/.cache/exponential-ci/ecode" -mindepth 1 -maxdepth 1 -type d -name '*.git' -user "$ME" -print0 2>/dev/null | xargs -0 -r du -sk 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }')"
      # Not cargo's lock alone (cargo_units): it is free between two cargo
      # commands of one job, the job's own `<target>.lock` is not (#ARC-57).
      local -a free_targets=()
      while IFS= read -r -d '' t; do
        if busy_now "$t"; then hold_ci "$t"; else free_targets+=("$t"); fi
      done < <(ci_targets)
      for t in ${free_targets[@]+"${free_targets[@]}"}; do cargo_units "$t"; done \
        | cap_pool "CI caches" "$ci_cap" "$total" "$(human "${git_kb:-0}") in git caches in use" ci
    fi
  fi
  # The lanes' own targets, one pool; a target its lane.sh works in is held.
  if [ -d "$OWN_ROOT" ]; then
    total="$(kb_of "$OWN_ROOT")"
    [ "$total" -gt "$own_cap" ] && own_units | cap_pool "own targets ($OWN_ROOT)" "$own_cap" "$total"
  fi
  # Each shared target on its own, once: CARGO_TARGET_DIR is often one of the
  # repo targets (a second du + scan of 87 GB = a minute for nothing).
  local seen=$'\n' real
  for t in "$SHARED_TARGET" "$REPOS"/*/*.cargo-target; do
    [ -d "$t" ] || continue
    real="$(realpath -- "$t" 2>/dev/null || printf '%s' "$t")"
    case "$seen" in *$'\n'"$real"$'\n'*) continue ;; esac
    seen="$seen$real"$'\n'
    cap_shared "$real" "$shared_cap"
  done
}
# One shared target under its cap; one a lane job works in is left to the next.
cap_shared() {
  local t="$1" cap="$2" total
  [ "$MODE" = dry-run ] || rm -f "$t.trim-wanted"
  total="$(kb_of "$t")"
  [ "$total" -gt "$cap" ] || return 0
  with_job_lock "$t" true
  if [ $? -eq 75 ]; then leave_to_lane cap "$t"; return 0; fi
  cargo_units "$t" | cap_pool "$t" "$cap" "$total" "" shared
}
# 0d. The pressure sweep (see the header): whole build targets, oldest first.
# Is some entry of the newline list <list> <path> itself or below it?
listed_under() { printf '%s\n' "$2" | awk -v p="$1" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }'; }
is_cargo_target() {
  grep -qs 'created by cargo' "$1/CACHEDIR.TAG" || [ -f "$1/.rustc_info.json" ] || [ -f "$1/exp-target" ]
}
pressure_candidates() {
  local d n
  for d in "$OWN_ROOT"/*; do
    n="${d##*/}"; [[ "$n" =~ ^[0-9a-f]{16}$ ]] && [ -d "$d" ] && printf '%s\n' "$d"
  done
  for d in "$REPOS"/*/*.worktrees/*/apps/desktop/target "$REPOS"/*/*.worktrees/*/target; do
    [ -d "$d" ] && [ ! -L "$d" ] && printf '%s\n' "$d"
  done
  for d in "$HOME"/.cache/exp-*; do
    n="${d##*/}"
    [[ "$n" =~ ^exp-[0-9a-f]{8}(-.*)?$ ]] && [ -d "$d" ] && [ ! -L "$d" ] && rig_targets "$d"
  done
}
# The cargo targets inside a session rig, by content; only the outermost of
# nested ones (<target>/<triple> has a tag of its own), and only what holds
# nothing but build output (only_build_output).
# Cargo tags only a dir it made itself; `.rustc_info.json` it writes into any dir
# CARGO_TARGET_DIR names, so that alone counts only for one called target. And no
# checkout or package in it (our own tests unpack crates there), no file of someone else's beside cargo's.
only_build_output() {
  local n="${1##*/}"
  case "$n" in target | target-* | *-target) ;; *) grep -qs 'created by cargo' "$1/CACHEDIR.TAG" || return 1 ;; esac
  [ -z "$(find "$1" -xdev -mindepth 1 -maxdepth 1 ! -type d ! -name CACHEDIR.TAG ! -name '.rustc_info.json' ! -name '.future-incompat-report.json' ! -name exp-target -print -quit 2>/dev/null)" ] || return 1
  [ -z "$(find "$1" -xdev -mindepth 1 -maxdepth 4 \( -name deps -o -name build -o -name incremental -o -name .fingerprint -o -name package -o -name doc -o -name trybuild -o -name etalk-wakeword-fixtures \) -prune \
    -o \( -name .git -o -name Cargo.toml \) -print -quit 2>/dev/null)" ]
}
rig_targets() {
  local t k
  local -a kept=()
  while IFS= read -r t; do
    for k in ${kept[@]+"${kept[@]}"}; do case "$t" in "$k"/*) continue 2 ;; esac; done
    is_cargo_target "$t" || continue
    # One that stays keeps its triples too: what guards it names it, not them.
    kept+=("$t")
    only_build_output "$t" && printf '%s\n' "$t"
  done < <(find "$1" -xdev -mindepth 2 -maxdepth 5 \( -type d \( -name node_modules -o -name .git -o -name deps -o -name build -o -name incremental \) -prune \) \
    -o -type f \( -name CACHEDIR.TAG -o -name .rustc_info.json \) -printf '%h\n' 2>/dev/null | LC_ALL=C sort -u)
}
target_owner() {
  local t="$1" o s
  if [ -f "$t/exp-target" ]; then
    o="$(sed -n 's/^owner=//p' "$t/exp-target" | head -n 1)"; s="$(sed -n 's/^session=//p' "$t/exp-target" | head -n 1)"
    printf 'own target of %s (owner %s, session %s)' "$(sed -n 's/^worktree=//p' "$t/exp-target" | head -n 1)" "${o:--}" "${s:--}"
  else
    case "$t" in
      "$HOME"/.cache/exp-*) o="${t#"$HOME"/.cache/}"; printf 'session rig %s' "${o%%/*}" ;;
      *) o="${t%/target}"; o="${o%/apps/desktop}"; printf 'worktree %s' "${o##*/}" ;;
    esac
  fi
}
pressure_sweep() {
  local free_kb sweep_kb until_kb t lp st newest kb fresh_cut g p live
  free_kb="${DISK_KEEPER_TEST_FREE_KB:-$(df -Pk "$HOME" | awk 'NR == 2 { print $4 }')}"
  sweep_kb="$(gb_kb "$SWEEP_GB")"; until_kb="$(gb_kb "$SWEEP_UNTIL_GB")"
  [ "$free_kb" -lt "$sweep_kb" ] || return 0
  log "pressure sweep: $(human "$free_kb") free, under $(human "$sweep_kb"): whole targets, oldest first, until $(human "$until_kb")"
  # Every process's cwd, program and open files, and every CARGO_TARGET_DIR, once.
  local open envs
  open="$(for p in /proc/[0-9]*; do readlink "$p/cwd" "$p/exe" 2>/dev/null; ls -l "$p/fd" 2>/dev/null | sed -n 's/.* -> \(\/.*\)/\1/p'; done | sort -u)"
  envs="$(for p in /proc/[0-9]*; do { tr '\0' '\n' < "$p/environ"; } 2>/dev/null | sed -n 's/^CARGO_TARGET_DIR=//p'; done | sort -u)"
  fresh_cut=$(( $(date +%s) - SWEEP_FRESH_MIN * 60 ))
  local -a list=()
  while IFS= read -r t; do
    [ -n "$t" ] || continue
    case "$t" in *.cargo-target | *.cargo-target/*) continue ;; esac
    [ "$t" = "$SHARED_TARGET" ] && continue
    is_cargo_target "$t" || continue
    live=""
    lp="$(sed -n 's/^lane_pid=//p' "$t/exp-target" 2>/dev/null | head -n 1)"
    case "$lp" in '' | - | *[!0-9]*) ;; *)
      st="$(ps -o stat= -p "$lp" 2>/dev/null)"; case "$st" in '' | Z*) ;; *) live="its lane run (pid $lp) works in it" ;; esac ;;
    esac
    [ -z "$live" ] && listed_under "$t" "$open" && live="a process has its cwd or a file open in it"
    [ -z "$live" ] && listed_under "$t" "$envs" && live="a process's CARGO_TARGET_DIR names it"
    [ -z "$live" ] && { with_job_lock "$t" true; [ $? -eq 75 ]; } && live="a job holds its lock"
    if [ -z "$live" ]; then
      while IFS= read -r -d '' p; do building "$p" && { live="a build holds $p's lock"; break; }; done < <(profiles_of "$t")
    fi
    if [ -z "$live" ]; then
      newest="$(find "$t" -type f -printf '%T@\n' 2>/dev/null | sort -n | tail -n 1)"; newest="${newest%.*}"
      [ "${newest:-0}" -ge "$fresh_cut" ] && live="written in the last $SWEEP_FRESH_MIN minutes"
    fi
    if [ -n "$live" ]; then log "pressure sweep: live, kept $t ($live)"; continue; fi
    list+=("${newest:-0}	$t")
  done < <(pressure_candidates)
  local n=0 freed=0 line who
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    [ "$free_kb" -ge "$until_kb" ] && break
    t="${line#*	}"
    [ -d "$t" ] || continue
    kb="$(kb_of "$t")"
    who="$(target_owner "$t")"
    if [ "$MODE" = dry-run ]; then
      log "pressure sweep: would remove $(human "$kb") $t ($who)"
    else
      # The earlier ones took minutes: is it still idle?
      if busy_now "$t" || [ -n "$(find "$t" -type f -newermt "@$fresh_cut" -print -quit 2>/dev/null)" ]; then
        log "pressure sweep: live by now, kept $t"; continue
      fi
      g="$(dirname "$t")/.gone-$(basename "$t")-$$"
      with_job_lock "$t" mv "$t" "$g" 2>/dev/null || continue
      rm -rf "$g"
      log "pressure sweep: removed $(human "$kb") $t ($who)"
    fi
    free_kb=$((free_kb + kb)); freed=$((freed + kb)); n=$((n + 1))
  done < <(printf '%s\n' ${list[@]+"${list[@]}"} | sort -n)
  log "pressure sweep: $n targets, $(human "$freed") $([ "$MODE" = dry-run ] && echo "would go" || echo freed), $(human "$free_kb") free"
}

# The order: an urgent run does only what frees much at once.
if [ -n "$TRIM" ]; then
  size_caps
  if low; then clean_cargo_target "$TRIM"; fi
  exit 0
fi
ci_leftovers
if [ -n "$URGENT" ]; then pressure_sweep; exit 0; fi
ci_caps
own_sweep
size_caps
pressure_sweep

start="$(free_gb)"
if [ "$MODE" != "dry-run" ] && [ "$start" -ge "$TARGET_GB" ]; then
  # Quiet when healthy: one line an hour so the log shows the job is alive.
  [ "$(date +%M)" -lt 15 ] && log "ok ${start} GB free"
  exit 0
fi
log "start ${start} GB free (cleaning until ${TARGET_GB} GB)"

# Every process's cwd and open files, once (the "something works here" signal).
# /proc of the user's own processes only; the CI containers' are root's.
CWDS="$(for p in /proc/[0-9]*; do readlink "$p/cwd" 2>/dev/null; done | sort -u)"
OPEN="$(for p in /proc/[0-9]*; do readlink "$p/cwd" 2>/dev/null; ls -l "$p/fd" 2>/dev/null | sed -n 's/.* -> \(\/.*\)/\1/p'; done | sort -u)"
# Anything under $1 is a cwd or open file.
in_use() { printf '%s\n' "$OPEN" | awk -v p="$1" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }'; }
# Nothing under $1 written within $2 days.
untouched() { [ -z "$(find "$1" -mtime -"$2" -print -quit 2>/dev/null)" ]; }

# 1. Docker: build cache above 20 GB, dangling images. The runners and every
# local stack keep their containers and volumes.
if low && command -v docker >/dev/null && docker info >/dev/null 2>&1; then
  if [ "$MODE" = "dry-run" ]; then
    log "would prune docker build cache to 20 GB: $(docker system df --format '{{.Type}} {{.Size}}' 2>/dev/null | sed -n 's/^Build Cache //p')"
  else
    out="$(docker builder prune --all --force --max-used-space 20GB 2>&1 | tail -1)"
    log "docker build cache pruned to 20 GB: ${out}"
    out="$(docker image prune --force 2>&1 | tail -1)"
    log "docker dangling images: ${out}"
  fi
  # #EXP-2570: anonymous volumes (a container's VOLUME without a name: test
  # stacks, testcontainers) that no container, running or stopped, uses any
  # more. `docker volume rm` refuses one a container still references.
  cutoff=$(( $(date +%s) - 3600 ))
  n=0
  while IFS= read -r v; do
    [[ "$v" =~ ^[0-9a-f]{64}$ ]] || continue
    created="$(docker volume inspect -f '{{.CreatedAt}}' "$v" 2>/dev/null)"
    ts="$(date -d "$created" +%s 2>/dev/null || echo 0)"
    [ "$ts" -gt 0 ] && [ "$ts" -lt "$cutoff" ] || continue
    if [ "$MODE" = "dry-run" ]; then log "would remove anonymous volume $v (created $created)"; n=$((n + 1))
    elif docker volume rm "$v" >/dev/null 2>&1; then log "removed anonymous volume $v (created $created)"; n=$((n + 1)); fi
  done < <(docker volume ls -q --filter dangling=true 2>/dev/null)
  log "docker anonymous volumes: $n $([ "$MODE" = "dry-run" ] && echo "would go" || echo removed)"
fi

# 2. Scratch cargo targets outside the worktrees, gone with their session.
SCRATCH=()
while IFS= read -r -d '' tag; do SCRATCH+=("${tag%/CACHEDIR.TAG}"); done < <(
  find "$HOME/.cache" "$TMP_ROOT" -mindepth 2 -maxdepth 2 -user "$ME" -name CACHEDIR.TAG -print0 2>/dev/null
  # #EXP-2150: a session's target sits one level deeper (~/.cache/exp-<id>/target).
  find "$HOME/.cache" "$TMP_ROOT" -mindepth 3 -maxdepth 3 -user "$ME" -name CACHEDIR.TAG -print0 2>/dev/null
)
for t in ${SCRATCH[@]+"${SCRATCH[@]}"}; do
  low || break
  [ "$t" = "$SHARED_TARGET" ] && continue
  grep -qs 'created by cargo' "$t/CACHEDIR.TAG" || continue
  # A CI job's target is among these (~/.cache/*-ci/<target>): never under its job.
  if untouched "$t" 2 && ! in_use "$t"; then
    with_job_lock "$t" remove "$t"
    [ $? -eq 75 ] && log "skipped $t: a job holds its .lock"
  fi
done

# 2b. #EXP-2570: whole session dirs ~/.cache/exp-<8 hex>[-…] of ended sessions.
# The keeper cannot read session rows, so "ended" is: no running process of
# the session, no manifest (the daemon deletes it at the teardown), no
# worktree of it, nothing written for SESSION_DAYS, nothing open in it.
if low; then
  SESSIONS_RUNNING="$(for p in /proc/[0-9]*; do tr '\0' '\n' 2>/dev/null < "$p/environ"; done | sed -n 's/^EXP_MCP_SESSION_ID=\([0-9a-f]\{8\}\).*/\1/p' | sort -u)"
  MANIFESTS="${EXP_SESSION_MANIFEST_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/exponential/session-manifests}"
  SESSIONS_KEPT="$(
    printf '%s\n' "$SESSIONS_RUNNING"
    ls "$MANIFESTS" 2>/dev/null | cut -c1-8
    find "$REPOS" -mindepth 3 -maxdepth 3 -type d -name 'exp-session-*' 2>/dev/null | sed 's#.*/exp-session-##' | cut -c1-8
  )"
  n=0
  while IFS= read -r -d '' d; do
    name="${d##*/}"
    [[ "$name" =~ ^exp-([0-9a-f]{8})(-.*)?$ ]] || continue
    id8="${BASH_REMATCH[1]}"
    printf '%s\n' "$SESSIONS_KEPT" | grep -qx "$id8" && continue
    case "$SHARED_TARGET/" in "$d"/*) continue ;; esac
    in_use "$d" && continue
    untouched "$d" "$SESSION_DAYS" || continue
    remove "$d"
    n=$((n + 1))
    low || break
  done < <(find "$HOME/.cache" -mindepth 1 -maxdepth 1 -type d -user "$ME" -name 'exp-*' -print0 2>/dev/null)
  log "ended session dirs in ~/.cache: $n"
fi

# 3. cargo deps + incremental: what is left of the scratch targets, idle worktrees, the shared target.
IDLE=()
while IFS= read -r -d '' gitdir; do
  repo="${gitdir%/.git}"
  wt="" locked=""
  while IFS= read -r line; do
    case "$line" in
      "worktree "*) wt="${line#worktree }"; locked="" ;;
      locked*) locked=1 ;;
      "")
        if [ -n "$wt" ] && [ "$wt" != "$repo" ] && [ -d "$wt" ]; then
          why=""
          wgit="$(git -C "$wt" rev-parse --absolute-git-dir 2>/dev/null)"
          if [ -n "$locked" ]; then why="locked"
          elif [ -z "$wgit" ]; then why="not a git worktree"
          elif [ -e "$wgit/index.lock" ]; then why="index.lock"
          elif printf '%s\n' "$CWDS" | awk -v p="$wt" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }'; then why="a process runs in it"
          elif [ -n "$(find "$wgit/index" "$wgit/HEAD" -mtime -1 2>/dev/null)" ]; then why="git activity in the last day"
          elif [ -n "$(find "$wt" \( -type d \( -name node_modules -o -name '.git' -o -name 'target*' -o -name build -o -name .gradle -o -name .turbo -o -name dist -o -name .output \) -prune \) -o -type f -mtime -1 -print -quit 2>/dev/null)" ]; then why="files written in the last day"
          elif [ -n "$(git -C "$wt" status --porcelain 2>/dev/null | head -1)" ]; then why="uncommitted changes"
          fi
          if [ -z "$why" ]; then IDLE+=("$wt"); elif [ "$MODE" = "dry-run" ]; then log "live ($why): $wt"; fi
        fi
        wt="" ;;
    esac
  done < <(git -C "$repo" worktree list --porcelain 2>/dev/null; echo)
done < <(find "$REPOS" -mindepth 2 -maxdepth 3 -name .git -type d -print0 2>/dev/null)
log "idle worktrees: ${#IDLE[@]}"

# Only git-ignored paths inside an idle worktree.
ignored() { git -C "$1" check-ignore -q "${2#"$1"/}/" 2>/dev/null; }

if low; then
  for t in ${SCRATCH[@]+"${SCRATCH[@]}"}; do
    if [ -d "$t" ] && [ "$t" != "$SHARED_TARGET" ] && grep -qs 'created by cargo' "$t/CACHEDIR.TAG"; then
      with_job_lock "$t" clean_cargo_target "$t"
      [ $? -eq 75 ] && log "skipped $t: a job holds its .lock"
    fi
    low || break
  done
fi
if low; then
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    for t in "$wt"/target "$wt"/target-* "$wt"/apps/*/target "$wt"/apps/*/target-*; do
      [ -d "$t" ] && ignored "$wt" "$t" && clean_cargo_target "$t"
    done
    low || break
  done
fi
for t in "$SHARED_TARGET" "$REPOS"/*/*.cargo-target; do
  low || break
  [ -d "$t" ] || continue
  t="$(realpath -- "$t")"
  with_job_lock "$t" clean_cargo_target "$t"
  if [ $? -eq 75 ]; then leave_to_lane "low disk" "$t"; fi
done

# 4. The CI runners' work dirs, only between jobs (no Runner.Worker in the container).
if low && command -v docker >/dev/null && docker info >/dev/null 2>&1; then
  for c in $RUNNERS; do
    [ "$(docker inspect -f '{{.State.Running}}' "$c" 2>/dev/null)" = "true" ] || continue
    if docker exec "$c" pgrep -f Runner.Worker >/dev/null 2>&1; then log "skipped runner $c: a job runs"; continue; fi
    find_cmd='find /tmp/runner-*/work -mindepth 3 -maxdepth 9 -type d -path "*/target/*" \( -name deps -o -name incremental \) 2>/dev/null'
    if [ "$MODE" = "dry-run" ]; then
      kb="$(docker exec -u root "$c" sh -c "$find_cmd | while read -r d; do find \"\$d\" -type f -mtime +0 -printf '%k\n'; done" | awk '{ s += $1 } END { printf "%d", s }')"
      log "would delete $(human "${kb:-0}") of stale target files in runner $c"
    else
      kb="$(docker exec -u root "$c" sh -c "$find_cmd | while read -r d; do find \"\$d\" -type f -mtime +0 -printf '%k\n' -delete; done" | awk '{ s += $1 } END { printf "%d", s }')"
      log "deleted $(human "${kb:-0}") of stale target files in runner $c"
    fi
  done
fi

# 5. Gradle.
if low; then
  remove_old_files "$HOME/.gradle/caches/build-cache-1"
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    for b in "$wt"/apps/android/build "$wt"/apps/android/*/build "$wt"/apps/android/.gradle; do
      [ -d "$b" ] && ignored "$wt" "$b" && remove "$b"
    done
  done
fi

# 6. /tmp scratch nobody uses: the user's own top-level entries, no write for a
# day, no process cwd or open file in it. Sockets and session dirs stay.
if low; then
  while IFS= read -r -d '' e; do
    case "${e#"$TMP_ROOT"/}" in .*|ssh-*|tmux-*|claude-*|systemd-*|snap-*|*.sock|*.lck|kotlin-*|hsperfdata_*) continue ;; esac
    [ -S "$e" ] && continue
    in_use "$e" && continue
    untouched "$e" 1 || continue
    remove "$e"
    low || break
  done < <(find "$TMP_ROOT" -mindepth 1 -maxdepth 1 -user "$ME" -mtime +0 -print0 2>/dev/null)
fi

# 7. Idle worktrees' dependency installs.
if low; then
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    [ -d "$wt/node_modules" ] && ignored "$wt" "$wt/node_modules" && remove "$wt/node_modules"
    low || break
  done
fi

# 8. Lane AVDs left behind, then stale cargo git checkouts.
avds="$HOME/.android/avd"
if low && [ -d "$avds" ]; then
  EMUS="$(pgrep -af 'qemu-system|emulator' 2>/dev/null)"
  while IFS= read -r -d '' a; do
    name="$(basename "$a" .avd)"
    printf '%s\n' "$EMUS" | grep -qE -- "-avd $name( |$)" && continue
    untouched "$a" 2 || continue
    remove "$a" "$avds/$name.ini"
  done < <(find "$avds" -mindepth 1 -maxdepth 1 -type d -name 'exp*.avd' -print0 2>/dev/null)
fi
if low && [ -d "$HOME/.cargo/git/checkouts" ]; then
  while IFS= read -r -d '' c; do remove "$c"; done \
    < <(find "$HOME/.cargo/git/checkouts" -mindepth 2 -maxdepth 2 -type d -mtime +3 -print0 2>/dev/null)
fi

uncapped="$(uncapped_slices)"
if [ -n "$uncapped" ]; then
  warn "no memory cap on ${uncapped% }: re-install the slice units (.github/runners/README.md, Desktop first)" "Memory caps missing" caps
fi

end="$(free_gb)"
log "done ${end} GB free (was ${start} GB)"
if [ "$MODE" != "dry-run" ] && [ "$end" -lt "$MIN_GB" ]; then
  warn "${end} GB free, below ${MIN_GB} GB after cleaning: see $LOG"
fi
exit 0
