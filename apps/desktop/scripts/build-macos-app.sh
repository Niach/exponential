#!/usr/bin/env bash
#
# Assemble a macOS .app bundle for the Exponential desktop IDE.
#
#   scripts/build-macos-app.sh <channel>          # channel: production | staging
#   scripts/build-macos-app.sh --stage <dir> <channel>
#       EXP-1430: only stage the Exponential-only inputs (Frameworks/ = the
#       CrispASR dylibs, Resources/ = the licences) under <dir> and print
#       app_name= / bundle_id= / frameworks_dir= / resources_dir= lines
#       (CI appends them to $GITHUB_OUTPUT and hands them to the shared
#       .github/actions/macos-app action).
#
# EXP-1430: assembly + signing live in the shared .github/actions/macos-app/
# bundle.sh (also used by Niach/spezl); this script stages the Exponential
# parts and delegates.
#
# Why a bundle at all: macOS only routes a custom URL scheme (our `exponential://`
# OAuth-callback / invite deep link, §5.7) to a Launch-Services-registered
# .app that declares `CFBundleURLTypes`. A bare Mach-O binary (what `cargo
# build` emits, and what CI used to ship) can never be that handler, so the
# callback fell through to whatever else claimed `exponential:`. This wraps the release
# binary in the bundle whose Info.plist (assets/packaging/Info.plist) declares
# the scheme, so `on_open_urls` (wired in app/src/main.rs) actually fires.
#
# Assumes the release binary is already built:
#   production: cargo build --release -p app
#   staging:    cargo build --release -p app --features staging
#
# Output: ${TARGET_DIR}/<AppName>.app (ad-hoc codesigned so it launches).
# Registration + launch is the caller's job (the `macapp:desktop` bun script
# does it locally; CI just zips + uploads the bundle).
set -euo pipefail

STAGE_ONLY=""
if [ "${1:-}" = "--stage" ]; then
  STAGE_ONLY="${2:?--stage needs a directory}"
  shift 2
fi

CHANNEL="${1:-production}"
DESKTOP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_ROOT="$(cd "${DESKTOP_DIR}/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-${DESKTOP_DIR}/target}"
# Defaults to the release binary; override with EXP_DESKTOP_BIN for a debug,
# custom or universal build (e.g. EXP_DESKTOP_BIN=target/debug/exp-desktop).
BIN="${EXP_DESKTOP_BIN:-${TARGET_DIR}/release/exp-desktop}"

# Channel identity. The bundle id is DISTINCT from the iOS app (`at.exponential`)
# so Launch Services never confuses the two; staging gets its own id + name so a
# prod and a staging build coexist (the iOS `AppConstants.isStaging` analog).
case "$CHANNEL" in
  production) BUNDLE_ID="at.exponential.desktop";         APP_NAME="Exponential" ;;
  staging)    BUNDLE_ID="at.exponential.desktop.staging"; APP_NAME="Exponential (staging)" ;;
  *) echo "unknown channel: $CHANNEL (expected production|staging)" >&2; exit 1 ;;
esac

[ -x "$BIN" ] || {
  echo "release binary not found at $BIN — build it first:" >&2
  echo "  cargo build --release -p app${CHANNEL:+ }${CHANNEL:+# add --features staging for staging}" >&2
  exit 1
}

if [ -n "$STAGE_ONLY" ]; then
  mkdir -p "$STAGE_ONLY"
  STAGE_DIR="$(cd "$STAGE_ONLY" && pwd)"
else
  STAGE_DIR="$(mktemp -d)"
  trap 'rm -rf "$STAGE_DIR"' EXIT
fi
rm -rf "${STAGE_DIR}/Frameworks" "${STAGE_DIR}/Resources"
mkdir -p "${STAGE_DIR}/Frameworks" "${STAGE_DIR}/Resources"

# --- Licences (EXP-376) ---------------------------------------------------
# Apache-2.0 section 4(a) requires giving recipients a copy of the License, and
# section 4(d) requires propagating our NOTICE. NOTICES.txt is the generated
# per-dependency inventory (packages/licenses) and carries the full OFL and ISC
# bodies for the fonts and icons embedded in the binary. bundle.sh copies
# Resources/ in BEFORE it signs (files added after signing break the seal).
cp "${REPO_ROOT}/LICENSE" "${STAGE_DIR}/Resources/LICENSE"
cp "${REPO_ROOT}/NOTICE" "${STAGE_DIR}/Resources/NOTICE"
cp "${DESKTOP_DIR}/assets/licenses/NOTICES.txt" "${STAGE_DIR}/Resources/NOTICES.txt"

# --- eTalk's voice runtime (NEW-74) ----------------------------------------
# CrispASR's prebuilt Metal runtime ships INSIDE the bundle (its licence and
# notices are in NOTICES.txt), signed by bundle.sh with the app's identity. The pins
# and the copy live with the crate so every eTalk host bundles the same files.
"${DESKTOP_DIR}/crates/etalk-crispasr/scripts/bundle-macos.sh" "${STAGE_DIR}/Frameworks" "$BIN" "${TARGET_DIR}/crispasr-cache"

