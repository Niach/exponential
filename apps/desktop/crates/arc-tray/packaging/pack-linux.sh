#!/usr/bin/env bash
# #EXP-2808: ARC for Linux, a .deb and an .rpm with the same files: the tray
# app, the runner it copies to ~/.local/bin (which updates itself there), the
# menu entry and the start at sign-in.
#   pack-linux.sh <dir with arc-tray + exponential> <out dir> <version> <x86_64|aarch64>
set -euo pipefail

BIN="$(cd "${1:?the binaries}" && pwd)"
mkdir -p "${2:?the out dir}"
OUT="$(cd "$2" && pwd)"
VERSION="${3:?the version}"
ARCH="${4:?the arch}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../../../.." && pwd)"
ID=com.agentremotecontrols.arc
NAME=arc-computer
SUMMARY="Answers your ARC from this computer"

case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64) DEB_ARCH=arm64 ;;
  *) echo "unknown arch: $ARCH" >&2; exit 1 ;;
esac

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
ROOT="$WORK/root"
install -Dm755 "$BIN/arc-tray" "$ROOT/usr/lib/$NAME/arc-tray"
install -Dm755 "$BIN/exponential" "$ROOT/usr/lib/$NAME/exponential"
mkdir -p "$ROOT/usr/bin"
ln -s "../lib/$NAME/arc-tray" "$ROOT/usr/bin/arc-tray"
install -Dm644 "$HERE/arc.desktop" "$ROOT/usr/share/applications/$ID.desktop"
install -Dm644 "$HERE/arc.png" "$ROOT/usr/share/icons/hicolor/512x512/apps/$ID.png"
mkdir -p "$ROOT/etc/xdg/autostart"
sed 's/^Exec=.*/Exec=arc-tray --hidden/' "$HERE/arc.desktop" > "$ROOT/etc/xdg/autostart/$ID.desktop"
install -Dm644 -t "$ROOT/usr/share/doc/$NAME" "$REPO/LICENSE" "$REPO/NOTICE"

# The .deb.
DEB="$WORK/deb"
cp -a "$ROOT" "$DEB"
mkdir "$DEB/DEBIAN"
cat > "$DEB/DEBIAN/control" <<EOF
Package: $NAME
Version: $VERSION
Architecture: $DEB_ARCH
Maintainer: Exponential <hello@exponential.at>
Installed-Size: $(du -sk "$ROOT" | cut -f1)
Section: utils
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libvulkan1 | libegl1
Homepage: https://agentremotecontrols.com
Description: $SUMMARY
EOF
dpkg-deb --build --root-owner-group -Zxz "$DEB" "$OUT/ARC-$ARCH.deb"

# The .rpm. Its library dependencies are the ones rpmbuild reads off the
# programs; the graphics loader is opened at run time.
command -v rpmbuild >/dev/null || { echo "no rpmbuild: only the .deb" >&2; [ -z "${REQUIRE_RPM:-}" ]; exit; }
cat > "$WORK/arc.spec" <<EOF
%global debug_package %{nil}
%global __strip /bin/true
%global _build_id_links none
Name: $NAME
Version: $VERSION
Release: 1
Summary: $SUMMARY
License: Apache-2.0
URL: https://agentremotecontrols.com
Requires: (vulkan-loader or libglvnd-egl)
%description
$SUMMARY.
%install
cp -a "$ROOT/." "%{buildroot}/"
%files
/usr/lib/$NAME
/usr/bin/arc-tray
/usr/share/applications/$ID.desktop
/usr/share/icons/hicolor/512x512/apps/$ID.png
/usr/share/doc/$NAME
/etc/xdg/autostart/$ID.desktop
EOF
rpmbuild -bb --quiet --target "$ARCH" --define "_topdir $WORK/rpm" "$WORK/arc.spec"
cp "$WORK"/rpm/RPMS/*/*.rpm "$OUT/ARC-$ARCH.rpm"
