#!/bin/bash
# hetzner-1's disk keeper (#ERR-15): a root systemd timer (every 15 minutes,
# install-disk-keeper.sh) that caps what can grow without anyone noticing.
# 2026-11-12: the 75 GB disk hit 100% from GlitchTip debug-file uploads and
# broke the package repo publish; prod web + DB live on the same disk.
#
#   disk-keeper.sh            cap the build cache, drop dangling images; retention at DISK_KEEPER_WARN_PCT; first aid at DISK_KEEPER_EMERGENCY_PCT
#   disk-keeper.sh --dry-run  print the usage and what first aid would run, delete nothing
#
# Every run (regenerable only, never volumes, never containers):
#   1. Docker build cache above DISK_KEEPER_BUILD_CACHE (1GB; 2026-12-10 a
#      marketing Dockerfile build left 3.1 GB the old 5GB cap kept)
#   2. dangling images
#   3. the GlitchTip worker's abandoned temp files (#EXP-2867): Python's
#      `/tmp/tmp????????` in the container's own layer, ~210 MB each, that a
#      killed worker leaves behind (7.3 GB by 2026-12-17). Only files older
#      than the container's last start: every process that could hold one
#      died with that start. A child killed while the container lives on
#      leaves its file until the next restart. Each exec is capped at 120 s
#      so a wedged container can't stall the keeper.
# At DISK_KEEPER_WARN_PCT (80) used, at most once an hour: GlitchTip's
# debug-file retention + its unreferenced chunks (step 4 below) now, not at
# the daily 03:40 task. A release uploads its debug files (12-10: 4.9 GB for
# desktop+Android+iOS 0.14.202) while the release that falls out of the last 3
# stays until that task; that overlap plus the next web image is what pushes a
# release day over 80% (#ERR-40, WEB-SERVER-E).
# At DISK_KEEPER_EMERGENCY_PCT (90) used, first aid, before the box fills:
#   4. GlitchTip's debug-file retention now (the daily Coolify task's job:
#      the last releases + the floor release per platform), then its
#      unreferenced upload chunks (the hourly task's job). 2026-12-02: the
#      debug files filled the disk and first aid never touched them.
#   5. every image no container uses that is older than a day (Coolify's
#      rollback images included: losing a rollback beats a full prod disk)
#   6. journald down to 100 MB
# The ALERTS are the web server's memory watch (80% used, mailed to the
# instance admins + MEMORY_ALERT_EMAIL) and Coolify's server disk-usage
# notification; this logs a warning to the journal at 80%
# (`journalctl -t exp-disk-keeper`).
set -uo pipefail

BUILD_CACHE="${DISK_KEEPER_BUILD_CACHE:-1GB}"
WARN_PCT="${DISK_KEEPER_WARN_PCT:-80}"
EMERGENCY_PCT="${DISK_KEEPER_EMERGENCY_PCT:-90}"
GLITCHTIP_WORKER="${DISK_KEEPER_GLITCHTIP_WORKER:-worker-ngxw7jcbbzgooaq225d1ffqt}"
# a refused retention mails GlitchTip's superusers: once an hour, not every run
RETENTION_STAMP="${DISK_KEEPER_RETENTION_STAMP:-/run/exp-disk-keeper.retention}"
dry_run=""
[ "${1:-}" = "--dry-run" ] && dry_run=1

log() { [ -n "$dry_run" ] || logger -t exp-disk-keeper -p "user.${2:-info}" "$1"; echo "$1"; }
used_pct() { df --output=pcent / | tail -1 | tr -dc '0-9'; }
run() { if [ -n "$dry_run" ]; then echo "would run: $*"; else "$@" >/dev/null 2>&1 || log "failed: $*" warning; fi; }

before=$(used_pct)
run docker builder prune -f --keep-storage "$BUILD_CACHE"
run docker image prune -f
worker_tmp() {
  local started epoch files
  started=$(docker inspect -f '{{.State.StartedAt}}' "$GLITCHTIP_WORKER" 2>/dev/null) || return 0
  epoch=$(date -d "$started" +%s 2>/dev/null) || return 0
  # a zero StartedAt (never started) reads as year 1: nothing is older
  [ "$epoch" -gt 0 ] || return 0
  files=$(timeout 120 docker exec "$GLITCHTIP_WORKER" find /tmp -maxdepth 1 -type f -name 'tmp????????' ! -newermt "@$epoch" -printf '%s\n' 2>/dev/null) || { log "failed: listing $GLITCHTIP_WORKER /tmp" warning; return 0; }
  [ -n "$files" ] || return 0
  local count bytes
  count=$(printf '%s\n' "$files" | wc -l)
  bytes=$(printf '%s\n' "$files" | awk '{ s += $1 } END { print s }')
  if [ -n "$dry_run" ]; then
    echo "would delete $count temp file(s), $((bytes / 1048576)) MB, from $GLITCHTIP_WORKER /tmp (older than its start $started)"
    return 0
  fi
  run timeout 120 docker exec "$GLITCHTIP_WORKER" find /tmp -maxdepth 1 -type f -name 'tmp????????' ! -newermt "@$epoch" -delete
  log "deleted $count temp file(s), $((bytes / 1048576)) MB, from $GLITCHTIP_WORKER /tmp (older than its start $started)" warning
}
worker_tmp
retention() {
  # refuses (deleting nothing) without floors; the chunks go regardless.
  run docker exec -e GLITCHTIP_DIF_KEEP=3 "$GLITCHTIP_WORKER" python /ops/glitchtip_maintenance.py retention --apply
  run docker exec "$GLITCHTIP_WORKER" python /ops/glitchtip_maintenance.py chunks
  [ -n "$dry_run" ] || touch "$RETENTION_STAMP"
}
if [ "$before" -ge "$EMERGENCY_PCT" ]; then
  log "disk ${before}% used (>= ${EMERGENCY_PCT}%): first aid" warning
  retention
  run docker image prune -af --filter until=24h
  run journalctl --vacuum-size=100M
elif [ "$before" -ge "$WARN_PCT" ] && [ -z "$(find "$RETENTION_STAMP" -mmin -60 2>/dev/null)" ]; then
  log "disk ${before}% used (>= ${WARN_PCT}%): debug-file retention now" warning
  retention
fi
after=$(used_pct)
if [ "$after" -ge "$WARN_PCT" ]; then
  log "disk ${after}% used (was ${before}%): above ${WARN_PCT}%, see .github/hetzner/README.md" warning
else
  log "disk ${after}% used (was ${before}%)"
fi
