//! KVM integration tests (#EXP-2364): real Firecracker v1.18 on /dev/kvm.
//! Compiled with `--features kvm-tests`, run only with EXP_CLOUD_HOST_KVM=1:
//!
//!   EXP_FC_BIN=…/firecracker-v1.18.0-x86_64
//!   EXP_FC_IMAGE_DIR=<dir with vmlinux + rootfs.ext4 from tests/kvm/make-test-image.sh>
//!   EXP_CLOUD_HOST_TEST_DIR=<scratch on disk, not tmpfs: snapshots are guest-RAM sized>
//!
//! Unprivileged (mint has no root for agents): firecracker runs directly in a
//! user + network namespace with a real tap and the real egress ruleset
//! loaded by nft, a plain overlay and the file-backed restore. The jailer,
//! LUKS and the UFFD restore need root and are covered by the unit tests'
//! fakes until the real-server proof (package 10).
#![cfg(feature = "kvm-tests")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cloud_host::config::{Encryption, HostConfig, Launch, Network, Restore};
use cloud_host::platform::SystemPlatform;
use cloud_host::tier::Tier;
use cloud_host::vm::{CreateVm, Host, VmState};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn enabled() -> bool {
    if env("EXP_CLOUD_HOST_KVM").as_deref() != Some("1") {
        eprintln!("skipped: set EXP_CLOUD_HOST_KVM=1 (needs /dev/kvm, EXP_FC_BIN, EXP_FC_IMAGE_DIR)");
        return false;
    }
    assert!(Path::new("/dev/kvm").exists(), "EXP_CLOUD_HOST_KVM=1 but no /dev/kvm");
    true
}

