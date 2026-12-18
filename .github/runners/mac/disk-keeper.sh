#!/bin/bash
# The MacBook's disk keeper: a launchd job (every 15 minutes, install-disk-keeper.sh)
# that keeps free disk above the minimum across every thread on the machine.
# 2026-11-06: free disk fell to 5 GB, OrbStack stopped and took every stack down.
# The CI jobs' own guard (.github/scripts/disk-guard.sh) only runs when a job starts.
#
#   disk-keeper.sh            below DISK_KEEPER_TARGET_GB clean stale build output until above it
#   disk-keeper.sh --dry-run  list what a cleanup would delete, delete nothing
#
# Deletes ONLY stale build output, each step only while free space is still low:
#   1. cargo `deps` files (every profile) and `incremental/` dirs older than a day, in the
#      `target*` dirs of idle worktrees, then in the shared targets
#      (CARGO_TARGET_DIR and every repo's `<repo>.cargo-target` under
#      DISK_KEEPER_REPOS: the hosted repo has its own since 2026-12-09)
#      (a profile only while no build holds its `.cargo-lock`)
#   1b. in those shared targets, whole profile dirs (`<triple>/<profile>`,
#      `debug`, `release`, …) nothing wrote to for 12 hours and no build holds
#      (2026-12-09: 5 GB of Android triples a Mac build had left behind)
#   2. Xcode DerivedData entries with nothing written for a day, and idle
#      worktrees' `apps/ios/build`
#   3. Gradle: build-cache entries older than a day, idle worktrees' Android `build/` dirs
#   4. simulators whose runtime is gone (`simctl delete unavailable`)
#   4b. the Mac runners' reused-xcframework stores (`~/.cache/exp-ios-xcframeworks`,
#      `~/.cache/exp-expcore-xcframework`, one dir per crates hash, 33-60 MB, touched
#      on a hit): keys untouched for a day, never the 3 newest of a store (the
#      workflows keep 7 days: 130+ keys, 7 GB on 2026-12-09)
#   5. finished capture stacks: docker containers exited over a day ago, then the
#      volumes no container (running or not) uses (anonymous ones included,
#      #EXP-2570); never the `exponential` stack, never starts docker
#   5b. #EXP-2570: whole session dirs `~/.cache/exp-<8 hex>[-…]` of sessions that
#      look ended: nothing written for 7 days, no process has it open or as its
#      cwd, no running process carries that session (EXP_MCP_SESSION_ID), no
#      session manifest and no `exp-session-<id>` worktree of it is left (the
#      daemon removes only an ended session's cargo targets there); any other
#      name under ~/.cache is left alone
#   6. /tmp scratch: the user's top-level /private/tmp entries nothing wrote to
#      for a day and no process has open (lane DerivedData, capture stacks, logs)
#   7. idle worktrees' `node_modules` and `apps/ios/Tuist/.build` (~5 GB of
#      SwiftPM binary artifacts each)
#   8. lane simulators (`exp-*`, never the shared `exp-store`) nothing wrote to
#      for two days, then cargo git checkouts unused for three days (they
#      re-check out from ~/.cargo/git/db offline); shut-down iPad simulators
#      nothing wrote to for two days (store pictures recreate theirs)
#   9. the CI runners (`~/actions-runner*`), only while no job runs
#      (`Runner.Worker`): their checkouts' `apps/desktop/target` (6-7 GB each;
#      sccache refills it) and `_diag` logs older than three days
#   10. the runners' shared sccache (`~/Library/Caches/sccache-ci`, capped at
#      15 GB by `install.sh`), oldest entries first, down to
#      DISK_KEEPER_SCCACHE_GB (8)
#   11. last resort, still low: whole profile dirs of the shared targets, least
#      recently built first, none a build holds or wrote to in the last
#      DISK_KEEPER_BUILD_MINUTES (60; under pressure DISK_KEEPER_PRESSURE_MIN_AGE_MIN, 10). On 2026-12-09 the hosted repo's new shared
#      target grew to 20 GB within hours beside the old Niach/exponential one
#      (12 GB): nothing was 12 hours old, so steps 1-10 freed nothing and free disk
#      fell from 47 to 22 GB. A rebuild costs minutes; a full disk stops every lane.
# Steps 1b, 9, 10 and 11 exist because everything older than a day was already gone
# on 2026-12-09 and free disk still sat at 27-29 GB: the keeper must hold
# DISK_KEEPER_TARGET_GB by itself, without a person's cleanup.
# Swap is disk too and no step can free it (#EXP-2711): the swap files share
# the APFS container. On 2026-12-11 swap swung between 19 and 23 GB within
# minutes, and fseventsd (up 24 days) held 16 GB of it, so free disk fell
# from 30 to 22 GB while every step freed nothing. Every start/done line
# carries the swap in use. Ending below DISK_KEEPER_MIN_GB with at least
# DISK_KEEPER_SWAP_WARN_GB (8) of swap, the warning names the swap and the
# biggest memory holder: only a restart of that process (fseventsd: sudo
# launchctl kickstart -k system/com.apple.fseventsd) or a reboot frees it.
# A worktree is LIVE (never touched) when it is locked (`git worktree lock`, a
# Claude agent's), holds a `.git` index.lock, is some process's cwd, has a file
# written in the last day (build output aside), or has anything uncommitted
# (modified, staged or untracked). Inside an idle worktree only git-ignored
# paths are deleted.
#
# Log: ~/Library/Logs/exponential/disk-keeper.log (every removal). Warnings go
# to that log AND, at most once an hour, one Notification Center banner.
# Env: DISK_KEEPER_TARGET_GB (45: clean until this much is free; one cold
# build writes 10-15 GB, so a 40 GB target left lanes refused under 30 GB
# several times a day, 2026-12-09), DISK_KEEPER_MIN_GB
# (30: warn below it after cleaning), DISK_KEEPER_REPOS (~/Exponential/repos:
# where the repos and their worktrees live), CARGO_TARGET_DIR, DISK_KEEPER_SESSION_DAYS
# (7), DISK_KEEPER_SCCACHE_GB (8), DISK_KEEPER_BUILD_MINUTES (60), DISK_KEEPER_SWAP_WARN_GB
# (8), EXP_SESSION_MANIFEST_DIR (the session manifests), EXP_OWN_TARGET_IDLE_HOURS (4),
# EXP_OWN_TARGET_ROOT (~/.cache/exp-targets), DISK_KEEPER_SHARED_CAP_GB (12),
# DISK_KEEPER_OWN_CAP_GB (6), DISK_KEEPER_PRESSURE_GB (35),
# DISK_KEEPER_SHARED_PRESSURE_CAP_GB (8), DISK_KEEPER_OWN_PRESSURE_CAP_GB (4),
# DISK_KEEPER_CAP_MIN_AGE_MIN (30), DISK_KEEPER_PRESSURE_MIN_AGE_MIN (10)
# (caps in GB, decimals allowed).
# Step 0, every run: the lanes' own targets (`lane.sh --own-target`), swept by
# scripts/lanes/own-target.sh once their session ended or idle for 4 h.
# Step 0d, every run: dead fetches' leftovers (`ecode-<pid>-*-fetch.pack` in the
# user temp dir, a repo's `tmp_pack_*`), DISK_KEEPER_FETCH_MIN_AGE_MIN (60),
# DISK_KEEPER_TMPDIR (getconf DARWIN_USER_TEMP_DIR).
# Step 0e, every run (#FEED-387): the app's own keeper, `exponential
# sweep-target --if-low` (its cadence = <data dir>/disk-keeper.json),
# DISK_KEEPER_CLI (else `exponential` on PATH, else ~/.local/bin).
# Step 0c, every run, whatever the free space: SIZE CAPS, oldest output first
# (mint's 0c, #272). 2026-12-16: free disk fell from 43 to 31 GB in 15 minutes
# while the shared target's `debug` grew from 6 to 24 GB; step 11 skips
# anything built in the last hour, so it freed nothing.
#   The caps are sized from this MacBook (2026-12-16): with every Rust build
#   output gone it would have ~61 GB free (31 GB free + 30 GB in the two
#   active shared targets, exponential and arc), so the caps' sum is that
#   budget: full at the normal caps (2 x 12 + 6 = 30 GB) free stays at about
#   the 30 GB lane floor, full at the pressure caps (2 x 8 + 4 = 20 GB) at
#   about 40 GB. 45 GB would leave ~15 GB for all build output, less than
#   one desktop debug build (24 GB); the rest of the disk is not build output.
#   - each shared target (CARGO_TARGET_DIR, every <repos>/<org>/<repo>.cargo-target,
#     once per realpath) at DISK_KEEPER_SHARED_CAP_GB (12);
#   - the lanes' own targets together (EXP_OWN_TARGET_ROOT) at
#     DISK_KEEPER_OWN_CAP_GB (6); a target whose marker's lane_pid still runs
#     is held whole;
#   - under pressure (less than DISK_KEEPER_PRESSURE_GB, 35, free) the smaller
#     DISK_KEEPER_SHARED_PRESSURE_CAP_GB (8) and DISK_KEEPER_OWN_PRESSURE_CAP_GB
#     (4), and both DISK_KEEPER_CAP_MIN_AGE_MIN and step 11's
#     DISK_KEEPER_BUILD_MINUTES drop to DISK_KEEPER_PRESSURE_MIN_AGE_MIN (10).
#   A cargo artifact is one entry of a profile's `deps/` or `examples/`, a
#   `build/` unit (`<crate>-<hash>/` or `<crate>/<hash>/`) or an `incremental/`
#   session, aged by its newest file; none written in the last
#   DISK_KEEPER_CAP_MIN_AGE_MIN (30) minutes goes. Skipped whole: a target a
#   running cargo/rustc names (its CARGO_TARGET_DIR or cwd), a profile whose
#   .cargo-lock/.cargo-build-lock/.cargo-artifact-lock a process holds, a
#   profile some process has its cwd or a file open in. Nothing outside those
#   four dirs of a profile is ever touched. Every pass and every skip is logged
#   (`cap: …`).
set -uo pipefail

