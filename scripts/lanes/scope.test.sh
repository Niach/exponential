#!/bin/sh
# Self-check for lane.sh's memory scope (#EXP-2510, `bun run test:lanes`): a
# caller outside a session's run gets its job in a capped
# `systemd-run --user --scope`; a caller inside a run scope
# (`…/expbg.slice/run-exp-<session>-….scope`) keeps the job in its run, with
# no scope of its own. systemd-run is a stub that records its arguments and
# runs the command, and the cgroup comes from LANE_CGROUP_FILE.
set -u
export LANE_TARGET_GUARD=0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d "${TMPDIR:-/tmp}/exp-scope-test.XXXXXX")
trap 'rm -rf "$root"' EXIT
fails=0
ok() { echo "ok - $1"; }
no() { echo "not ok - $1"; fails=$((fails + 1)); }

export EXP_OWN_TARGET_ROOT="$root/targets" EXP_LANE_LOCK_ROOT="$root/locks" \
  EXP_SESSION_MANIFEST_DIR="$root/manifests" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state"
export LANE_QUEUE=0 LANE_MEMORY_WAIT=0 LANE_FREE_GB=999 LANE_LOG="$root/lanes.log"
unset LANE_MEMORY_MAX LANE_LIGHT_MEMORY_MAX
printf '#!/bin/sh\nexit 0\n' > "$root/no-sweep"; chmod +x "$root/no-sweep"
export LANE_SWEEP_CLI="$root/no-sweep"
mkdir -p "$root/locks" "$root/manifests" "$root/wt" "$root/bin"
wt="$root/wt/exp-scope-test"
git init -q "$wt" 2>/dev/null

# The stub: every call appends its arguments to calls; a real job (after
# `--`) runs, the probe (`… true`) just succeeds.
cat > "$root/bin/systemd-run" <<STUB
#!/bin/sh
echo "\$*" >> "$root/calls"
while [ \$# -gt 0 ] && [ "\$1" != -- ]; do shift; done
[ \$# -gt 0 ] && shift
[ \$# -gt 0 ] && exec "\$@"
exit 0
STUB
chmod +x "$root/bin/systemd-run"
export PATH="$root/bin:$PATH"

run_scope='0::/user.slice/user-1000.slice/user@1000.service/expbg.slice/run-exp-14d67651-4ab1-4051-a986-be18d339f668-925146x141.scope'
outside='0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.gnome.Terminal.slice/vte-spawn-1.scope'
lookalike='0::/user.slice/user-1000.slice/user@1000.service/app.slice/run-exp-fake.scope'

# job <cgroup line> <lane>: runs a lane job; prints the job's systemd-run call
# (empty = none) after the job's own output.
job() {
  printf '%s\n' "$1" > "$root/cgroup"
  : > "$root/calls"
  out=$(cd "$wt" && LANE_CGROUP_FILE="$root/cgroup" "$here/lane.sh" "$2" scope-test -- sh -c 'echo ran' 2>"$root/err")
  status=$?
  call=$(grep -- ' -- ' "$root/calls" | head -1)
}

if [ "$(uname -s)" != Linux ]; then
  echo "scope: no memory scopes off Linux, skipped"
  exit 0
fi

for lane in heavy android light; do
  job "$outside" "$lane"
  [ "$status" -eq 0 ] && [ "$out" = ran ] && ok "$lane outside a run: the job runs" || no "$lane outside a run: the job runs ($status, $out)"
  case "$call" in
    *--user*--scope*MemoryMax=*) ok "$lane outside a run: in a capped scope of its own" ;;
    *) no "$lane outside a run: in a capped scope of its own ($call)" ;;
  esac

  job "$run_scope" "$lane"
  [ "$status" -eq 0 ] && [ "$out" = ran ] && ok "$lane in a run: the job runs" || no "$lane in a run: the job runs ($status, $out)"
  [ -z "$call" ] && ok "$lane in a run: no scope, it stays in the run" || no "$lane in a run: no scope, it stays in the run ($call)"

  job "$lookalike" "$lane"
  case "$call" in
    *--user*--scope*MemoryMax=*) ok "$lane: a run-exp scope outside expbg.slice is no run" ;;
    *) no "$lane: a run-exp scope outside expbg.slice is no run ($call)" ;;
  esac
done

job "$run_scope" heavy
grep -q ' in-run owner=scope-test' "$LANE_LOG" && ok "the lane log says the job stayed in its run" || no "the lane log says the job stayed in its run"

# A cap of 0 keeps the old opt-out: no scope either way.
printf '%s\n' "$outside" > "$root/cgroup"; : > "$root/calls"
(cd "$wt" && LANE_MEMORY_MAX=0 LANE_CGROUP_FILE="$root/cgroup" "$here/lane.sh" heavy scope-test -- true 2>/dev/null)
grep -q -- ' -- ' "$root/calls" && no "LANE_MEMORY_MAX=0: no scope" || ok "LANE_MEMORY_MAX=0: no scope"

[ "$fails" -eq 0 ] && echo "scope: all ok" || { echo "scope: $fails failed"; exit 1; }
