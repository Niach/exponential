#!/usr/bin/env bash
# Builds arcOS (#AOS-2; Exponential Desktop before) and stages what every package ships (#EDE-34):
#   apps/ede/packaging/stage.sh [--dev] [--no-build] <dir>
# The .deb, .rpm and Arch package are packed from the same tree
# (pack-deb.sh, pack-rpm.sh, pack-arch.sh), built once on Ubuntu 24.04 (the
# oldest glibc of the matrix, so the binaries run on every newer distro).
# Build deps: cargo and the headers in apps/ede/README.md (udev feature),
# plus the shell's, built in apps/desktop (gpui: libxkbcommon, wayland, vulkan loader,
# fontconfig, clang). --dev stages the dev profile (a VM check in minutes;
# never a release); --no-build stages what target/ already holds.
# Contents (#EDE-2; #AOS-2 named them arcos-*): arcos-compositor, arcos-session,
# arcos-ui, arcos-shell, arcos-sealed (#EDE-17: lock,
# polkit, consent), arcos-services (#EDE-13) and its child
# arcos-secrets (#EDE-316, off by default), arcos-theme
# (#EDE-19) in /usr/bin, xdg-desktop-portal-exponential (#EDE-15) and the space
# guard (#EDE-146..148, a system service started by its socket) in /usr/libexec, the
# factory documents in /usr/share/arcos/ui, the factory apps in
# /usr/share/arcos/apps (#VAPP-273), the session's
# systemd user units (arcos-session.target starts
# arcos-shell.service = `arcos-ui supervise -- arcos-shell`),
# the login screen entries (/usr/share/wayland-sessions: GDM, LightDM, SDDM).
# The lock screen's PAM service is per distro family (pack-*.sh).
# #AOS-1: exponential (the computer's daemon and CLI, exponential-daemon-install.service).
# #EDE-293: exponential-app (#EDE-227: the app as the session's component)
# is its own package since 0.2.51 (stage-app.sh), which this one depends on.
set -euo pipefail
profile=release
build=1
while [ $# -gt 1 ]; do
  case "$1" in
    --dev) profile=debug ;;
    --no-build) build=0 ;;
    *) echo "usage: $0 [--dev] [--no-build] <dir>" >&2; exit 2 ;;
  esac
  shift
