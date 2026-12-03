#!/usr/bin/env bash
# #EXP-2365: build the cloud device guest image.
#
#   apps/cloud-image/build.sh --version <v> --cli <exponential> \
#     --guest <exponential-cloud-guest> --out <dir> [--kernel <vmlinux>] [--work <dir>]
#
# Writes <out>/vmlinux, <out>/rootfs.ext4 and <out>/manifest.json (the
# digests the host checks, #EXP-2364). --kernel reuses a built vmlinux
# (kernel/build.sh otherwise). Needs docker; no root (mkfs runs inside a
# container, so file ownership in the image is right).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/pins.env"

version= cli= guest= out= kernel= work=
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version=$2; shift 2 ;;
    --cli) cli=$2; shift 2 ;;
    --guest) guest=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    --kernel) kernel=$2; shift 2 ;;
    --work) work=$2; shift 2 ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -n "$version" ] && [ -x "$cli" ] && [ -x "$guest" ] && [ -n "$out" ] || {
  echo "usage: build.sh --version <v> --cli <bin> --guest <bin> --out <dir> [--kernel <vmlinux>]" >&2
  exit 2
}
case "$version" in *[!A-Za-z0-9._-]*) echo "bad version $version" >&2; exit 2 ;; esac
docker=${DOCKER:-docker}
work=${work:-$(mktemp -d)}
mkdir -p "$out" "$work"
out=$(cd "$out" && pwd)

# 1. Kernel.
if [ -n "$kernel" ]; then
  [ "$kernel" -ef "$out/vmlinux" ] || cp "$kernel" "$out/vmlinux"
else
  "$here/kernel/build.sh" "$out" "$work/kernel"
fi

# 2. The root filesystem as a docker image.
context="$work/context"
rm -rf "$context" && mkdir -p "$context/bin"
cp -r "$here/Dockerfile" "$here/rootfs" "$context/"
# COPY keeps the checkout's modes (a 0775 umask would make /etc group-
# writable): normalize to 0755 dirs, 0644 files, exec bits kept.
chmod -R u+rwX,go+rX,go-w "$context/rootfs"
cp "$cli" "$context/bin/exponential"
cp "$guest" "$context/bin/exponential-cloud-guest"
# Debug info stays with the build (GlitchTip), not in every VM's base.
if command -v strip >/dev/null; then
  strip --strip-debug "$context/bin/exponential" "$context/bin/exponential-cloud-guest"
fi
tag="exponential-cloud-image:$version"
"$docker" build --pull -t "$tag" "$context"

# 3. Export it to ext4. `docker create` never starts it; the export carries
# docker's placeholder /etc/hosts|hostname|resolv.conf and /.dockerenv,
# which the helper replaces.
cid=$("$docker" create "$tag" /bin/true)
trap '"$docker" rm -f "$cid" >/dev/null 2>&1 || true' EXIT
rm -f "$out/rootfs.ext4"
# Rootful docker writes the file as root: hand it back. Rootless podman's
# container root IS the caller already.
owner=
[ "$(basename "$docker")" = docker ] && owner="$(id -u):$(id -g)"
"$docker" export "$cid" | "$docker" run --rm -i --network none -v "$out:/out" --entrypoint /bin/sh "$tag" -c "
  set -e
  mkdir /r && tar -xpf - -C /r
  rm -f /r/.dockerenv
  echo exponential-cloud > /r/etc/hostname
  printf '127.0.0.1 localhost exponential-cloud\n::1 localhost\n' > /r/etc/hosts
  : > /r/etc/resolv.conf
  truncate -s $ROOTFS_SIZE /out/rootfs.ext4
  mkfs.ext4 -q -F -L exp-base -m 0 -E root_owner=0:0 -d /r /out/rootfs.ext4
  [ -z "$owner" ] || chown $owner /out/rootfs.ext4
"

# 4. The manifest: what the host checks before it boots anything.
sha() { sha256sum "$1" | cut -d' ' -f1; }
cat > "$out/manifest.json" <<JSON
{
  "version": "$version",
  "builtAt": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "kernel": { "file": "vmlinux", "sha256": "$(sha "$out/vmlinux")", "linux": "$KERNEL_VERSION", "configSha256": "$KERNEL_CONFIG_SHA256" },
  "rootfs": { "file": "rootfs.ext4", "sha256": "$(sha "$out/rootfs.ext4")", "bytes": $(stat -c %s "$out/rootfs.ext4") },
  "inputs": {
    "cliSha256": "$(sha "$cli")",
    "guestSha256": "$(sha "$guest")",
    "cliVersion": "$("$cli" version 2>/dev/null | tr -d '\n' || true)",
    "dockerfileSha256": "$(sha "$here/Dockerfile")"
  },
  "guestContract": { "mmdsPath": "/exponential", "mmdsVersion": 1, "resumeVsockPort": 5264, "bootArgs": "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init=/sbin/exp-overlay-init" }
}
JSON
cat "$out/manifest.json"
