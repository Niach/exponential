//! Backups (#EXP-2368, cloud devices package 7): restic, one repository per
//! device under the configured target (a Storage Box over sftp in
//! production, a local directory in tests). The scheduler sends `backup`
//! nightly for every device with the per-device key; the host derives the
//! repository password from it (never stored), copies the overlay (the LUKS
//! container, so the Storage Box only ever holds ciphertext under restic's
//! own encryption), uploads it and forgets all but the newest `keep` (7).
//!
//! - A suspended overlay is copied under the VM's lock (sparse; a wake waits
//!   for the copy, not the upload). A running one is paused for a reflink
//!   copy only (XFS/btrfs data dirs); without reflink it is DEFERRED: the
//!   scheduler backs it up after its next suspend.
//! - Reset wipes the repository (nothing kept); delete wipes it, also for a
//!   device on a lost host (any host runs the delete).
//! - Host lost: `restoreBackup` places the device on this host from its
//!   newest snapshot and cold-boots it (the wake that found the host gone).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::{BackupConfig, BackupTarget, Encryption, HostConfig};
use crate::fc_api::Fc;
use crate::config::rel;
use crate::platform::Cmd;
use crate::protocol::hex;
use crate::secret::Secret;
use crate::storage;
use crate::tier::Tier;
use crate::vm::{Host, VmRecord, VmState};

/// The tag every overlay snapshot carries.
pub const TAG: &str = "overlay";
/// The file name inside a snapshot.
pub const FILE: &str = "overlay.img";
/// The domain the repository password is derived under: the LUKS key itself
/// never reaches restic.
const PASSWORD_DOMAIN: &[u8] = b"exponential-cloud-backup-v1";

/// What a finished backup reports upstream (in the command's result).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub snapshot_id: String,
    pub at_ms: u64,
    /// New bytes this backup added to the repository (before compression).
    pub data_added: u64,
    /// The overlay's size as read.
    pub total_bytes: u64,
    /// Snapshots the repository keeps.
    pub keep: u32,
}

/// What the scheduler sends to place a device from its newest backup.
#[derive(Debug, Clone)]
pub struct RestoreVm {
    pub id: String,
    pub tier: Tier,
    pub image_version: String,
    pub device_name: String,
    pub key: Option<Secret>,
}

/// The repository password: hex(HMAC-SHA256(device key, domain)) + newline
/// (restic reads it from stdin).
pub fn password(key: &Secret) -> Secret {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.expose());
    let tag = ring::hmac::sign(&k, PASSWORD_DOMAIN);
    Secret::new(format!("{}\n", hex(tag.as_ref())).into_bytes())
}

pub fn repository(target: &BackupTarget, vm_id: &str) -> String {
    match target {
        BackupTarget::Sftp { user, host, path, .. } => format!("sftp:{user}@{host}:{}/{vm_id}", path.trim_end_matches('/')),
        BackupTarget::Local { dir } => dir.join(vm_id).to_string_lossy().into_owned(),
    }
}