TARGET_GB="${DISK_KEEPER_TARGET_GB:-45}"
MIN_GB="${DISK_KEEPER_MIN_GB:-30}"
REPOS="${DISK_KEEPER_REPOS:-$HOME/Exponential/repos}"
LOG_DIR="$HOME/Library/Logs/exponential"
LOG="$LOG_DIR/disk-keeper.log"
MODE=clean
case "${1:-}" in
  "") ;;
  --dry-run) MODE=dry-run ;;
  -h|--help) sed -n '2,/^set -uo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "usage: $0 [--dry-run]" >&2; exit 2 ;;
esac
[ "$(uname -s)" = "Darwin" ] || { echo "disk-keeper: macOS only" >&2; exit 0; }

mkdir -p "$LOG_DIR"
# One run at a time: a slow du on a full disk must not stack up runs.
LOCK="$LOG_DIR/disk-keeper.lock"
if ! mkdir "$LOCK" 2>/dev/null; then
  if [ -n "$(find "$LOCK" -maxdepth 0 -mmin +60 2>/dev/null)" ]; then rm -rf "$LOCK"; mkdir "$LOCK"; else exit 0; fi
fi
trap 'rm -rf "$LOCK"' EXIT

log() {
  local line="$(date '+%Y-%m-%d %H:%M:%S') $*"
  if [ "$MODE" = "dry-run" ]; then echo "$line"; else echo "$line" >> "$LOG"; fi
}
warn() {
  log "WARN $1"
  [ "$MODE" = "dry-run" ] && return 0
  local stamp="$LOG_DIR/disk-keeper.warned"
  if [ -z "$(find "$stamp" -maxdepth 0 -mmin -60 2>/dev/null)" ]; then
    touch "$stamp"
    osascript -e "display notification \"$1\" with title \"Disk low\"" >/dev/null 2>&1 || true
  fi
}

