#!/usr/bin/env bash
# #EXP-2365: build the guest kernel (uncompressed vmlinux, x86_64): upstream
# Linux $KERNEL_VERSION + Firecracker's CI guest config, both sha256-pinned
# in ../pins.env. Usage: kernel/build.sh <out-dir> [<work-dir>]
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
. "$here/pins.env"
out=${1:?usage: kernel/build.sh <out-dir> [<work-dir>]}
work=${2:-$(mktemp -d)}
mkdir -p "$out" "$work"

tarball="$work/linux-$KERNEL_VERSION.tar.xz"
[ -f "$tarball" ] || curl -fsSL -o "$tarball" \
  "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$KERNEL_VERSION.tar.xz"
echo "$KERNEL_SHA256  $tarball" | sha256sum -c -
config="$work/microvm-6.1.config"
[ -f "$config" ] || curl -fsSL -o "$config" "$KERNEL_CONFIG_URL"
echo "$KERNEL_CONFIG_SHA256  $config" | sha256sum -c -

# The build runs in the same pinned Debian as the rootfs, so a laptop, mint
# and CI produce it with the same toolchain (and no build deps on the host).
docker=${DOCKER:-docker}
base=$(sed -n 's/^FROM //p' "$here/Dockerfile" | head -1)
# The toolchain image (cached by the builder after the first run).
printf 'FROM %s\nRUN apt-get update && apt-get install -y --no-install-recommends build-essential bc bison flex libelf-dev libssl-dev dwarves python3 xz-utils && rm -rf /var/lib/apt/lists/*\n' "$base" \
  | "$docker" build -q -t exponential-cloud-kernel-toolchain - >/dev/null
"$docker" run --rm --network none -v "$work:/w" -v "$out:/out" \
  -e KERNEL_VERSION="$KERNEL_VERSION" \
  -e HOST_IDS="$( [ "$(basename "$docker")" = docker ] && echo "$(id -u):$(id -g)" )" \
  exponential-cloud-kernel-toolchain sh -euc '
  src=/w/linux-$KERNEL_VERSION
  [ -d "$src" ] || tar -xf "/w/linux-$KERNEL_VERSION.tar.xz" -C /w
  cp /w/microvm-6.1.config "$src/.config"
  # Written for Amazon 6.1; olddefconfig fills what upstream adds. The guest
  # needs (and the config has): virtio blk/net, vsock, ext4, overlayfs,
  # devtmpfs, ip= autoconfig, cgroups.
  make -C "$src" olddefconfig >/dev/null
  for option in VIRTIO_VSOCKETS OVERLAY_FS EXT4_FS VIRTIO_BLK VIRTIO_NET IP_PNP DEVTMPFS_MOUNT; do
    grep -q "^CONFIG_$option=y" "$src/.config" || { echo "kernel config lacks CONFIG_$option=y" >&2; exit 1; }
  done
  # Reproducible-ish: no build host, user or time in the image.
  export KBUILD_BUILD_TIMESTAMP="1970-01-01" KBUILD_BUILD_USER=exponential KBUILD_BUILD_HOST=cloud-image
  make -C "$src" -j"$(nproc)" vmlinux
  cp "$src/vmlinux" /out/vmlinux
  [ -z "$HOST_IDS" ] || chown -R "$HOST_IDS" /out/vmlinux "$src"
'
echo "kernel: $out/vmlinux ($(sha256sum "$out/vmlinux" | cut -d' ' -f1))"
