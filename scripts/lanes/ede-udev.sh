#!/bin/sh
# #EDE-327: build eDE's udev backend (`--features ede-compositor/udev`) on a
# machine without the -dev packages it asks pkg-config for (mint has the
# runtime libraries only, and sessions have no sudo).
#
#   scripts/lanes/lane.sh heavy <owner> -- scripts/lanes/ede-udev.sh \
#     cargo check --manifest-path apps/ede/Cargo.toml --workspace --all-targets --locked --features ede-compositor/udev
#   scripts/lanes/ede-udev.sh      # print the pkg-config directory it adds (empty = none needed)
#
# It writes what cargo reads of those packages: a .pc file and a `lib<x>.so`
# link per library, onto the INSTALLED runtime library and with that
# package's own version (dpkg), so neither can drift from what the binary
# runs against. No download: `apt-get download` needs the archive to still
# have the version in the machine's package lists, and nobody here may
# refresh those. No headers: the four -sys crates ship their bindings; a
# crate that compiles C against one fails here, loudly, and needs the real
# -dev package. With all of them installed (CI) it adds nothing.
#
# The directory is shared by every session and never edited once there (its
# name holds the versions): cargo keeps its path in the shared target, so it
# lives outside any session's own cache. EDE_UDEV_ROOT overrides it.
set -eu

# <pkg-config name> <library> <runtime soname> <runtime package>
libs='libseat seat libseat.so.1 libseat1
libinput input libinput.so.10 libinput10
gbm gbm libgbm.so.1 libgbm1
libdrm drm libdrm.so.2 libdrm2'

die() { echo "ede-udev.sh: $*" >&2; exit 1; }

# Prints the directory, made if it is not there yet; nothing when the real
# -dev packages answer.
ede_udev_pc() {
  # shellcheck disable=SC2046
  if pkg-config --exists $(printf '%s\n' "$libs" | cut -d' ' -f1); then return 0; fi
  command -v dpkg-query >/dev/null || die "no dpkg here: install the -dev packages of libseat, libinput, gbm and libdrm"
  arch=$(dpkg --print-architecture)
  multi=$(dpkg-architecture -a"$arch" -qDEB_HOST_MULTIARCH 2>/dev/null || cc -print-multiarch)
  libdir=${EDE_UDEV_LIBDIR:-/usr/lib/$multi}
  key=v1-$arch
  rows=
  while read -r pc lib so pkg; do
    [ -e "$libdir/$so" ] || die "$libdir/$so is missing: install $pkg"
    # "1:2.4.125-1ubuntu0.1~24.04.2" -> "2.4.125"
    version=$(dpkg-query -W -f '${Version}' "$pkg:$arch" | sed 's/^[0-9]*://; s/-[^-]*$//; s/[+~].*//')
    [ -n "$version" ] || die "$pkg has no version"
    key=$key-$lib$version
    rows="$rows$pc $lib $so $version
"
  done <<EOF
$libs
EOF
  root=${EDE_UDEV_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/exponential-ede-udev}
  dir=$root/$key
  if [ ! -d "$dir" ]; then
    mkdir -p "$root"
    tmp=$(mktemp -d "$root/.new.XXXXXX")
    mkdir "$tmp/lib" "$tmp/pkgconfig"
    printf '%s' "$rows" | while read -r pc lib so version; do
      ln -s "$libdir/$so" "$tmp/lib/lib$lib.so"
      printf 'libdir=%s/lib\n\nName: %s\nDescription: the installed runtime library (scripts/lanes/ede-udev.sh)\nVersion: %s\nLibs: -L${libdir} -l%s\n' \
        "$dir" "$pc" "$version" "$lib" > "$tmp/pkgconfig/$pc.pc"
    done
    # One rename: a session sees all of it or none. Lost the race = the
    # other's is the same.
    mv -T "$tmp" "$dir" 2>/dev/null || { rm -rf "$tmp"; [ -d "$dir" ] || die "cannot write $dir"; }
  fi
  echo "$dir/pkgconfig"
}

pc=$(ede_udev_pc)
if [ $# -eq 0 ]; then
  [ -z "$pc" ] || echo "$pc"
  exit 0
fi
[ -z "$pc" ] || export PKG_CONFIG_PATH="$pc${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
exec "$@"