free_gb() { df -k "$HOME" | awk 'NR == 2 { printf "%d", $4 / 1048576 }'; }
low() { [ "$MODE" = "dry-run" ] || [ "$(free_gb)" -lt "$TARGET_GB" ]; }
kb_of() { du -sk "$@" 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }'; }
# Docker's timestamps (RFC 3339: ...Z or ...+01:00) as epoch seconds, 0 when unparsable.
epoch() {
  local t="$1" base="${1:0:19}" zone
  case "$t" in *Z) zone="+0000" ;; *) zone="$(printf '%s' "${t: -6}" | tr -d ':')" ;; esac
  date -j -f '%Y-%m-%dT%H:%M:%S%z' "$base$zone" +%s 2>/dev/null || echo 0
}
# Swap in use, whole GB (`vm.swapusage`: "total = …M  used = 22603.88M  free = …").
swap_gb() { sysctl -n vm.swapusage 2>/dev/null | awk '{ for (i = 1; i < NF; i++) if ($i == "used") { v = $(i + 2); sub(/M$/, "", v); printf "%d", v / 1024 } }'; }
# The process holding the most memory (resident + compressed/swapped), as "name size".
top_mem() { top -l 1 -o mem -n 1 -stats command,mem 2>/dev/null | tail -1 | awk '{ print $1, $NF }'; }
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
  kb="$(find "$dir" -type f -mtime +0 -print0 2>/dev/null | xargs -0 du -ck 2>/dev/null | awk 'END { printf "%d", $1 }')"
  [ "${kb:-0}" -gt 0 ] || return 0
  if [ "$MODE" = "dry-run" ]; then log "would delete $(human "$kb") of files older than a day in $dir"; else
    find "$dir" -type f -mtime +0 -delete 2>/dev/null
    log "deleted $(human "$kb") of files older than a day in $dir"
  fi
}
# The stale part of one cargo target dir: every profile's (debug, release,
# <triple>/<profile>) deps files and incremental dirs older than a day,
# skipping a profile while a build holds its .cargo-lock.
clean_cargo_target() {
  local t="$1" p sub
  [ -d "$t" ] || return 0
  while IFS= read -r -d '' p; do
    if [ -n "$(lsof -t "$p/.cargo-lock" 2>/dev/null)" ]; then log "skipped $p: a build holds its .cargo-lock"; continue; fi
    remove_old_files "$p/deps"
    [ -d "$p/incremental" ] || continue
    while IFS= read -r -d '' sub; do remove "$sub"; done \
      < <(find "$p/incremental" -mindepth 1 -maxdepth 1 -mtime +0 -print0 2>/dev/null)
  done < <(find "$t" -mindepth 2 -maxdepth 3 -type d -name deps -print0 2>/dev/null | xargs -0 -n1 dirname 2>/dev/null | tr '\n' '\0')
}

# 0. The lanes' own targets (`lane.sh --own-target`, ~/.cache/exp-targets/<hash>),
# every run, whatever the free space: `own-target.sh sweep` removes each one whose
# session ended or that sat idle for EXP_OWN_TARGET_IDLE_HOURS (4), never while a
# lane run works in its worktree. A timer of its own: no lane slot, no queue, no
# session, so the 30 GB floor never refuses it. The installed copy sits beside
# this script; a run from the checkout finds the repo's.
ot=""
for f in "$(cd "$(dirname "$0")" && pwd)/own-target.sh" "$(cd "$(dirname "$0")" && pwd)/../../../scripts/lanes/own-target.sh"; do
  [ -f "$f" ] && { ot="$f"; break; }
done
if [ -n "$ot" ]; then
  while IFS= read -r line; do
    case "$line" in "own-target: keeps "*) [ "$MODE" = "dry-run" ] && log "$line" ;; "") ;; *) log "$line" ;; esac
  done < <(sh "$ot" sweep $([ "$MODE" = "dry-run" ] && echo --dry-run) 2>&1)
else
  log "WARN own-target.sh not found beside $0: own targets not swept (re-run install-disk-keeper.sh)"
fi

