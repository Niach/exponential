#!/usr/bin/env bash
# #EXP-2360 → #EXP-2545: `bun install --frozen-lockfile`, retried. The
# registry's tarballs sometimes arrive truncated (`Integrity check failed for
# tarball`, `Fail extracting tarball`, a different package each time), and a
# corrupt entry in a runner's package cache fails every later install the same
# way. Up to BUN_INSTALL_ATTEMPTS tries (3); every retry starts from an EMPTY
# package cache of its own (BUN_INSTALL_CACHE_DIR under the job's temp dir),
# so nothing a failed try left behind is reused and a self-hosted runner's
# shared cache is never wiped under a neighbouring job. Bun's integrity check
# stays as it is. ONE implementation for GitHub's `bun-install` action and
# eCode CI's Install steps (.exponential/ci.json).
set -uo pipefail
export PATH="$HOME/.bun/bin:$PATH"
attempts="${BUN_INSTALL_ATTEMPTS:-3}"
temp="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
retry_caches=()
cleanup() { [ "${#retry_caches[@]}" -eq 0 ] || rm -rf "${retry_caches[@]}"; }
trap cleanup EXIT
for attempt in $(seq 1 "$attempts"); do
  bun install --frozen-lockfile "$@" && exit 0
  [ "$attempt" -lt "$attempts" ] || break
  cache="$(mktemp -d "$temp/bun-install-cache-$attempt.XXXXXX")" || exit 1
  retry_caches+=("$cache")
  export BUN_INSTALL_CACHE_DIR="$cache"
  echo "::warning::bun install failed (try $attempt of $attempts); retrying with an empty package cache"
  sleep $((attempt * ${BUN_INSTALL_BACKOFF_S:-10}))
done
echo "::error::bun install failed $attempts times"
exit 1
