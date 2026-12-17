#!/usr/bin/env bash
# The file rules of a desktop-v* release (build-desktop.yml).
#
#   desktop-release-files.sh hold  <hold-file>         is macOS held? validates the hold file
#   desktop-release-files.sh check <dist> <hold-file>  may these files be published?
#
# No hold file: the production AppImage and the macOS .dmg (or the ad-hoc .zip)
# are required; the Windows .exe attaches later (release-windows).
# With .github/desktop-macos-hold: Linux AND Windows are required and any macOS
# file stops the release. The hold file names why and where macOS stays:
#   reason: <one neutral line, it is published>
#   macos-version: 0.14.210
# A hold file without either one stops the release. Dry run: desktop-release-files.test.sh.
set -euo pipefail
fail() { echo "::error::$1" >&2; exit 1; }

held=false reason='' version=''
read_hold() {
  [ -e "$1" ] || [ -L "$1" ] || return 0
  [ -f "$1" ] || fail "$1 is not a regular file"
  held=true
  reason="$(sed -nE 's/^reason:[[:space:]]*(.*[^[:space:]])[[:space:]]*$/\1/p' "$1")"
  version="$(sed -nE 's/^macos-version:[[:space:]]*(.*[^[:space:]])[[:space:]]*$/\1/p' "$1")"
  [ -n "$reason" ] || fail "$1 names no reason: not releasing"
  [ "$(wc -l <<<"$reason")" = 1 ] || fail "$1 names more than one reason: not releasing"
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$1 names no macos-version (x.y.z): not releasing"
}

case "${1:-}" in
  hold)
    read_hold "${2:?hold file}"
    ;;
  check)
    dist="${2:?dist dir}"
    read_hold "${3:?hold file}"
    shopt -s nullglob
    linux=("$dist"/Exponential-production-*.AppImage)
    [ ${#linux[@]} -gt 0 ] || fail "missing production AppImage"
    if [ "$held" = true ]; then
      [ -s "$dist/Exponential-production-x86_64-windows.exe" ] \
        || fail "missing production Windows .exe (required while macOS is held): not publishing a partial release"
      shopt -s nocaseglob
      mac=("$dist"/*.dmg "$dist"/*.zip "$dist"/*.pkg "$dist"/*.app "$dist"/*macos* "$dist"/*darwin*)
      [ ${#mac[@]} -eq 0 ] || fail "macOS is held, but the release carries ${mac[0]##*/}"
    else
      # Literal paths, not globs, so `nullglob` never drops them: the old array
      # check always counted 2 and let desktop-v0.14.120 publish as `latest`
      # without a .dmg. Test each file for real.
      [ -s "$dist/Exponential-production.dmg" ] || [ -s "$dist/exp-desktop-production.zip" ] \
        || fail "missing production macOS .dmg/.zip: not publishing a partial release"
    fi
    ;;
  *) fail "usage: desktop-release-files.sh hold <hold-file> | check <dist> <hold-file>" ;;
esac

note=''
if [ "$held" = true ]; then
  note="**macOS is not part of this release and stays on $version.** $reason Installed Linux and Windows apps are not offered this version automatically yet; download it from https://exponential.at."
  echo "macOS held at $version: $reason"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "$note" >>"$GITHUB_STEP_SUMMARY"
fi
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  { echo "held=$held"; echo "note=$note"; } >>"$GITHUB_OUTPUT"
fi
