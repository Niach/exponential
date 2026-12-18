#!/usr/bin/env bash
# eDE in a VM or on a dev box (#EDE-7): the compositor nested in the running
# desktop (or headless), the supervisor and the shell from this checkout's
# factory documents, with a scratch ui directory. Prints the socket an agent
# points `exponential-ctl` at (captures, input) and keeps running until Ctrl-C.
#
#   apps/ede/scripts/ede-dev.sh                 # nested: a window on the desktop around it
#   apps/ede/scripts/ede-dev.sh --headless 1280x720
#   apps/ede/scripts/ede-dev.sh --dir ~/.config/exponential-desktop/ui   # your own documents, not a scratch dir
#   WAYLAND_DISPLAY=<the socket it prints> target/debug/exponential-ctl capture --png /tmp/panel.png
#
# Never point exponential-ctl at a person's live desktop: on a dev box the
# socket you inherited (often wayland-1 too) is THEIR compositor, and every
# ctl process asks them. Agents drive a person's desktop through the daemon
# they already allowed (Computer Use), never through exponential-ctl.
#
# QEMU/KVM (the `ede vm` of the plan) is not what runs here: inside the
# VirtualBox VM there is no /dev/kvm, so the harness is this nested or
# headless compositor plus exponential-ctl; on a host with KVM, the same script runs
# inside the guest.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$here/target}"
# The shell is a member of apps/desktop (#EDE-51): its own target/ unless CARGO_TARGET_DIR is shared.
desktop="$(dirname "$here")/desktop"
shell_target="${CARGO_TARGET_DIR:-$desktop/target}"
headless=""
dir="${EDE_UI_DIR:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --headless) headless="$2"; shift 2 ;;
    --dir) dir="$2"; shift 2 ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
if [ -z "$dir" ]; then
  dir="$(mktemp -d /tmp/ede-dev.XXXXXX)/ui"
  echo "ui directory: $dir (scratch; --dir keeps your own)"
fi
(cd "$here" && cargo build -q -p ede-compositor -p ede-ui -p ede-ctl)
(cd "$desktop" && cargo build -q -p ede-shell)
args=(--no-xwayland)
[ -n "$headless" ] && args=(--headless "$headless" --no-xwayland)
export EDE_FACTORY_DIR="$here/ui"
export RUST_LOG="${RUST_LOG:-info,smithay=warn,wgpu_core=warn,wgpu_hal=warn}"
echo "exponential-ctl: WAYLAND_DISPLAY=<the socket logged below> $target/debug/exponential-ctl capture --png /tmp/panel.png"
exec "$target/debug/exponential-compositor" "${args[@]}" -- "$target/debug/exponential-ui" --dir "$dir" --factory "$here/ui" supervise -- "$shell_target/debug/exponential-shell"
