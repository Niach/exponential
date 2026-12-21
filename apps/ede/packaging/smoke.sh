#!/bin/sh
# The install test of one distro (#EDE-35), inside its container, against a
# copy of the repositories at $EXPONENTIAL_PKG_URL (build-ede.yml):
#   EXPONENTIAL_PKG_URL=http://127.0.0.1:8080 apps/ede/packaging/smoke.sh
# Installs through setup.sh, then: every binary finds its libraries, the
# factory documents validate, the theme bridge writes its files, the doctor
# runs. On apt it first installs a stand-in for the 0.1.x `ede` package and
# checks the upgrade (ede replaced, the remembered session renamed to arcos), and a
# stand-in for an exponential-desktop from before #EDE-293 that still ships
# /usr/bin/exponential-app: the file moves to the exponential-app package in
# the same upgrade. Then the app's upgrade unit runs against the copy, and
# (#AOS-2) an installed exponential-desktop upgrades onto arcos.
set -eu
. /etc/os-release
echo "== $PRETTY_NAME"
case " ${ID:-} ${ID_LIKE:-} " in
  *" debian "*|*" ubuntu "*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq && apt-get install -y -qq curl gpg ca-certificates >/dev/null
    old="$(mktemp -d)"; mkdir -p "$old/DEBIAN" "$old/usr/bin" "$old/etc/pam.d"
    printf 'Package: ede\nVersion: 0.1.2\nArchitecture: amd64\nMaintainer: x <x@x>\nDescription: stand-in\n stand-in\n' > "$old/DEBIAN/control"
    echo /etc/pam.d/ede > "$old/DEBIAN/conffiles"; : > "$old/etc/pam.d/ede"; : > "$old/usr/bin/ede-compositor"
    dpkg-deb --build "$old" /tmp/ede.deb >/dev/null && dpkg -i /tmp/ede.deb >/dev/null
    mkdir -p /var/lib/AccountsService/users && printf '[User]\nSession=ede\n' > /var/lib/AccountsService/users/person
    # #EDE-293: an exponential-desktop of before the split, its app inside.
    split="$(mktemp -d)"; mkdir -p "$split/DEBIAN" "$split/usr/bin"
    printf 'Package: exponential-desktop\nVersion: 0.0.1-1\nArchitecture: amd64\nMaintainer: x <x@x>\nDescription: stand-in\n stand-in\n' > "$split/DEBIAN/control"
    printf '#!/bin/sh\necho old\n' > "$split/usr/bin/exponential-app"; chmod 755 "$split/usr/bin/exponential-app"
    dpkg-deb --build "$split" /tmp/exponential-desktop-old.deb >/dev/null && dpkg -i /tmp/exponential-desktop-old.deb >/dev/null
    ;;
  *" fedora "*) dnf install -y -q curl gnupg2 >/dev/null ;;
  *" arch "*) pacman-key --init >/dev/null 2>&1; pacman -Syu --noconfirm --needed curl gnupg >/dev/null ;;
esac
# The rendered script the repositories serve (the host and key filled in).
curl -fsSL "$EXPONENTIAL_PKG_URL/setup.sh" | sh

for b in /usr/bin/arcos-compositor /usr/bin/arcos-session /usr/bin/arcos-shell /usr/bin/exponential-app /usr/bin/arcos-sealed /usr/bin/arcos-ui /usr/bin/arcos-services /usr/bin/arcos-secrets /usr/bin/arcos-theme /usr/bin/arcos-ctl /usr/bin/exponential /usr/libexec/xdg-desktop-portal-exponential /usr/libexec/arcos-space-guard; do
  test -x "$b"
  if ldd "$b" | grep 'not found'; then echo "$b: missing libraries" >&2; exit 1; fi
done
# #EDE-316 (review S9): every package installs the sealed prompts unreadable
# by others (the packers set it; the stage leaves it readable).
# #AOS-2: the old names link to the new programs for one release (a session
# started before the upgrade restarts its lock screen and shell by them).
for b in compositor session ui services secrets theme ctl shell sealed; do
  test "$(readlink /usr/bin/exponential-$b)" = "arcos-$b" || { echo "/usr/bin/exponential-$b is no link to arcos-$b" >&2; exit 1; }
