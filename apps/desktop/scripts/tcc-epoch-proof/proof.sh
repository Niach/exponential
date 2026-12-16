#!/usr/bin/env bash
# #EXP-2827 (option 1b): the permission epoch, proved with STAND-INS on a
# throwaway hosted Mac (SIP off, password-free sudo): a self-signed code
# signing identity instead of our Developer ID, a tiny stand-in executable
# instead of the app. What it proves is the shape: the requirement the
# release signs with, that macOS's TCC keeps a grant to it, that an older
# build fails it while a later epoch-2 build meets it, the reset the app
# runs, and the updater's install path between such bundles. The real chain
# (Developer ID, notarised DMG) waits for the signed candidate.
#
#   proof.sh <work dir>     needs: the repo checkout as cwd; run only where
#                           EXP_DISPOSABLE_MAC=1 (it edits the system TCC.db)
set -euo pipefail
[ "${EXP_DISPOSABLE_MAC:-}" = 1 ] || { echo "proof.sh: not a throwaway Mac (EXP_DISPOSABLE_MAC=1)"; exit 2; }
WORK="$1"; mkdir -p "$WORK"; cd "$WORK"
REPO="${GITHUB_WORKSPACE:?}"
BUNDLE_ID=at.exponential.desktop
ok() { echo "PROOF ok: $*"; }
fail() { echo "PROOF FAILED: $*"; exit 1; }

# --- a stand-in identity (self-signed, trusted for code signing) ------------
cat > cert.cnf <<'CNF'
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = Exponential TCC epoch stand-in
OU = STANDIN
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -config cert.cnf -keyout key.pem -out cert.pem 2>/dev/null
openssl pkcs12 -export -legacy -inkey key.pem -in cert.pem -out id.p12 -passout pass:standin 2>/dev/null \
  || openssl pkcs12 -export -inkey key.pem -in cert.pem -out id.p12 -passout pass:standin
