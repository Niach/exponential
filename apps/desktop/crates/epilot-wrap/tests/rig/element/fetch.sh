#!/bin/sh
# The Element rig's two downloads (tests/element.rs; docs/spec/app-wrappers.md
# 13.3): Element Desktop and the Tuwunel homeserver, pinned, each into an
# empty directory of its own, verified against its publisher's checksum and
# unpacked in user space (no apt, no system install, nothing run from the
# download directory).
#
#   sh fetch.sh <rig dir>     # e.g. ~/.cache/exp-<session>; idempotent
#
# Element: the official Debian repository's `default` suite. Its archive key
# signs InRelease, InRelease carries the SHA-256 of `Packages`, `Packages`
# the SHA-256 of the .deb; the pinned hash below must match all of that.
# The .deb is unpacked with `dpkg-deb -x` (never installed).
# Tuwunel: one binary from its GitHub release; SHA256SUMS of the release and
# the pinned hash below must both match. No signature key of Tuwunel's is
# known to this rig, so SHA256SUMS.asc is not checked (said, not hidden).
set -eu

ELEMENT_VERSION=1.12.37
ELEMENT_SHA256=866543d4458aca3b9eabf0309f079c4856022b90a838d5afb6dab512f97381bf
TUWUNEL_VERSION=v2.1.1
TUWUNEL_ASSET=$TUWUNEL_VERSION-release-default-x86_64-v1-linux-gnu-tuwunel.zst
TUWUNEL_SHA256=0e8ae951cd07d2badca4a09d5cd93149b6058aafdec3ae34cbb612ca31bd0ce5

rig=${1:?usage: fetch.sh <rig dir>}
mkdir -p "$rig"
rig=$(cd "$rig" && pwd)
case "$rig" in "$HOME"/.cache/exp-*) ;; *) echo "fetch.sh: the rig lives under ~/.cache/exp-<session>, not $rig" >&2; exit 2 ;; esac
cd /

fresh() { rm -rf "$1"; mkdir -p "$1"; chmod 700 "$1"; }
sha() { sha256sum "$1" | cut -d' ' -f1; }

if [ ! -x "$rig/element/opt/Element/element-desktop" ]; then
  dl=$rig/dl/element
  fresh "$dl"
  base=https://packages.element.io/debian
  curl -fsSL --proto '=https' "$base/element-io-archive-keyring.gpg" -o "$dl/keyring.gpg"
  curl -fsSL --proto '=https' "$base/dists/default/InRelease" -o "$dl/InRelease"
  curl -fsSL --proto '=https' "$base/dists/default/main/binary-amd64/Packages" -o "$dl/Packages"
  # A keyring of its own: never the person's GnuPG home.
  GNUPGHOME=$dl/gnupg; export GNUPGHOME; fresh "$GNUPGHOME"
  gpgv --keyring "$dl/keyring.gpg" "$dl/InRelease"
  want=$(awk '/^SHA256:/{s=1;next} /^[A-Za-z]/{s=0} s && $3=="main/binary-amd64/Packages"{print $1}' "$dl/InRelease")
  [ "$want" = "$(sha "$dl/Packages")" ] || { echo "fetch.sh: Packages does not match InRelease" >&2; exit 1; }
  listed=$(awk -v v="$ELEMENT_VERSION" '/^Package: /{p=$2} /^Version: /{ver=$2} /^SHA256: /{if (p=="element-desktop" && ver==v) print $2}' "$dl/Packages")
  [ "$listed" = "$ELEMENT_SHA256" ] || { echo "fetch.sh: the publisher lists $listed for element-desktop $ELEMENT_VERSION, the pin is $ELEMENT_SHA256" >&2; exit 1; }
  deb=$dl/element-desktop_${ELEMENT_VERSION}_amd64.deb
  curl -fsSL --proto '=https' "$base/pool/main/e/element-desktop/element-desktop_${ELEMENT_VERSION}_amd64.deb" -o "$deb"
  [ "$(sha "$deb")" = "$ELEMENT_SHA256" ] || { echo "fetch.sh: the .deb's checksum is wrong" >&2; exit 1; }
  fresh "$rig/element"
  dpkg-deb -x "$deb" "$rig/element"
  rm -f "$deb"
  echo "element-desktop $ELEMENT_VERSION verified and unpacked"
fi

if [ ! -x "$rig/bin/tuwunel" ]; then
  dl=$rig/dl/tuwunel
  fresh "$dl"
  rel=https://github.com/matrix-construct/tuwunel/releases/download/$TUWUNEL_VERSION
  curl -fsSL --proto '=https' "$rel/SHA256SUMS" -o "$dl/SHA256SUMS"
  listed=$(awk -v a="$TUWUNEL_ASSET" '$2==a{print $1}' "$dl/SHA256SUMS")
  [ "$listed" = "$TUWUNEL_SHA256" ] || { echo "fetch.sh: the release lists $listed for $TUWUNEL_ASSET, the pin is $TUWUNEL_SHA256" >&2; exit 1; }
  curl -fsSL --proto '=https' "$rel/$TUWUNEL_ASSET" -o "$dl/tuwunel.zst"
  [ "$(sha "$dl/tuwunel.zst")" = "$TUWUNEL_SHA256" ] || { echo "fetch.sh: the binary's checksum is wrong" >&2; exit 1; }
  mkdir -p "$rig/bin"
  zstd -q -d -f "$dl/tuwunel.zst" -o "$rig/bin/tuwunel"
  chmod 700 "$rig/bin/tuwunel"
  rm -f "$dl/tuwunel.zst"
  echo "tuwunel $TUWUNEL_VERSION verified and unpacked"
fi