fn ssh_args(target: &BackupTarget) -> Vec<String> {
    match target {
        BackupTarget::Sftp { user, host, port, identity_file, known_hosts, .. } => vec![
            "-p".into(),
            port.to_string(),
            "-i".into(),
            identity_file.to_string_lossy().into_owned(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "StrictHostKeyChecking=yes".into(),
            "-o".into(),
            format!("UserKnownHostsFile={}", known_hosts.display()),
            format!("{user}@{host}"),
        ],
        BackupTarget::Local { .. } => vec![],
    }
}

/// `restic -r <repo> --cache-dir … [-o sftp.command=…] <args…>`, the password on stdin.
fn restic(cfg: &HostConfig, b: &BackupConfig, vm_id: &str, key: &Secret, args: &[&str]) -> Cmd {
    let mut cmd = Cmd::new(&b.restic_bin.to_string_lossy(), &["-r", &repository(&b.target, vm_id), "--cache-dir"])
        .arg(cfg.data_dir.join("restic-cache").to_string_lossy().into_owned());
    if let BackupTarget::Sftp { .. } = b.target {
        cmd = cmd.arg("-o").arg(format!("sftp.command=ssh {} -s sftp", ssh_args(&b.target).join(" ")));
    }
    for a in args {
        cmd = cmd.arg(*a);
    }
    cmd.with_stdin(password(key))
}

pub fn init_cmd(cfg: &HostConfig, b: &BackupConfig, vm_id: &str, key: &Secret) -> Cmd {
    restic(cfg, b, vm_id, key, &["init"])
}

pub fn backup_cmd(cfg: &HostConfig, b: &BackupConfig, vm_id: &str, key: &Secret, file: &Path) -> Cmd {
    restic(cfg, b, vm_id, key, &["backup", "--json", "--host", vm_id, "--tag", TAG, &file.to_string_lossy()])
}

pub fn forget_cmd(cfg: &HostConfig, b: &BackupConfig, vm_id: &str, key: &Secret) -> Cmd {
    let keep = b.keep.to_string();
    restic(cfg, b, vm_id, key, &["forget", "--host", vm_id, "--tag", TAG, "--group-by", "host", "--keep-last", &keep, "--prune"])
}

pub fn restore_cmd(cfg: &HostConfig, b: &BackupConfig, vm_id: &str, key: &Secret, target: &Path) -> Cmd {
    restic(cfg, b, vm_id, key, &["restore", "latest", "--host", vm_id, "--tag", TAG, "--sparse", "--target", &target.to_string_lossy()])
}

/// Remove the whole repository; no key needed (a reset's new key could not
/// open it, a delete may come after the key is gone). None = a local
/// directory, removed by the caller.
pub fn wipe_cmd(b: &BackupConfig, vm_id: &str) -> Option<Cmd> {
    match &b.target {
        // The Storage Box's restricted shell runs `rm -rf`; user, host and
        // path are checked plain in `HostConfig::validate`, the id in `valid_id`.
        BackupTarget::Sftp { path, .. } => {
            let mut args = ssh_args(&b.target);
            args.extend(["rm".into(), "-rf".into(), format!("{}/{vm_id}", path.trim_end_matches('/'))]);
            Some(Cmd { program: "ssh".into(), args, stdin: None })
        }
        BackupTarget::Local { .. } => None,
    }
}

/// The last `summary` line of `restic backup --json`.
pub fn parse_summary(out: &str) -> Result<(String, u64, u64)> {
    for line in out.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        if v["message_type"] == "summary" {
            let id = v["snapshot_id"].as_str().ok_or_else(|| anyhow!("restic summary without a snapshot id"))?;
            return Ok((id.to_string(), v["data_added"].as_u64().unwrap_or(0), v["total_bytes_processed"].as_u64().unwrap_or(0)));
        }
    }
    bail!("restic backup printed no summary")
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let path = e.path();
        let ty = e.file_type().ok()?;
        if ty.is_file() && path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
        if ty.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        }
    }
    None
}

fn backup_config(cfg: &HostConfig) -> Result<&BackupConfig> {
    cfg.backup.as_ref().ok_or_else(|| anyhow!("backups are not configured on this host"))
}

fn stage_dir(cfg: &HostConfig, vm_id: &str) -> PathBuf {
    cfg.layout(vm_id).vm_dir.join("backup")
}