# 0c. The size caps (see the header), every run, oldest output first. Mint's
# 0c (../linux/disk-keeper.sh) in bash 3.2 and BSD find/stat.
gb_kb() { awk -v g="$1" 'BEGIN { printf "%d", g * 1048576 }'; }
real_dir() { (cd "$1" 2>/dev/null && pwd -P); }
# Is <path> some entry of the newline list <list>, or below one?
listed_under() { printf '%s\n' "$2" | awk -v p="$1" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }'; }
# A build holds this profile: a process has one of cargo's locks open.
building() {
  local l
  for l in "$1/.cargo-lock" "$1/.cargo-build-lock" "$1/.cargo-artifact-lock"; do
    [ -e "$l" ] && [ -n "$(lsof -t "$l" 2>/dev/null)" ] && return 0
  done
  return 1
}
# A cargo target's profiles (classic `deps` or the per-unit layout's lock), one per line.
profiles_of() {
  find "$1" -mindepth 2 -maxdepth 3 \( -type d -name deps -o -type f -name .cargo-lock \) -print 2>/dev/null | sed 's#/[^/]*$##' | sort -u
}
# Who works where, read once per run and only when a pool is over its cap:
# CAP_OPEN = every cwd and open file of the user's processes; CAP_CARGO = the
# CARGO_TARGET_DIR and cwd of every running cargo/rustc (cargo-*, clippy-driver).
CAP_SCANNED=""
cap_scan() {
  [ -n "$CAP_SCANNED" ] && return 0
  CAP_SCANNED=1
  CAP_OPEN="$(lsof -u "$(id -un)" -Fn 2>/dev/null | sed -n 's/^n\(\/.*\)/\1/p' | sort -u)"
  local pid comm d
  CAP_CARGO="$(ps -u "$(id -un)" -o pid= -o comm= 2>/dev/null | while read -r pid comm; do
    case "${comm##*/}" in (cargo | cargo-* | rustc | clippy-driver) ;; (*) continue ;; esac
    d="$(ps -wwE -o command= -p "$pid" 2>/dev/null | grep -o 'CARGO_TARGET_DIR=[^ ]*' | head -n 1)"
    d="${d#CARGO_TARGET_DIR=}"
    [ -n "$d" ] && { real_dir "$d" || printf '%s\n' "$d"; }
    lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p'
  done | sort -u)"
}
# Why <target> is busy as a whole (a running cargo/rustc builds into it or runs in it), or nothing.
target_busy() {
  cap_scan
  listed_under "$1" "$CAP_CARGO" && echo "a running cargo/rustc names it (CARGO_TARGET_DIR or cwd)"
}
# One line per artifact of <target>'s free profiles: "<newest mtime>\t<kb>\t<path>".
# A unit is one entry of `deps/` or `examples/`, a `build/` unit
# (`<crate>-<hash>/` or `<crate>/<16 hex>/`) or an `incremental/` session,
# aged by its newest file; nothing written in the last CAP_MIN_AGE minutes, no
# profile a build holds or a process has a file open in.
cargo_units() {
  local t="$1" p cutoff why
  why="$(target_busy "$t")"
  if [ -n "$why" ]; then log "cap: skipped $t: $why" >&2; return 0; fi
  cutoff=$(( $(date +%s) - CAP_MIN_AGE * 60 ))
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    if building "$p"; then log "cap: skipped $p: a build holds its lock" >&2; continue; fi
    if listed_under "$p" "$CAP_OPEN"; then log "cap: skipped $p: a process has a file open in it" >&2; continue; fi
    find "$p/deps" "$p/examples" "$p/build" "$p/incremental" -type f -print0 2>/dev/null \
      | xargs -0 stat -f '%m%t%b%t%N' 2>/dev/null \
      | awk -F'\t' -v p="$p" -v cutoff="$cutoff" '
        {
          rel = substr($3, length(p) + 2); n = split(rel, a, "/"); u = ""
          if (n < 2) next
          if (a[1] == "build" && n >= 4 && a[3] ~ /^[0-9a-f]{16}$/) u = p "/build/" a[2] "/" a[3]
          else u = p "/" a[1] "/" a[2]
          if (!(u in t) || $1 > t[u]) t[u] = $1
          k[u] += $2 / 2
        }
        END { for (u in t) if (t[u] < cutoff) printf "%d\t%d\t%s\n", t[u], k[u], u }'
  done < <(profiles_of "$t")
}
# The own targets' artifacts (cargo_units), none of a target whose marker's
# lane_pid still runs (a lane run works in it: held whole, like a build's lock).
own_units() {
  local t lp st
  for t in "$OWN_ROOT"/*; do
    [[ "${t##*/}" =~ ^[0-9a-f]{16}$ ]] && [ -d "$t" ] || continue
    lp="$(sed -n 's/^lane_pid=//p' "$t/exp-target" 2>/dev/null | head -n 1)"
    case "$lp" in '' | - | *[!0-9]*) ;; *)
      st="$(ps -o stat= -p "$lp" 2>/dev/null)"
      case "$st" in '' | Z*) ;; *) log "cap: skipped $t: its lane run (pid $lp) works in it" >&2; continue ;; esac ;;
    esac
    cargo_units "$t"
  done
}
# cap_pool <label> <cap kb> <total kb>: removes the units on stdin, oldest
# first, until the total is under the cap; still over with nothing left = said.
cap_pool() {
  local label="$1" cap="$2" total="$3" ts kb path n=0 freed=0
  [ "$total" -gt "$cap" ] || return 0
  log "cap: $label $(human "$total") over $(human "$cap"): oldest output first"
  while IFS=$'\t' read -r ts kb path; do
    [ "$total" -le "$cap" ] && break
    [ -e "$path" ] || continue
    remove "$path"
    total=$((total - kb)); freed=$((freed + kb)); n=$((n + 1))
  done < <(sort -n)
  log "cap: $label $([ "$MODE" = dry-run ] && echo "would free" || echo freed) $(human "$freed") in $n artifacts, now $(human "$total")"
  [ "$total" -gt "$cap" ] && log "cap: $label still over cap (the rest is fresh or held)"
  return 0
}
OWN_ROOT="${EXP_OWN_TARGET_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/exp-targets}"
PRESSURE_GB="${DISK_KEEPER_PRESSURE_GB:-35}"
CAP_MIN_AGE="${DISK_KEEPER_CAP_MIN_AGE_MIN:-30}"
BUILD_MINUTES="${DISK_KEEPER_BUILD_MINUTES:-60}"
PRESSURE=""
size_caps() {
  local shared_cap own_cap free t real total seen=$'\n'
  free="$(free_gb)"
  shared_cap="$(gb_kb "${DISK_KEEPER_SHARED_CAP_GB:-12}")"; own_cap="$(gb_kb "${DISK_KEEPER_OWN_CAP_GB:-6}")"
  if [ "$free" -lt "$PRESSURE_GB" ]; then
    PRESSURE=1
    shared_cap="$(gb_kb "${DISK_KEEPER_SHARED_PRESSURE_CAP_GB:-8}")"; own_cap="$(gb_kb "${DISK_KEEPER_OWN_PRESSURE_CAP_GB:-4}")"
    local m="${DISK_KEEPER_PRESSURE_MIN_AGE_MIN:-10}"
    [ "$m" -lt "$CAP_MIN_AGE" ] && CAP_MIN_AGE="$m"
    [ "$m" -lt "$BUILD_MINUTES" ] && BUILD_MINUTES="$m"
    log "cap: ${free} GB free, under ${PRESSURE_GB} GB: pressure caps, min age ${CAP_MIN_AGE} min"
  fi
  # The lanes' own targets, one pool; a target its lane.sh works in is held.
  if [ -d "$OWN_ROOT" ]; then
    total="$(kb_of "$OWN_ROOT")"
    [ "$total" -gt "$own_cap" ] && cap_scan && own_units | cap_pool "own targets ($OWN_ROOT)" "$own_cap" "$total"
  fi
  # Each shared target on its own, once: CARGO_TARGET_DIR is usually one of the repo targets.
  for t in "${CARGO_TARGET_DIR:-}" "$REPOS"/*/*.cargo-target; do
    [ -n "$t" ] && [ -d "$t" ] || continue
    real="$(real_dir "$t")"
    [ -n "$real" ] && [ "$real" != / ] && [ "$real" != "$(real_dir "$HOME")" ] || continue
    case "$seen" in *$'\n'"$real"$'\n'*) continue ;; esac
    seen="$seen$real"$'\n'
    total="$(kb_of "$real")"
    [ "$total" -gt "$shared_cap" ] || continue
    cap_scan
    cargo_units "$real" | cap_pool "$real" "$shared_cap" "$total"
  done
}
size_caps

# 0d. Dead fetches' leftovers, every run (2026-12-16: four ecode fetches died at
# 12:29-12:31 and left 2.2 GB of `ecode-<pid>-<n>-fetch.pack` in the user temp
# dir plus an 0.8 GB `tmp_pack_*` in the shared repo's pack dir; no step looked
# there): a fetch pack whose pid no longer runs, and a repo's `tmp_pack_*` /
# `tmp_idx_*` nothing wrote to for DISK_KEEPER_FETCH_MIN_AGE_MIN (60), neither
# open in any process.
fetch_leftovers() {
  local tmp="${DISK_KEEPER_TMPDIR:-$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null)}" f pid age="${DISK_KEEPER_FETCH_MIN_AGE_MIN:-60}"
  if [ -n "$tmp" ] && [ -d "$tmp" ]; then
    while IFS= read -r -d '' f; do
      pid="${f##*/ecode-}"; pid="${pid%%-*}"
      case "$pid" in '' | *[!0-9]*) continue ;; esac
      ps -p "$pid" >/dev/null 2>&1 && continue
      [ -n "$(lsof -t "$f" 2>/dev/null)" ] && continue
      remove "$f"
    done < <(find "$tmp" -maxdepth 1 -type f -name 'ecode-*-fetch.pack' -print0 2>/dev/null)
  fi
  while IFS= read -r -d '' f; do
    [ -n "$(lsof -t "$f" 2>/dev/null)" ] && continue
    remove "$f"
  done < <(find "$REPOS" -mindepth 6 -maxdepth 6 -path '*/.git/objects/pack/*' -type f \( -name 'tmp_pack_*' -o -name 'tmp_idx_*' \) -mmin +"$age" -print0 2>/dev/null)
}
fetch_leftovers

