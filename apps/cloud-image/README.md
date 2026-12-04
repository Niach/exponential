# Cloud device guest image (#EXP-2365)

What a cloud device (#EXP-2289) boots under Firecracker: an uncompressed
guest kernel (`vmlinux`), a read-only base filesystem (`rootfs.ext4`) and
`manifest.json` with both digests. The host daemon (`crates/cloud-host`,
#EXP-2364) checks the digests, attaches the base as `vda` and the user's
overlay disk as `vdb`, and puts the one-time install token in MMDS.

| Path | What |
|---|---|
| `Dockerfile` | Debian trixie slim + systemd, git, Node 22, Python, build-essential, Claude Code, Codex, our CLI and `exponential-cloud-guest` |
| `rootfs/usr/sbin/exp-overlay-init` | PID 1 before systemd: mounts `vdb`, lays an overlayfs over the read-only base, pivots, execs systemd |
| `rootfs/etc/systemd/system/` | `exponential-cloud-boot` (MMDS → resolver, marker, first-boot login), `exponential-cloud-agent` (vsock resume listener), `exponential-daemon` (the normal CLI daemon as `exp`) |
| `kernel/build.sh` | Linux 6.1 LTS + Firecracker's CI guest config (both sha256-pinned in `pins.env`) |
| `build.sh` | kernel + `docker build` → `docker export` → `mkfs.ext4 -d` + manifest. `DOCKER=podman` works too |
| `scripts/boot-test.sh` | boots the image on this machine's KVM without root (pasta network namespace) against a LOCAL backend |
| `.github/workflows/build-cloud-image.yml` | `cloud-image-v*` tags: build, sign `SHA256SUMS.txt`, upload to Object Storage (dry run without secrets) |

## Boot sequence

1. Kernel cmdline (the host's): `console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init=/sbin/exp-overlay-init ip=<guest>::<gw>:<mask>::eth0:off`.
2. `exp-overlay-init`: `vdb` (ext4, label `exp-overlay`) at `/overlay`, overlayfs `lower=/ upper=/overlay/upper work=/overlay/work`, pivot, `exec /sbin/init`. No `vdb` = the VM stops (never runs on the bare base).
3. `exponential-cloud-boot.service` (root, every boot): routes `169.254.169.254` over eth0, reads MMDS, writes `/etc/resolv.conf` (MMDS `nameserver`), `/etc/exponential/cloud-guest.json` (the marker, never the token) and the daemon's label. First boot only: `exponential login --no-browser` as `exp` with `EXP_INSTALL_TOKEN` (environment, not argv), then `update --auto off` (the image replaces the CLI, never itself).
4. `exponential-daemon.service`: `exponential daemon --foreground` as `exp`. The marker makes it register as kind `cloud`.
5. After a snapshot restore the host connects on vsock port 5264 and sends `{"type":"resumed","v":1,"host_unix_ms":…}`; `exponential-cloud-guest agent` steps the clock, answers `{"type":"ack","v":1}` and sends the daemon SIGUSR1, which restarts its sync and drops pooled connections at once.

Everything the guest writes lands on the overlay, so it survives image
updates and restores; Reset = a new overlay = a new first boot.

## The contract with the host

Defined by #EXP-2364 (`crates/cloud-host/GUEST_CONTRACT.md`), mirrored and
test-pinned in `crates/cloud-guest/src/contract.rs`:

- **MMDS V2**, path `/exponential`: `{"v":1, "install_token":"expi_…"|null, "server_url", "device_name", "cloud_device_id", "tier":"s"|"m", "image_version", "nameserver"}`. `null` token = already registered.
- **vsock**: guest CID 3, port **5264**, one JSON line each way.

## Building locally

```bash
cargo build --release --manifest-path apps/desktop/Cargo.toml -p exp-cli -p cloud-guest
apps/cloud-image/build.sh --version dev --out /tmp/cloud-image \
  --cli "$CARGO_TARGET_DIR/release/exponential" \
  --guest "$CARGO_TARGET_DIR/release/exponential-cloud-guest"
```

On mint: every step is a heavy job (lane + `expbg.slice`, one at a time).

## Boot test

Needs a local web server (never production) with an `expi_` token minted
for a test user, then:

```bash
apps/cloud-image/scripts/boot-test.sh --image /tmp/cloud-image \
  --server-port 5190 --install-token expi_…
```

It prints `BOOT-TEST-OK` once the guest signed in, the daemon registered and
the resume ping was acked and woke the daemon's sync; the guest's console
(journal forwarded) is in `<work>/serial.log`.
