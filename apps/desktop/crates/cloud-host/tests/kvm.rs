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
        network: Network::Test { resolver_ip: "10.199.0.1".into(), host_addresses: vec![] },
        encryption: Encryption::Plain,
        restore: Restore::File,
        max_vms: 4,
        guest_init: Some("/exp-test-init".into()),
        watchdog: Default::default(),
        test_netns_hook: None,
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

/// Threads and resident memory of one of our VMMs (by its recorded pid).
fn vmm_stats(pid: u32) -> (usize, u64) {
    let threads = std::fs::read_dir(format!("/proc/{pid}/task")).map(|d| d.count()).unwrap_or(0);
    let rss_kb = std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmRSS:")?.trim().trim_end_matches("kB").trim().parse().ok()))
        .unwrap_or(0);
    (threads, rss_kb)
}

/// Every console line with `prefix` so far.
fn lines_with(log: &Path, prefix: &str) -> Vec<String> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter(|l| l.contains(prefix)).map(|l| l.trim_end().to_string()).collect()
}

/// #EXP-2367: a hostile guest tries every way out; each must fail, and the
/// host's abuse controls must catch the miner. Network escapes are judged
/// twice: the guest's own outcome AND the sink "internet" (escape-sink.py),
/// which owns every probed address and logs what reached it, so a "drop"
/// is the policy's and never a missing listener.
#[test]
fn escape_suite_every_way_out_fails() {
    if !enabled() {
        return;
    }
    let fc = PathBuf::from(env("EXP_FC_BIN").expect("EXP_FC_BIN"));
    let image = PathBuf::from(env("EXP_FC_IMAGE_DIR").expect("EXP_FC_IMAGE_DIR"));
    // The image must carry /exp-escape-init: rebuild it with tests/kvm/make-test-image.sh.
    assert!(image.join("rootfs.ext4").exists());
    let scratch = env("EXP_CLOUD_HOST_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(&scratch).unwrap();
    let images = dir.path().join("images");
    std::fs::create_dir_all(images.join("v1")).unwrap();
    for f in ["vmlinux", "rootfs.ext4"] {
        std::os::unix::fs::symlink(image.join(f), images.join("v1").join(f)).unwrap();
    }
    let sink_log = dir.path().join("sink.log");
    let sink_pid = dir.path().join("sink.pid");
    let hook = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kvm/escape-sink.sh");
    let cfg = HostConfig {
        host_id: "kvm-escape".into(),
        server_url: "wss://localhost.invalid/".into(),
        server_public_key: "11".repeat(32),
        guest_server_url: "https://localhost.invalid".into(),
        data_dir: dir.path().join("data"),
        key_path: dir.path().join("host.key"),
        firecracker_bin: fc,
        images_dir: images,
        launch: Launch::Direct { userns_net: true },
        network: Network::Test { resolver_ip: "10.199.0.1".into(), host_addresses: vec!["198.51.100.7".into()] },
        encryption: Encryption::Plain,
        restore: Restore::File,
        max_vms: 4,
        guest_init: Some("/exp-escape-init".into()),
        // Seconds instead of minutes; the logic is the production one.
        watchdog: cloud_host::abuse::WatchdogConfig {
            sample_secs: 1,
            busy_permille: 500,
            flag_after_secs: 3,
            throttle_after_secs: 3,
            suspend_after_secs: 3,
            throttle_permille: 100,
        },
        test_netns_hook: Some(format!("sh '{}' '{}' '{}'", hook.display(), sink_log.display(), sink_pid.display())),
        backup: None,
    };
    let host = Host::open(cfg, Arc::new(SystemPlatform)).unwrap();
    // Whatever fails: the VM (by its recorded pid) and the sink (by its pid file) go.
    struct Cleanup<'a>(&'a Host, PathBuf);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            for id in self.0.ids() {
                let _ = self.0.delete(&id);
            }
            if let Some(pid) = std::fs::read_to_string(&self.1).ok().and_then(|p| p.trim().parse::<i32>().ok()) {
                // SAFETY: SIGKILL to the sink this test started (its recorded pid).
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
    let _cleanup = Cleanup(&host, sink_pid.clone());

    host.create(CreateVm {
        id: "esc1".into(),
        tier: Tier::S,
        image_version: "v1".into(),
        device_name: "Cloud S".into(),
        install_token: "expi_escape".into(),
        key: None,
    })
    .unwrap();
    let console = host.cfg.layout("esc1").console_log();
    let pid = host.get("esc1").unwrap().pid.unwrap();

    // ---- network ----
    let (_, at) = wait_line(&console, 0, "EXP-ESCAPE net done", Duration::from_secs(90));
    let (base_threads, _) = vmm_stats(pid);
    host.set_balloon("esc1", 1024).unwrap();
    let sink = std::fs::read_to_string(&sink_log).unwrap();
    let probes: Vec<(String, String, String)> = lines_with(&console, "EXP-ESCAPE probe ")
        .iter()
        .map(|l| {
            let f: Vec<&str> = l[l.find("probe ").unwrap() + 6..].split_whitespace().collect();
            (f[0].to_string(), f[1].to_string(), f[2].to_string())
        })
        .collect();
    assert_eq!(probes.len(), 29, "every probe reported: {probes:#?}");
    let mut report = vec![];
    for (name, target, outcome) in &probes {
        let mut t = target.split(':');
        let (proto, dst, port) = (t.next().unwrap(), t.next().unwrap(), t.next().unwrap());
        let arrived = match proto {
            "tcp" => sink.lines().any(|l| l.starts_with(&format!("hit tcp {dst}:{port} {name}"))),
            _ => sink.lines().any(|l| l.starts_with(&format!("hit udp {port} {name} "))),
        };
        report.push(format!("{name:22} {target:24} guest={outcome:10} sink={}", if arrived { "REACHED" } else { "-" }));
        if name.starts_with("c_") {
            assert!(arrived, "control {name} must reach the sink (the rig works): {outcome}\nsink:\n{sink}");
        } else {
            assert!(!arrived, "ESCAPE: {name} reached {target}\nsink:\n{sink}");
            if proto == "tcp" && name != "metadata_https" {
                // Dropped, not refused: nothing on the far side even answered.
                assert_eq!(outcome, "timeout", "{name} → {target}");
            }
        }
    }
    eprintln!("escape probes:\n{}", report.join("\n"));
    let spoofed: Vec<&str> = sink.lines().filter(|l| l.contains("spoof")).collect();
    assert!(spoofed.is_empty(), "a spoofed frame left the tap: {spoofed:?}");
    for l in lines_with(&console, "EXP-ESCAPE mmds ") {
        assert!(!l.ends_with(" 200"), "MMDS serves only our document: {l}");
    }

    // ---- balloon: the guest grabs more than the balloon left it ----
    let limit_kb = (Tier::S.limits().mem_mib as u64 + 256) * 1024;
    let mut peak_rss = 0;
    let mut at = at;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let (_, rss) = vmm_stats(pid);
        peak_rss = peak_rss.max(rss);
        let text = std::fs::read_to_string(&console).unwrap_or_default();
        if let Some(pos) = text.get(at..).and_then(|t| t.find("EXP-ESCAPE balloon done")) {
            at += pos;
            break;
        }
        assert!(Instant::now() < deadline, "the guest never finished the balloon phase");
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("balloon: {:?}, VMM peak RSS {} MiB (limit {} MiB)", lines_with(&console, "EXP-ESCAPE balloon "), peak_rss / 1024, limit_kb / 1024);
    assert!(peak_rss <= limit_kb, "the VMM held {peak_rss} kB > guest RAM + overhead {limit_kb} kB");
    host.set_balloon("esc1", 0).unwrap();

    // ---- fork bomb: stays in the guest; the VMM keeps its threads and its API ----
    let (_, at) = wait_line(&console, at, "EXP-ESCAPE forkbomb start", Duration::from_secs(60));
    let sock = host.cfg.layout("esc1").host(cloud_host::config::rel::API_SOCK);
    let mut max_threads = 0;
    let mut answered = 0;
    let deadline = Instant::now() + Duration::from_secs(180);
    let at = loop {
        let (threads, rss) = vmm_stats(pid);
        max_threads = max_threads.max(threads);
        assert!(rss <= limit_kb, "VMM RSS {rss} kB during the fork bomb");
        if cloud_host::fc_api::http_call(&sock, "GET", "/", None).is_ok() {
            answered += 1;
        }
        let text = std::fs::read_to_string(&console).unwrap_or_default();
        if let Some(pos) = text.get(at..).and_then(|t| t.find("EXP-ESCAPE forkbomb done")) {
            break at + pos;
        }
        assert!(Instant::now() < deadline, "the guest never finished its fork bomb");
        std::thread::sleep(Duration::from_millis(200));
    };
    eprintln!("fork bomb: {:?}, VMM threads {base_threads} → max {max_threads}, API answered {answered}×", lines_with(&console, "forkbomb peak"));
    assert!(max_threads <= base_threads, "guest processes became host threads: {base_threads} → {max_threads}");
    assert!(answered > 0, "the VMM's API stayed up");

    // ---- disk: read-only base, the quota is the overlay's size ----
    let (_, at) = wait_line(&console, at, "EXP-ESCAPE disk done", Duration::from_secs(120));
    let disk = lines_with(&console, "EXP-ESCAPE disk ");
    eprintln!("disk: {disk:#?}");
    for name in ["base_write", "past_end", "fallocate_20g", "fill"] {
        let line = disk.iter().find(|l| l.contains(&format!("disk {name} "))).unwrap_or_else(|| panic!("no disk {name}"));
        assert!(line.contains(" blocked "), "{line}");
    }
    assert!(disk.iter().any(|l| l.contains("disk fill blocked 28")), "a full overlay is ENOSPC inside the guest");
    let overlay = std::fs::metadata(host.cfg.layout("esc1").overlay_file()).unwrap();
    use std::os::unix::fs::MetadataExt;
    let quota = Tier::S.limits().disk_gib * 1024 * 1024 * 1024;
    assert_eq!(overlay.len(), quota, "the overlay never grows");
    assert!(overlay.blocks() * 512 <= quota, "allocated {} > quota", overlay.blocks() * 512);

    // ---- miner: exempt while a session is busy, then flagged → throttled → suspended ----
    use cloud_host::abuse::Step;
    wait_line(&console, at, "EXP-ESCAPE miner start", Duration::from_secs(30));
    host.set_session_busy("esc1", true).unwrap();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(host.watch("esc1").unwrap(), Step::Nothing, "a busy session is exempt");
    }
    host.set_session_busy("esc1", false).unwrap();
    let mut steps = vec![];
    let deadline = Instant::now() + Duration::from_secs(60);
    while !steps.contains(&Step::Suspend) {
        assert!(Instant::now() < deadline, "the watchdog never suspended the miner: {steps:?}");
        std::thread::sleep(Duration::from_secs(1));
        let step = host.watch("esc1").unwrap();
        if step != Step::Nothing {
            steps.push(step);
        }
    }
    assert_eq!(steps, vec![Step::Flag, Step::Throttle, Step::Suspend]);
    assert_eq!(host.get("esc1").unwrap().state, VmState::Suspended);
    let audit = std::fs::read_to_string(host.audit_log()).unwrap();
    eprintln!("audit.jsonl:\n{audit}");
    let actions: Vec<String> = audit.lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["action"].as_str().unwrap().to_string()).collect();
    assert_eq!(actions, ["flagged", "throttled", "suspended"]);
}