KC="$WORK/standin.keychain-db"
security create-keychain -p standin "$KC"
security set-keychain-settings "$KC"
security unlock-keychain -p standin "$KC"
security import id.p12 -k "$KC" -P standin -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k standin "$KC" >/dev/null
security list-keychains -d user -s "$KC" $(security list-keychains -d user | sed s/\"//g)
sudo security add-trusted-cert -d -r trustRoot -p codeSign -k /Library/Keychains/System.keychain cert.pem
IDENTITY="$(security find-identity -v -p codesigning "$KC" | awk 'NR==1{print $2}')"
[ -n "$IDENTITY" ] || fail "no stand-in identity"
LEAF="$(openssl x509 -in cert.pem -outform der | shasum -a 1 | awk '{print toupper($1)}')"
# The release's requirement has Apple's Developer ID chain and our team; the
# stand-in names the stand-in leaf instead. The epoch clause is the same.
OLD_DR="identifier \"$BUNDLE_ID\" and certificate leaf = H\"$LEAF\""
NEW_DR="$OLD_DR and info [ExpTccEpoch] = \"2\""
printf '%s\n' "$OLD_DR" > old.req
printf '%s\n' "$NEW_DR" > new.req
ok "stand-in identity $IDENTITY (leaf $LEAF)"

# --- the stand-in builds, through the release's own bundle.sh ----------------
swiftc -O "$REPO/apps/desktop/scripts/tcc-epoch-proof/standin.swift" -o standin
grep -q ExpTccEpoch "$REPO/apps/desktop/assets/packaging/Info.plist" || fail "Info.plist has no ExpTccEpoch"
cp "$REPO/apps/desktop/assets/packaging/Info.plist" epoch2.plist
cp epoch2.plist old.plist
/usr/libexec/PlistBuddy -c 'Delete :ExpTccEpoch' old.plist
build() { # <out dir> <plist> <version> [requirement]
  local args=(--binary standin --app-name Exponential --bundle-id "$BUNDLE_ID" --executable exp-desktop
    --plist "$2" --out-dir "$1" --version "$3" --identity "$IDENTITY")
  [ -n "${4:-}" ] && args+=(--requirement "$4")
  MACOS_SIGN_TIMESTAMP=none "$REPO/.github/actions/macos-app/bundle.sh" "${args[@]}"
}
mkdir -p old new new2 plain
build old old.plist 0.14.209 "$OLD_DR" >/dev/null
build new epoch2.plist 0.15.0 "$NEW_DR" >/dev/null
build new2 epoch2.plist 0.15.1 "$NEW_DR" >/dev/null
build plain epoch2.plist 0.15.0 >/dev/null
codesign -d -r- new/Exponential.app 2>&1 | grep -q 'ExpTccEpoch' || fail "the epoch build does not carry the requirement"
ok "bundle.sh signs with the requirement given"
codesign -d -r- plain/Exponential.app 2>&1 | grep -q 'ExpTccEpoch' && fail "bundle.sh without --requirement changed the default"
ok "bundle.sh without --requirement keeps codesign's default (spezl untouched)"
if MACOS_SIGN_TIMESTAMP=none "$REPO/.github/actions/macos-app/bundle.sh" --binary standin --app-name Bad --bundle-id x --executable x \
  --plist old.plist --out-dir plain --identity "$IDENTITY" --requirement 'identifier "x" and ; rm -rf /' >/dev/null 2>&1; then
  fail "a requirement that does not compile was accepted"
fi
ok "a requirement that does not compile is refused (data, never run)"

codesign --verify --strict -R new.req new/Exponential.app && ok "epoch 2 meets the new requirement" || fail "epoch 2 fails the new requirement"
codesign --verify --strict -R new.req new2/Exponential.app && ok "a later epoch-2 build meets it" || fail "a later epoch-2 build fails it"
codesign --verify --strict -R new.req old/Exponential.app 2>/dev/null && fail "the old build meets the new requirement" || ok "the old build fails the new requirement"
codesign --verify --strict -R old.req new/Exponential.app && ok "epoch 2 still meets the OLD requirement (its other grants stay)" || fail "epoch 2 fails the old requirement"

# --- TCC keeps a grant to the requirement -----------------------------------
DB="/Library/Application Support/com.apple.TCC/TCC.db"
csreq -r new.req -b new.csreq
HEX="$(xxd -p new.csreq | tr -d '\n')"
grant() { # <service>
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='$1' AND client='$BUNDLE_ID';
    INSERT INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags, last_modified)
    VALUES ('$1', '$BUNDLE_ID', 0, 2, 4, 1, X'$HEX', 0, CAST(strftime('%s','now') AS INTEGER));"
}
rows() { sudo sqlite3 "$DB" "SELECT count(*) FROM access WHERE client='$BUNDLE_ID' AND service IN ('kTCCServiceScreenCapture','kTCCServiceAccessibility');"; }
grant kTCCServiceScreenCapture
grant kTCCServiceAccessibility
sudo killall -HUP tccd 2>/dev/null || true
ask() { # <app dir> → the stand-in's line
  rm -f out.txt
  STANDIN_OUT="$WORK/out.txt" open -n -W --env "STANDIN_OUT=$WORK/out.txt" "$1/Exponential.app"
  cat out.txt
}
mkdir -p elsewhere && cp -R old/Exponential.app elsewhere/
for build in new new2 old elsewhere; do echo "TCC $build: $(ask "$build")"; done
ask new | grep -q 'accessibility=true screen=true' && ok "TCC grants epoch 2 under the new requirement" || fail "TCC refused epoch 2"
ask new2 | grep -q 'accessibility=true screen=true' && ok "TCC grants a later epoch-2 build" || fail "TCC refused a later epoch-2 build"
ask elsewhere | grep -q 'accessibility=false screen=false' && ok "TCC refuses the old build (from another path)" || fail "TCC granted the old build"

# --- the reset the app runs (its own id, as the person, no root) -------------
[ "$(rows)" = 2 ] || fail "the grant rows are not there before the reset"
for service in ScreenCapture Accessibility; do /usr/bin/tccutil reset "$service" "$BUNDLE_ID"; done
[ "$(rows)" = 0 ] && ok "tccutil reset (no root, the app's command line) removes both grants" || fail "rows left after the reset"
ask new | grep -q 'accessibility=false screen=false' && ok "after the reset epoch 2 asks again" || fail "epoch 2 still granted after the reset"

# --- the updater's install path between such bundles -------------------------
hdiutil create -quiet -fs HFS+ -volname Exponential -srcfolder new/Exponential.app new.dmg
hdiutil create -quiet -fs HFS+ -volname Exponential -srcfolder new2/Exponential.app new2.dmg
mkdir -p installed && cp -R old/Exponential.app installed/
echo "$WORK/installed/Exponential.app" > bundle.path
echo "$WORK/new.dmg" > first.dmg
echo "$WORK/new2.dmg" > second.dmg
ok "stand-in DMGs ready for the updater test"