# #EXP-2827: the designated requirement a Developer ID build is signed with:
# today's (Apple's Developer ID chain, our team) plus the Info.plist's
# permission epoch, which no older build carries, so macOS keeps Screen
# Recording and Accessibility granted to this epoch away from older copies.
# The epoch's one source is Info.plist; the team is public (in every DR).
TCC_EPOCH="$(/usr/libexec/PlistBuddy -c 'Print :ExpTccEpoch' "${DESKTOP_DIR}/assets/packaging/Info.plist")"
case "$TCC_EPOCH" in ''|*[!0-9]*) echo "Info.plist ExpTccEpoch must be digits, got '${TCC_EPOCH}'" >&2; exit 1 ;; esac
TEAM_ID="${MACOS_TEAM_ID:-V6W7BVCSM8}"
DESIGNATED_REQUIREMENT="identifier \"${BUNDLE_ID}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = ${TEAM_ID} and info [ExpTccEpoch] = \"${TCC_EPOCH}\""

# #EXP-2827: the permission canary (assets/packaging/tcc-canary): the same id,
# NO epoch, signed with the requirement WITHOUT the epoch clause, nested in
# the app. Universal like the app (arm64 + x86_64).
CANARY_REQUIREMENT="${DESIGNATED_REQUIREMENT% and info \[ExpTccEpoch\] = *}"
[ "$CANARY_REQUIREMENT" != "$DESIGNATED_REQUIREMENT" ] || { echo "the canary requirement must drop the epoch clause" >&2; exit 1; }
CANARY_DIR="${STAGE_DIR}/canary"
mkdir -p "$CANARY_DIR"
for arch in arm64 x86_64; do
  swiftc -O -target "${arch}-apple-macos13.0" "${DESKTOP_DIR}/assets/packaging/tcc-canary/main.swift" -o "${CANARY_DIR}/exp-tcc-canary-${arch}"
done
lipo -create "${CANARY_DIR}/exp-tcc-canary-arm64" "${CANARY_DIR}/exp-tcc-canary-x86_64" -output "${CANARY_DIR}/exp-tcc-canary"

if [ -n "$STAGE_ONLY" ]; then
  echo "app_name=${APP_NAME}"
  echo "helper_binary=${CANARY_DIR}/exp-tcc-canary"
  echo "helper_plist=${DESKTOP_DIR}/assets/packaging/tcc-canary/Info.plist"
  echo "helper_requirement=${CANARY_REQUIREMENT}"
  echo "designated_requirement=${DESIGNATED_REQUIREMENT}"
  echo "bundle_id=${BUNDLE_ID}"
  echo "frameworks_dir=${STAGE_DIR}/Frameworks"
  echo "resources_dir=${STAGE_DIR}/Resources"
  exit 0
fi

# --- Assemble + sign (the shared script) ------------------------------------
# Version strings: real values come from the release tag via env; local builds
# default to a dev placeholder. MACOS_SIGN_IDENTITY set → Developer ID +
# hardened runtime + timestamp (build-macos-dmg.sh then notarizes); unset →
# ad-hoc `-s -` (launches locally, not Gatekeeper-clean). NEW-78:
# entitlements = device.audio-input (push to talk's microphone). The icon is
# the macOS variant (EXP-68/EXP-143: a dark rounded-square plate), falling back
# to logo-white.svg.
# #EXP-2827: a Developer ID build carries the epoch's requirement; the
# canary is built and signed first (its own requirement, no entitlements).
REQUIREMENT_ARGS=()
CANARY_REQ_ARGS=()
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  REQUIREMENT_ARGS=(--requirement "$DESIGNATED_REQUIREMENT")
  CANARY_REQ_ARGS=(--requirement "$CANARY_REQUIREMENT")
fi
"${REPO_ROOT}/.github/actions/macos-app/bundle.sh" \
  --binary "${CANARY_DIR}/exp-tcc-canary" --app-name ExpTccCanary --bundle-id "$BUNDLE_ID" \
  --executable exp-tcc-canary --plist "${DESKTOP_DIR}/assets/packaging/tcc-canary/Info.plist" \
  --out-dir "${CANARY_DIR}" --version "${VERSION:-0.0.0}" --build "${BUILD:-0}" --lsuielement true \
  ${CANARY_REQ_ARGS[@]+"${CANARY_REQ_ARGS[@]}"} --identity "${MACOS_SIGN_IDENTITY:-}" >/dev/null
REQUIREMENT_ARGS+=(--helper "${CANARY_DIR}/ExpTccCanary.app")
LOGO_SVG="${DESKTOP_DIR}/assets/icons/logo-macos.svg"
[ -f "$LOGO_SVG" ] || LOGO_SVG="${DESKTOP_DIR}/assets/icons/logo-white.svg"
"${REPO_ROOT}/.github/actions/macos-app/bundle.sh" \
  --binary "$BIN" \
  --app-name "$APP_NAME" \
  --bundle-id "$BUNDLE_ID" \
  --executable exp-desktop \
  --plist "${DESKTOP_DIR}/assets/packaging/Info.plist" \
  --out-dir "$TARGET_DIR" \
  --version "${VERSION:-0.0.0}" \
  --build "${BUILD:-0}" \
  --entitlements "${DESKTOP_DIR}/assets/packaging/exp-desktop.entitlements" \
  --icon "$LOGO_SVG" \
  --frameworks-dir "${STAGE_DIR}/Frameworks" \
  --resource "${STAGE_DIR}/Resources" \
  --lsuielement false \
  ${REQUIREMENT_ARGS[@]+"${REQUIREMENT_ARGS[@]}"} \
  --identity "${MACOS_SIGN_IDENTITY:-}" >/dev/null

echo "built: ${TARGET_DIR}/${APP_NAME}.app  (id=${BUNDLE_ID}, exponential:// handler)"
