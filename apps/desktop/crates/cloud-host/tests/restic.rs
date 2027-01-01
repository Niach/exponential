//! #EXP-2368: backups against a REAL restic and a local repository (no VM,
//! no root): a suspended device's overlay is backed up nine times and keeps
//! seven, another "host" restores the newest bytes (sparse), the wrong key
//! cannot read it, delete wipes it. Runs when `EXP_RESTIC_BIN` names a restic
//! binary (or `restic` is on PATH); skips otherwise.

use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cloud_host::backup;
use cloud_host::config::{BackupConfig, BackupTarget, Encryption, HostConfig, Launch, Network, Restore};
use cloud_host::guest_contract::MmdsDocument;
use cloud_host::platform::{Platform, SystemPlatform};
use cloud_host::secret::Secret;
use cloud_host::tier::Tier;
use cloud_host::vm::{Host, Meter, VmRecord, VmState};

fn restic_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("EXP_RESTIC_BIN") {
        return Some(p.into());
    }
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join("restic")).find(|p| p.is_file())
}

fn config(dir: &Path, host: &str, restic: &Path, repos: &Path) -> HostConfig {
    HostConfig {
        host_id: host.into(),
        server_url: "wss://exponential.example/api/cloud-hosts/ws".into(),
        server_public_key: "11".repeat(32),
        guest_server_url: "https://exponential.example".into(),
        data_dir: dir.join(host),
        key_path: dir.join(host).join("host.key"),
        firecracker_bin: "/nonexistent/firecracker".into(),
        images_dir: dir.join("images"),
        launch: Launch::Direct { userns_net: false },
        network: Network::Test { resolver_ip: "10.199.0.1".into(), host_addresses: vec![] },
        encryption: Encryption::Plain,
        restore: Restore::File,
        max_vms: 4,
        guest_init: None,
        watchdog: Default::default(),
        test_netns_hook: None,
        backup: Some(BackupConfig { restic_bin: restic.into(), target: BackupTarget::Local { dir: repos.into() }, keep: 7 }),
    }
}

/// A device suspended on `cfg`'s host: its record and a sparse overlay.
fn suspended_device(cfg: &HostConfig, id: &str) -> PathBuf {
    let layout = cfg.layout(id);
    std::fs::create_dir_all(&layout.vm_dir).unwrap();
    let rec = VmRecord {
        id: id.into(),
        tier: Tier::S,
        image_version: "v1".into(),
        slot: 0,
        state: VmState::Suspended,
        pid: None,
        pid_mark: None,
        mmds: MmdsDocument {
            v: 1,
            install_token: None,
            server_url: cfg.guest_server_url.clone(),
            device_name: "Cloud S".into(),
            cloud_device_id: id.into(),
            tier: Tier::S,
            image_version: "v1".into(),
            nameserver: "10.199.0.1".into(),
        },
        meter: Meter::default(),
        throttled: false,
        snapshot_at_ms: None,
        cold_boots: 0,
        backup_at_ms: None,
        disk_ready: true,
        disk_left_open: false,
        paused: false,
        lazy_memory: false,
        ends_ms: vec![],
        session_busy: false,
        watch: Default::default(),
    };
    std::fs::write(layout.record(), serde_json::to_vec(&rec).unwrap()).unwrap();
    let file = layout.overlay_file();
    std::fs::File::create(&file).unwrap().set_len(64 << 20).unwrap();
    file
}

fn write_at(file: &Path, offset: u64, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new().write(true).open(file).unwrap();
    f.seek(SeekFrom::Start(offset)).unwrap();
    f.write_all(bytes).unwrap();
}

#[test]
fn backup_keep_seven_restore_elsewhere_and_delete_with_a_real_restic() {
    let Some(restic) = restic_bin() else {
        eprintln!("skipped: no restic (set EXP_RESTIC_BIN)");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let repos = dir.path().join("storage-box");
    let cfg_a = config(dir.path(), "host-a", &restic, &repos);
    let overlay = suspended_device(&cfg_a, "vm1");
    let host_a = Host::open(cfg_a.clone(), Arc::new(SystemPlatform)).unwrap();
    let key = || Some(Secret::new(b"per-device-key".to_vec()));

    let mut last = None;
    for night in 0..9u8 {
        write_at(&overlay, 1 << 20, format!("night {night}").as_bytes());
        let report = host_a.backup("vm1", key()).unwrap();
        assert_eq!(report.total_bytes, 64 << 20);
        last = Some(report);
    }
    let last = last.unwrap();
    assert_eq!(host_a.get("vm1").unwrap().backup_at_ms, Some(last.at_ms));
    let pw = || Secret::new(b"per-device-key".to_vec());
    let b = cfg_a.backup.as_ref().unwrap();
    let mut list = backup::init_cmd(&cfg_a, b, "vm1", &pw());
    list.args.pop(); // "init"
    let snapshots = SystemPlatform.exec(&list.clone().arg("snapshots").arg("--json")).unwrap();
    let snapshots: Vec<serde_json::Value> = serde_json::from_str(&snapshots).unwrap();
    assert_eq!(snapshots.len(), 7, "keep 7");
    assert!(snapshots.iter().any(|s| s["id"] == last.snapshot_id.as_str()));
    assert!(snapshots.iter().all(|s| s["hostname"] == "vm1" && s["tags"][0] == "overlay"));

    // The wrong key opens nothing.
    let wrong = backup::restore_cmd(&cfg_a, b, "vm1", &Secret::new(b"other".to_vec()), &dir.path().join("x"));
    assert!(SystemPlatform.exec(&wrong).is_err());

    // Host A is lost: host B restores the newest snapshot (sparse).
    let cfg_b = config(dir.path(), "host-b", &restic, &repos);
    let stage = dir.path().join("restore-b");
    SystemPlatform.exec(&backup::restore_cmd(&cfg_b, cfg_b.backup.as_ref().unwrap(), "vm1", &pw(), &stage)).unwrap();
    let restored = walk(&stage).into_iter().find(|p| p.ends_with("overlay.img")).expect("overlay.img in the snapshot");
    let meta = std::fs::metadata(&restored).unwrap();
    assert_eq!(meta.len(), 64 << 20);
    assert!(meta.blocks() * 512 < 8 << 20, "restored sparse: {} blocks", meta.blocks());
    let bytes = std::fs::read(&restored).unwrap();
    assert_eq!(&bytes[1 << 20..(1 << 20) + 7], b"night 8");

    // Delete wipes the repository; the copy stage is gone.
    assert!(repos.join("vm1").join("config").exists());
    host_a.delete("vm1").unwrap();
    assert!(!repos.join("vm1").exists());
    // A lost host's device: any host deletes what is left (idempotent).
    host_a.delete("vm1").unwrap();
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
