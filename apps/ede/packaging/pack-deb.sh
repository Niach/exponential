#!/usr/bin/env bash
# Packs a staged tree (stage.sh) into the .deb of one apt suite (#EDE-34):
#   apps/ede/packaging/pack-deb.sh <stage> <out> <suite> [--xwayland <dir>]
# noble (Ubuntu 24.04, Linux Mint 22) bundles the Xwayland from
# xwayland/build.sh (<dir>; noble's 23.2 has no explicit sync); the other
# suites depend on the distro's (24.1 or newer). Also packs
# the transitional exponential-desktop (#AOS-2: the package is arcos now;
# the old name depends on it, so an installed one upgrades onto it) and
# exponential-repo for the suite: the source entry and the key, owned by a
# package so a new host or key reaches every install as an update.
set -euo pipefail
[ $# -ge 3 ] || { echo "usage: $0 <stage> <out> <suite> [--xwayland <dir>]" >&2; exit 2; }
src="$1"; out="$2"; suite="$3"; shift 3
xwl=""
[ "${1:-}" = --xwayland ] && xwl="$2"
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=repo.env
. "$here/repo.env"
version="$(cat "$src/.version")"
arch="$(dpkg --print-architecture)"
mkdir -p "$out"
stage="$(mktemp -d)"; chmod 755 "$stage"
trap 'rm -rf "$stage"' EXIT
cp -a "$src/." "$stage/"; rm -f "$stage/.version"
# #EDE-316 (review S9): the sealed prompts unreadable by others, set here at
# pack time (the stage keeps it readable for packers running as other users).
chmod 0711 "$stage/usr/bin/arcos-sealed"
install -Dm644 "$src/usr/share/licenses/arcos/LICENSE" "$stage/usr/share/doc/arcos/copyright"
rm -rf "$stage/usr/share/licenses"
# The lock screen's PAM service (#EDE-17); a conffile, so a local edit survives upgrades.
install -Dm644 "$here/pam/arcos" "$stage/etc/pam.d/arcos"

# #EDE-293: the app (the session's component) is exponential-app, its own
# package (pack-app.sh), released with the app and upgraded without this one.
# The compositor's, then the shell's (gpui on Wayland: Vulkan through the
# loader, fontconfig/freetype) and arcos-ui's history (git). The
# Vulkan driver is a Recommends: Mesa's for AMD and Intel, NVIDIA's comes
# with its own driver packages (#EDE-59). Mesa's also brings lavapipe, the
# software Vulkan an agent space's apps draw with (#EDE-138).
depends="libc6, libpipewire-0.3-0, libseat1, libinput10, libgbm1, libudev1, libxkbcommon0, libpixman-1-0, libegl1, libgles2, libwayland-client0, libvulkan1, libfontconfig1, libfreetype6, git, libstdc++6, libxcb1, libxcb-xkb1, libxkbcommon-x11-0"
if [ -n "$xwl" ]; then
  cp -a "$xwl/usr" "$stage/"
  # One entry per package: the versioned one wins.
  depends="$(printf '%s, %s' "$depends" "$(cat "$xwl/DEPENDS")" | tr ',' '\n' | sed 's/^ *//' | awk '
    { n = $1 } !(n in seen) { seen[n] = $0; order[++k] = n; next } index($0, "(") && !index(seen[n], "(") { seen[n] = $0 }
    END { for (i = 1; i <= k; i++) printf "%s%s", (i > 1 ? ", " : ""), seen[order[i]] }')"
else
  depends="$depends, xwayland (>= 2:24.1)"
fi

mkdir -p "$stage/DEBIAN"
echo /etc/pam.d/arcos > "$stage/DEBIAN/conffiles"
# The upgrades from 0.1.x (the `ede` package, session `ede`) and from
# exponential-desktop (#AOS-2, session `exponential`): login screens that
# remember the last session (AccountsService for GDM and LightDM, LightDM's
# dmrc cache) keep picking it under its new name; the old `exponential`
# entries stay one release as hidden aliases. The person's own directories
# move at their next login (arcos-session). Nothing here restarts anything:
# a running session keeps running, the new version starts at the next login.
cat > "$stage/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
  for f in /var/lib/AccountsService/users/* /var/cache/lightdm/dmrc/*.dmrc; do
    [ -f "$f" ] || continue
    sed -i -e 's/^\(X\{0,1\}Session\)=\(ede\|exponential\)$/\1=arcos/' -e 's/^\(X\{0,1\}Session\)=\(ede\|exponential\)-safe$/\1=arcos-safe/' "$f" || true
  done
  # #EDE-146..148: the space guard's socket listens from now on (the
  # package's link in sockets.target.wants starts it at every boot); a
  # guard of the old version still running takes the new one. #AOS-2: the
  # guard of exponential-desktop (its units are gone with the package)
  # stops first, so the new socket can take the path.
  if [ -d /run/systemd/system ]; then
    systemctl stop exponential-space-guard.socket exponential-space-guard.service 2>/dev/null || true
    systemctl daemon-reload || true
    systemctl start arcos-space-guard.socket || true
    systemctl try-restart arcos-space-guard.service || true
  fi
fi
exit 0
POSTINST
chmod 755 "$stage/DEBIAN/postinst"
# Removal stops the space guard (an upgrade keeps it listening).
cat > "$stage/DEBIAN/prerm" <<'PRERM'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -d /run/systemd/system ]; then
  systemctl stop arcos-space-guard.socket arcos-space-guard.service || true
fi
exit 0
PRERM
chmod 755 "$stage/DEBIAN/prerm"
debversion="$version-1"
[ "$suite" = noble ] && debversion="$version-1~noble1"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: arcos
Version: $debversion
Architecture: $arch
Maintainer: Exponential <hello@exponential.at>
Section: x11
Priority: optional
Homepage: https://exponential.at/desktop/
Depends: $depends, exponential-app, dbus-user-session | dbus-x11, dbus-daemon, systemd, libglib2.0-bin, xdg-desktop-portal (>= 1.18), xdg-desktop-portal-gtk, pipewire
Recommends: exponential-repo, mesa-vulkan-drivers, vulkan-tools, gnome-keyring, fonts-inter
Replaces: ede, exponential-desktop (<< $debversion)
Conflicts: ede, exponential-desktop (<< $debversion)
Provides: ede, exponential-desktop (= $debversion)
Description: arcOS
 A Wayland desktop session, "arcOS" on the login screen: a compositor
 with floating windows, edge snapping and Xwayland 24.1+ (explicit sync),
 crash recovery and a safe mode, and a shell drawn from genUI documents
 (/usr/share/arcos/ui; a person's copies in
 ~/.config/arcos/ui, every edit a commit).
CONTROL
deb="$out/arcos_${debversion}_${arch}.deb"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$deb" >/dev/null
echo "$deb"

# #AOS-2: exponential-desktop, empty, one release so installed ones move onto
# arcos with their next upgrade. It stays installed until the person removes
# it (apt's autoremove takes only what an install pulled in), and the release
# after this one drops it from the repository. Its old lock screen PAM file
# goes (the lock screen is arcos-sealed now, also for a session started
# before the upgrade: /usr/bin/exponential-sealed links to it).
old="$(mktemp -d)"; chmod 755 "$old"
install -Dm644 "$src/usr/share/licenses/arcos/LICENSE" "$old/usr/share/doc/exponential-desktop/copyright"
mkdir -p "$old/DEBIAN"
for script in preinst postinst postrm; do
  printf '#!/bin/sh\nset -e\ndpkg-maintscript-helper rm_conffile /etc/pam.d/exponential-desktop %s exponential-desktop -- "$@"\nexit 0\n' "$debversion~" > "$old/DEBIAN/$script"
  chmod 755 "$old/DEBIAN/$script"
done
cat > "$old/DEBIAN/control" <<CONTROL
Package: exponential-desktop
Version: $debversion
Architecture: all
Maintainer: Exponential <hello@exponential.at>
Section: oldlibs
Priority: optional
Homepage: https://exponential.at/desktop/
Depends: arcos (>= $debversion)
Description: transitional package for arcOS
 Exponential Desktop is arcOS now. This package moves an installed one
 onto the arcos package and can be removed afterwards.
CONTROL
dpkg-deb --root-owner-group --build "$old" "$out/exponential-desktop_${debversion}_all.deb" >/dev/null
rm -rf "$old"
echo "$out/exponential-desktop_${debversion}_all.deb"

# exponential-repo: not conffiles on purpose, so an update rewrites them.
repo="$(mktemp -d)"; chmod 755 "$repo"
install -Dm644 "$here/repo/exponential.asc" "$repo/etc/apt/keyrings/exponential.asc"
mkdir -p "$repo/etc/apt/sources.list.d" "$repo/DEBIAN"
sed -e "s|@PKG_HOST@|$PKG_HOST|g" -e "s|@SUITE@|$suite|g" "$here/repo/exponential.sources.in" > "$repo/etc/apt/sources.list.d/exponential.sources"
chmod 644 "$repo/etc/apt/sources.list.d/exponential.sources"
cat > "$repo/DEBIAN/control" <<CONTROL
Package: exponential-repo
Version: $PKG_REPO_VERSION~$suite
Architecture: all
Maintainer: Exponential <hello@exponential.at>
Section: admin
Priority: optional
Homepage: https://exponential.at/desktop/
Description: Exponential package repository
 The apt source and signing key of the Exponential packages ($suite).
CONTROL
dpkg-deb --root-owner-group --build "$repo" "$out/exponential-repo_${PKG_REPO_VERSION}~${suite}_all.deb" >/dev/null
rm -rf "$repo"
echo "$out/exponential-repo_${PKG_REPO_VERSION}~${suite}_all.deb"
