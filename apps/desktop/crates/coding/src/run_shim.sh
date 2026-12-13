#!/bin/sh
# Exponential #EXP-2351: an agent run's `systemd-run` (coding::run_shim).
# A `--user` unit started from inside a run without a `--slice` lands in the
# run's own slice (expbg.slice: the runs' memory cap) instead of app.slice,
# with the run's MemoryMax when the device sets one, and every `--user` unit
# carries the run's session id, so the device can name what escaped its run.
# Then the real systemd-run: the first one on PATH that is not this one.
set -f
here=$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd -P)
real=
saved_ifs=$IFS
IFS=:
for dir in $PATH; do
  [ -n "$dir" ] || continue
  [ "$(CDPATH= cd -- "$dir" 2>/dev/null && pwd -P)" = "$here" ] && continue
  # Another data dir's shim (a second backend's, or a daemon started from
  # inside a run) does what this one does: handing over to it would bounce
  # between the two forever.
  grep -q '^# Exponential #EXP-2351' "$dir/systemd-run" 2>/dev/null && continue
  if [ -f "$dir/systemd-run" ] && [ -x "$dir/systemd-run" ]; then
    real=$dir/systemd-run
    break
  fi
done
IFS=$saved_ifs
if [ -z "$real" ]; then
  echo "systemd-run: command not found" >&2
  exit 127
fi

# The options before the command: `--user`, and whether a slice was chosen.
user=
sliced=
skip=
for arg in "$@"; do
  if [ -n "$skip" ]; then
    skip=
    continue
  fi
  case $arg in
    --) break ;;
    --user) user=1 ;;
    --system) user= ;;
    --slice) sliced=1; skip=1 ;;
    --slice=* | --slice-inherit) sliced=1 ;;
    -p | --property | -u | --unit | -E | --setenv | -M | --machine | -H | --host | -C | --capsule | \
      --description | --uid | --gid | --nice | --working-directory | --service-type | --on-active | \
      --on-boot | --on-startup | --on-unit-active | --on-unit-inactive | --on-calendar | \
      --timer-property | --path-property | --socket-property) skip=1 ;;
    -*) ;;
    *) break ;;
  esac
done
[ -n "$user" ] || exec "$real" "$@"

# This run's slice: the parent of the scope this process lives in, under the
# user manager (`…/user@1000.service/expbg.slice/run-exp-<session>-….scope`).
cgroup=$(sed -n 's/^0:://p' "${EXP_RUN_SHIM_CGROUP_FILE:-/proc/self/cgroup}" 2>/dev/null)
parent=${cgroup%/*}
slice=${parent##*/}
case $cgroup in */user@*.service/*) ;; *) slice= ;; esac
case ${cgroup##*/} in *.scope) ;; *) slice= ;; esac
case $slice in *.slice) ;; *) slice= ;; esac

if [ -n "${EXP_MCP_SESSION_ID:-}" ]; then
  set -- "--setenv=EXP_MCP_SESSION_ID=$EXP_MCP_SESSION_ID" "$@"
fi
if [ -z "$sliced" ] && [ -n "$slice" ]; then
  if [ -n "${EXP_RUN_MEMORY_MAX:-}" ]; then
    set -- "--property=MemoryMax=$EXP_RUN_MEMORY_MAX" "$@"
  fi
  set -- "--slice=$slice" "$@"
  echo "systemd-run: Exponential starts this unit in $slice, under your run's memory cap; stop it before your session ends" >&2
fi
exec "$real" "$@"