/// Wait for a console line containing `needle` after byte `from`; returns it.
fn wait_line(log: &Path, from: usize, needle: &str, timeout: Duration) -> (String, usize) {
    let deadline = Instant::now() + timeout;
    loop {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        if let Some(tail) = text.get(from..) {
            if let Some(pos) = tail.find(needle) {
                let line_end = tail[pos..].find('\n').map(|e| pos + e).unwrap_or(tail.len());
                let start = tail[..pos].rfind('\n').map(|s| s + 1).unwrap_or(0);
                return (tail[start..line_end].trim_end().to_string(), from + line_end);
            }
        }
        if Instant::now() > deadline {
            panic!("no {needle:?} on the console after {timeout:?}; console:\n{}", text.get(from..).unwrap_or(""));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn mmds_of(line: &str) -> serde_json::Value {
    let json = &line[line.find("mmds ").expect("mmds in line") + 5..];
    serde_json::from_str(json).expect("mmds json")
}

#[test]
fn boot_mmds_snapshot_resume_ping_and_image_update() {
    if !enabled() {
        return;
    }
    let fc = PathBuf::from(env("EXP_FC_BIN").expect("EXP_FC_BIN"));
    let image = PathBuf::from(env("EXP_FC_IMAGE_DIR").expect("EXP_FC_IMAGE_DIR"));
    let scratch = env("EXP_CLOUD_HOST_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(&scratch).unwrap();
    let images = dir.path().join("images");
    for v in ["v1", "v2"] {
        std::fs::create_dir_all(images.join(v)).unwrap();
        for f in ["vmlinux", "rootfs.ext4"] {
            std::os::unix::fs::symlink(image.join(f), images.join(v).join(f)).unwrap();
        }
    }
    let cfg = HostConfig {
        host_id: "kvm-test".into(),
        server_url: "wss://localhost.invalid/".into(),
        server_public_key: "11".repeat(32),
        guest_server_url: "https://localhost.invalid".into(),
        data_dir: dir.path().join("data"),
        key_path: dir.path().join("host.key"),
        firecracker_bin: fc,
        images_dir: images,
        launch: Launch::Direct { userns_net: true },
        network: Network::Test { resolver_ip: "10.199.0.1".into() },
        encryption: Encryption::Plain,
        restore: Restore::File,
        max_vms: 4,
        guest_init: Some("/exp-test-init".into()),
        backup: None,
    };
    let host = Host::open(cfg, Arc::new(SystemPlatform)).unwrap();
    // A failed assertion must not leave a VMM running: delete by recorded pid.
    struct Cleanup<'a>(&'a Host);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            for id in self.0.ids() {
                let _ = self.0.delete(&id);
            }
        }
    }
    let _cleanup = Cleanup(&host);

    // Create: boot, the overlay is new, MMDS carries the token.
    let t = Instant::now();
    let rec = host
        .create(CreateVm {
            id: "kvm1".into(),
            tier: Tier::S,
            image_version: "v1".into(),
            device_name: "Cloud S".into(),
            install_token: "expi_kvmtest".into(),
            key: None,
        })
        .unwrap();
    assert_eq!(rec.state, VmState::Running);
    let console = host.cfg.layout("kvm1").console_log();
    let (line, at) = wait_line(&console, 0, "EXP-TEST overlay new", Duration::from_secs(60));
    assert!(line.ends_with("label exp-overlay"), "{line}");
    let (line, at) = wait_line(&console, at, "EXP-TEST mmds", Duration::from_secs(30));
    let doc = mmds_of(&line);
    assert_eq!(doc["v"], 1);
    assert_eq!(doc["install_token"], "expi_kvmtest");
    assert_eq!(doc["cloud_device_id"], "kvm1");
    assert_eq!(doc["tier"], "s");
    assert_eq!(doc["nameserver"], "10.199.0.1");
    let (_, at) = wait_line(&console, at, "EXP-TEST ready", Duration::from_secs(30));
    eprintln!("create → guest ready: {:?}", t.elapsed());

    // Registration burns the token; the balloon takes a target.
    host.clear_install_token("kvm1").unwrap();
    host.set_balloon("kvm1", 256).unwrap();

    // Suspend: a full snapshot of guest RAM, the VMM gone.
    let t = Instant::now();
    let rec = host.suspend("kvm1").unwrap();
    eprintln!("suspend (full snapshot, 2 GiB guest): {:?}", t.elapsed());
    assert_eq!((rec.state, rec.pid), (VmState::Suspended, None));
    let layout = host.cfg.layout("kvm1");
    assert!(layout.snapshot_state().exists());
    assert_eq!(std::fs::metadata(layout.snapshot_mem()).unwrap().len(), 2048 * 1024 * 1024);

    // Resume from the snapshot: the guest answers the vsock ping and sees the burnt token.
    let t = Instant::now();
    let rec = host.resume("kvm1", None, "v1").unwrap();
    eprintln!("resume (file restore + vsock ack): {:?}", t.elapsed());
    assert_eq!((rec.state, rec.cold_boots), (VmState::Running, 0));
    let (line, at) = wait_line(&console, at, "EXP-TEST resumed", Duration::from_secs(10));
    assert!(mmds_of(&line)["install_token"].is_null(), "{line}");
    let ms: u64 = line.split_whitespace().nth(2).unwrap().parse().unwrap();
    assert!(ms > 1_700_000_000_000, "host_unix_ms is wall time: {line}");

    // An image update: the snapshot is dropped, the guest cold-boots and keeps its files.
    host.suspend("kvm1").unwrap();
    let rec = host.resume("kvm1", None, "v2").unwrap();
    assert_eq!((rec.image_version.as_str(), rec.cold_boots), ("v2", 1));
    let (line, _) = wait_line(&console, at, "EXP-TEST overlay kept", Duration::from_secs(60));
    assert!(line.contains("written-on-first-boot"), "{line}");

    let m = host.meter("kvm1").unwrap();
    assert!(m.running_seconds < 600);
    let pid = host.get("kvm1").unwrap().pid.expect("running vm has a pid") as i32;
    host.delete("kvm1").unwrap();
    assert!(!layout.vm_dir.exists());
    std::thread::sleep(Duration::from_millis(200));
    // SAFETY: signal 0 only checks existence.
    assert!(unsafe { libc::kill(pid, 0) } != 0, "the VMM {pid} is gone after delete");
}