done
[ $# -eq 1 ] || { echo "usage: $0 [--dev] [--no-build] <dir>" >&2; exit 2; }
stage="$1"
here="$(cd "$(dirname "$0")" && pwd)"
ede="$(dirname "$here")"
target="${CARGO_TARGET_DIR:-$ede/target}"
# The shell is a member of the IDE's workspace (apps/desktop, #EDE-51), with
# its own target directory unless a shared CARGO_TARGET_DIR says otherwise.
desktop="$(dirname "$ede")/desktop"
shell_target="${CARGO_TARGET_DIR:-$desktop/target}"

if [ "$build" = 1 ]; then
  release=(--release); [ "$profile" = debug ] && release=()
  (cd "$ede" && cargo build "${release[@]}" --locked -p ede-compositor -p ede-session -p ede-ui -p ede-services -p ede-secrets-service -p ede-portal -p ede-theme -p ede-ctl -p ede-space-guard --features ede-compositor/udev)
  # The shell builds in the IDE's workspace (gpui never enters the compositor's).
  (cd "$desktop" && cargo build "${release[@]}" --locked -p ede-shell --bins)
  # #AOS-1: the computer's daemon (exponential-daemon-install.service).
  (cd "$desktop" && cargo build "${release[@]}" --locked -p exp-cli --bin exponential)
fi

rm -rf "$stage"; mkdir -p "$stage"; chmod 755 "$stage"
for bin in arcos-compositor arcos-session arcos-ui arcos-services arcos-secrets arcos-theme arcos-ctl; do
  install -Dm755 "$target/$profile/$bin" "$stage/usr/bin/$bin"
done
install -Dm755 "$shell_target/$profile/arcos-shell" "$stage/usr/bin/arcos-shell"
# #AOS-1: `exponential`, the computer's daemon and CLI (exponential-daemon-install.service
# runs its `daemon install` at the first login).
install -Dm755 "$shell_target/$profile/exponential" "$stage/usr/bin/exponential"
# Tier B (#EDE-17): the lock screen, the polkit agent and consent.
# #EDE-316 (review S9): the INSTALLED file is 0711, never readable by others,
# so the kernel never makes a sealed prompt dumpable at exec (its /proc files
# closed from the first instruction, before its own PR_SET_DUMPABLE 0). Each
# packer sets that mode on the packaged file (pack-deb.sh, pack-rpm.sh,
# pack-arch.sh); the stage keeps it readable, because packers run as other
# users than the one that staged it (build-ede's arch job packs as `builder`).
install -Dm755 "$shell_target/$profile/arcos-sealed" "$stage/usr/bin/arcos-sealed"
# #AOS-2: the old names link to the new programs for one release. A session
# started before the upgrade keeps running its exponential-compositor, which
# starts /usr/bin/exponential-sealed for its lock screen and whose supervisor
# restarts /usr/bin/exponential-shell; a person's control.toml entries naming
# /usr/bin/exponential-ctl keep matching too. Removed with the transitional
# package (the release after this one).
for bin in compositor session ui services secrets theme ctl shell sealed; do
  ln -s "arcos-$bin" "$stage/usr/bin/exponential-$bin"
done
# The portal backend (#EDE-15): ScreenCast, Screenshot, RemoteDesktop,
# GlobalShortcuts, Settings; the frontend routes them here (exponential-portals.conf).
install -Dm755 "$target/$profile/xdg-desktop-portal-exponential" "$stage/usr/libexec/xdg-desktop-portal-exponential"
install -Dm644 "$here/portal/exponential.portal" "$stage/usr/share/xdg-desktop-portal/portals/exponential.portal"
install -Dm644 "$here/portal/exponential-portals.conf" "$stage/usr/share/xdg-desktop-portal/exponential-portals.conf"
install -Dm644 "$here/portal/org.freedesktop.impl.portal.desktop.exponential.service" "$stage/usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.exponential.service"
install -Dm644 "$here/portal/xdg-desktop-portal-exponential.service" "$stage/usr/lib/systemd/user/xdg-desktop-portal-exponential.service"
for f in "$ede"/ui/*.express; do install -Dm644 "$f" "$stage/usr/share/arcos/ui/$(basename "$f")"; done
# #EDE-235: the factory theme (the Rerusted palette, eDE's spacing scale) beside them.
install -Dm644 "$ede/ui/theme.json" "$stage/usr/share/arcos/ui/theme.json"
# #EDE-314: the weather widget's offline place list (GeoNames, CC BY 4.0) and its notice.
install -Dm644 "$ede/data/geonames-cities15000.tsv" "$stage/usr/share/arcos/data/geonames-cities15000.tsv"
install -Dm644 "$ede/data/NOTICE-geonames.txt" "$stage/usr/share/licenses/arcos/NOTICE-geonames.txt"
# #VAPP-273: the factory apps (Apps packages the shell runs on the Engine); a
# person's ~/.config/arcos/apps/<name>.app.json replaces one by file name.
for f in "$ede"/apps/*.app.json; do install -Dm644 "$f" "$stage/usr/share/arcos/apps/$(basename "$f")"; done
for f in "$here"/wayland-sessions/*.desktop; do install -Dm644 "$f" "$stage/usr/share/wayland-sessions/$(basename "$f")"; done
for f in "$here"/systemd/*; do install -Dm644 "$f" "$stage/usr/lib/systemd/user/$(basename "$f")"; done
# #EDE-315: drop-ins for other packages' user units (Diodon's autostart stays off under eDE).
# #EDE-315: the drop-in's unit name holds systemd's `\x2d` escape, a backslash
# no Windows checkout allows in a path: kept under a plain name, installed here.
install -Dm644 "$here/systemd-dropins/diodon-autostart.conf" "$stage/usr/lib/systemd/user/"'app-diodon\x2dautostart@autostart.service.d'"/exponential.conf"
# #EDE-146..148: the space guard, a system service started by its socket
# (enabled by the package itself: the link in sockets.target.wants).
install -Dm755 "$target/$profile/arcos-space-guard" "$stage/usr/libexec/arcos-space-guard"
for f in "$here"/system/*; do install -Dm644 "$f" "$stage/usr/lib/systemd/system/$(basename "$f")"; done
mkdir -p "$stage/usr/lib/systemd/system/sockets.target.wants"
ln -sf ../arcos-space-guard.socket "$stage/usr/lib/systemd/system/sockets.target.wants/arcos-space-guard.socket"
# #EDE-146: polkit refuses every action to a process of an agent space.
install -Dm644 "$here/polkit/00-00-exponential-agent-spaces.rules" "$stage/usr/share/polkit-1/rules.d/00-00-exponential-agent-spaces.rules"
install -Dm644 "$here/polkit/at.exponential.desktop.space-probe.policy" "$stage/usr/share/polkit-1/actions/at.exponential.desktop.space-probe.policy"
install -Dm644 "$ede/../../LICENSE" "$stage/usr/share/licenses/arcos/LICENSE"
sed -n 's/^version = "\(.*\)"/\1/p' "$ede/Cargo.toml" | head -1 > "$stage/.version"
echo "$stage"
