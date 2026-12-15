#!/usr/bin/env bash
# #EDE-293: builds the Exponential app as eDE's component and stages its own
# package, exponential-app (stage.sh stages exponential-desktop around it):
#   apps/ede/packaging/stage-app.sh [--dev] [--no-build] <dir>
# Its own package so the app updates on its own release (desktop-v* tags,
# build-ede.yml) without the desktop: the package's system unit
# exponential-app-upgrade.service (hourly timer, and the app through the
# polkit rule) upgrades exponential-app alone, and the app restarts onto it
# at a quiet moment (ui::package_update).
# Contents: /usr/bin/exponential-app, its windows' entry and icon, the
# upgrade (/usr/libexec/exponential-app-upgrade, its service and timer, the
# timer enabled by the package's own link), the polkit rule, and the
# package's version (/usr/share/exponential-app/version, what the running
# app reads to restart onto it).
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
desktop="$(dirname "$ede")/desktop"
target="${CARGO_TARGET_DIR:-$desktop/target}"

if [ "$build" = 1 ]; then
  release=(--release); [ "$profile" = debug ] && release=()
  (cd "$desktop" && cargo build "${release[@]}" --locked -p app --features ede-component --bin exponential-app)
fi

rm -rf "$stage"; mkdir -p "$stage"; chmod 755 "$stage"
install -Dm755 "$target/$profile/exponential-app" "$stage/usr/bin/exponential-app"
install -Dm644 "$here/applications/at.exponential.desktop" "$stage/usr/share/applications/at.exponential.desktop"
install -Dm644 "$desktop/assets/icons/logo-white.svg" "$stage/usr/share/icons/hicolor/scalable/apps/at.exponential.svg"
install -Dm755 "$here/app/exponential-app-upgrade" "$stage/usr/libexec/exponential-app-upgrade"
install -Dm644 "$here/app/exponential-app-upgrade.service" "$stage/usr/lib/systemd/system/exponential-app-upgrade.service"
install -Dm644 "$here/app/exponential-app-upgrade.timer" "$stage/usr/lib/systemd/system/exponential-app-upgrade.timer"
install -d -m755 "$stage/usr/lib/systemd/system/timers.target.wants"
ln -sf ../exponential-app-upgrade.timer "$stage/usr/lib/systemd/system/timers.target.wants/exponential-app-upgrade.timer"
install -Dm644 "$here/app/50-exponential-app-upgrade.rules" "$stage/usr/share/polkit-1/rules.d/50-exponential-app-upgrade.rules"
install -Dm644 "$ede/../../LICENSE" "$stage/usr/share/licenses/exponential-app/LICENSE"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$desktop/Cargo.toml" | head -1)"
install -d -m755 "$stage/usr/share/exponential-app"
printf '%s\n' "$version" > "$stage/usr/share/exponential-app/version"
chmod 644 "$stage/usr/share/exponential-app/version"
echo "$version" > "$stage/.version"
echo "$stage"
