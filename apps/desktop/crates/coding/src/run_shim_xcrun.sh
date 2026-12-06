#!/bin/sh
# Exponential: an agent run's `xcrun` on macOS (coding::run_shim).
# A simulator the run creates (`xcrun simctl create …`, ~5-30 GB each) is
# listed in the session's manifest (`sim <udid>`, the format of
# scripts/lanes/session-manifest.sh), so the device deletes it when the
# session ends (coding::session_manifest). Everything else, and the call
# itself, is the real xcrun's: the first one on PATH that is not this one.
set -f
here=$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd -P)
real=
saved_ifs=$IFS
IFS=:
for dir in $PATH; do
  [ -n "$dir" ] || continue
  [ "$(CDPATH= cd -- "$dir" 2>/dev/null && pwd -P)" = "$here" ] && continue
  if [ -f "$dir/xcrun" ] && [ -x "$dir/xcrun" ]; then
    real=$dir/xcrun
    break
  fi
done
IFS=$saved_ifs
if [ -z "$real" ]; then
  echo "xcrun: command not found" >&2
  exit 127
fi

session=${EXP_MCP_SESSION_ID:-}
case $session in
  '' | *[!A-Za-z0-9-]*) exec "$real" "$@" ;;
esac

# Is this `[xcrun options] simctl [simctl options] create …`?
stage=xcrun
skip=
create=
for arg in "$@"; do
  if [ -n "$skip" ]; then
    skip=
    continue
  fi
  case $stage:$arg in
    xcrun:--sdk | xcrun:-sdk | xcrun:--toolchain | xcrun:-toolchain) skip=1 ;;
    xcrun:-f | xcrun:--find | xcrun:--show-*) break ;;
    xcrun:-*) ;;
    xcrun:simctl) stage=simctl ;;
    xcrun:*) break ;;
    simctl:--set | simctl:--profiles) skip=1 ;;
    simctl:-*) ;;
    simctl:create) create=1; break ;;
    *) break ;;
  esac
done
[ -n "$create" ] || exec "$real" "$@"

out=$(mktemp "${TMPDIR:-/tmp}/exp-xcrun.XXXXXX") || exec "$real" "$@"
"$real" "$@" > "$out"
status=$?
cat "$out"
udid=$(tr -d ' \r\n' < "$out")
rm -f "$out"
[ "$status" -eq 0 ] || exit "$status"

h='[0-9A-Fa-f]'
case $udid in
  $h$h$h$h$h$h$h$h-$h$h$h$h-$h$h$h$h-$h$h$h$h-$h$h$h$h$h$h$h$h$h$h$h$h) ;;
  *) exit 0 ;;
esac
manifests=${EXP_SESSION_MANIFEST_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/exponential/session-manifests}
file=$manifests/$session
line=$(printf 'sim\t%s' "$udid")
if ! grep -qxF "$line" "$file" 2>/dev/null; then
  mkdir -p "$manifests" 2>/dev/null && printf '%s\n' "$line" >> "$file" 2>/dev/null
fi
exit 0
