#!/bin/bash
# app.sh <derived data>: the app, its share extension and its UI tests for the
# simulator (Debug), plus the run's tests; and the ExpUI suite. The Rust
# libraries and `tuist install` come first (see the workflow).
# The checkout is as before afterwards.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); A=$(cd "$HERE/../../../apps/ios" && pwd); DD=$1; LOG=${LOG:-$DD/../app-build.log}; mkdir -p "$DD"
ADDED=(); SAVED=
undo() { rm -f ${ADDED[@]+"${ADDED[@]}"}; [ -z "$SAVED" ] || mv "$SAVED" "$A/Exponential/AppDependencies.swift"; }
trap undo EXIT
add() { [ ! -e "$2/$1" ]; cp "$HERE/$1" "$2/"; ADDED+=("$2/$1"); }
if [ -f "$A/ExpCore/Sources/Domain/UploadOutcomes.swift" ]; then add UploadRunTests.swift "$A/ExponentialUITests"; fi
if [ -n "${RUN_CONTROL:-}" ] || grep -rq "class SealedFiles\|actor SealedFiles" "$A/Exponential" "$A/ExpCore/Sources"; then
  add FileRunTests.swift "$A/ExponentialUITests"; add RunProbe.swift "$A/Exponential"
  # An app from before encrypted files: the probe without what measures them.
  grep -rq "class SealedFiles" "$A/ExpCore/Sources" || sed -i '' '/case "measure":/,/measure failed/d' "$A/Exponential/RunProbe.swift"
  SAVED=$A/Exponential/.AppDependencies.saved; cp "$A/Exponential/AppDependencies.swift" "$SAVED"
  python3 - "$A/Exponential/AppDependencies.swift" <<'P'
import sys
p = sys.argv[1]; s = open(p).read()
for after, more in (
    ("        SealedOpener.shared = opener\n", "        #if DEBUG\n        RunProbe.keys(keyRing)\n        #endif\n"),
    ("            notificationDelegate.requestPermission()\n        }\n", "        #if DEBUG\n        let probed = self\n        Task { @MainActor in RunProbe.start(probed) }\n        #endif\n"),
):
    assert s.count(after) == 1, after
    s = s.replace(after, after + more)
open(p, "w").write(s)
P
fi
cd "$A"; tuist generate --no-open
for scheme in Exponential ExpUI; do
  [ ! -d "$DD/Build/Products" ] || chmod -R u+w "$DD/Build/Products"
  if ! xcodebuild build-for-testing -workspace Exponential.xcworkspace -scheme $scheme -configuration Debug -derivedDataPath "$DD" \
    ARCHS=arm64 ONLY_ACTIVE_ARCH=YES -destination 'generic/platform=iOS Simulator' > "$LOG" 2>&1; then
    grep -E "error: " "$LOG" | sort -u | head -40; tail -20 "$LOG"; exit 1
  fi
  echo "[${SECONDS}s] $scheme built"
done
