#!/usr/bin/env bash
# #EXP-2545: scripts/ci/bun-install.sh retries on a fresh package cache, and
# every Install step of eCode CI and GitHub's bun-install action goes through it.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/home/.bun/bin" "$work/tmp"
# A fake bun: fails its first N calls, logs each call's cache dir.
cat > "$work/home/.bun/bin/bun" <<'FAKE'
#!/usr/bin/env bash
n=$(( $(cat "$FAKE_STATE" 2>/dev/null || echo 0) + 1 ))
echo "$n" > "$FAKE_STATE"
echo "${BUN_INSTALL_CACHE_DIR:-shared} $*" >> "$FAKE_LOG"
[ "$n" -gt "$FAKE_FAILS" ]
FAKE
chmod +x "$work/home/.bun/bin/bun"
run() { HOME="$work/home" RUNNER_TEMP="$work/tmp" BUN_INSTALL_BACKOFF_S=0 FAKE_STATE="$work/state" FAKE_LOG="$work/log" FAKE_FAILS="$1" bash "$root/scripts/ci/bun-install.sh"; }
fail() { echo "FAIL: $*"; cat "$work/log" 2>/dev/null; exit 1; }

rm -f "$work/state" "$work/log"; run 2 >/dev/null || fail "two bad tries then a good one must pass"
[ "$(wc -l < "$work/log")" -eq 3 ] || fail "three tries expected"
first=$(sed -n 1p "$work/log" | cut -d' ' -f1); second=$(sed -n 2p "$work/log" | cut -d' ' -f1); third=$(sed -n 3p "$work/log" | cut -d' ' -f1)
[ "$first" = shared ] || fail "the first try uses the runner's cache"
[ "$second" != shared ] && [ "$third" != shared ] && [ "$second" != "$third" ] || fail "each retry gets its own empty cache"
grep -q -- "install --frozen-lockfile" "$work/log" || fail "frozen lockfile"
[ -z "$(ls "$work/tmp")" ] || fail "retry caches are removed after"

rm -f "$work/state" "$work/log"; if run 5 >/dev/null 2>&1; then fail "three bad tries must fail"; fi
[ "$(wc -l < "$work/log")" -eq 3 ] || fail "stops after three tries"

# Every install in eCode CI and the GitHub action goes through the script.
if grep -n 'bun install --frozen-lockfile' "$root/.exponential/ci.json" "$root/.github/actions/bun-install/action.yml"; then
  fail "a bare bun install (use scripts/ci/bun-install.sh)"
fi
grep -q 'scripts/ci/bun-install.sh' "$root/.github/actions/bun-install/action.yml" || fail "the action runs the script"
echo "bun-install: ok"
