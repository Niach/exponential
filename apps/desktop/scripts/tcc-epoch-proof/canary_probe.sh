#!/usr/bin/env bash
# #EXP-2827 review: what macOS grants for Screen Recording and Accessibility
# under rows of each requirement, printed as ROWS (nothing asserted), on the
# throwaway hosted Mac after proof.sh (same work dir, stand-in identity and
# builds). Four questions:
#   1. a copied-out canary (the signed canary copied to a fresh folder);
#   2. an OLD build nested inside a bundle that meets the new requirement:
#      (a) sealed by bundle.sh, (b) dropped into a copy of the signed app
#      afterwards (outer seal broken), (c) in a plain folder named like the
#      bundle, (d) next to the bundle;
#   3. a cache: an old copy granted, the row rewritten, each daemon restarted;
#   4. tccd's full lines (artifact).
set -uo pipefail
[ "${EXP_DISPOSABLE_MAC:-}" = 1 ] || { echo "canary_probe.sh: not a throwaway Mac"; exit 2; }
WORK="$1"; cd "$WORK"; . ./vars.sh
REPO="${GITHUB_WORKSPACE:?}"
DB="/Library/Application Support/com.apple.TCC/TCC.db"
START="$(date '+%Y-%m-%d %H:%M:%S')"
row() { printf 'ROW | %-58s | %s\n' "$1" "$2" | tee -a rows.txt; }
grant_hex() { # <service> <hex>
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='$1' AND client='$BUNDLE_ID';
    INSERT INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags, last_modified)
    VALUES ('$1', '$BUNDLE_ID', 0, 2, 4, 1, X'$2', 0, CAST(strftime('%s','now') AS INTEGER));"
}
fresh() { sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 3; }
as_row() { # <new|old> → rows for both services, tccd fresh
  local hex="$HEX"; [ "$1" = old ] && hex="$OLDHEX"
  grant_hex kTCCServiceScreenCapture "$hex"; grant_hex kTCCServiceAccessibility "$hex"; fresh
}
run() { "$WORK/disclaim_run" "$1" </dev/null 2>&1 | tail -1; }   # an executable, disclaimed

# The shapes (built once).
CANARY_NESTED="$WORK/canaried/Exponential.app/Contents/Helpers/ExpTccCanary.app"
COPYOUT="$(mktemp -d)/ExpTccCanary.app"; cp -R "$CANARY_NESTED" "$COPYOUT"
mkdir -p sealed tamper fakefolder/Exponential.app nextto
MACOS_SIGN_TIMESTAMP=none "$REPO/.github/actions/macos-app/bundle.sh" --binary standin --app-name Exponential \
  --bundle-id "$BUNDLE_ID" --executable exp-desktop --plist epoch2.plist --out-dir sealed --version 0.15.0 \
  --identity "$IDENTITY" --requirement "$(cat new.req)" --helper "$WORK/old/Exponential.app" >/dev/null 2>&1 \
  || echo "note: sealing an old build inside failed"
cp -R "$WORK/new/Exponential.app" tamper/ && mkdir -p tamper/Exponential.app/Contents/Helpers \
  && cp -R "$WORK/old/Exponential.app" tamper/Exponential.app/Contents/Helpers/Old.app
mkdir -p fakefolder/Exponential.app/Contents/Helpers && cp -R "$WORK/old/Exponential.app" fakefolder/Exponential.app/Contents/Helpers/Old.app
cp -R "$WORK/new/Exponential.app" nextto/ && cp -R "$WORK/old/Exponential.app" nextto/Old.app
codesign --verify --strict tamper/Exponential.app >/dev/null 2>&1 && row "tamper: outer seal" "still valid" || row "tamper: outer seal" "broken (as expected)"
OLD_EXE="Contents/MacOS/exp-desktop"
declare -a SHAPES=(
  "copied-out canary|$COPYOUT/Contents/MacOS/exp-tcc-canary"
  "nested canary (as before)|$CANARY_NESTED/Contents/MacOS/exp-tcc-canary"
  "(a) old build sealed inside epoch 2|$WORK/sealed/Exponential.app/Contents/Helpers/Exponential.app/$OLD_EXE"
  "(b) old build dropped into a copy of epoch 2|$WORK/tamper/Exponential.app/Contents/Helpers/Old.app/$OLD_EXE"
  "(c) old build in a folder named Exponential.app|$WORK/fakefolder/Exponential.app/Contents/Helpers/Old.app/$OLD_EXE"
  "(d) old build next to epoch 2|$WORK/nextto/Old.app/$OLD_EXE"
  "old build on its own|$WORK/old/Exponential.app/$OLD_EXE"
  "epoch 2 on its own|$WORK/new/Exponential.app/$OLD_EXE"
)
for which in new old; do
  as_row "$which"
  for shape in "${SHAPES[@]}"; do
    name="${shape%%|*}"; exe="${shape#*|}"
    [ -x "$exe" ] && row "$which row: $name" "$(run "$exe")" || row "$which row: $name" "not built"
  done