impl Host {
    /// The nightly backup of one device. Running: pause, reflink copy,
    /// resume (no reflink = deferred until it suspends). Suspended: a sparse
    /// copy under the VM's lock. Then upload and keep the newest `keep`.
    pub fn backup(&self, id: &str, key: Option<Secret>) -> Result<BackupReport> {
        let b = backup_config(&self.cfg)?;
        let key = key.ok_or_else(|| anyhow!("a backup needs the device key"))?;
        let _gate = self.vm_gate(id);
        let cell = self.vm(id)?;
        let stage = stage_dir(&self.cfg, id);
        let copy = stage.join(FILE);
        {
            let mut rec = cell.lock().unwrap();
            if rec.state == VmState::Suspended {
                self.settle_disk(&mut rec)?;
            }
            let overlay = self.cfg.layout(id).overlay_file();
            let _ = std::fs::remove_dir_all(&stage);
            std::fs::create_dir_all(&stage)?;
            let src = overlay.to_string_lossy();
            let dst = copy.to_string_lossy();
            match rec.state {
                VmState::Suspended => {
                    self.p.exec(&Cmd::new("cp", &["--reflink=auto", "--sparse=always", &src, &dst]))?;
                }
                VmState::Running => {
                    let sock = self.cfg.layout(id).host(rel::API_SOCK);
                    let fc = Fc { platform: &*self.p, sock: &sock };
                    // Paused, the guest writes nothing; what it wrote goes
                    // through the mapping into the file first: a
                    // crash-consistent copy.
                    let sync = || -> Result<()> {
                        if self.cfg.encryption == Encryption::Luks {
                            self.p.exec(&Cmd::new("sync", &[&storage::overlay_device(self.cfg.encryption, id, &overlay)]))?;
                        }
                        self.p.exec(&Cmd::new("sync", &[&src]))?;
                        Ok(())
                    };
                    // Most of it before the pause, which stays short.
                    sync()?;
                    rec.paused = true;
                    self.save(&rec)?;
                    let copied = fc.pause().and_then(|()| {
                        sync()?;
                        self.p.exec(&Cmd::new("cp", &["--reflink=always", &src, &dst]))
                    });
                    self.run_on(&mut rec)?;
                    if let Err(e) = copied {
                        let _ = std::fs::remove_dir_all(&stage);
                        bail!("deferred: no reflink copy of a running overlay ({e:#}); it backs up after its next suspend");
                    }
                }
                other => bail!("vm {id} is {other:?}: nothing to back up"),
            }
        }
        let result = (|| -> Result<BackupReport> {
            let _upload = self.upload.lock().unwrap();
            if let Err(e) = self.p.exec(&init_cmd(&self.cfg, b, id, &key)) {
                if !e.to_string().contains("already exists") {
                    return Err(e).context("restic init");
                }
            }
            let out = self.p.exec(&backup_cmd(&self.cfg, b, id, &key, &copy)).context("restic backup")?;
            let (snapshot_id, data_added, total_bytes) = parse_summary(&out)?;
            self.p.exec(&forget_cmd(&self.cfg, b, id, &key)).context("restic forget")?;
            Ok(BackupReport { snapshot_id, at_ms: self.p.now_unix_ms(), data_added, total_bytes, keep: b.keep })
        })();
        let _ = std::fs::remove_dir_all(&stage);
        let report = result?;
        let mut rec = cell.lock().unwrap();
        rec.backup_at_ms = Some(report.at_ms);
        self.save(&rec)?;
        Ok(report)
    }

    /// The host was lost: place the device here from its newest backup and
    /// boot it (no install token: the guest is registered, its credentials
    /// are on the overlay). No backup = an error; the scheduler resets.
    pub fn restore_backup(&self, req: RestoreVm) -> Result<VmRecord> {
        let b = backup_config(&self.cfg)?;
        let key = req.key.clone().ok_or_else(|| anyhow!("a restore needs the device key"))?;
        let _gate = self.vm_gate(&req.id);
        // A failed earlier placement here is cleared (its backups stay).
        if let Some(old) = self.get(&req.id) {
            if old.state != VmState::Failed {
                bail!("vm {} is already on this host ({:?})", req.id, old.state);
            }
            self.remove_local(&req.id)?;
        }
        self.place(&req.id, req.tier, &req.image_version, &req.device_name, None, |rec| {
            let layout = self.cfg.layout(&rec.id);
            let stage = stage_dir(&self.cfg, &rec.id);
            let _ = std::fs::remove_dir_all(&stage);
            std::fs::create_dir_all(&stage)?;
            let restored = (|| -> Result<()> {
                let _upload = self.upload.lock().unwrap();
                self.p.exec(&restore_cmd(&self.cfg, b, &rec.id, &key, &stage)).context("restic restore")?;
                let file = find_file(&stage, FILE).ok_or_else(|| anyhow!("the newest backup holds no {FILE}"))?;
                std::fs::rename(&file, layout.overlay_file())?;
                Ok(())
            })();
            let _ = std::fs::remove_dir_all(&stage);
            restored?;
            self.run(storage::open(self.cfg.encryption, &rec.id, &layout.overlay_file(), req.key.as_ref())?)
        })
    }

