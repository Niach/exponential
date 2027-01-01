#!/bin/bash
# Prod Postgres PITR: weekly WAL-G base backup + prune to the 14-day window (keeps 21 days, so 14 are always covered). See README.md ("Prod Postgres PITR").
# Lives at /data/walg/pitr-cron.sh on hetzner-1; root crontab: 0 1 * * 0 /data/walg/pitr-cron.sh base
# `manual`: copies made by hand before a change ($MANUAL/manual-*, pre-*) go after 14 days; root crontab: 30 1 * * * ... manual
set -euo pipefail
LOG=/var/log/walg-pitr.log; exec >>"$LOG" 2>&1; echo "== $(date -u +%FT%TZ) $1"
PG=$(docker ps --format "{{.Names}}" | grep ^hqc1ofbam3x5kyxjexwj1oio | head -1 || true)
walg() { docker exec -u postgres "$PG" /walg/walg-env "$@"; }
case "$1" in
  base)
    walg backup-push /var/lib/postgresql/data
    walg delete before FIND_FULL "$(date -u -d "21 days ago" +%Y-%m-%dT%H:%M:%SZ)" --confirm
    walg backup-list ;;
  manual)
    MANUAL=${MANUAL:-/data/coolify/backups/databases/root-team-0}
    find "$MANUAL" -mindepth 2 -type f \( -path "$MANUAL/manual-*" -o -path "$MANUAL/pre-*" \) -mtime +13 -print -delete
    find "$MANUAL" -mindepth 1 -maxdepth 1 -type d \( -name 'manual-*' -o -name 'pre-*' \) -empty -print -delete ;;
  *) echo "usage: $0 base|manual"; exit 2 ;;
esac
echo "== done"
