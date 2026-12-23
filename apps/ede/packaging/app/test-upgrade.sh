#!/usr/bin/env bash
# #EDE-293: the app's own package and its upgrade unit, with stand-in
# binaries in an Ubuntu 24.04 container (docker), in seconds:
#   apps/ede/packaging/app/test-upgrade.sh
# 1. The split: an exponential-desktop of before it ships
#    /usr/bin/exponential-app; installing the new desktop and exponential-app
#    moves the file to exponential-app in one upgrade.
# 2. The unit's script: it takes no arguments; against a repository with a
#    newer app it upgrades exponential-app alone, also when that app was
#    packed beside a newer desktop (#AOS-21); then it is up to date; an app
#    that needs a newer exponential-desktop waits (the desktop never
#    upgrades through it).
set -euo pipefail
P="$(cd "$(dirname "$0")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin/release" "$T/a" "$T/b" "$T/c" "$T/split"
printf '#!/bin/sh\necho new\n' > "$T/bin/release/exponential-app"; chmod 755 "$T/bin/release/exponential-app"
app() { # <version> <the desktop it is packed beside> <out>
  rm -rf "$T/as"; CARGO_TARGET_DIR="$T/bin" "$P/stage-app.sh" --no-build "$T/as" >/dev/null
  printf '%s\n' "$1" > "$T/as/usr/share/exponential-app/version"; echo "$1" > "$T/as/.version"
  printf '#!/bin/sh\necho %s\n' "$1" > "$T/as/usr/bin/exponential-app"
  APP_DESKTOP_VERSION="$2" "$T/pack/pack-app.sh" "$T/as" "$3" deb noble >/dev/null
}
# The packer with numbers of the test's own: the app needs desktop $1.
needs() {
  rm -rf "$T/pack"; mkdir "$T/pack"; cp "$P/pack-app.sh" "$T/pack/"
  sed "s/^APP_NEEDS_DESKTOP=.*/APP_NEEDS_DESKTOP=$1/; s/^APP_SPLIT_DESKTOP=.*/APP_SPLIT_DESKTOP=0.2.51/" "$P/repo.env" > "$T/pack/repo.env"
}
desktop() { # <version> <out>
  rm -rf "$T/d"; mkdir -p "$T/d/DEBIAN"
  printf 'Package: exponential-desktop\nVersion: %s-1~noble1\nArchitecture: amd64\nMaintainer: x <x@x>\nDepends: exponential-app\nDescription: stand-in\n stand-in\n' "$1" > "$T/d/DEBIAN/control"
  dpkg-deb --root-owner-group --build "$T/d" "$2/exponential-desktop_$1-1~noble1_amd64.deb" >/dev/null
}
# Installed: desktop 0.2.51 + app 0.14.208. b: app 0.14.209 packed beside
# desktop 0.2.52, needing 0.2.51. c: app 0.14.210 needing desktop 0.2.52.
# old: a pull request's build, a desktop older than what the app needs.
needs 0.2.51
desktop 0.2.51 "$T/a"; app 0.14.208 0.2.51 "$T/a"
desktop 0.2.51 "$T/b"; desktop 0.2.52 "$T/b"; app 0.14.209 0.2.52 "$T/b"
needs 0.2.52
desktop 0.2.51 "$T/c"; desktop 0.2.52 "$T/c"; app 0.14.210 0.2.52 "$T/c"
mkdir "$T/old"; app 0.14.210 0.2.32 "$T/old"
dpkg-deb -f "$T"/old/*.deb Depends | grep -qF 'exponential-desktop (>= 0.2.32)'
dpkg-deb -f "$T"/old/*.deb Breaks | grep -qF 'exponential-desktop (<< 0.2.32)'
chmod -R a+rX "$T"
docker run --rm -v "$T:/t:ro" mirror.gcr.io/library/ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18 bash -euc '
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq >/dev/null; apt-get install -y -qq dpkg-dev >/dev/null 2>&1
  old="$(mktemp -d)"; mkdir -p "$old/DEBIAN" "$old/usr/bin"
  printf "Package: exponential-desktop\nVersion: 0.2.50-1~noble1\nArchitecture: amd64\nMaintainer: x <x@x>\nDescription: old\n old\n" > "$old/DEBIAN/control"
  printf "#!/bin/sh\necho old\n" > "$old/usr/bin/exponential-app"; chmod 755 "$old/usr/bin/exponential-app"
  dpkg-deb --build "$old" /tmp/old.deb >/dev/null; dpkg -i /tmp/old.deb >/dev/null
  apt-get install -y -qq /t/a/*.deb >/dev/null 2>&1
  test "$(dpkg -S /usr/bin/exponential-app | cut -d: -f1)" = exponential-app
  test "$(/usr/bin/exponential-app)" = 0.14.208
  test -L /usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer
  echo "ok: the file moved to exponential-app"
  if /usr/libexec/exponential-app-upgrade now >/dev/null 2>&1; then echo "it took an argument" >&2; exit 1; fi
  serve() { rm -rf /srv; mkdir -p /srv; cp /t/$1/*.deb /srv/; (cd /srv && dpkg-scanpackages . /dev/null > Packages 2>/dev/null)
    printf "Types: deb\nURIs: file:/srv\nSuites: ./\nTrusted: yes\n" > /etc/apt/sources.list.d/exponential.sources; }
  serve b; /usr/libexec/exponential-app-upgrade > /tmp/o 2>&1 || { cat /tmp/o; exit 1; }
  test "$(/usr/bin/exponential-app)" = 0.14.209 && test "$(cat /usr/share/exponential-app/version)" = 0.14.209
  test "$(dpkg-query -W -f="\${Version}" exponential-desktop)" = 0.2.51-1~noble1
  echo "ok: $(tail -n 1 /tmp/o)"
  /usr/libexec/exponential-app-upgrade 2>&1 | tail -n 1 | grep "up to date"
  serve c; /usr/libexec/exponential-app-upgrade 2>&1 | tail -n 1 | tee /tmp/o | grep -q "waiting: the upgrade would also change: exponential-app exponential-desktop"
  test "$(/usr/bin/exponential-app)" = 0.14.209
  test "$(dpkg-query -W -f="\${Version}" exponential-desktop)" = 0.2.51-1~noble1
  echo "ok: $(cat /tmp/o)"
'
echo "app upgrade: ok"