    /// Remove a device's repository (reset, delete). Needs no key and no VM
    /// on this host.
    pub(crate) fn wipe_backups(&self, id: &str) -> Result<()> {
        let Some(b) = &self.cfg.backup else { return Ok(()) };
        match (&b.target, wipe_cmd(b, id)) {
            (_, Some(cmd)) => {
                self.p.exec(&cmd).context("wipe backups")?;
            }
            (BackupTarget::Local { dir }, None) => match std::fs::remove_dir_all(dir.join(id)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).context("wipe backups"),
                _ => {}
            },
            (BackupTarget::Sftp { .. }, None) => unreachable!("sftp always wipes over ssh"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    #[test]
    fn the_password_is_derived_and_never_the_key() {
        let key = Secret::new(b"device-key".to_vec());
        let pw = password(&key);
        let text = std::str::from_utf8(pw.expose()).unwrap();
        assert_eq!(text.len(), 65);
        assert!(text.ends_with('\n') && !text.contains("device-key"));
        assert_eq!(password(&key), pw, "stable: another host derives the same");
        assert_ne!(password(&Secret::new(b"other".to_vec())), pw);
    }

    #[test]
    fn sftp_commands_pin_the_host_key_and_keep_seven() {
        let cfg = test_config(Path::new("/srv"), true);
        let b = cfg.backup.as_ref().unwrap();
        let key = Secret::new(b"k".to_vec());
        assert_eq!(repository(&b.target, "vm1"), "sftp:u1@u1.your-storagebox.de:/exp-cloud/vm1");
        let ssh = "ssh -p 23 -i /etc/exponential-cloud-host/backup.key -o BatchMode=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/etc/exponential-cloud-host/backup.known_hosts u1@u1.your-storagebox.de";
        let base = format!("/usr/local/bin/restic -r sftp:u1@u1.your-storagebox.de:/exp-cloud/vm1 --cache-dir /srv/data/restic-cache -o sftp.command={ssh} -s sftp");
        assert_eq!(
            backup_cmd(&cfg, b, "vm1", &key, Path::new("/srv/data/vms/vm1/backup/overlay.img")).to_string(),
            format!("{base} backup --json --host vm1 --tag overlay /srv/data/vms/vm1/backup/overlay.img <secret>")
        );
        assert_eq!(
            forget_cmd(&cfg, b, "vm1", &key).to_string(),
            format!("{base} forget --host vm1 --tag overlay --group-by host --keep-last 7 --prune <secret>")
        );
        assert_eq!(
            restore_cmd(&cfg, b, "vm1", &key, Path::new("/t")).to_string(),
            format!("{base} restore latest --host vm1 --tag overlay --sparse --target /t <secret>")
        );
        assert_eq!(wipe_cmd(b, "vm1").unwrap().to_string(), format!("{ssh} rm -rf /exp-cloud/vm1"));
        assert!(wipe_cmd(b, "vm1").unwrap().stdin.is_none(), "the wipe needs no key");
    }

    #[test]
    fn local_targets_are_a_directory_per_device() {
        let cfg = test_config(Path::new("/srv"), false);
        let b = cfg.backup.as_ref().unwrap();
        assert_eq!(repository(&b.target, "vm1"), "/srv/backups/vm1");
        assert!(wipe_cmd(b, "vm1").is_none());
        let init = init_cmd(&cfg, b, "vm1", &Secret::new(b"k".to_vec())).to_string();
        assert_eq!(init, "/usr/local/bin/restic -r /srv/backups/vm1 --cache-dir /srv/data/restic-cache init <secret>");
    }

    #[test]
    fn the_summary_line_parses() {
        let out = "{\"message_type\":\"status\",\"percent_done\":1}\n{\"message_type\":\"summary\",\"data_added\":1064571,\"total_bytes_processed\":104857600,\"snapshot_id\":\"6e60\"}\n";
        assert_eq!(parse_summary(out).unwrap(), ("6e60".to_string(), 1064571, 104857600));
        assert!(parse_summary("{\"message_type\":\"status\"}").is_err());
    }
}

#[cfg(test)]
mod host_tests {
    use std::sync::Arc;

    use super::*;
    use crate::config::test_config;
    use crate::testing::FakePlatform;
    use crate::vm::CreateVm;

    fn host(jailed: bool) -> (tempfile::TempDir, Arc<FakePlatform>, Host) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_config(dir.path(), jailed);
        let img = cfg.image_dir("v1");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("vmlinux"), b"k").unwrap();
        std::fs::write(img.join("rootfs.ext4"), b"r").unwrap();
        let p = Arc::new(FakePlatform::default());
        let h = Host::open(cfg, p.clone()).unwrap();
        (dir, p, h)
    }

