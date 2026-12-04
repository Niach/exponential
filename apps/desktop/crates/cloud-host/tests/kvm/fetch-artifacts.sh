#!/bin/sh
# Downloads what the KVM tests need, pinned by sha256 (#EXP-2367; CI's
# release-suite job `cloud-host-kvm`, or a fresh machine):
#   fetch-artifacts.sh <dir>
# → <dir>/firecracker (v1.18.0 x86_64) and <dir>/image/{vmlinux,rootfs.ext4}
# (Firecracker's CI Ubuntu 24.04 rootfs + 6.1 kernel, with the test inits,
# via make-test-image.sh). Needs curl, unsquashfs, mkfs.ext4.
set -eu
out=$1
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out/dl"
fetch() { # <url> <file> <sha256>
  [ -f "$out/dl/$2" ] && echo "$3  $out/dl/$2" | sha256sum -c --quiet - 2>/dev/null && return 0
  curl -fsSL --retry 3 -o "$out/dl/$2" "$1"
  echo "$3  $out/dl/$2" | sha256sum -c --quiet -
}
ci=https://s3.amazonaws.com/spec.ccfc.min/firecracker-ci/v1.15/x86_64
fetch https://github.com/firecracker-microvm/firecracker/releases/download/v1.18.0/firecracker-v1.18.0-x86_64.tgz fc.tgz 1ac8eec866dd5eea14efecf6323e22b23eea24054545338a5b34bc5bca6623cd
fetch "$ci/ubuntu-24.04.squashfs" ubuntu-24.04.squashfs 68321e0482baeb3844dafe8a6b08a6902401a7afc41fbfd8c3d9ea08aadd244f
fetch "$ci/vmlinux-6.1.155" vmlinux-6.1.155 e20e46d0c36c55c0d1014eb20576171b3f3d922260d9f792017aeff53af3d4f2
tar -xzf "$out/dl/fc.tgz" -C "$out/dl"
install -m 0755 "$out/dl/release-v1.18.0-x86_64/firecracker-v1.18.0-x86_64" "$out/firecracker"
rm -rf "$out/image"
sh "$here/make-test-image.sh" "$out/dl/ubuntu-24.04.squashfs" "$out/dl/vmlinux-6.1.155" "$out/image"