done
test "$(stat -c %a /usr/bin/arcos-sealed)" = 711 || { echo "arcos-sealed: mode $(stat -c %a /usr/bin/arcos-sealed), not 711" >&2; exit 1; }
arcos-ui --dir "$(mktemp -d)/ui" check
test -f /usr/share/arcos/apps/notes.app.json
HOME="$(mktemp -d)" arcos-theme apply --files-only | grep -q '^GTK '
grep -q arcos-shell.service /usr/lib/systemd/user/arcos-session.target
grep -q '^Exec=arcos-session$' /usr/share/wayland-sessions/arcos.desktop
# #AOS-2: the old session entry stays one release, hidden, starting arcOS.
grep -q "^Exec=arcos-session$" /usr/share/wayland-sessions/exponential.desktop
test -f /etc/pam.d/arcos
# #EDE-146..148: the space guard's units, enabled by the package's own link.
test -f /usr/lib/systemd/system/arcos-space-guard.service
test -L /usr/lib/systemd/system/sockets.target.wants/arcos-space-guard.socket
arcos-compositor doctor || true
# #EDE-293: the app is its own package, with its upgrade (no arguments).
test -s /usr/share/exponential-app/version
test -x /usr/libexec/exponential-app-upgrade
test -f /usr/lib/systemd/system/exponential-app-upgrade.service
test -f /usr/share/polkit-1/rules.d/50-exponential-app-upgrade.rules
if /usr/libexec/exponential-app-upgrade now 2>/dev/null; then echo "the upgrade took an argument" >&2; exit 1; fi
if command -v dpkg >/dev/null 2>&1; then
  test "$(dpkg -S /usr/bin/exponential-app | cut -d: -f1)" = exponential-app
  test -L /usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer
  if grep -q 'echo old' /usr/bin/exponential-app; then echo "the old exponential-desktop's app is still there" >&2; exit 1; fi
  # The unit's run against this copy (exponential-repo pointed the source at the host).
  sed -i "s|^URIs: .*|URIs: $EXPONENTIAL_PKG_URL/apt|" /etc/apt/sources.list.d/exponential.sources
  # exponential-repo holds the real key; a copy signed with a run's own key
  # (PKG_TEST_KEY, build-ede.yml off a release ref) needs that one back.
  [ -z "${PKG_TEST_KEY:-}" ] || curl -fsSL "$EXPONENTIAL_PKG_URL/exponential.asc" > /etc/apt/keyrings/exponential.asc
  /usr/libexec/exponential-app-upgrade | tee /tmp/app-upgrade.txt
  grep -q '^exponential-app-upgrade: up to date' /tmp/app-upgrade.txt
elif command -v rpm >/dev/null 2>&1 && ! command -v pacman >/dev/null 2>&1; then
  test "$(rpm -qf --qf '%{NAME}' /usr/bin/exponential-app)" = exponential-app
  test -L /usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer
else
  test "$(pacman -Qoq /usr/bin/exponential-app)" = exponential-app
  test ! -e /usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer
fi
if command -v dpkg >/dev/null 2>&1; then
  if dpkg-query -W -f '${Status}' ede 2>/dev/null | grep -q 'ok installed'; then echo "ede is still installed" >&2; exit 1; fi
  grep -q '^Session=arcos$' /var/lib/AccountsService/users/person
  grep -q "^Suites: ${UBUNTU_CODENAME:-$VERSION_CODENAME}$" /etc/apt/sources.list.d/exponential.sources
  case "${UBUNTU_CODENAME:-}" in
    noble) /usr/lib/arcos/bin/Xwayland -version 2>&1 | grep 'Xwayland Version 24\.1\.' ;;
    *) test ! -e /usr/lib/arcos/bin/Xwayland ;;
  esac
  # #AOS-2: an installed exponential-desktop moves onto arcos through the
  # Updates button's upgrade (`--with-new-pkgs`, ede-services' updates),
  # its remembered session renamed with it.
  # (exponential-app depends on exponential-desktop, which only arcos provides
  # now: a purge would take the app too.) The stand-in is the release's own
  # version with revision 0: new enough for the app, older than the
  # transitional package.
  upstream="$(dpkg-query -W -f '${Version}' arcos | sed 's/-[^-]*$//')"
  dpkg -r --force-depends arcos >/dev/null
  moved="$(mktemp -d)"; mkdir -p "$moved/DEBIAN"
  printf 'Package: exponential-desktop\nVersion: %s-0\nArchitecture: amd64\nDepends: exponential-app\nMaintainer: x <x@x>\nDescription: stand-in\n stand-in\n' "$upstream" > "$moved/DEBIAN/control"
  dpkg-deb --build "$moved" /tmp/exponential-desktop-installed.deb >/dev/null && dpkg -i /tmp/exponential-desktop-installed.deb >/dev/null
  printf '[User]\nSession=exponential\n' > /var/lib/AccountsService/users/person
  apt-get -y -qq --with-new-pkgs upgrade >/dev/null
  dpkg-query -W -f '${Status}' arcos | grep -q 'ok installed' || { echo "the upgrade did not bring arcos" >&2; exit 1; }
  test "$(dpkg-query -W -f '${Architecture}' exponential-desktop)" = all || { echo "exponential-desktop is not the transitional package" >&2; exit 1; }
  grep -q '^Session=arcos$' /var/lib/AccountsService/users/person
  test -x /usr/bin/arcos-compositor
fi
echo "== $PRETTY_NAME: ok"
