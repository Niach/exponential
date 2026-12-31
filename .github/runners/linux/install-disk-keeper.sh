#!/usr/bin/env bash
# Installs the Mint's disk keeper (disk-keeper.sh) as a systemd USER timer that
# runs every 15 minutes, and the disk watch (disk-watch.sh) as a user service that
# looks every few seconds. Idempotent; rerun to upgrade. The Mint only.
#   bash .github/runners/linux/install-disk-keeper.sh              # install or upgrade
#   bash .github/runners/linux/install-disk-keeper.sh --uninstall  # remove both
# The script is copied out of the checkout, so deleting a worktree never breaks
# the job. Picks up CARGO_TARGET_DIR (the shared target) from the installing shell.
# Runs while Danny is logged in; `loginctl enable-linger` would keep it running
# logged out (not needed on a desktop that is always logged in).
set -euo pipefail

UNIT=exp-disk-keeper
WATCH=exp-disk-watch
case "${1:-}" in
  "" | --uninstall) ;;
  *) echo "usage: $0 [--uninstall]" >&2; exit 2 ;;
esac
# Not XDG_*_HOME: a coding session has its own, where systemd never looks, and
# the upgrade would leave the old units in place without a word.
DEST="$HOME/.local/share/exponential-disk-keeper"
UNITS="$HOME/.config/systemd/user"

systemctl --user disable --now "$UNIT.timer" >/dev/null 2>&1 || true
systemctl --user disable --now "$WATCH.service" >/dev/null 2>&1 || true
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$UNITS/$UNIT.service" "$UNITS/$UNIT.timer" "$UNITS/$WATCH.service"
  rm -rf "$DEST"
  systemctl --user daemon-reload
  echo "disk-keeper: uninstalled"
  exit 0
fi

mkdir -p "$DEST" "$UNITS"
install -m 755 "$(dirname "$0")/disk-keeper.sh" "$DEST/disk-keeper.sh"
install -m 755 "$(dirname "$0")/disk-watch.sh" "$DEST/disk-watch.sh"
# Step 0b's sweep of the lanes' own targets (lane.sh --own-target).
install -m 755 "$(dirname "$0")/../../../scripts/lanes/own-target.sh" "$DEST/own-target.sh"

cat > "$UNITS/$UNIT.service" <<UNITFILE
[Unit]
Description=Exponential disk keeper (stale build output, .github/runners/linux/disk-keeper.sh)

[Service]
Type=oneshot
ExecStart=/bin/bash $DEST/disk-keeper.sh
Environment=CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-}
Nice=10
IOSchedulingClass=idle
UNITFILE
# Not idle like the keeper: it has to get its turn while something fills the disk.
cat > "$UNITS/$WATCH.service" <<UNITFILE
[Unit]
Description=Exponential disk watch (reacts when the disk falls fast, .github/runners/linux/disk-watch.sh)

[Service]
Type=simple
ExecStart=/bin/bash $DEST/disk-watch.sh
Environment=CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-}
Restart=always
RestartSec=10

[Install]
WantedBy=default.target
UNITFILE
# An empty CARGO_TARGET_DIR= would override the script's default.
[ -n "${CARGO_TARGET_DIR:-}" ] || sed -i '/^Environment=CARGO_TARGET_DIR=$/d' "$UNITS/$UNIT.service" "$UNITS/$WATCH.service"

cat > "$UNITS/$UNIT.timer" <<UNITFILE
[Unit]
Description=Run the Exponential disk keeper every 15 minutes

[Timer]
OnBootSec=5min
OnUnitActiveSec=15min
AccuracySec=1min

[Install]
WantedBy=timers.target
UNITFILE

systemctl --user daemon-reload
systemctl --user enable --now "$UNIT.timer"
systemctl --user enable --now "$WATCH.service"
echo "disk-keeper: installed ($UNIT.timer, every 15 minutes; $WATCH.service, every 5 seconds); log: ${XDG_STATE_HOME:-$HOME/.local/state}/exponential/disk-keeper.log"
