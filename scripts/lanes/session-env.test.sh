#!/bin/sh
# Self-check for session-env.sh: a lane job (every lane) sees none of the
# person's display, session-bus, audio or eDE variables, and on Linux it gets
# a private, empty XDG_RUNTIME_DIR that lane.sh removes afterwards
# (`bun run test:lanes`). The names come from session-env.sh itself, so a
# name added there is checked here without editing this file.
set -u
export LANE_TARGET_GUARD=0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-session-env-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

export EXP_OWN_TARGET_ROOT="$root/targets" EXP_LANE_LOCK_ROOT="$root/locks" \
  EXP_SESSION_MANIFEST_DIR="$root/manifests" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state"
export LANE_QUEUE=0 LANE_MEMORY_WAIT=0 LANE_MEMORY_MAX=0 LANE_LIGHT_MEMORY_MAX=0 LANE_FREE_GB=999
unset LANE_LOG
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"; chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep"
mkdir -p "$root/locks" "$root/manifests" "$root/wt" "$root/person-run"
. "$here/session-env.sh"
wt="$root/wt/exp-session-test"
git init -q "$wt" 2>/dev/null

# The person's session, as a lane.sh caller inherits it: every listed name,
# one name per prefix, and a multi-line value.
for n in $SESSION_ENV_NAMES; do export "$n=person-$n"; done
for p in $SESSION_ENV_PREFIXES; do export "${p}PROBE_SOCKET=person-$p"; done
export EDE_CONTROL_FD=7 EXP_COMPUTER_TOKEN=secret
export XDG_RUNTIME_DIR="$root/person-run"
export EXP_MCP_SESSION_ID=keep-me CARGO_TARGET_DIR="$root/shared"
export EXP_SESSION_ENV_MULTI='first
EDE_IN_A_VALUE=not-a-name'
want_gone=$(session_env_names | sort -u)
printf '%s\n' "$want_gone" | grep -qx EDE_IN_A_VALUE && no "a line of a value is no name" || ok "a line of a value is no name"
[ "$(printf '%s\n' "$want_gone" | grep -c .)" -ge 25 ] && ok "session_env_names finds every name set here" \
  || no "session_env_names finds every name set here ($(printf '%s\n' "$want_gone" | grep -c .))"

for lane in light heavy android; do
  seen=$(cd "$wt" && "$here/lane.sh" "$lane" se-test -- sh -c 'env; echo "RUNDIR_MODE=$(ls -ld "$XDG_RUNTIME_DIR" | cut -c1-10)"; echo "RUNDIR_FILES=$(ls -A "$XDG_RUNTIME_DIR" | wc -l)"' 2>"$root/err")
  leaked=
  for n in $want_gone; do
    printf '%s\n' "$seen" | grep -q "^$n=" && leaked="$leaked $n"
  done
  [ -z "$leaked" ] && ok "$lane: the job sees none of the session's variables" || no "$lane: the job sees none of the session's variables (leaked:$leaked)"
  printf '%s\n' "$seen" | grep -qx "EXP_MCP_SESSION_ID=keep-me" && printf '%s\n' "$seen" | grep -q "^CARGO_TARGET_DIR=" \
    && ok "$lane: the rest of the environment stays" || no "$lane: the rest of the environment stays"
  # #EXP-2979: the job knows its lane (apps/web/vitest.config.ts asks).
  printf '%s\n' "$seen" | grep -qx "EXP_LANE=$lane" && ok "$lane: EXP_LANE names the lane" || no "$lane: EXP_LANE names the lane"
  rd=$(printf '%s\n' "$seen" | sed -n 's/^XDG_RUNTIME_DIR=//p')
  if [ "$(uname -s)" = Linux ]; then
    case "$rd" in
      '' | "$root/person-run") no "$lane: a private XDG_RUNTIME_DIR ($rd)" ;;
      *) ok "$lane: a private XDG_RUNTIME_DIR" ;;
    esac
    printf '%s\n' "$seen" | grep -qx 'RUNDIR_MODE=drwx------' && printf '%s\n' "$seen" | grep -qx 'RUNDIR_FILES=0' \
      && ok "$lane: it is empty and only the user's" || no "$lane: it is empty and only the user's"
    [ -n "$rd" ] && [ ! -e "$rd" ] && ok "$lane: lane.sh removes it afterwards" || no "$lane: lane.sh removes it afterwards ($rd)"
  else
    [ -z "$rd" ] && ok "$lane: no XDG_RUNTIME_DIR off Linux" || no "$lane: no XDG_RUNTIME_DIR off Linux ($rd)"
  fi
done

# The person's agents: gone by default, kept with LANE_KEEP_AGENTS=1.
for v in SSH_AUTH_SOCK GPG_AGENT_INFO; do
  printf '%s\n' "$want_gone" | grep -qx "$v" && ok "$v is stripped by default" || no "$v is stripped by default"
done
seen=$(cd "$wt" && LANE_KEEP_AGENTS=1 "$here/lane.sh" light se-test -- sh -c 'echo "ssh=${SSH_AUTH_SOCK:-}"; echo "display=${DISPLAY:-}"' 2>/dev/null)
printf '%s\n' "$seen" | grep -qx "ssh=person-SSH_AUTH_SOCK" && printf '%s\n' "$seen" | grep -qx "display=" \
  && ok "LANE_KEEP_AGENTS=1 keeps the agents and nothing else" || no "LANE_KEEP_AGENTS=1 keeps the agents and nothing else ($seen)"

# A job that needs a display sets its own: lane.sh only clears the inherited.
seen=$(cd "$wt" && "$here/lane.sh" light se-test -- sh -c 'DISPLAY=:190 sh -c "echo \$DISPLAY"' 2>/dev/null)
[ "$seen" = ":190" ] && ok "a job can still start and name its own display" || no "a job can still start and name its own display ($seen)"

[ "$fails" -eq 0 ] && echo "session-env: all ok" || { echo "session-env: $fails failed"; exit 1; }
