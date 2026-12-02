#!/usr/bin/env bash
# The Mint's "Desktop first" user units (.github/runners/README.md), no root:
# expbg.slice (agent runs, their builds, the desktop app's CI and eCode jobs:
# idle CPU, capped memory), run-.scope.d (every `systemd-run --user --scope`
# into it: agent runs, and each CI step and eCode job the desktop app's runner
# starts), and the Steam game hook (CPUWeight + exp-gaming.service = one Docker
# runner while a game runs). Idempotent; rerun to upgrade. --uninstall removes
# them. #EXP-2304: the mint-ci daemon is retired (#EXP-2174); the desktop app
# on the Mint is the runner now, so an upgrade removes the daemon's old drop-in.
# The root half (expci.slice, systemd-oomd) is the README's sudo line.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
DEST="${XDG_DATA_HOME:-$HOME/.local/share}/exponential-desktop-first"
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

if [ "${1:-}" = "--uninstall" ]; then
  systemctl --user stop exp-gaming.service >/dev/null 2>&1 || true
  rm -f "$UNITS/expbg.slice" "$UNITS/exp-gaming.service" \
    "$UNITS/run-.scope.d/50-exp-background.conf" \
    "$UNITS/exponential-ci-daemon.service.d/50-exp-background.conf" \
    "$UNITS/app-steam-.scope.d/50-exp-game.conf"
  rm -rf "$DEST"
  systemctl --user daemon-reload
  echo "desktop-first: uninstalled"
  exit 0
fi

# The retired mint-ci daemon's drop-in (#EXP-2304): nothing runs that unit now.
rm -f "$UNITS/exponential-ci-daemon.service.d/50-exp-background.conf"
rmdir "$UNITS/exponential-ci-daemon.service.d" 2>/dev/null || true
mkdir -p "$DEST" "$UNITS/run-.scope.d" "$UNITS/app-steam-.scope.d"
install -m 755 "$HERE/gaming-ci.sh" "$DEST/gaming-ci.sh"
install -m 644 "$HERE/expbg.slice" "$UNITS/expbg.slice"
install -m 644 "$HERE/run-scope-background.conf" "$UNITS/run-.scope.d/50-exp-background.conf"
install -m 644 "$HERE/app-steam-game.conf" "$UNITS/app-steam-.scope.d/50-exp-game.conf"
sed "s|@DEST@|$DEST|g" "$HERE/exp-gaming.service" >"$UNITS/exp-gaming.service"
systemctl --user daemon-reload
echo "desktop-first: installed. The desktop app's CI steps and eCode jobs land in expbg.slice from their next start."
