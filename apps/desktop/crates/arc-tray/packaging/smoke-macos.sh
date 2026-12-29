#!/usr/bin/env bash
#
# #EXP-2808: ARC.dmg installed on a clean Mac, the way a person does it, then
# removed again: build-cli.yml's arc-macos job, on a GitHub-hosted runner
# that is thrown away afterwards. It installs the real launchd service
# (at.exponential.cli, one per user), so it refuses to run anywhere else.
#
#   smoke-macos.sh <ARC.dmg> <signed: true|false> [an earlier signed ARC.dmg]
#
# 1. The dmg gets the download mark, is mounted, ARC.app is copied to
#    /Applications. Signed: Gatekeeper (spctl) and the stapled ticket.
# 2. The app opens; the runner it copies to ~/.local/bin has no download
#    mark and starts.
# 3. The service step for real: an ARC backend in the registry (what pairing
#    leaves; prepare_install needs one when no Exponential account is signed
#    in), `exponential daemon install`, launchd runs it.
# 4. Everything removed; nothing of it left running.
# 5. With an earlier ARC.dmg: 1 to 3 with that one, then the new one over it,
#    as a person does: the runner is the new one, the service runs it, the
#    paired ARC is still there. Then 4 again.
# Not tried: the service's start after the person logs in again.
# SMOKE_PICTURES=<dir>: pictures of the screen along the way.
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ] || [ "$(uname)" != Darwin ]; then
  echo "smoke-macos.sh: only on a GitHub-hosted macOS runner (it installs the real launchd service)" >&2
  exit 2
fi
DMG="$1"; SIGNED="$2"; EARLIER="${3:-}"
APP=/Applications/ARC.app
BIN="$HOME/.local/bin/exponential"
DATA="$HOME/Library/Application Support/at.exponential"
LABEL=at.exponential.cli
DOMAIN="gui/$(id -u)"
fail() { echo "::error::$*"; picture failed; exit 1; }
quarantined() { xattr -p com.apple.quarantine "$1" >/dev/null 2>&1; }
picture() {
  [ -n "${SMOKE_PICTURES:-}" ] || return 0
  mkdir -p "$SMOKE_PICTURES"
  screencapture -x "$SMOKE_PICTURES/$1.png" || echo "note: no picture of $1"
}
[ ! -e "$APP" ] && [ ! -e "$BIN" ] && [ ! -e "$HOME/Library/LaunchAgents/$LABEL.plist" ] || fail "not a clean Mac: ARC, the runner or the service is already there"

# copy_app <dmg> <signed>: the download mark, Gatekeeper, /Applications.
copy_app() {
  local dmg="$1" signed="$2" mnt
  xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Safari;" "$dmg"
  if [ "$signed" = true ]; then
    spctl --assess --type open --context context:primary-signature -vv "$dmg"
    xcrun stapler validate "$dmg"
  else
    echo "::warning::unsigned build: no Gatekeeper (spctl) and no stapler check"
  fi
  mnt="$(mktemp -d)"
  hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$dmg" >/dev/null
  # "Replace" in the Finder: the old app goes as a whole.
  rm -rf "$APP"
  ditto "$mnt/ARC.app" "$APP"
  hdiutil detach "$mnt" >/dev/null
  # Asked before the mark: whether the marked one answers is the app's to show.
  WANT="$("$APP/Contents/MacOS/exponential" version)"
  # What a copy from a downloaded dmg carries: the mark on every file.
  find "$APP" -exec xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Safari;" {} \;
  if [ "$signed" = true ]; then
    spctl --assess --type execute -vv "$APP"
    xcrun stapler validate "$APP" || echo "note: the ticket is stapled to the dmg; Gatekeeper finds the app's online"
  fi
  # Opening it asks the person once ("downloaded from the Internet"); their
  # yes is what this stands for: the app's own mark goes, the runner inside
  # keeps its own.
  if [ "$signed" = true ]; then
    xattr -d com.apple.quarantine "$APP" "$APP/Contents/MacOS/ARC"
    quarantined "$APP/Contents/MacOS/exponential" || fail "the bundled runner lost its mark before the app ran"
  else
    echo "::warning::unsigned build: Gatekeeper refuses marked ad-hoc code, so no download mark from here on"
    xattr -r -d com.apple.quarantine "$APP"
  fi
}

