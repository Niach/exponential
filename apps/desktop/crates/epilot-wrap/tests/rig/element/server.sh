#!/bin/sh
# The Element rig's throwaway Matrix homeserver (Tuwunel, one user-space
# binary from fetch.sh): bound to 127.0.0.1 only, federation off, no
# trusted key servers, no presence or anything else going out;
# registration only with `start --register` (a token this script made,
# for seed.py), off otherwise.
#
#   sh server.sh <rig dir> start [--register] | stop | status
#
# Its pid is in <rig>/hs/pid; `stop` ends only that pid, after checking it
# is this rig's tuwunel.
set -eu

PORT=${ELEMENT_RIG_PORT:-38461}
rig=${1:?usage: server.sh <rig dir> start [--register]|stop|status}
rig=$(cd "$rig" && pwd -P)
case "$rig" in "$(cd "$HOME/.cache" && pwd -P)"/exp-*) ;; *) echo "server.sh: the rig lives under ~/.cache/exp-<session>, not $rig" >&2; exit 2 ;; esac
what=${2:?usage: server.sh <rig dir> start [--register]|stop|status}
hs=$rig/hs
mkdir -p "$hs/db"
chmod 700 "$hs"
cd "$hs"

running() {
  [ -f "$hs/pid" ] || return 1
  pid=$(cat "$hs/pid")
  [ -r "/proc/$pid/cmdline" ] && tr '\0' ' ' <"/proc/$pid/cmdline" | grep -q "^$rig/bin/tuwunel "
}

case "$what" in
start)
  if running; then echo "tuwunel runs (pid $pid)"; exit 0; fi
  register=false
  [ "${3:-}" = --register ] && register=true
  if [ ! -s "$hs/registration-token" ]; then
    (umask 077; head -c 24 /dev/urandom | base64 | tr -d '/+=' >"$hs/registration-token")
  fi
  umask 077
  cat >"$hs/tuwunel.toml" <<EOF
[global]
server_name = "element-rig.test"
database_path = "$hs/db"
new_user_displayname_suffix = ""

[global.configuration]
error_on_unknown_opts = true

[global.http.listen]
address = ["127.0.0.1"]
port = $PORT

[global.federation]
enable = false

[global.federation.keys]
trusted_servers = []

[global.presence]
allow_local = false
allow_incoming = false
allow_outgoing = false

[global.registration]
enable = $register
token_file = "$hs/registration-token"

[global.logging]
filter = "warn"
journald = false
to_stderr = true
colors = false
EOF
  # The pid is the server's own (the shell execs it), detached from this one.
  setsid -f sh -c 'echo $$ >"$1/pid"; exec "$2" -c "$1/tuwunel.toml" >"$1/log" 2>&1 </dev/null' sh "$hs" "$rig/bin/tuwunel"
  i=0
  until curl -fs "http://127.0.0.1:$PORT/_matrix/client/versions" >/dev/null 2>&1; do
    i=$((i + 1))
    [ $i -lt 100 ] || { echo "tuwunel did not answer; its log:" >&2; tail -20 "$hs/log" >&2; exit 1; }
    sleep 0.1
  done
  echo "tuwunel on 127.0.0.1:$PORT (pid $(cat "$hs/pid"), registration $register)"
  ;;
stop)
  if running; then
    kill "$pid"
    i=0
    while [ -d "/proc/$pid" ] && [ $i -lt 50 ]; do i=$((i + 1)); sleep 0.1; done
    echo "tuwunel stopped (pid $pid)"
  else
    echo "tuwunel was not running"
  fi
  rm -f "$hs/pid"
  ;;
status)
  if running; then echo "tuwunel runs (pid $pid)"; else echo "tuwunel stopped"; exit 1; fi
  ;;
*) echo "server.sh: unknown $what" >&2; exit 2 ;;
esac
