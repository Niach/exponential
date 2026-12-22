#!/usr/bin/env bash
# #EDE-293: packs the app's staged tree (stage-app.sh) into exponential-app:
#   apps/ede/packaging/pack-app.sh <stage> <out> deb <suite>   (Debian/Ubuntu, dpkg-deb)
#   apps/ede/packaging/pack-app.sh <stage> <out> rpm           (Fedora, rpmbuild)
#   apps/ede/packaging/pack-app.sh <stage> <out> arch          (Arch, makepkg as a user)
# Its version is the desktop app's (apps/desktop/Cargo.toml). It depends on
# the exponential-desktop whose protocol it speaks (APP_NEEDS_DESKTOP) and
# takes /usr/bin/exponential-app over from the ones before the split
# (APP_SPLIT_DESKTOP: Replaces/Breaks, Conflicts), so the file moves in one
# upgrade. The libraries are exponential-desktop's. Installing it enables
# the upgrade timer (the package's own link); nothing restarts: the running
# app restarts onto a new version by itself, at a quiet moment.
set -euo pipefail
[ $# -ge 3 ] || { echo "usage: $0 <stage> <out> deb <suite> | rpm | arch" >&2; exit 2; }
src="$(cd "$1" && pwd)"; mkdir -p "$2"; out="$(cd "$2" && pwd)"; format="$3"
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=repo.env
. "$here/repo.env"
version="$(cat "$src/.version")"
# #AOS-21: it needs the oldest desktop whose protocol it speaks, also when
# packed beside a newer one (an ede-v* build: APP_DESKTOP_VERSION = its
# version): needing that one held the app back on every running session,
# whose desktop never upgrades by itself. A pull request's build packs a
# desktop older than both numbers: that one, or the two never install.
older() { [ -n "${APP_DESKTOP_VERSION:-}" ] || { echo "$1"; return; }; printf '%s\n' "$1" "$APP_DESKTOP_VERSION" | sort -V | head -n 1; }
needs="$(older "$APP_NEEDS_DESKTOP")"
split="$(older "$APP_SPLIT_DESKTOP")"
work="$(mktemp -d)"; chmod 755 "$work"
trap 'rm -rf "$work"' EXIT
summary="Exponential: the app as Exponential Desktop's component"
description="The Exponential app as a part of the Exponential Desktop session: the
login's account, install, device and coding sessions. It upgrades itself
from the Exponential repository (exponential-app-upgrade.timer)."

case "$format" in
deb)
  suite="${4:?usage: $0 <stage> <out> deb <suite>}"
  root="$work/root"; mkdir -p "$root"; chmod 755 "$root"
  cp -a "$src/." "$root/"; rm -f "$root/.version"
  install -Dm644 "$src/usr/share/licenses/exponential-app/LICENSE" "$root/usr/share/doc/exponential-app/copyright"
  rm -rf "$root/usr/share/licenses"
  arch="$(dpkg --print-architecture)"
  debversion="$version-1"
  [ "$suite" = noble ] && debversion="$version-1~noble1"
  mkdir -p "$root/DEBIAN"
  cat > "$root/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
if [ "$1" = configure ] && [ -d /run/systemd/system ]; then
  systemctl daemon-reload || true
  systemctl start exponential-app-upgrade.timer || true
fi
exit 0
POSTINST
  cat > "$root/DEBIAN/prerm" <<'PRERM'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -d /run/systemd/system ]; then
  systemctl stop exponential-app-upgrade.timer || true
fi
exit 0
PRERM
  chmod 755 "$root/DEBIAN/postinst" "$root/DEBIAN/prerm"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: exponential-app
Version: $debversion
Architecture: $arch
Maintainer: Exponential <hello@exponential.at>
Section: x11
Priority: optional
Homepage: https://exponential.at/desktop/
Depends: exponential-desktop (>= $needs), libc6, git, systemd
Replaces: exponential-desktop (<< $split)
Breaks: exponential-desktop (<< $split)
Description: $summary
$(printf '%s\n' "$description" | sed 's/^/ /')
CONTROL
  deb="$out/exponential-app_${debversion}_${arch}.deb"
  dpkg-deb --root-owner-group -Zxz --build "$root" "$deb" >/dev/null
  echo "$deb"
  ;;
rpm)
  mkdir -p "$work/root"
  cp -a "$src/." "$work/root/"; rm -f "$work/root/.version"
  (cd "$work/root" && find . -mindepth 1 -type d -path '*exponential-app*' | sed 's|^\.|%dir |' | sort
    find . -mindepth 1 \( -type f -o -type l \) | sed 's|^\.||' | sort) > "$work/app.files"
  cat > "$work/exponential-app.spec" <<SPEC
%global debug_package %{nil}
%global _build_id_links none
%global __brp_strip %{nil}
%global __brp_strip_comment_note %{nil}
%global __brp_strip_static_archive %{nil}
Name: exponential-app
Version: $version
Release: 1
Summary: $summary
License: Apache-2.0
URL: https://exponential.at/desktop/
Requires: exponential-desktop >= $needs
Requires: systemd
Conflicts: exponential-desktop < $split

%description
$description

%install
cp -a $work/root/. %{buildroot}/

%post
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload || :
  systemctl start exponential-app-upgrade.timer || :
fi

%preun
if [ \$1 -eq 0 ] && [ -d /run/systemd/system ]; then
  systemctl stop exponential-app-upgrade.timer || :
fi

%files -f $work/app.files
SPEC
  rpmbuild -bb --define "_topdir $work/build" --define "_rpmdir $out" --define "_build_name_fmt %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm" "$work/exponential-app.spec" >&2
  ls "$out"/exponential-app-*.rpm
  ;;
arch)
  # Arch has no partial upgrades: the app comes with `pacman -Syu`, so the
  # upgrade timer stays off (the unit says so when started by hand).
  cat > "$work/PKGBUILD" <<PKGBUILD
pkgname=exponential-app
pkgver=$version
pkgrel=1
pkgdesc="$summary"
arch=(x86_64)
url=https://exponential.at/desktop/
license=(Apache-2.0)
options=(!strip !debug)
depends=('exponential-desktop>=$needs' glibc git systemd)
conflicts=('exponential-desktop<$split')

package() {
  cp -a "$src/." "\$pkgdir/"
  rm -f "\$pkgdir/.version"
  rm -f "\$pkgdir/usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer"
  rmdir "\$pkgdir/usr/lib/systemd/system/timers.target.wants"
}
PKGBUILD
  (cd "$work" && PKGDEST="$out" makepkg -f --nodeps >&2)
  ls "$out"/exponential-app-*.pkg.tar.zst
  ;;
*) echo "usage: $0 <stage> <out> deb <suite> | rpm | arch" >&2; exit 2 ;;
esac
