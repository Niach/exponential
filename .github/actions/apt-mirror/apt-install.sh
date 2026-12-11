#!/usr/bin/env bash
# `apt-get update` then `apt-get install "$@"`, 3 attempts with a backoff
# (#EXP-2699: the ede and eui / rust jobs found NO package, "Unable to locate
# package" for every one, exit 100: the lists were empty or stale at install
# time). Every CI install goes through here, after ./.github/actions/apt-mirror
# picked the mirror:
#   bash "$GITHUB_WORKSPACE/.github/actions/apt-mirror/apt-install.sh" -y <pkg>...
# An update that fails (non-zero, an `E:` line, or no package lists left
# behind) counts as a failed attempt; the third one fails the step loudly.
set -euo pipefail

sudo=""
[ "$(id -u)" -eq 0 ] || sudo="sudo"

update() {
  local out rc=0
  out="$($sudo apt-get update 2>&1)" || rc=$?
  printf '%s\n' "$out"
  if [ "$rc" -ne 0 ]; then
    echo "::warning::apt-get update exited $rc"
    return 1
  fi
  if grep -qE '^E:' <<<"$out"; then
    echo "::warning::apt-get update reported an error"
    return 1
  fi
  # Exit 0 with nothing to install from is exactly #EXP-2699's failure.
  if ! compgen -G '/var/lib/apt/lists/*_Packages*' >/dev/null; then
    echo "::warning::apt-get update left no package lists in /var/lib/apt/lists"
    return 1
  fi
}

attempts=3
for attempt in $(seq 1 "$attempts"); do
  if update; then
    if $sudo env DEBIAN_FRONTEND=noninteractive apt-get install "$@"; then exit 0; fi
    step="apt-get install"
  else
    step="apt-get update"
  fi
  if [ "$attempt" -lt "$attempts" ]; then
    delay=$((attempt * 15))
    echo "::warning::$step failed (attempt $attempt/$attempts); retrying in ${delay}s"
    sleep "$delay"
  fi
done

echo "::error::$step failed after $attempts attempts: apt-get install $*"
exit 1