# 0e. #FEED-387: the app's own disk keeper, every run. This job is NOT the
# one that keeps `<data dir>/disk-keeper.json`: that is coding::disk_keeper
# (unused triples, simulators, DerivedData, ended sessions' temp dirs),
# which only the daemon's beat, the IDE and `exponential sweep-target` ran,
# so a `launchctl kickstart` of this job never moved it (2026-12-13: it sat
# at its 15:34 pass while every lane refused under 30 GB). Its own cadence
# and floor decide (`--if-low`); every shared target, not CARGO_TARGET_DIR's
# alone. DISK_KEEPER_CLI, else the `exponential` on PATH, else
# ~/.local/bin/exponential; one too old for `sweep-target` is said and skipped.
# A dry run runs `sweep-target --dry-run` (a report of a pass now, nothing
# deleted): never `--if-low --dry-run`, which a CLI before #FEED-387 ran for
# real (its keeper ignored --dry-run under --if-low).
app_keeper() {
  local cli out rc
  for cli in "${DISK_KEEPER_CLI:-}" "$(command -v exponential 2>/dev/null)" "$HOME/.local/bin/exponential"; do
    [ -n "$cli" ] && [ -x "$cli" ] && [ ! -d "$cli" ] || continue
    out="$(env -u CARGO_TARGET_DIR "$cli" sweep-target $([ "$MODE" = "dry-run" ] && echo --dry-run || echo --if-low) 2>&1)"; rc=$?
    case "$out" in *"Unknown command"*) log "WARN app keeper: $cli is too old for sweep-target"; continue ;; esac
    [ "$rc" -eq 0 ] || log "WARN app keeper: $cli sweep-target failed (exit $rc)"
    [ -n "$out" ] && printf '%s\n' "$out" | while IFS= read -r line; do log "app keeper: $line"; done
    return 0
  done
  log "WARN app keeper: no exponential CLI found (DISK_KEEPER_CLI, PATH, ~/.local/bin)"
}
app_keeper

