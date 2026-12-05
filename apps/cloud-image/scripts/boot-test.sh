#!/usr/bin/env bash
# #EXP-2365: boot the guest image under Firecracker on this machine's KVM
# and watch it sign in, register and answer the resume ping. No root: the
# VM's tap lives in a private network namespace that pasta(1) connects to
# the host (its gateway address reaches the host's loopback), with NAT from
# the tap. Point it at a LOCAL backend only.
#
#   scripts/boot-test.sh --image <dir with vmlinux + rootfs.ext4> \
#     --server-port <host loopback port of the web server> \
#     --install-token <expi_…> [--work <dir>] [--firecracker <bin>]
#
# The guest's serial console (journal forwarded) lands in <work>/serial.log,
# the daemon's own log in <work>/exponential-daemon.log. Exits 0 once the
# boot helper signed in, the daemon started without a register failure, and
# the vsock resume ping was acked and woke the daemon's sync. The caller
# checks the backend's `devices` row (kind `cloud`).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
. "$here/pins.env"

if [ "${1:-}" = --inner ]; then
  shift
  work=$1
  cd "$work"
  # Inside pasta's namespace (we are root in our own user namespace here).
  gw=$(ip -4 route show default | awk '{print $3; exit}')
  ip tuntap add tap0 mode tap
  ip addr add 172.16.0.1/30 dev tap0
  ip link set tap0 up
  echo 1 > /proc/sys/net/ipv4/ip_forward
  nft -f - <<NFT
table ip nat {
  chain postrouting { type nat hook postrouting priority 100; oifname != "tap0" masquerade; }
}
NFT
  sed -i "s#__SERVER__#http://$gw:$(cat server-port)#" metadata.json
  echo "guest server_url: http://$gw:$(cat server-port)"
  rm -f fc.sock vsock.sock
  ./firecracker --api-sock fc.sock --config-file vm.json --metadata metadata.json > serial.log 2>&1 &
  fc=$!
  echo "$fc" > fc.pid
  cleanup() {
    # A clean shutdown (Ctrl+Alt+Del → systemd reboots → reboot=k stops the
    # VMM) so the overlay's ext4 has the daemon's log on disk; kill only
    # our own VMM, and only if it outlives that.
    curl -s --unix-socket fc.sock -X PUT http://localhost/actions \
      -H 'Content-Type: application/json' -d '{"action_type":"SendCtrlAltDel"}' >/dev/null || true
    for _ in $(seq 1 60); do kill -0 "$fc" 2>/dev/null || break; sleep 0.5; done
    kill "$fc" 2>/dev/null || true
    wait "$fc" 2>/dev/null || true
  }
  trap cleanup EXIT

  wait_for() { # <pattern> <seconds>
    local deadline=$((SECONDS + $2))
    while [ $SECONDS -lt $deadline ]; do
      grep -q -- "$1" serial.log && return 0
      kill -0 "$fc" 2>/dev/null || { echo "firecracker exited" >&2; return 1; }
      sleep 1
    done
    echo "timed out waiting for: $1" >&2
    return 1
  }
  wait_for "cloud-guest: signed in" 180
  wait_for "Started exponential-daemon.service" 30
  # The daemon logs to its file (checked after the VM stops); give it time
  # to register and start its sync.
  sleep 20
  # The resume ping, exactly as the host sends it (#EXP-2364): CONNECT on
  # the vsock uds, one JSON line, one ack line back.
  sleep 5
  python3 -I - <<'PY'
import json, socket, time
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(5)
s.connect("vsock.sock")
s.sendall(b"CONNECT 5264\n")
f = s.makefile("rb")
print("vsock:", f.readline().decode().strip())
s.sendall((json.dumps({"type": "resumed", "v": 1, "host_unix_ms": int(time.time() * 1000)}) + "\n").encode())
ack = f.readline().decode().strip()
print("ack:", ack)
assert json.loads(ack) == {"type": "ack", "v": 1}, ack
PY
  # The poke lands within the sync watchdog's 1 s tick.
  sleep 5
  exit 0
fi

