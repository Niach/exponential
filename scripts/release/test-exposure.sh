#!/bin/bash
# exposure.sh against fixtures (no network, no host): the clean set passes; every way an
# internal-only resource gets reachable FAILS; webdeploy.sh and advert.sh stop before touching
# anything when it fails. Run by test-tagkeep.sh (CI: test.yml `release-scripts`).
set -u; R=$(cd "$(dirname "$0")" && pwd); fail=0; CLEAN=$R/fixtures/exposure/clean
pass() { echo "PASS $1"; }; bad() { echo "FAIL $1"; echo "$2" | sed 's/^/    /'; fail=1; }
TMPS=(); trap 'rm -rf "${TMPS[@]}"' EXIT
# variant <python mutating `j` (the loaded file) or appending to a text file>: a copy of the clean set
variant() { local v; v=$(mktemp -d); TMPS+=("$v"); cp "$CLEAN"/* "$v/"; python3 - "$v" "$1" "$2" <<'PY'
import json, os, sys
d, f, code = sys.argv[1:]; p = os.path.join(d, f)
if f.endswith(".json"):
    j = json.load(open(p)); exec(code); json.dump(j, open(p, "w"))
else:
    open(p, "a").write(code + "\n")
PY
  echo "$v"; }
expect() { local name=$1 dir=$2 want=$3 out rc; out=$(EXPOSURE_FIXTURES=$dir DRY_RUN=1 "$R/exposure.sh" 2>&1); rc=$?
  [[ $rc == 1 && $out == *"$want"* && $out == *"exposure: FAILED"* ]] && pass "exposure: $name fails" || bad "exposure: $name (rc=$rc)" "$out"; }

out=$(DRY_RUN=1 "$R/exposure.sh" 2>&1); rc=$?
[[ $rc == 0 && $out == *"exposure: clean"* ]] && pass "exposure: the clean set passes (DRY_RUN default)" || bad "exposure clean rc=$rc" "$out"

expect "an internal app on an sslip.io domain (2026-12-02)" \
  "$(variant applications.json 'j[2]["fqdn"] = "http://electric-next.46.225.140.133.sslip.io"')" \
  "app exponential-electric: domain electric-next.46.225.140.133.sslip.io is not on the public list"
expect "a public app with an extra domain" \
  "$(variant applications.json 'j[0]["fqdn"] = "https://app.exponential.at,https://debug.exponential.at:8443"')" "domain debug.exponential.at"
expect "a host port mapping" "$(variant applications.json 'j[4]["ports_mappings"] = "3001:3000"')" "app exp-embedder: host port mapping 3001:3000"
expect "a public database" "$(variant databases.json 'j[1]["is_public"] = True; j[1]["public_port"] = 5433')" "database exponential-next-postgres: is_public"
expect "a stale public port on a private database" "$(variant databases.json 'j[0]["public_port"] = 54322')" \
  "database exponential-postgres: public_port 54322"
expect "a service app with a domain" "$(variant services.json 'j[1]["applications"][0]["fqdn"] = "https://valkey.example.com"')" \
  "service app glitchtip/valkey: domain valkey.example.com"
expect "a public service database" "$(variant services.json 'j[1]["databases"][0]["is_public"] = True')" "service db glitchtip/postgres: is_public"
expect "a Traefik router for an unlisted host" "$(variant routers.txt 'traefik.http.routers.x.rule=Host(`electric.sslip.io`)')" \
  "traefik router for electric.sslip.io"
expect "the proxy publishing 8080" "$(variant published.txt 'coolify-proxy|0.0.0.0:80->80/tcp, 0.0.0.0:8080->8080/tcp, [::]:8080->8080/tcp')" \
  "container coolify-proxy: publishes host port 8080/tcp"
expect "a container publishing a port" "$(variant published.txt 'pgnext|0.0.0.0:54323->5432/tcp')" "container pgnext: publishes host port 54323/tcp"

# the deploy scripts stop at once: nothing touched
dirty=$(variant databases.json 'j[0]["public_port"] = 54322')
out=$(DRY_RUN=1 EXPOSURE_FIXTURES=$dirty FAKE_TAG=latest FAKE_RUNNING=sha-1234567 "$R/advert.sh" CLIENT_LATEST_VERSION_DESKTOP=9.9.9 2>&1); rc=$?
[[ $rc == 1 && $out == *"EXPOSURE CHECK FAILED"* && $out != *"coolify app"* ]] && pass "advert: an exposure stops it before any change" || bad "advert exposure rc=$rc" "$out"
out=$(DRY_RUN=1 EXPOSURE_FIXTURES=$dirty "$R/webdeploy.sh" bbbbbbb 2>&1); rc=$?
[[ $rc == 1 && $out == *"EXPOSURE CHECK FAILED"* && $out != *shares* && $out != *"tags before"* ]] \
  && pass "webdeploy: an exposure stops it before the shares check and any deploy" || bad "webdeploy exposure rc=$rc" "$out"
exit $fail
