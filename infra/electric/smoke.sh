#!/bin/sh
# Proves an exponential-electric image boots, reports healthy, serves a shape
# and keeps that shape under ELECTRIC_STORAGE_DIR (/app/persistent, the volume
# the compose files mount). Usage: infra/electric/smoke.sh <image>
set -eu
image="$1"
net="exp-electric-smoke-$$"
pg="$net-pg"
el="$net-electric"
trap 'docker rm -f "$pg" "$el" >/dev/null 2>&1 || true; docker network rm "$net" >/dev/null 2>&1 || true' EXIT
docker network create "$net" >/dev/null
docker run -d --name "$pg" --network "$net" -e POSTGRES_PASSWORD=smoke -e POSTGRES_DB=exponential \
  postgres:18-alpine -c wal_level=logical >/dev/null
ok=
for _ in $(seq 60); do
  if docker exec "$pg" psql -U postgres -d exponential -tAc 'select 1' >/dev/null 2>&1; then ok=1; break; fi
  sleep 1
done
[ -n "$ok" ] || { docker logs "$pg"; echo "postgres did not come up" >&2; exit 1; }
sleep 2
docker exec "$pg" psql -U postgres -d exponential -v ON_ERROR_STOP=1 -qc \
  "create table smoke (id int primary key, title text); insert into smoke values (1, 'electric smoke')"
# The compose files' settings: the storage dir and the shape cap.
docker run -d --name "$el" --network "$net" -p 127.0.0.1:30000:3000 \
  -e DATABASE_URL="postgresql://postgres:smoke@$pg:5432/exponential?sslmode=disable" \
  -e ELECTRIC_INSECURE=true -e ELECTRIC_STORAGE_DIR=/app/persistent -e ELECTRIC_MAX_SHAPES=2000 \
  "$image" >/dev/null
ok=
for _ in $(seq 90); do
  if curl -fsS http://127.0.0.1:30000/v1/health 2>/dev/null | grep -q '"active"'; then ok=1; break; fi
  sleep 1
done
[ -n "$ok" ] || { docker logs "$el"; echo "electric never reported /v1/health active" >&2; exit 1; }
curl -fsS http://127.0.0.1:30000/v1/health; echo
body="$(curl -fsS 'http://127.0.0.1:30000/v1/shape?table=smoke&offset=-1')" || { docker logs "$el"; exit 1; }
echo "$body" | grep -q 'electric smoke' || { echo "the shape did not carry the row: $body" >&2; exit 1; }
docker exec "$el" sh -c 'test -n "$(ls -A /app/persistent)"' || { echo "nothing written to /app/persistent" >&2; exit 1; }
# Same release as upstream: the image starts /app/bin/entrypoint (there is no
# /app/bin/electric in electricsql/electric:1.8.1) on release 1.8.1.
docker exec "$el" sh -c 'test -x /app/bin/entrypoint && test -d /app/releases/1.8.1' || { echo "not the upstream 1.8.1 release layout" >&2; exit 1; }
echo "electric smoke: ok"