start="$(free_gb)"
if [ "$MODE" != "dry-run" ] && [ "$start" -ge "$TARGET_GB" ]; then
  # Quiet when healthy: one line an hour so the log shows the job is alive.
  [ "$(date +%M)" -lt 15 ] && log "ok ${start} GB free, swap $(swap_gb) GB"
  exit 0
fi
log "start ${start} GB free, swap $(swap_gb) GB (cleaning until ${TARGET_GB} GB)"

# Every process's cwd, once (the cheapest "a session is working here" signal).
CWDS="$(lsof -a -u "$(id -un)" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | sort -u)"

# Worktrees: every repo under $REPOS, each with its linked worktrees, never the main checkout.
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
          elif [ -n "$(find "$wt" \( -type d \( -name node_modules -o -name '.git' -o -name 'target*' -o -name build -o -name .gradle -o -name DerivedData -o -name .turbo -o -name dist -o -name .output \) -prune \) -o -type f -mtime -1 -print 2>/dev/null | head -1)" ]; then why="files written in the last day"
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
ignored() { git -C "$1" check-ignore -q "${2#$1/}/" 2>/dev/null; }

# 1. cargo deps + incremental.
if low; then
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    for t in "$wt"/target "$wt"/target-* "$wt"/apps/*/target "$wt"/apps/*/target-*; do
      [ -d "$t" ] && ignored "$wt" "$t" && clean_cargo_target "$t"
    done
  done
fi
# The shared targets: CARGO_TARGET_DIR and every repo's `<repo>.cargo-target`.
SHARED_TARGETS=()
[ -n "${CARGO_TARGET_DIR:-}" ] && [ -d "$CARGO_TARGET_DIR" ] && SHARED_TARGETS+=("$CARGO_TARGET_DIR")
while IFS= read -r -d '' t; do
  [ "$t" = "${CARGO_TARGET_DIR:-}" ] || SHARED_TARGETS+=("$t")
done < <(find "$REPOS" -mindepth 2 -maxdepth 2 -type d -name '*.cargo-target' -print0 2>/dev/null)
for t in ${SHARED_TARGETS[@]+"${SHARED_TARGETS[@]}"}; do
  low && clean_cargo_target "$t"
done

# 1b. Whole profile dirs of the shared targets nothing wrote to for 12 hours.
for t in ${SHARED_TARGETS[@]+"${SHARED_TARGETS[@]}"}; do
  low || break
  while IFS= read -r -d '' lock; do
    p="$(dirname "$lock")"
    [ -n "$(lsof -t "$lock" 2>/dev/null)" ] && continue
    [ -n "$(find "$p" -mmin -720 -print 2>/dev/null | head -1)" ] && continue
    remove "$p"
    low || break
  done < <(find "$t" -mindepth 2 -maxdepth 3 -name .cargo-lock -print0 2>/dev/null)
done

# 2. DerivedData: an entry nothing wrote to for a day.
dd="$HOME/Library/Developer/Xcode/DerivedData"
if low && [ -d "$dd" ]; then
  while IFS= read -r -d '' entry; do
    [ -z "$(find "$entry" -mtime -1 -print 2>/dev/null | head -1)" ] && remove "$entry"
  done < <(find "$dd" -mindepth 1 -maxdepth 1 -print0)
fi
if low; then
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    [ -d "$wt/apps/ios/build" ] && ignored "$wt" "$wt/apps/ios/build" && remove "$wt/apps/ios/build"
  done
fi