image= port= token= work= fc_bin=
while [ $# -gt 0 ]; do
  case "$1" in
    --image) image=$2; shift 2 ;;
    --server-port) port=$2; shift 2 ;;
    --install-token) token=$2; shift 2 ;;
    --work) work=$2; shift 2 ;;
    --firecracker) fc_bin=$2; shift 2 ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -f "$image/vmlinux" ] && [ -f "$image/rootfs.ext4" ] && [ -n "$port" ] && [ -n "$token" ] || {
  echo "usage: boot-test.sh --image <dir> --server-port <port> --install-token <expi_…>" >&2; exit 2; }
[ -r /dev/kvm ] && [ -w /dev/kvm ] || { echo "no access to /dev/kvm" >&2; exit 1; }
work=${work:-$(mktemp -d)}
mkdir -p "$work"
work=$(cd "$work" && pwd)
image=$(cd "$image" && pwd)

if [ -z "$fc_bin" ]; then
  tgz="$work/firecracker-$FIRECRACKER_VERSION-x86_64.tgz"
  [ -f "$tgz" ] || curl -fsSL -o "$tgz" \
    "https://github.com/firecracker-microvm/firecracker/releases/download/$FIRECRACKER_VERSION/firecracker-$FIRECRACKER_VERSION-x86_64.tgz"
  echo "$FIRECRACKER_SHA256  $tgz" | sha256sum -c -
  tar -xzf "$tgz" -C "$work"
  fc_bin="$work/release-$FIRECRACKER_VERSION-x86_64/firecracker-$FIRECRACKER_VERSION-x86_64"
fi
cp "$fc_bin" "$work/firecracker"

# The user's overlay disk, as the host makes it on create (#EXP-2364:
# plain ext4 as the guest sees it, label exp-overlay).
rm -f "$work/overlay.ext4"
truncate -s 4G "$work/overlay.ext4"
mkfs.ext4 -q -F -L exp-overlay "$work/overlay.ext4"

echo "$port" > "$work/server-port"
umask 077
cat > "$work/metadata.json" <<JSON
{ "exponential": {
  "v": 1,
  "install_token": "$token",
  "server_url": "__SERVER__",
  "device_name": "Cloud S (boot test)",
  "cloud_device_id": "00000000-0000-4000-8000-000000002365",
  "tier": "s",
  "image_version": "boot-test",
  "nameserver": "172.16.0.1"
} }
JSON
umask 022
cat > "$work/vm.json" <<JSON
{
  "boot-source": {
    "kernel_image_path": "$image/vmlinux",
    "boot_args": "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init=/sbin/exp-overlay-init ip=172.16.0.2::172.16.0.1:255.255.255.252::eth0:off systemd.journald.forward_to_console=1"
  },
  "drives": [
    { "drive_id": "base", "path_on_host": "$image/rootfs.ext4", "is_root_device": true, "is_read_only": true },
    { "drive_id": "overlay", "path_on_host": "$work/overlay.ext4", "is_root_device": false, "is_read_only": false }
  ],
  "network-interfaces": [ { "iface_id": "eth0", "host_dev_name": "tap0", "guest_mac": "06:00:ac:10:00:02" } ],
  "machine-config": { "vcpu_count": 2, "mem_size_mib": 2048 },
  "vsock": { "guest_cid": 3, "uds_path": "vsock.sock" },
  "mmds-config": { "version": "V2", "network_interfaces": ["eth0"] }
}
JSON

pasta --config-net --quiet -- "$0" --inner "$work"

# The VM is gone: read the daemon's own log off the overlay disk (it logs
# info lines to its file, not the console, under systemd).
log="$work/exponential-daemon.log"
debugfs -R "dump /upper/home/exp/.local/share/exponential/logs/exponential-daemon.log $log" \
  "$work/overlay.ext4" >/dev/null 2>&1
[ -s "$log" ] || { echo "no daemon log on the overlay" >&2; exit 1; }
grep -m1 "daemon starting" "$log"
grep -q "devices.register failed" "$log" && { grep -m1 "devices.register failed" "$log" >&2; exit 1; }
grep -m1 "wake detected" "$log" || { echo "the resume ping did not wake the daemon's sync" >&2; exit 1; }
echo "BOOT-TEST-OK (check the devices row: kind cloud, label 'Cloud S (boot test)')"
