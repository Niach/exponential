#!/bin/bash
# usage: exposure.sh   FAILS (exit 1) when anything internal-only is reachable from outside: a Coolify
# resource with a domain not on PUBLIC_HOSTS (Electric, the DBs, Valkey, GlitchTip workers, the
# embedder…), a database that is public or keeps a public port, a host port mapping, a Traefik router
# for a host not on the list, or a host port published by anything but coolify-proxy on 80/443.
# (2026-12-02: staging Electric sat on an sslip.io domain with ELECTRIC_INSECURE.)
# exit 0 = clean · 1 = exposed · 2 = could not run (API/ssh: never a result)
#   EXPOSURE_FIXTURES=<dir>  read the inputs from <dir> instead (tests; DRY_RUN defaults to fixtures/exposure/clean)
# Coolify API: the `coolify` CLI's context ($EXP_COOLIFY_CONTEXT, else its default) in
# $EXP_COOLIFY_CONFIG (default ~/.config/coolify/config.json); the token goes to curl on stdin, never argv.
. "$(dirname "$0")/env.sh"
PUBLIC_HOSTS="app.exponential.at next.exponential.at exponential.at steer.exponential.at steer-next.exponential.at
  bridge.agentremotecontrols.com push.agentremotecontrols.com
  push.exponential.at ui.exponential.at pkg.exponential.at relay.exponential.at flash.exponential.at
  flash.agentremotecontrols.com agentremotecontrols.com www.agentremotecontrols.com
  straehhuber.com www.straehhuber.com"
[ -n "$DRY_RUN" ] && : "${EXPOSURE_FIXTURES:=$REL/fixtures/exposure/clean}"
D=${EXPOSURE_FIXTURES:-}
if [ -z "$D" ]; then
  need EXP_SSH; D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
  capi() { python3 - "$1" <<'PY' | curl -sS -m 30 -f -K - || return 1
import json, os, sys
c = json.load(open(os.environ.get("EXP_COOLIFY_CONFIG") or os.path.expanduser("~/.config/coolify/config.json")))
want = os.environ.get("EXP_COOLIFY_CONTEXT")
i = [x for x in c["instances"] if (x.get("name") == want if want else x.get("default"))][0]
print(f'url = "{i["fqdn"].rstrip("/")}/api/v1{sys.argv[1]}"\nheader = "Authorization: Bearer {i["token"]}"')
PY
  }
  for r in applications databases services; do
    capi /$r >"$D/$r.json" 2>"$D/err" || { echo "exposure: CHECK COULD NOT RUN (Coolify /$r: $(head -c 200 "$D/err"))"; exit 2; }; done
  # published host ports (name|ports) and every Traefik Host rule: container labels + the file provider
  on_host 'docker ps --format "{{.Names}}|{{.Ports}}"' >"$D/published.txt" \
    && on_host 'docker ps -q | xargs -r docker inspect -f "{{.Name}}{{range \$k, \$v := .Config.Labels}}{{\"\\n\"}}{{\$k}}={{\$v}}{{end}}" | grep -E "^traefik\.(http|tcp|udp)\.routers\..*\.rule="; grep -rhoE "rule: .*" /data/coolify/proxy/dynamic/ 2>/dev/null; true' >"$D/routers.txt" \
    || { echo "exposure: CHECK COULD NOT RUN (ssh)"; exit 2; }
fi
PUBLIC_HOSTS="$PUBLIC_HOSTS" python3 - "$D" <<'PY'
import json, os, re, sys
from urllib.parse import urlparse
d = sys.argv[1]; ok = set(os.environ["PUBLIC_HOSTS"].split()); bad = []
load = lambda f: json.load(open(os.path.join(d, f)))
def hosts(fqdn):
    return [urlparse(u.strip() if "://" in u else "http://" + u.strip()).hostname for u in (fqdn or "").split(",") if u.strip()]
def domains(kind, name, fqdn):
    for h in hosts(fqdn):
        if h not in ok: bad.append(f"{kind} {name}: domain {h} is not on the public list")
def db(kind, name, x):
    if x.get("is_public"): bad.append(f"{kind} {name}: is_public")
    if x.get("public_port"): bad.append(f"{kind} {name}: public_port {x['public_port']} (clear it even when not public)")
for a in load("applications.json"):
    domains("app", a.get("name"), a.get("fqdn"))
    if (a.get("ports_mappings") or "").strip(): bad.append(f"app {a.get('name')}: host port mapping {a['ports_mappings']}")
for x in load("databases.json"): db("database", x.get("name"), x)
for s in load("services.json"):
    for a in s.get("applications") or []:
        domains("service app", f"{s.get('name')}/{a.get('name')}", a.get("fqdn"))
        if (a.get("ports") or "").strip(): bad.append(f"service app {s.get('name')}/{a.get('name')}: host ports {a['ports']}")
    for x in s.get("databases") or []: db("service db", f"{s.get('name')}/{x.get('name')}", x)
for line in open(os.path.join(d, "routers.txt")):
    for h in re.findall(r"Host(?:SNI)?\(([^)]*)\)", line):
        for h in re.findall(r"`([^`]*)`", h):
            if h not in ok: bad.append(f"traefik router for {h} is not on the public list ({line.strip()[:120]})")
for line in open(os.path.join(d, "published.txt")):
    name, _, ports = line.strip().partition("|")
    for m in re.finditer(r"(?<![\w.:\[])(?!127\.)((?:\d+\.){3}\d+|\[[0-9a-f:]*\]):(\d+)->(\d+)/(\w+)", ports):
        host, proto = m.group(2), m.group(4)
        if m.group(1) == "[::1]": continue
        if not (name == "coolify-proxy" and host in ("80", "443")):
            bad.append(f"container {name}: publishes host port {host}/{proto}")
n = lambda f: sum(1 for l in open(os.path.join(d, f)) if l.strip())
print(f"exposure: checked {len(load('applications.json'))} apps, {len(load('databases.json'))} databases, {len(load('services.json'))} services, "
      f"{n('routers.txt')} traefik rules, {n('published.txt')} containers against {len(ok)} public hosts")
for b in dict.fromkeys(bad): print("EXPOSED:", b)
print("exposure: " + (f"FAILED ({len(set(bad))} finding(s)): internal-only resources reachable" if bad else "clean"))
sys.exit(1 if bad else 0)
PY
