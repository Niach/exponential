#!/usr/bin/env bash
# #EXP-2954: the plain Mac CLI, signed exactly as the copy inside ARC.app
# (macos-app's bundle.sh): identifier `exponential`, our Developer ID, hardened
# runtime, the same entitlements. ARC's installed copy updates itself from the
# plain file, and macOS keeps a permission (local network, microphone) only for
# a program of the same identity.
#
#   sign-macos-cli.sh <program>...
#
# MACOS_CERT_P12 (base64) and MACOS_CERT_PASSWORD come from the environment.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: sign-macos-cli.sh <program>..." >&2; exit 2; }
: "${MACOS_CERT_P12:?}" "${MACOS_CERT_PASSWORD:?}"
TEAM=V6W7BVCSM8
HERE="$(cd "$(dirname "$0")" && pwd)"
W="$(mktemp -d)"; keychain="$W/cli.keychain-db"; pw="$(uuidgen)"
trap 'security delete-keychain "$keychain" >/dev/null 2>&1 || true; rm -rf "$W"' EXIT

security create-keychain -p "$pw" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$pw" "$keychain"
printf '%s' "$MACOS_CERT_P12" | base64 --decode > "$W/cert.p12"
security import "$W/cert.p12" -k "$keychain" -P "$MACOS_CERT_PASSWORD" -T /usr/bin/codesign >/dev/null
rm -f "$W/cert.p12"
unset MACOS_CERT_P12 MACOS_CERT_PASSWORD
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$pw" "$keychain" >/dev/null
security list-keychains -d user -s "$keychain" login.keychain-db
identity="$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ {print $2; exit}')"
[ -n "$identity" ] || { echo "::error::no Developer ID Application identity in the certificate" >&2; exit 1; }

for program in "$@"; do
  codesign --force --options runtime --timestamp --identifier exponential \
    --entitlements "$HERE/exponential.entitlements" --sign "$identity" "$program"
  codesign --verify --strict \
    -R="identifier exponential and anchor apple generic and certificate leaf[subject.OU] = \"$TEAM\"" "$program"
  codesign -dvv "$program" 2>&1 | grep -E '^(Identifier|CodeDirectory|TeamIdentifier|Timestamp)'
done
