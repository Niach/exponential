#!/bin/bash
# Hourly check of prod's database backups. See README.md ("Prod Postgres PITR").
# Lives at /data/backup-check/backup-check.sh on hetzner-1; root crontab: 30 * * * * /data/backup-check/backup-check.sh
# Something wrong = an event in GlitchTip. Every complete run = a ping to GlitchTip's heartbeat
# monitor (2 h), which raises the alarm itself when the ping stays away (no run, or no event delivered).
# Hourly, because that monitor waits 24 h at most: a daily ping would be noticed missing up to two days late.
# From outside, GlitchTip sits behind Cloudflare's login (it answers 302), so both go straight to its container.
# Only reads the backups. Its folder holds `env` (0600: GLITCHTIP_DSN, HEARTBEAT_URL, GLITCHTIP_CONTAINER), `last-good-size`
# (delete it when a much smaller copy is right) and `log`.
set -uo pipefail
HOME_DIR=${BACKUP_CHECK_DIR:-/data/backup-check}
exec >>"$HOME_DIR/log" 2>&1
. "$HOME_DIR/env" || { echo "$(date -u +%FT%TZ) no $HOME_DIR/env"; exit 1; }
DB=hqc1ofbam3x5kyxjexwj1oio
DUMPS=${DUMPS:-/data/coolify/backups/databases/root-team-0/exponential-postgres-$DB}
# Coolify makes a copy at 00:00 in about two minutes: 25 hours is the first miss, at 01:30.
RETRIES=${RETRIES:-3} DUMP_MAX_HOURS=25 WAL_MAX_MINUTES=30 BASE_MAX_DAYS=8
now=$(date +%s); problems=0; undelivered=0; direct=()
if [ -n "${GLITCHTIP_CONTAINER:-}" ]; then
  ip=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{println .IPAddress}}{{end}}' "$GLITCHTIP_CONTAINER" | grep -m1 .)
  direct=(--connect-to "::${ip:-127.0.0.1}:8000")
fi

send() { # <curl arguments>: only a 2xx is delivered, a redirect to a login page is not
  local code; code=$(curl -fsS -m 30 --retry "$RETRIES" --retry-all-errors -o /dev/null -w '%{http_code}' ${direct[@]+"${direct[@]}"} "$@")
  [[ $code == 2?? ]] || { echo "$(date -u +%FT%TZ) GlitchTip answered $code"; return 1; }
}

problem() { # <kind> <text>
  echo "$(date -u +%FT%TZ) PROBLEM $1: $2"; problems=$((problems + 1))
  # The day is part of the fingerprint: GlitchTip mails once per issue: one mail a day, and a later failure is a new one.
  local key host project scheme=${GLITCHTIP_DSN%%://*} rest=${GLITCHTIP_DSN#*://}
  key=${rest%%@*}; rest=${rest#*@}; host=${rest%/*}; project=${rest##*/}
  printf '{"event_id":"%s","timestamp":"%s","platform":"other","level":"error","logger":"backup-check","message":"Backup check: %s","fingerprint":["backup-check","%s","%s"]}' \
    "$(tr -d - </proc/sys/kernel/random/uuid)" "$(date -u +%FT%TZ)" "$2" "$1" "$(date -u +%F)" |
    send -H 'Content-Type: application/json' -H "X-Sentry-Auth: Sentry sentry_version=7, sentry_client=backup-check/1, sentry_key=$key" \
      --data-binary @- "$scheme://$host/api/$project/store/" || { echo "$(date -u +%FT%TZ) event not delivered"; undelivered=1; }
}

# 1. The nightly copy
newest=$(find "$DUMPS" -maxdepth 1 -type f -name 'pg-dump-*' -printf '%T@ %s\n' | sort -rn | head -1)
size= hours=
if [ -z "$newest" ]; then problem dump-missing "no nightly copy on the server"
else
  read -r at size <<<"$newest"; hours=$(((now - ${at%.*}) / 3600)); good=$(cat "$HOME_DIR/last-good-size" 2>/dev/null || echo 0)
  if [ "$hours" -ge "$DUMP_MAX_HOURS" ]; then problem dump-old "the newest nightly copy is $hours hours old"
  elif [ "$size" -eq 0 ] || [ "$size" -lt $((good / 2)) ]; then problem dump-small "the nightly copy has $size bytes, the last good one had $good"
  else echo "$size" >"$HOME_DIR/last-good-size"; fi
fi

# 2. The continuous backup: the log of changes, and the weekly full copy it builds on
pg=$(docker ps --format '{{.Names}}' | grep "^$DB" | head -1)
wal=$(docker exec "$pg" sh -c 'psql -XAtq -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "select coalesce(extract(epoch from now() - last_archived_time)::bigint / 60, 999999) from pg_stat_archiver"' </dev/null)
if ! [[ $wal =~ ^[0-9]+$ ]]; then problem wal-unknown "the database did not say when it last saved its changes"
elif [ "$wal" -ge "$WAL_MAX_MINUTES" ]; then problem wal-stopped "the continuous backup has saved nothing for $wal minutes"; fi
base=$(docker exec -u postgres "$pg" /walg/walg-env backup-list </dev/null | grep -oE '[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z' | sort | tail -1)
if [ -z "$base" ]; then problem base-unknown "no weekly full copy found in the storage"
else
  days=$(((now - $(date -d "$base" +%s)) / 86400))
  [ "$days" -lt "$BASE_MAX_DAYS" ] || problem base-old "the newest weekly full copy is $days days old"
fi

echo "$(date -u +%FT%TZ) done: $problems problem(s), copy ${size:-none} bytes ${hours:-?} h old, changes saved ${wal:-?} min ago, full copy ${base:-none}"
[ "$undelivered" = 0 ] || exit 1
send -X POST "$HEARTBEAT_URL" || { echo "$(date -u +%FT%TZ) ping not delivered"; exit 1; }
