# exponential-cloud-host

The per-box daemon of Exponential's cloud devices (#EXP-2364, package 3 of
#EXP-2289). It runs every cloud device placed on the box as a Firecracker
v1.18 microVM and dials out to apps/web. The guest side is in
[GUEST_CONTRACT.md](GUEST_CONTRACT.md).

## Per VM

- **Jail:** the jailer (chroot under `<dataDir>/jail`, uid `uidBase + slot`,
  cgroup v2 `cpu.max` burst, `memory.max` = RAM + 256 MiB, `pids.max` 64, its
  own pid namespace, the VM's netns; Firecracker's default seccomp filters).
- **Disk:** the shared read-only base + a sparse overlay of the tier's size
  (S 10 GiB, M 25 GiB: the hard quota), LUKS2 with the per-device key the
  scheduler hands over at create, resume and reset. The key is never stored.
- **Network:** netns `expvm<slot>` with `tap0` (guest link) and a veth to the
  host; the egress policy in nftables (`network.rs`): nothing inbound,
  RFC1918/CGNAT/link-local/loopback/multicast/other VMs/the host dropped,
  25/465/587 dropped, DNS only to the resolver, no IPv6; the tap takes only
  the guest's own MAC + IPv4 (ARP included: no spoofing); Firecracker's rate
  limiter at 50/100 Mbit/s, 1 Mbit/s once the month's egress (100/300 GB) is used.
- **Suspend:** balloon to 0, pause, full snapshot, the VMM ends, the disk closes.
- **Resume:** the disk opens, the snapshot loads (UFFD lazily, or the file),
  the vsock "resumed" ping. A broken snapshot or a newer image cold-boots
  on the kept overlay. A snapshot is loaded once, never twice. A wake that
  fails leaves the VM as it was, and the next one tries again.
