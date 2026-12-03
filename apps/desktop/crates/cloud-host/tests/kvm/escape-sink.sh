#!/bin/sh
# The escape suite's network hook (#EXP-2367), run by the KVM test inside the
# VM's user + network namespace after the egress ruleset loaded and before
# firecracker starts (config `testNetnsHook`):
#   escape-sink.sh <sink log> <sink pid file>
# eg0 (the name the ruleset knows) becomes a veth to a second namespace, the
# sink "internet" (escape-sink.py), which owns every address the guest tries
# and logs what reaches it. Without the ruleset each probe would get there.
set -eu
log=$1 pidfile=$2
here=$(cd "$(dirname "$0")" && pwd)
echo 1 > /proc/sys/net/ipv4/ip_forward
ip link add eg0 type veth peer name sink0
ip addr add 10.200.0.2/30 dev eg0
ip link set eg0 up
unshare --net python3 "$here/escape-sink.py" "$log" &
pid=$!
echo "$pid" > "$pidfile"
mine=$(readlink /proc/self/ns/net)
i=0
while [ "$(readlink "/proc/$pid/ns/net" 2>/dev/null || echo "$mine")" = "$mine" ]; do
  i=$((i + 1)); [ "$i" -lt 500 ] || { echo "escape-sink: no sink netns" >&2; exit 1; }
  sleep 0.01
done
ip link set sink0 netns "$pid"
ip route add default via 10.200.0.1
i=0
until grep -q '^ready' "$log" 2>/dev/null; do
  i=$((i + 1)); [ "$i" -lt 1000 ] || { echo "escape-sink: sink not ready" >&2; exit 1; }
  sleep 0.01
done
