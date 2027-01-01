#!/bin/bash
# server.sh <cmd…>: the real web server (built: $WEB_OUTPUT) with its own new
# Postgres, the relay, the stand-in for table sync and files, made-up
# accounts and chats; then <cmd>. Everything ends with it.
#   RUN_DIR  a new folder for this run     MEDIA  media.sh's folder
#   SEALTOOL the sealtool binary (unset = no encrypted chats)
# The app talks to https://localhost:5214: proxy.py, tls.mjs (HTTP/2), then
# the web server on 5213. $RUN_DIR/tls.crt is the certificate it has to trust.
# PG_URL + PSQL: use this empty database instead of starting a Postgres.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); R=$(cd "$HERE/../../.." && pwd)
mkdir -p "$RUN_DIR"; chmod 700 "$RUN_DIR"; echo ok > "$RUN_DIR/mode"
WEB_OUTPUT=${WEB_OUTPUT:-$R/apps/web/.output}
P=(); PGDIR=
stop() { for p in ${P[@]+"${P[@]}"}; do kill "$p" 2>/dev/null || true; done; [ -z "$PGDIR" ] || pg_ctl -D "$PGDIR" -m immediate stop >/dev/null 2>&1 || true; }
trap stop EXIT
step() { echo "[${SECONDS}s] $*"; }

if [ -z "${PG_URL:-}" ]; then
  PGDIR=$RUN_DIR/pg
  LC_ALL=C initdb -D "$PGDIR" -U postgres -A trust -E UTF8 --locale=C > "$RUN_DIR/pg.log"
  LC_ALL=C pg_ctl -D "$PGDIR" -w -l "$RUN_DIR/pg.log" -o "-p 54461 -c listen_addresses=127.0.0.1 -c unix_socket_directories='' -c fsync=off" start >/dev/null
  PG_URL=postgresql://postgres@127.0.0.1:54461/postgres; PSQL="psql $PG_URL"
fi
secret() { openssl rand -hex 32; }
export DATABASE_URL=$PG_URL BETTER_AUTH_SECRET=$(secret) VAULT_KEY=run:$(openssl rand -base64 32) BETTER_AUTH_URL=http://localhost:5214 \
  BETTER_AUTH_TRUSTED_ORIGINS=http://localhost:5213,http://localhost:5214,https://localhost:5214 ELECTRIC_URL=http://127.0.0.1:30141 \
  S3_ENDPOINT=http://127.0.0.1:3951 S3_ACCESS_KEY=run S3_SECRET_KEY=$(secret) S3_BUCKET=exponential-attachments S3_REGION=garage \
  STEER_RELAY_URL=ws://localhost:4042 STEER_RELAY_SECRET=$(secret) PSQL
unset CARGO_TARGET_DIR EXP_GIT_DATA_DIR EXP_CODEMODE_TOKEN EXP_MCP_SESSION_ID EXP_MCP_TOKEN EXP_SERVER EXP_SESSION_TOKEN EXP_GIT_SERVER EXP_GIT_TOKEN EXP_ACCOUNT EXP_TOKEN

(cd "$R/apps/web" && bun run migrate) > "$RUN_DIR/migrate.log" 2>&1 || { tail -20 "$RUN_DIR/migrate.log"; exit 1; }
step "tables"
start() { local log=$1 dir=$2; shift 2; (cd "$dir" && exec "$@") > "$RUN_DIR/$log.log" 2>&1 & P+=($!); }
start standin "$R" bun "$HERE/standin.ts" 30141 3951
PORT=4042 start relay "$R/apps/steer-relay" bun src/index.ts
PORT=5213 NITRO_PORT=5213 BUN_CONFIG_MAX_HTTP_REQUESTS=65336 start web "$WEB_OUTPUT/.." bun "$WEB_OUTPUT/server/index.mjs"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" -addext "extendedKeyUsage=serverAuth" \
  -keyout "$RUN_DIR/tls.key" -out "$RUN_DIR/tls.crt" 2>/dev/null
start tls "$R" node "$HERE/tls.mjs" "$RUN_DIR/tls.crt" "$RUN_DIR/tls.key"
start proxy "$R" python3 -I "$HERE/proxy.py" "$RUN_DIR/mode"
for _ in $(seq 90); do curl -sf --cacert "$RUN_DIR/tls.crt" -o /dev/null https://localhost:5214/auth/login && curl -sf -o /dev/null localhost:4042/healthz && break; sleep 1; done
curl -sf --cacert "$RUN_DIR/tls.crt" -o /dev/null https://localhost:5214/auth/login || { echo "the web server is not up"; tail -20 "$RUN_DIR/web.log"; exit 1; }
step "web server"
(cd "$R/apps/web" && bun run seed:screenshots) > "$RUN_DIR/seed.log" 2>&1 || { tail -20 "$RUN_DIR/seed.log"; exit 1; }
step "accounts and data"
if [ -n "${SEALTOOL:-}" ]; then python3 -I "$HERE/seed.py" "$R"; step "encrypted chats"; fi
"$@"
