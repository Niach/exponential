#!/usr/bin/env bash
# #EXP-2827: store both grants for the app's id under the NEW or the OLD
# requirement (proof.sh's stand-ins), tccd restarted; `old-screen` = Screen
# Recording alone under the old one. Throwaway Mac only.
set -euo pipefail
[ "${EXP_DISPOSABLE_MAC:-}" = 1 ] || exit 2
cd "$1"; . ./vars.sh
hex="$HEX"; [ "$2" != new ] && hex="$OLDHEX"
DB="/Library/Application Support/com.apple.TCC/TCC.db"
services="kTCCServiceScreenCapture kTCCServiceAccessibility"
if [ "$2" = old-screen ]; then
  # Screen Recording alone (review R2).
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='kTCCServiceAccessibility' AND client='$BUNDLE_ID';"
  services="kTCCServiceScreenCapture"
fi
for service in $services; do
  sudo sqlite3 "$DB" "DELETE FROM access WHERE service='$service' AND client='$BUNDLE_ID';
    INSERT INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags, last_modified)
    VALUES ('$service', '$BUNDLE_ID', 0, 2, 4, 1, X'$hex', 0, CAST(strftime('%s','now') AS INTEGER));"
done
sudo killall tccd 2>/dev/null || true; killall tccd 2>/dev/null || true; sleep 3
