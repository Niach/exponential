#!/bin/sh
# Builds the KVM integration tests' image directory from Firecracker's CI
# artifacts (no root needed):
#   make-test-image.sh <ubuntu-24.04.squashfs> <vmlinux-6.1> <out-dir>
# → <out-dir>/vmlinux + <out-dir>/rootfs.ext4 (the stock Ubuntu rootfs with
# exp-test-init and exp-escape-init (#EXP-2367) as /exp-test-init and /exp-escape-init). Artifacts: s3://spec.ccfc.min/firecracker-ci/v1.15/x86_64/
set -eu
squash=$1 kernel=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
work=$(mktemp -d "$out/.rootfs.XXXXXX")
# Device nodes cannot be made unprivileged; the guest mounts devtmpfs.
unsquashfs -q -no-xattrs -ignore-errors -d "$work/root" "$squash" >/dev/null 2>&1 || true
test -x "$work/root/usr/bin/python3"
for init in exp-test-init exp-escape-init; do
  cp "$here/$init" "$work/root/$init"
  chmod 0755 "$work/root/$init"
done
rm -f "$out/rootfs.ext4"
mkfs.ext4 -q -F -L exp-test-root -d "$work/root" "$out/rootfs.ext4" 2G
chmod -R u+w "$work" && rm -rf "$work"
cp "$kernel" "$out/vmlinux"
echo "$out"