- **A VMM that ends by itself** (a crash, a reboot in the guest, a reboot of
  this box): the VM is `suspended` without a snapshot. The scheduler wakes a
  device that should run, which cold-boots its disk. Its hours count up to the
  last time the VMM was seen alive. More than 5 ends in 30 minutes leave it
  `failed`; a `resume` (the person's restart) then tries again.
- **A restart of the daemon** leaves running VMs alone, except the ones it woke
  over UFFD: their memory comes from the daemon that ended, so they are ended
  and boot again on their disks. Suspend the VMs before a planned update.
- **A record that cannot be read** never stops the daemon: the VM is `failed`,
  and a `resume` boots its disk. Start the daemon only once `dataDir` is
  mounted (`RequiresMountsFor=`), or every VM looks gone.
- **Reset:** a new disk and a new install token, nothing kept. Only a reset, a
  delete and a restored backup ever replace a disk.
- **Metering:** running seconds, cgroup CPU time, the nft egress counter.
- **Backups (#EXP-2368, `backup.rs`):** the scheduler sends `backup` nightly
  with the device key (the first one soon after the first use of the disk); restic, one repository per device
  (`<target>/<vmId>`), the password derived from the key (HMAC, never
  stored), the overlay uploaded as its LUKS ciphertext, `forget --keep-last 7
  --prune`. A suspended overlay is copied sparse under the VM's lock; a
  running one is paused for a reflink copy only (put `dataDir` on XFS or
  btrfs), else the result is `deferred:` and it backs up after its next
  suspend. Uploads run one at a time per box, beside the command loop.
  **Reset** wipes the repository (nothing kept); **delete** wipes it too, on
  any host when the device's host is gone. A delete is confirmed only when the
  disk is closed and its files and backups are gone; otherwise it reports the
  error and can be sent again. **Host lost:** `restoreBackup`
  places the device on this host from its newest snapshot and boots it
  without an install token; no backup = an error.

All hosts of one server share one backup target, because any of them may be the
one that deletes or restores a device. Two servers never share one: the folders
are named after the device ID only, so a test server with a copy of another
server's database would delete that server's backups.

## Commands

The connection never waits for a VM: meters go out every minute whatever the
VMs do, because a host that is silent for three minutes counts as lost. One
VM's commands run in the order they came, up to four VMs side by side. A VM
that is busy with a long job is reported with its last saved state and meters.
A command that had not started when its connection ended is dropped. The
scheduler asks again for what follows from the device's state (create, suspend,
resume, the regular jobs).

A create, restore or reset that ends in an error, or that a restart of the
daemon cut off, leaves the VM `failed`. The daemon does nothing with it by
itself: its disk and backups stay until the server sends the next command. A
`resume` boots a failed VM whose disk was ever up; the others need a reset.

## Abuse controls (#EXP-2367)

The daemon's own tick (`watchdog.sampleSecs`, 60 s; runs without the server):

- **Miner watchdog** (`abuse.rs`): busy = the VMM's CPU time ≥ 50 % of the
  tier's vCPUs. Busy 15 min with no busy session → **flagged**; 15 min more →
  **throttled** (`cpu.max` = 10 % of one CPU); still busy against that quota
  30 min after the throttle → **suspended**. A busy session (the server's
  `sessionBusy` command) clears every stage and lifts the throttle; a quiet
  sample clears a flag, never a throttle.
- **Egress cap:** the month's egress counter (the nft `egress` counter) past
  S 100 GB / M 300 GB → 1 Mbit/s until the server's `newPeriod`.
- **Audit:** every step is one JSON line in `<dataDir>/audit.jsonl` and an
  `audit` frame to the server (one audit row each).
- **Resolver:** `<dataDir>/unbound-denylist.conf` (written at every start,
  `resolver.rs`) answers NXDOMAIN for mining pools; the box's unbound
  includes it (`include: "/srv/exp-cloud/unbound-denylist.conf"` in
  `server:`). DoH or a bare IP get past it: the watchdog is the backstop.

Thresholds: config `watchdog` `{sampleSecs, busyPermille, flagAfterSecs,
throttleAfterSecs, suspendAfterSecs, throttlePermille}`.

## Box setup (operator, once)

Firecracker + jailer v1.18 from the release tarball, restic ≥ 0.17, `cryptsetup`, `nft`,
`iproute2`; `/dev/kvm`; a resolver (unbound with the mining-pool denylist)
listening on `resolverIp`, which the daemon puts on the `expdns0` dummy link;
the config at `/etc/exponential-cloud-host/config.json`:

```json
{
  "hostId": "fsn1-ax102-1",
  "serverUrl": "wss://exponential.at/api/cloud-hosts/ws",
  "serverPublicKey": "<the server's ed25519 public key, 64 hex>",
  "guestServerUrl": "https://exponential.at",
  "dataDir": "/srv/exp-cloud",
  "keyPath": "/etc/exponential-cloud-host/host.key",
  "firecrackerBin": "/usr/local/bin/firecracker",
  "imagesDir": "/srv/exp-cloud/images",
  "launch": {"kind": "jailer", "jailerBin": "/usr/local/bin/jailer", "uidBase": 900000, "gid": 900000, "parentCgroup": "exponential-cloud"},
  "network": {"kind": "netns", "uplink": "enp5s0", "hostAddresses": ["<public IPv4>"], "resolverIp": "10.199.0.1"},
  "encryption": "luks",
  "restore": "uffd",
  "maxVms": 150,
  "backup": {
    "resticBin": "/usr/local/bin/restic",
    "target": {"kind": "sftp", "user": "u123456", "host": "u123456.your-storagebox.de", "port": 23, "path": "/exp-cloud",
               "identityFile": "/etc/exponential-cloud-host/backup.key", "knownHosts": "/etc/exponential-cloud-host/backup.known_hosts"},
    "keep": 7
  }
}
```

`exponential-cloud-host public-key` prints the host key for `cloud_hosts.public_key`;
`exponential-cloud-host run` is the systemd unit.

## Server protocol (v2, `protocol.rs`, `client.rs`)

The host dials out; its `hello` carries a fresh `nonce` (32 random bytes,
hex) per connection. Host frames are `{payload, ts, sig}`, signed by the host
key over `payload\nts`. Server frames are `{payload, ts, seq, sig}`, signed by
the server key (`serverPublicKey`) over `payload\nts\nseq\nnonce`; the host
drops (and logs) any frame that is unsigned, badly signed, bound to another
connection's nonce, more than 5 minutes off its clock, or whose `seq` does
not strictly increase.

## Tests

- `cargo test -p cloud-host`: unit tests with a recording fake platform (the gate).
- Backups against a real restic and a local repository (`tests/restic.rs`; skips
  without one): `EXP_RESTIC_BIN=<restic> cargo test -p cloud-host --test restic`.
- KVM integration (`tests/kvm.rs`), on a machine with `/dev/kvm` and
  unprivileged user namespaces, no root. CI: release-suite.yml's
  `cloud-host-kvm` on GitHub's ubuntu-24.04 runner (KVM via a udev rule),
  on the release tags and `workflow_dispatch` (`only: cloud-host-kvm`); never
  in the PR gate. By hand (mint: in the heavy lane, ~1 min, one 2 GiB VM at a time):

  ```sh
  tests/kvm/fetch-artifacts.sh <dir>   # firecracker + <dir>/image, sha256-pinned
  EXP_CLOUD_HOST_KVM=1 EXP_FC_BIN=<dir>/firecracker EXP_FC_IMAGE_DIR=<dir>/image EXP_CLOUD_HOST_TEST_DIR=<disk scratch> \
    cargo test -p cloud-host --features kvm-tests --test kvm -- --nocapture --test-threads=1
  ```

  Boot, MMDS V2, the overlay, snapshot, file restore, the vsock ping, an image
  update keeping the overlay, with the real tap and egress ruleset in a user
  namespace. The jailer, LUKS and UFFD restore need root: the real-server
  proof (package 10).
- The escape suite (`escape_suite_every_way_out_fails`): the guest
  (`tests/kvm/exp-escape-init`) is a hostile tenant; behind the VM's `eg0`
  sits a sink "internet" (`escape-sink.sh` + `.py`, its own netns) owning
  every probed address, so each network attempt is judged by the guest's
  outcome (a drop is a timeout, never a refusal) AND by what reached the
  sink. Must fail: the host's public address, its veth and the netns
  gateway, the resolver on any port but 53, a neighbour's veth and guest
  address, link-local + a provider metadata port (MMDS serves only our
  document), RFC1918 + CGNAT, SMTP 25/465/587, foreign DNS/DoT, raw-socket
  IP spoofing, MAC spoofing; the controls (1.1.1.1:443, the resolver's 53,
  UDP, a raw packet with the guest's own source) must arrive. Then: a
  1.9 GB grab past an inflated balloon (the VMM stays ≤ RAM + 256 MiB),
  a dash fork bomb (the VMM keeps its 4 threads and its API), writes to the
  read-only base, past the overlay's end and a full overlay (ENOSPC; the
  overlay file never grows), and a miner the watchdog flags, throttles and
  suspends (audit.jsonl). The host ruleset (a second layer between VMs and
  the host) needs root: unit-tested here, proven on the real server.
