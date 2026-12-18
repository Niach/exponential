#!/usr/bin/env bash
#
# #EXP-2808: ARC.dmg installed on a clean Mac, the way a person does it, then
# removed again: build-cli.yml's arc-macos job, on a GitHub-hosted runner
# that is thrown away afterwards. It installs the real launchd service
# (at.exponential.cli, one per user), so it refuses to run anywhere else.
#
#   smoke-macos.sh <ARC.dmg> <signed: true|false>
#
# 1. The dmg gets the download mark, is mounted, ARC.app is copied to
#    /Applications. Signed: Gatekeeper (spctl) and the stapled ticket.
# 2. The app opens; the runner it copies to ~/.local/bin has no download
#    mark and starts.
# 3. The service step for real: an ARC backend in the registry (what pairing
#    leaves; prepare_install needs one when no Exponential account is signed
#    in), `exponential daemon install`, launchd runs it.
# 4. Everything removed; nothing of it left running.
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ] || [ "$(uname)" != Darwin ]; then
  echo "smoke-macos.sh: only on a GitHub-hosted macOS runner (it installs the real launchd service)" >&2
  exit 2
fi
DMG="$1"; SIGNED="$2"
APP=/Applications/ARC.app
BIN="$HOME/.local/bin/exponential"
DATA="$HOME/Library/Application Support/at.exponential"
LABEL=at.exponential.cli
DOMAIN="gui/$(id -u)"
fail() { echo "::error::$*"; exit 1; }
quarantined() { xattr -p com.apple.quarantine "$1" >/dev/null 2>&1; }
[ ! -e "$APP" ] && [ ! -e "$BIN" ] && [ ! -e "$HOME/Library/LaunchAgents/$LABEL.plist" ] || fail "not a clean Mac: ARC, the runner or the service is already there"

echo "== 1. download, mount, copy"
xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Safari;" "$DMG"
if [ "$SIGNED" = true ]; then
  spctl --assess --type open --context context:primary-signature -vv "$DMG"
  xcrun stapler validate "$DMG"
else
  echo "::warning::unsigned build: no Gatekeeper (spctl) and no stapler check"
fi
MNT="$(mktemp -d)"
hdiutil attach -nobrowse -readonly -mountpoint "$MNT" "$DMG" >/dev/null
ditto "$MNT/ARC.app" "$APP"
hdiutil detach "$MNT" >/dev/null
# What a copy from a downloaded dmg carries: the mark on every file.
find "$APP" -exec xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Safari;" {} \;
if [ "$SIGNED" = true ]; then
  spctl --assess --type execute -vv "$APP"
  xcrun stapler validate "$APP" || echo "note: the ticket is stapled to the dmg; Gatekeeper finds the app's online"
fi
# Opening it asks the person once ("downloaded from the Internet"); their
# yes is what this stands for: the app's own mark goes, the runner inside
# keeps its own.
if [ "$SIGNED" = true ]; then
  xattr -d com.apple.quarantine "$APP" "$APP/Contents/MacOS/ARC"
  quarantined "$APP/Contents/MacOS/exponential" || fail "the bundled runner lost its mark before the app ran"
else
  echo "::warning::unsigned build: Gatekeeper refuses marked ad-hoc code, so no download mark from here on"
  xattr -r -d com.apple.quarantine "$APP"
fi

echo "== 2. open the app"
open "$APP"
for _ in $(seq 60); do [ -x "$BIN" ] && pgrep -f "^$BIN __tray" >/dev/null && break; sleep 1; done
[ -x "$BIN" ] || fail "the app did not copy the runner to $BIN"
quarantined "$BIN" && fail "the runner's copy still has the download mark"
pgrep -f "^$BIN __tray" >/dev/null || fail "the runner did not start"
"$BIN" version
codesign --verify --strict "$BIN"
ARC_PID="$(pgrep -f "^$APP/Contents/MacOS/ARC")" || fail "the app is not running"

echo "== 3. the service"
mkdir -p "$DATA"
# A paired ARC's entry (made up: this runner has no phone).
cat > "$DATA/backends.json" <<JSON
{"backends": [{"id": "arc", "kind": "arc", "config": {"device": "$(openssl rand -hex 32)", "user": "$(openssl rand -hex 32)", "name": "smoke", "agent": "claude", "speech": false}}]}
JSON
"$BIN" daemon install
for _ in $(seq 30); do launchctl print "$DOMAIN/$LABEL" 2>/dev/null | grep -q 'state = running' && break; sleep 1; done
launchctl print "$DOMAIN/$LABEL" | grep -E 'state =|program|pid =' || true
launchctl print "$DOMAIN/$LABEL" | grep -q 'state = running' || fail "launchd does not run $LABEL"
launchctl print "$DOMAIN/$LABEL" | grep -q "$BIN" || fail "the service does not run the runner's copy"

echo "== 4. remove it all"
"$BIN" daemon uninstall
kill "$ARC_PID"
for _ in $(seq 20); do pgrep -f "^$APP/|^$BIN" >/dev/null || break; sleep 1; done
rm -rf "$APP" "$BIN" "$DATA"
launchctl print "$DOMAIN/$LABEL" >/dev/null 2>&1 && fail "$LABEL is still loaded"
[ -e "$HOME/Library/LaunchAgents/$LABEL.plist" ] && fail "the service's plist is still there"
if pgrep -fl "ARC.app/|\.local/bin/exponential"; then fail "left running"; fi
echo "smoke: install, first start, service and removal all passed"