# 3. Gradle.
if low; then
  remove_old_files "$HOME/.gradle/caches/build-cache-1"
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    for b in "$wt"/apps/android/build "$wt"/apps/android/*/build "$wt"/apps/android/.gradle; do
      [ -d "$b" ] && ignored "$wt" "$b" && remove "$b"
    done
  done
fi

# 4. Simulators whose runtime is gone. Booted and available devices stay.
if low && command -v xcrun >/dev/null; then
  n="$(xcrun simctl list devices unavailable 2>/dev/null | grep -c '(unavailable' || true)"
  if [ "${n:-0}" -gt 0 ]; then
    if [ "$MODE" = "dry-run" ]; then log "would delete ${n} unavailable simulators"
    else xcrun simctl delete unavailable && log "deleted ${n} unavailable simulators"; fi
  fi
fi

# 4b. Reused-xcframework stores: stale keys, the 3 newest of each store stay.
if low; then
  for store in "$HOME/.cache/exp-ios-xcframeworks" "$HOME/.cache/exp-expcore-xcframework"; do
    [ -d "$store" ] || continue
    while IFS= read -r key; do
      [ -n "$(find "$store/$key" -maxdepth 0 -mtime +0 2>/dev/null)" ] && remove "$store/$key"
    done < <(ls -t "$store" 2>/dev/null | grep -v '^\.' | tail -n +4)
  done
fi

# 5. Finished capture stacks, only when docker (OrbStack) already runs.
if low && command -v docker >/dev/null && docker info >/dev/null 2>&1; then
  cutoff="$(date -v-1d +%s)"
  docker ps -a --filter status=exited --filter status=created --filter status=dead \
    --format '{{.ID}}|{{.Names}}|{{.Label "com.docker.compose.project"}}' 2>/dev/null |
  while IFS='|' read -r id name project; do
    [ "$project" = "exponential" ] && continue
    finished="$(docker inspect -f '{{.State.FinishedAt}}' "$id" 2>/dev/null)"
    ts="$(epoch "$finished")"
    [ "$ts" -gt 0 ] && [ "$ts" -lt "$cutoff" ] || continue
    if [ "$MODE" = "dry-run" ]; then log "would remove container $name (exited $finished)"
    else docker rm "$id" >/dev/null && log "removed container $name (exited $finished)"; fi
  done
  # Volumes no container uses, created over a day ago, never the trunk stack's.
  docker volume ls -q --filter dangling=true 2>/dev/null | while IFS= read -r v; do
    case "$v" in exponential_*) continue ;; esac
    ts="$(epoch "$(docker volume inspect -f '{{.CreatedAt}}' "$v" 2>/dev/null)")"
    [ "$ts" -gt 0 ] && [ "$ts" -lt "$cutoff" ] || continue
    if [ "$MODE" = "dry-run" ]; then log "would remove volume $v"
    else docker volume rm "$v" >/dev/null 2>&1 && log "removed volume $v"; fi
  done
fi

# 5b. #EXP-2570: whole session dirs ~/.cache/exp-<8 hex>[-…] of ended sessions.
# The keeper cannot read session rows, so "ended" is: no running process of
# the session (`ps -E`: the user's own processes' environment), no manifest
# (the daemon deletes it at the teardown), no worktree of it, nothing written
# for DISK_KEEPER_SESSION_DAYS, nothing open in it.
if low && [ -d "$HOME/.cache" ]; then
  days="${DISK_KEEPER_SESSION_DAYS:-7}"
  MANIFESTS="${EXP_SESSION_MANIFEST_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/exponential/session-manifests}"
  SESSIONS_KEPT="$(
    ps -wwE -u "$(id -un)" -o command= 2>/dev/null | grep -o 'EXP_MCP_SESSION_ID=[0-9a-f]\{8\}' | cut -d= -f2
    ls "$MANIFESTS" 2>/dev/null | cut -c1-8
    find "$REPOS" -mindepth 3 -maxdepth 3 -type d -name 'exp-session-*' 2>/dev/null | sed 's#.*/exp-session-##' | cut -c1-8
  )"
  CACHE_OPEN="$(lsof -u "$(id -un)" -Fn 2>/dev/null | sed -n 's/^n//p' | sed -n "s#^\($HOME/.cache/exp-[^/]*\).*#\1#p" | sort -u)"
  n=0
  while IFS= read -r -d '' d; do
    name="${d##*/}"
    [[ "$name" =~ ^exp-([0-9a-f]{8})(-.*)?$ ]] || continue
    id8="${BASH_REMATCH[1]}"
    printf '%s\n' "$SESSIONS_KEPT" | grep -qx "$id8" && continue
    printf '%s\n' "$CACHE_OPEN" | grep -qxF "$d" && continue
    printf '%s\n' "$CWDS" | awk -v p="$d" '$0 == p || index($0, p "/") == 1 { f = 1 } END { exit !f }' && continue
    [ -n "$(find "$d" -mtime -"$days" -print 2>/dev/null | head -1)" ] && continue
    remove "$d"
    n=$((n + 1))
    low || break
  done < <(find "$HOME/.cache" -mindepth 1 -maxdepth 1 -type d -user "$(id -un)" -name 'exp-*' -print0 2>/dev/null)
  log "ended session dirs in ~/.cache: $n"
fi

# 6. /tmp scratch nobody uses: no write for a day, no process cwd or open file in it.
if low; then
  OPEN="$(lsof -u "$(id -un)" -Fn 2>/dev/null | sed -n 's/^n//p' | sed 's#^/tmp/#/private/tmp/#' | awk -F/ '$2 == "private" && $3 == "tmp" && NF > 3 { print "/private/tmp/" $4 }' | sort -u)"
  while IFS= read -r -d '' e; do
    [ -O "$e" ] || continue
    printf '%s\n' "$OPEN" | grep -qxF "$e" && continue
    [ -n "$(find "$e" -mtime -1 -print 2>/dev/null | head -1)" ] && continue
    remove "$e"
    low || break
  done < <(find /private/tmp -mindepth 1 -maxdepth 1 -mtime +0 -print0 2>/dev/null)
fi

# 7. Idle worktrees' dependency installs.
if low; then
  for wt in ${IDLE[@]+"${IDLE[@]}"}; do
    for d in "$wt"/node_modules "$wt"/apps/ios/Tuist/.build; do
      [ -d "$d" ] && ignored "$wt" "$d" && remove "$d"
    done
  done
fi

# 8. Lane simulators left behind, then stale cargo git checkouts.
if low && command -v xcrun >/dev/null; then
  sims="$HOME/Library/Developer/CoreSimulator/Devices"
  xcrun simctl list devices 2>/dev/null | sed -n 's/^ *\(exp-[^ ]*\) (\([0-9A-F-]\{36\}\)).*/\1 \2/p' |
  while read -r name udid; do
    [ "$name" = "exp-store" ] && continue
    [ -d "$sims/$udid" ] || continue
    [ -n "$(find "$sims/$udid" -mtime -2 -print 2>/dev/null | head -1)" ] && continue
    if [ "$MODE" = "dry-run" ]; then log "would delete simulator $name $(human "$(kb_of "$sims/$udid")")"
    else
      kb="$(kb_of "$sims/$udid")"
      xcrun simctl shutdown "$udid" >/dev/null 2>&1
      xcrun simctl delete "$udid" && log "deleted simulator $name $(human "$kb")"
    fi
  done