# Opens the app: its runner is the installed one, without the mark, and runs.
open_app() {
  open "$APP"
  for _ in $(seq 60); do
    [ -x "$BIN" ] && [ "$("$BIN" version)" = "$WANT" ] && pgrep -f "^$BIN __tray" >/dev/null && break
    sleep 1
  done
  [ -x "$BIN" ] || fail "the app did not copy the runner to $BIN"
  [ "$("$BIN" version)" = "$WANT" ] || fail "the installed runner is $("$BIN" version), not the app's $WANT"
  quarantined "$BIN" && fail "the runner's copy still has the download mark"
  pgrep -f "^$BIN __tray" >/dev/null || fail "the runner did not start"
  "$BIN" version
  codesign --verify --strict "$BIN"
  ARC_PID="$(pgrep -f "^$APP/Contents/MacOS/ARC")" || fail "the app is not running"
  sleep 5
}

running() { launchctl print "$DOMAIN/$LABEL" 2>/dev/null | grep 'state = running' >/dev/null; }

# A paired ARC's entry (made up: this runner has no phone), then the service.
service() {
  mkdir -p "$DATA"
  cat > "$DATA/backends.json" <<JSON
{"backends": [{"id": "arc", "kind": "arc", "config": {"device": "$(openssl rand -hex 32)", "user": "$(openssl rand -hex 32)", "name": "smoke", "agent": "claude", "speech": false}}]}
JSON
  # A published release must not replace the program under test.
  "$BIN" update --auto off
  "$BIN" daemon install
  for _ in $(seq 30); do running && break; sleep 1; done
  launchctl print "$DOMAIN/$LABEL" | grep -E 'state =|program|pid =' || true
  running || fail "launchd does not run $LABEL"
  launchctl print "$DOMAIN/$LABEL" | grep "$BIN" >/dev/null || fail "the service does not run the runner's copy"
}

quit_app() {
  kill "$ARC_PID"
  for _ in $(seq 20); do pgrep -f "^$APP/|^$BIN __tray" >/dev/null || break; sleep 1; done
}

remove_all() {
  "$BIN" daemon uninstall
  kill "$ARC_PID"
  for _ in $(seq 20); do pgrep -f "^$APP/|^$BIN" >/dev/null || break; sleep 1; done
  rm -rf "$APP" "$BIN" "$DATA"
  launchctl print "$DOMAIN/$LABEL" >/dev/null 2>&1 && fail "$LABEL is still loaded"
  [ -e "$HOME/Library/LaunchAgents/$LABEL.plist" ] && fail "the service's plist is still there"
  if pgrep -fl "ARC.app/|\.local/bin/exponential"; then fail "left running"; fi
}

echo "== 1. download, mount, copy"
copy_app "$DMG" "$SIGNED"
echo "== 2. open the app"
open_app
picture 1-first-start
echo "== 3. the service"
service
sleep 5
picture 2-service
echo "== 4. remove it all"
remove_all
echo "smoke: install, first start, service and removal all passed"

if [ -z "$EARLIER" ]; then
  echo "::warning::no earlier ARC.dmg: the update over an installed ARC was not tried"
  exit 0
fi
echo "== 5. an earlier ARC, then this one over it"
copy_app "$EARLIER" true
open_app
service
before="$("$BIN" version)"
paired="$(shasum -a 256 < "$DATA/backends.json")"
picture 3-earlier
# The Finder replaces an app only once it has quit; the service goes on.
quit_app
running || fail "the service ended with the app"
[ "$("$BIN" version)" = "$before" ] || fail "the earlier ARC ($before) updated itself to $("$BIN" version)"
copy_app "$DMG" "$SIGNED"
if [ "$(printf '%s\n' "$before" "$WANT" | sort -V | tail -1)" = "$before" ]; then
  fail "$EARLIER ($before) is not older than this build"
fi
open_app
echo "updated: $before -> $("$BIN" version)"
# The service moves to the new file by itself.
moved=
for _ in $(seq 120); do
  pid="$(launchctl print "$DOMAIN/$LABEL" 2>/dev/null | awk '$1 == "pid" { print $3; exit }')" || true
  if [ -n "$pid" ] && lsof -a -p "$pid" -d txt -Fi 2>/dev/null | grep -x "i$(stat -f %i "$BIN")" >/dev/null; then moved=1; break; fi
  sleep 1
done
[ -n "$moved" ] || fail "the service still runs the old program 2 minutes after the update"
running || fail "the service does not run after the update"
[ "$(shasum -a 256 < "$DATA/backends.json")" = "$paired" ] || fail "the update changed the paired ARC"
picture 4-updated
remove_all
echo "smoke: the update over $before and its removal passed"