# --- the canary (#EXP-2827 review P1/P2) --------------------------------------
# A tiny bundle INSIDE the app: the same bundle id, the same signature, but NO
# epoch key, so it meets only the OLD requirement. Started with its
# responsibility disclaimed it asks TCC for itself: if it is granted, the
# stored row accepts old builds (reset and ask again), whatever any marker says.
clang -O2 -o disclaim_run "$REPO/apps/desktop/scripts/tcc-epoch-proof/disclaim_run.c"
mkdir -p canary canaried canaried2
MACOS_SIGN_TIMESTAMP=none "$REPO/.github/actions/macos-app/bundle.sh" --binary standin --app-name ExpTccCanary \
  --bundle-id "$BUNDLE_ID" --executable exp-tcc-canary --plist old.plist --out-dir canary --version 0.15.0 \
  --identity "$IDENTITY" --requirement "$OLD_DR" >/dev/null
CANARY_APP="$WORK/canary/ExpTccCanary.app"
codesign -d -r- "$CANARY_APP" 2>&1 | grep -q ExpTccEpoch && fail "the canary carries the epoch"
ok "the canary is signed with the OLD requirement shape (no epoch)"
for out in canaried canaried2; do
  MACOS_SIGN_TIMESTAMP=none "$REPO/.github/actions/macos-app/bundle.sh" --binary standin --app-name Exponential \
    --bundle-id "$BUNDLE_ID" --executable exp-desktop --plist epoch2.plist --out-dir "$out" --version 0.15.0 \
    --identity "$IDENTITY" --requirement "$NEW_DR" --helper "$CANARY_APP" >/dev/null
done
OUTER="$WORK/canaried/Exponential.app"
NESTED="$OUTER/Contents/Helpers/ExpTccCanary.app"
codesign --verify --strict "$OUTER" && ok "the outer app verifies strictly with the canary nested" || fail "the nested canary breaks the outer signature"
codesign --verify --strict -R new.req "$OUTER" && ok "the outer app still meets the new requirement" || fail "outer requirement"
codesign --verify --strict -R new.req "$NESTED" 2>/dev/null && fail "the nested canary meets the new requirement" || ok "the nested canary fails the new requirement"
codesign --verify --strict -R old.req "$NESTED" && ok "the nested canary meets the old requirement" || fail "canary old requirement"
canary() { "$WORK/disclaim_run" "$NESTED/Contents/MacOS/exp-tcc-canary"; }

# Rows under each requirement, in BOTH orders, with tccd restarted (system and
# the user's) between, to tell TCC's verdict from a cache (run 49716395690:
# screen read granted under a new row right after an old row).
csreq -r old.req -b old.csreq
OLDHEX="$(xxd -p old.csreq | tr -d '\n')"
grant_hex() { # <service> <hex>
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='$1' AND client='$BUNDLE_ID';
    INSERT INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags, last_modified)
    VALUES ('$1', '$BUNDLE_ID', 0, 2, 4, 1, X'$2', 0, CAST(strftime('%s','now') AS INTEGER));"
}
fresh() { sudo killall tccd 2>/dev/null || true; killall tccd 2>/dev/null || true; sleep 3; }
rows_as() { # <label> <hex>
  grant_hex kTCCServiceScreenCapture "$2"; grant_hex kTCCServiceAccessibility "$2"; fresh
  echo "canary, $1 row: $(canary)"
  echo "app, $1 row: $(ask canaried)"
}
since="$(date '+%Y-%m-%d %H:%M:%S')"
rows_as new-first "$HEX"
rows_as old "$OLDHEX"
rows_as new-after-old "$HEX"
sudo log show --style compact --start "$since" --predicate 'process == "tccd"' 2>/dev/null | grep -iE 'exp-tcc-canary' | grep -iE 'ScreenCapture|kTCCService|auth' | cut -c1-300 | head -20
rows_as new-first "$HEX" > verdict.new
rows_as old "$OLDHEX" > verdict.old
cat verdict.new verdict.old
grep -q 'canary, new-first row: accessibility=false screen=false' verdict.new && ok "under a NEW row the canary reads not granted" || fail "the canary read a new row as granted (see the lines above)"
grep -q 'app, new-first row: accessibility=true screen=true' verdict.new && ok "while the epoch-2 app (canary inside) reads granted" || fail "the epoch-2 app with the canary is refused"
grep -q 'canary, old row: accessibility=true screen=true' verdict.old && ok "under an OLD row the canary reads granted (old builds accepted: reset)" || fail "the canary did not read the old row"
# The updater installs the canary-bearing builds too (the next step reads these).
rm -rf installed && mkdir -p installed && cp -R old/Exponential.app installed/
hdiutil create -quiet -fs HFS+ -volname Exponential -srcfolder canaried/Exponential.app canaried.dmg
hdiutil create -quiet -fs HFS+ -volname Exponential -srcfolder canaried2/Exponential.app canaried2.dmg
echo "$WORK/canaried.dmg" > first.dmg
echo "$WORK/canaried2.dmg" > second.dmg
ok "canary-bearing DMGs ready for the updater test"