done

# 3. A cache: an old copy granted under an old row, kept running; the row
# rewritten to the new requirement with nothing restarted; then each restart.
as_row old
LOOP="$WORK/loop.txt"; rm -f "$LOOP"
STANDIN_LOOP="$LOOP" "$WORK/disclaim_run" "$WORK/old/Exponential.app/$OLD_EXE" &
LOOP_PID=$!; sleep 3
latest() { tail -1 "$LOOP" 2>/dev/null || echo "no line"; }
row "cache: old row: fresh old copy" "$(run "$WORK/old/Exponential.app/$OLD_EXE")"
row "cache: old row: running old copy" "$(latest)"
grant_hex kTCCServiceScreenCapture "$HEX"; grant_hex kTCCServiceAccessibility "$HEX"; sleep 2
row "cache: new row, nothing restarted: fresh old copy" "$(run "$WORK/old/Exponential.app/$OLD_EXE")"
row "cache: new row, nothing restarted: running old copy" "$(sleep 2; latest)"
step() { # <label> <command>
  eval "$2" 2>/dev/null; sleep 3
  row "cache: after $1: fresh old copy" "$(run "$WORK/old/Exponential.app/$OLD_EXE")"
  row "cache: after $1: running old copy" "$(sleep 2; latest)"
}
step "tccd -HUP" "sudo killall -HUP tccd"
step "the user's tccd restart" "killall tccd"
step "the system tccd restart" "sudo killall tccd"
step "replayd restart" "sudo killall replayd"
kill "$LOOP_PID" 2>/dev/null

# The canary carries NO entitlements and the hardened runtime.
ENTS="$(codesign -d --entitlements - --xml "$CANARY_NESTED" 2>/dev/null | tr -d '\n')"
FLAGS="$(codesign -dv "$CANARY_NESTED" 2>&1 | sed -n 's/.*flags=\(0x[0-9a-f]*\)(\([a-z,-]*\)).*/\1 \2/p')"
row "canary: entitlements" "${ENTS:-none}"
row "canary: code flags" "$FLAGS"

# 4. tccd's own lines, whole (artifact).
sudo log show --style compact --start "$START" --predicate 'process == "tccd"' > "$WORK/tccd.log" 2>/dev/null
grep -m3 'attempted to call' "$WORK/tccd.log" | cut -c1-1200
echo "rows: $(wc -l < rows.txt); tccd.log: $(wc -l < "$WORK/tccd.log") lines"

# The rows a later macOS must not change (they fail the job; every row above
# printed first).
bad=0
want() { grep -qF "ROW | $(printf '%-58s' "$1") | $2" rows.txt || { echo "WANTED: $1 → $2"; bad=1; }; }
want "new row: copied-out canary" "accessibility=false screen=false"
want "old row: copied-out canary" "accessibility=true screen=true"
for shape in "(b) old build dropped into a copy of epoch 2" "(c) old build in a folder named Exponential.app" "(d) old build next to epoch 2" "old build on its own"; do
  want "new row: $shape" "accessibility=false screen=false"
done
want "new row: epoch 2 on its own" "accessibility=true screen=true"
grep -qF "ROW | $(printf '%-58s' 'canary: entitlements') | none" rows.txt || { echo "WANTED: the canary has no entitlements"; bad=1; }
grep -F "ROW | $(printf '%-58s' 'canary: code flags')" rows.txt | grep -q runtime || { echo "WANTED: the canary has the hardened runtime"; bad=1; }
[ "$bad" = 0 ] && echo "PROOF ok: the canary rows hold" || { echo "PROOF FAILED: a canary row changed"; exit 1; }
