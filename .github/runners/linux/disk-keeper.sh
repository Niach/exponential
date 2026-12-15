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
#
# Every run, whatever the free space (the CI caps, 2026-12-13: mint fell under
# the 30 GB lane floor with 74 GB in the runner's git caches, 27 GB of them the
# pre-cutover GitHub mirror nobody fetched since 12-09, and 57 GB in one day of
# ARC's CI target):
#   0. the CI runner's git caches (~/.cache/exponential-ci/{mirrors,ecode}/*.git)
#      nothing fetched into for DISK_KEEPER_CI_CACHE_DAYS (3); a CI job's cargo
#      target (a CACHEDIR-tagged ~/.cache/*-ci/target) over DISK_KEEPER_CI_TARGET_GB
#      (25), whole, while no process works in it (the next job rebuilds it).
#   0b. the lanes' own targets (`lane.sh --own-target`, ~/.cache/exp-targets/<hash>):
#      `own-target.sh sweep` removes each one whose session ended or that sat idle
#      for EXP_OWN_TARGET_IDLE_HOURS (4), never while a lane run works in its
#      worktree (scripts/lanes/own-target.sh). 2026-12-15: per-worktree targets
#      of 6-30 GB each took mint under the 30 GB floor. The keeper is a timer of
#      its own: it never takes a lane slot, asks the lane queue or starts a session,
#      so the floor that refuses those never refuses it.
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
# DISK_KEEPER_CI_CACHE_DAYS (3), DISK_KEEPER_CI_TARGET_GB (25), EXP_OWN_TARGET_IDLE_HOURS (4),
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
CI_TARGET_GB="${DISK_KEEPER_CI_TARGET_GB:-25}"
BUILD_KEEP="${DISK_KEEPER_BUILD_KEEP:-2}"
BUILD_HASH_MIN="${DISK_KEEPER_BUILD_HASH_MIN:-120}"
LOG_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/exponential"
LOG="$LOG_DIR/disk-keeper.log"
ME="$(id -un)"
MODE=clean
case "${1:-}" in
  "") ;;
  --dry-run) MODE=dry-run ;;
  -h|--help) sed -n '2,76p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "usage: $0 [--dry-run]" >&2; exit 2 ;;
esac
[ "$(uname -s)" = "Linux" ] || { echo "disk-keeper: Linux only" >&2; exit 0; }

mkdir -p "$LOG_DIR"
# One run at a time: a slow du on a full disk must not stack up runs.
LOCK="$LOG_DIR/disk-keeper.lock"
if ! mkdir "$LOCK" 2>/dev/null; then
  if [ -n "$(find "$LOCK" -maxdepth 0 -mmin +60 2>/dev/null)" ]; then rm -rf "$LOCK"; mkdir "$LOCK"; else exit 0; fi
fi
trap 'rm -rf "$LOCK"' EXIT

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
busy_now() {
  local p
  for p in /proc/[0-9]*; do
    case "$(readlink "$p/cwd" 2>/dev/null)/" in "$1"/*) return 0 ;; esac
    ls -l "$p/fd" 2>/dev/null | grep -qF -- " -> $1/" && return 0
  done
  return 1
}
ci_caps() {
  local d kb
  while IFS= read -r -d '' d; do
    find "$d" -mtime -"$CI_CACHE_DAYS" -print -quit 2>/dev/null | grep -q . && continue
    busy_now "$d" && continue
    remove "$d"
  done < <(find "$HOME/.cache/exponential-ci/mirrors" "$HOME/.cache/exponential-ci/ecode" -mindepth 1 -maxdepth 1 -type d -name '*.git' -user "$ME" -print0 2>/dev/null)
  while IFS= read -r -d '' d; do
    d="${d%/CACHEDIR.TAG}"
    grep -qs 'created by cargo' "$d/CACHEDIR.TAG" || continue
    kb="$(kb_of "$d")"
    [ "$kb" -gt $((CI_TARGET_GB * 1048576)) ] || continue
    if busy_now "$d"; then log "skipped CI target $d ($(human "$kb")): a job works in it"; continue; fi
    remove "$d"
  done < <(find "$HOME/.cache" -mindepth 3 -maxdepth 3 -path "$HOME/.cache/*-ci/target/CACHEDIR.TAG" -user "$ME" -print0 2>/dev/null)
}
ci_caps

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
if ot="$(own_target_script)"; then
  while IFS= read -r line; do
    case "$line" in "own-target: keeps "*) [ "$MODE" = "dry-run" ] && log "$line" ;; "") ;; *) log "$line" ;; esac
  done < <(sh "$ot" sweep $([ "$MODE" = "dry-run" ] && echo --dry-run) 2>&1)
else
  log "WARN own-target.sh not found beside $0: own targets not swept (re-run install-disk-keeper.sh)"
fi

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
  if untouched "$t" 2 && ! in_use "$t"; then remove "$t"; fi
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
    [ -d "$t" ] && [ "$t" != "$SHARED_TARGET" ] && grep -qs 'created by cargo' "$t/CACHEDIR.TAG" && clean_cargo_target "$t"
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
  [ -d "$t" ] && clean_cargo_target "$t"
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