fi
# iPad simulators: shut down and untouched for two days.
if low && command -v xcrun >/dev/null; then
  sims="$HOME/Library/Developer/CoreSimulator/Devices"
  xcrun simctl list devices 2>/dev/null | sed -n 's/^ *\(iPad.*\) (\([0-9A-F-]\{36\}\)) (Shutdown).*/\2 \1/p' |
  while read -r udid name; do
    [ -d "$sims/$udid" ] || continue
    [ -n "$(find "$sims/$udid" -mtime -2 -print 2>/dev/null | head -1)" ] && continue
    kb="$(kb_of "$sims/$udid")"
    if [ "$MODE" = "dry-run" ]; then log "would delete simulator $name $(human "$kb")"
    else xcrun simctl delete "$udid" && log "deleted simulator $name $(human "$kb")"; fi
  done
fi
if low && [ -d "$HOME/.cargo/git/checkouts" ]; then
  while IFS= read -r -d '' c; do remove "$c"; done \
    < <(find "$HOME/.cargo/git/checkouts" -mindepth 2 -maxdepth 2 -type d -mtime +3 -print0 2>/dev/null)
fi

# 9. Idle CI runners: their checkouts' cargo targets and old _diag logs.
if low && ! pgrep -q -f Runner.Worker; then
  for r in "$HOME"/actions-runner*; do
    [ -d "$r/_work" ] || continue
    for t in "$r"/_work/*/*/apps/desktop/target; do
      [ -d "$t" ] && remove "$t"
    done
    [ -d "$r/_diag" ] || continue
    while IFS= read -r -d '' f; do remove "$f"; done \
      < <(find "$r/_diag" -maxdepth 1 -type f -name '*.log' -mtime +3 -print0 2>/dev/null)
  done
fi

# 10. The runners' sccache, oldest entries first, down to DISK_KEEPER_SCCACHE_GB.
sc="$HOME/Library/Caches/sccache-ci"
if low && [ -d "$sc" ]; then
  keep_kb=$(( ${DISK_KEEPER_SCCACHE_GB:-8} * 1048576 ))
  list="$(mktemp -t disk-keeper-sccache)"
  find "$sc" -type f -print0 2>/dev/null | xargs -0 stat -f '%m %z %N' 2>/dev/null | sort -n |
    awk -v keep="$keep_kb" '{ sub(/^[0-9]+ /, ""); n = index($0, " "); s[NR] = substr($0, 1, n - 1); f[NR] = substr($0, n + 1); t += s[NR] }
      END { over = t - keep * 1024; for (i = 1; i <= NR && over > 0; i++) { print f[i]; over -= s[i] } }' > "$list"
  n="$(wc -l < "$list" | tr -d ' ')"
  if [ "${n:-0}" -gt 0 ]; then
    kb="$(tr '\n' '\0' < "$list" | xargs -0 du -ck 2>/dev/null | awk 'END { printf "%d", $1 }')"
    if [ "$MODE" = "dry-run" ]; then log "would delete $(human "$kb") of the oldest sccache entries ($n files) in $sc"
    else tr '\n' '\0' < "$list" | xargs -0 rm -f && log "deleted $(human "$kb") of the oldest sccache entries ($n files) in $sc"; fi
  fi
  rm -f "$list"
fi

# 11. Last resort: least recently built profile dirs of the shared targets.
if low && [ ${#SHARED_TARGETS[@]} -gt 0 ]; then
  mins="$BUILD_MINUTES"
  list="$(mktemp -t disk-keeper-lru)"
  for t in "${SHARED_TARGETS[@]}"; do
    [ -d "$t" ] || continue
    while IFS= read -r -d '' lock; do
      p="$(dirname "$lock")"
      [ -n "$(lsof -t "$lock" 2>/dev/null)" ] && continue
      # A build touches the profile's bookkeeping dirs; their newest mtime is its last build.
      last="$(stat -f %m "$p" "$p"/deps "$p"/.fingerprint "$p"/build "$lock" 2>/dev/null | sort -n | tail -1)"
      [ -n "$last" ] || continue
      [ "$last" -gt "$(( $(date +%s) - mins * 60 ))" ] && continue
      printf '%s\t%s\n' "$last" "$p" >> "$list"
    done < <(find "$t" -mindepth 2 -maxdepth 3 -name .cargo-lock -print0 2>/dev/null)
  done
  while IFS="$(printf '\t')" read -r _ p; do
    low || break
    [ -n "$(lsof -t "$p/.cargo-lock" 2>/dev/null)" ] && continue
    remove "$p"
  done < <(sort -n "$list")
  rm -f "$list"
fi

end="$(free_gb)"
swap="$(swap_gb)"
log "done ${end} GB free (was ${start} GB), swap ${swap:-?} GB"
if [ "$MODE" != "dry-run" ] && [ "$end" -lt "$MIN_GB" ]; then
  if [ "${swap:-0}" -ge "${DISK_KEEPER_SWAP_WARN_GB:-8}" ]; then
    warn "${end} GB free, below ${MIN_GB} GB after cleaning; swap holds ${swap} GB (biggest: $(top_mem)): restart that process or reboot"
  else
    warn "${end} GB free, below ${MIN_GB} GB after cleaning: see $LOG"
  fi
fi
exit 0