    fn key() -> Option<Secret> {
        Some(Secret::new(b"device-key".to_vec()))
    }

    fn create(h: &Host, id: &str) {
        let req = CreateVm { id: id.into(), tier: Tier::S, image_version: "v1".into(), device_name: "Cloud S".into(), install_token: "expi_once".into(), key: key() };
        h.create(req).unwrap();
    }

    #[test]
    fn a_suspended_overlay_is_copied_uploaded_and_trimmed_to_seven() {
        let (_d, p, h) = host(true);
        create(&h, "vm1");
        h.suspend("vm1").unwrap();
        p.clear();
        let report = h.backup("vm1", key()).unwrap();
        assert_eq!((report.snapshot_id.as_str(), report.data_added, report.keep), ("snap1", 42, 7));
        let log = p.log();
        assert!(log[0].starts_with("cp --reflink=auto --sparse=always ") && log[0].ends_with("/vms/vm1/backup/overlay.img"));
        assert!(log[1].contains(" init <secret>"));
        assert!(log[2].contains(" backup --json --host vm1 --tag overlay ") && log[2].ends_with("/vms/vm1/backup/overlay.img <secret>"));
        assert!(log[3].contains(" forget --host vm1 --tag overlay --group-by host --keep-last 7 --prune <secret>"));
        assert_eq!(log.len(), 4, "a suspended VM is never touched: {log:?}");
        assert!(log.iter().all(|l| !l.contains("device-key")));
        assert_eq!(h.get("vm1").unwrap().backup_at_ms, Some(report.at_ms));
        assert!(!h.cfg.layout("vm1").vm_dir.join("backup").exists(), "the copy is gone");
        assert!(h.backup("vm1", None).is_err(), "no key, no backup");
    }

