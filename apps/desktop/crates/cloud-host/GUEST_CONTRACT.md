# Cloud device guest contract (v1)

What the host daemon (`exponential-cloud-host`, #EXP-2364) and the cloud image
(#EXP-2365) agree on. The code is `src/guest_contract.rs`; a change edits both
and both packages.

## Drives and boot

| Drive | Guest device | What |
|---|---|---|
| `rootfs` | `/dev/vda` | the read-only base image (`rootfs.ext4`), shared by every VM on the image version |
| `overlay` | `/dev/vdb` | the user's overlay: plain ext4 to the guest, label `exp-overlay` (the host decrypts LUKS and formats it on create) |

Kernel command line:

```
console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init=/sbin/exp-overlay-init ip=172.16.0.2::172.16.0.1:255.255.255.252::eth0:off
```

The image ships `/sbin/exp-overlay-init`: mount `/dev/vdb` at `/overlay`,
create `/overlay/{upper,work}`, mount overlayfs (`lower=/`), switch root, exec
`/sbin/init`. An image update swaps `vda` and keeps `vdb`.

The image directory a host installs: `vmlinux` (uncompressed, Firecracker's
6.1 config), `rootfs.ext4`, `manifest.json` `{version, kernel_sha256, rootfs_sha256}`.

## Network

The guest is `172.16.0.2/30`, its gateway `172.16.0.1`, MAC `06:00:ac:10:00:02`
(the same in every VM: each has its own netns). The guest adds the route to
`169.254.169.254` on `eth0` itself. DNS: only the MMDS `nameserver` answers;
the egress policy drops port 53/853 anywhere else.

## MMDS (V2)

`PUT http://169.254.169.254/latest/api/token` with `X-metadata-token-ttl-seconds`,
then `GET http://169.254.169.254/exponential` with `X-metadata-token` and
`Accept: application/json`:

```json
{
  "v": 1,
  "install_token": "expi_…",
  "server_url": "https://exponential.at",
  "device_name": "Cloud S",
  "cloud_device_id": "<uuid>",
  "tier": "s",
  "image_version": "2026.12.03",
  "nameserver": "10.199.0.1"
}
```

`install_token` is one-time (15 minutes). Once the device registered the host
sets it to `null`: `null` means "already registered", never "log in again".

## vsock resume ping

Guest CID 3. The guest daemon listens on vsock port **5264**. After every
snapshot restore the host connects (Firecracker's host-initiated
`CONNECT 5264\n`) and sends one JSON line:

```
{"type":"resumed","v":1,"host_unix_ms":1764786000000}
```

The guest steps its clock to `host_unix_ms`, answers `{"type":"ack","v":1}\n`,
then reconnects its server WebSocket at once. Unknown types are ignored. The
host waits 5 s for the ack; none is logged, not fatal (the daemon's own
reconnect catches up).