    #[test]
    fn a_running_overlay_is_paused_for_a_reflink_only() {
        let (_d, p, h) = host(true);
        create(&h, "vm1");
        p.clear();
        h.backup("vm1", key()).unwrap();
        let log = p.log();
        // What the guest wrote is in the file before the copy.
        for at in [0, 3] {
            assert_eq!(log[at], "sync /dev/mapper/exp-vm1");
            assert!(log[at + 1].starts_with("sync ") && log[at + 1].ends_with("/overlay.img"), "{log:#?}");
        }
        assert_eq!(log[2], r#"PATCH /vm {"state":"Paused"}"#);
        assert!(log[5].starts_with("cp --reflink=always "));
        assert_eq!(log[6], r#"PATCH /vm {"state":"Resumed"}"#);
        // No reflink (ext4): resumed, nothing uploaded, deferred.
        p.clear();
        p.fail_exec("cp --reflink=always", "Operation not supported");
        let err = h.backup("vm1", key()).unwrap_err().to_string();
        assert!(err.starts_with("deferred:"), "{err}");
        let log = p.log();
        assert_eq!(log.last().unwrap(), r#"PATCH /vm {"state":"Resumed"}"#);
        assert!(log.iter().all(|l| !l.contains("restic")));
        assert_eq!(h.get("vm1").unwrap().state, VmState::Running);
    }

    #[test]
    fn an_existing_repository_is_fine_and_a_failed_upload_reports() {
        let (_d, p, h) = host(true);
        create(&h, "vm1");
        h.suspend("vm1").unwrap();
        p.fail_exec("/usr/local/bin/restic", "Fatal: create repository failed: config file already exists");
        // init "fails" as existing, then backup fails for real: an error.
        assert!(h.backup("vm1", key()).is_err());
        assert_eq!(h.get("vm1").unwrap().backup_at_ms, None);
    }

    #[test]
    fn reset_and_delete_wipe_the_backups_without_the_key() {
        let (_d, p, h) = host(true);
        create(&h, "vm1");
        p.clear();
        h.reset("vm1", Some(Secret::new(b"new-key".to_vec())), "v1", "expi_again").unwrap();
        let log = p.log();
        let wipe = log.iter().position(|l| l.ends_with("rm -rf /exp-cloud/vm1")).expect("reset wipes");
        assert!(wipe < log.iter().position(|l| l.contains("luksFormat")).unwrap(), "before the new disk");
        p.clear();
        h.delete("vm1").unwrap();
        assert!(p.log().last().unwrap().ends_with("rm -rf /exp-cloud/vm1"));
        // The host was lost: another host deletes what is left (the backups).
        p.clear();
        h.delete("vm9").unwrap();
        assert_eq!(p.log().len(), 1);
        assert!(p.log()[0].ends_with("rm -rf /exp-cloud/vm9"));
        assert!(h.delete("bad;id").is_err());
    }

    #[test]
    fn a_lost_host_restores_the_newest_backup_here_and_boots_without_a_token() {
        let (_d, p, h) = host(true);
        let req = || RestoreVm { id: "vm1".into(), tier: Tier::M, image_version: "v1".into(), device_name: "Cloud M".into(), key: key() };
        let rec = h.restore_backup(req()).unwrap();
        assert_eq!((rec.state, rec.tier), (VmState::Running, Tier::M));
        let overlay = h.cfg.layout("vm1").overlay_file();
        assert_eq!(std::fs::read(&overlay).unwrap(), b"restored");
        let log = p.log();
        let pos = |needle: &str| log.iter().position(|l| l.contains(needle)).unwrap();
        assert!(pos(" restore latest --host vm1 --tag overlay --sparse --target ") < pos("cryptsetup open"));
        assert!(log.iter().all(|l| !l.contains("luksFormat") && !l.contains("mkfs")), "the backup's disk, not a new one");
        assert!(log.iter().all(|l| !l.contains("expi_")), "no install token");
        assert!(!h.cfg.layout("vm1").vm_dir.join("backup").exists());
        assert!(h.restore_backup(req()).is_err(), "already placed here");
    }

    #[test]
    fn no_backup_fails_the_restore_and_a_retry_clears_it() {
        let (_d, p, h) = host(true);
        let req = || RestoreVm { id: "vm1".into(), tier: Tier::S, image_version: "v1".into(), device_name: "Cloud S".into(), key: key() };
        p.fail_exec("/usr/local/bin/restic", "Fatal: no snapshot found");
        assert!(h.restore_backup(req()).is_err());
        assert_eq!(h.get("vm1").unwrap().state, VmState::Failed);
        p.fail_exec("nothing", "");
        assert_eq!(h.restore_backup(req()).unwrap().state, VmState::Running);
    }

    #[test]
    fn hosts_without_backups_refuse_them_and_delete_stays_strict() {
        let (_d, _p, mut h) = host(false);
        h.cfg.backup = None;
        create(&h, "vm1");
        assert!(h.backup("vm1", key()).is_err());
        assert!(h.delete("vm9").is_err(), "unknown vm");
        h.delete("vm1").unwrap();
    }
}
