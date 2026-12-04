//! The outbound connection to apps/web: hello (with a fresh nonce), then
//! signed commands in (each through the connection's `CommandGate`) and
//! signed results out, meters (+ audit rows) every minute, reconnect with
//! backoff. Host operations block (snapshots, cryptsetup), so they run on
//! the blocking pool.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use crate::backup::{BackupReport, RestoreVm};
use crate::protocol::{fresh_nonce, unhex, Capacity, CommandGate, HostKey, HostToServer, ServerToHost, VmSummary, PROTOCOL_VERSION};
use crate::secret::Secret;
use crate::vm::{CreateVm, Host, VmState};

/// What a command left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The VM's state after it, if the VM is (still) on this host.
    pub state: Option<VmState>,
    pub backup: Option<BackupReport>,
}

/// Apply one command.
pub fn apply(host: &Host, cmd: ServerToHost) -> Result<Applied> {
    let key = |hex: &str| -> Result<Option<Secret>> { Ok(if hex.is_empty() { None } else { Some(Secret::new(unhex(hex)?)) }) };
    if let ServerToHost::Backup { vm_id, disk_key, .. } = &cmd {
        let report = host.backup(vm_id, key(disk_key)?)?;
        return Ok(Applied { state: host.get(vm_id).map(|r| r.state), backup: Some(report) });
    }
    let state = match cmd {
        ServerToHost::Create { vm_id, tier, image_version, device_name, install_token, disk_key, .. } => {
            let key = key(&disk_key)?;
            Some(host.create(CreateVm { id: vm_id, tier, image_version, device_name, install_token, key })?.state)
        }
        ServerToHost::Suspend { vm_id, .. } => Some(host.suspend(&vm_id)?.state),
        ServerToHost::Resume { vm_id, image_version, disk_key, .. } => Some(host.resume(&vm_id, key(&disk_key)?, &image_version)?.state),
        ServerToHost::Reset { vm_id, image_version, install_token, disk_key, .. } => {
            Some(host.reset(&vm_id, key(&disk_key)?, &image_version, &install_token)?.state)
        }
        ServerToHost::Delete { vm_id, .. } => {
            host.delete(&vm_id)?;
            None
        }
        ServerToHost::ClearInstallToken { vm_id, .. } => {
            host.clear_install_token(&vm_id)?;
            host.get(&vm_id).map(|r| r.state)
        }
        ServerToHost::SetBalloon { vm_id, amount_mib, .. } => {
            host.set_balloon(&vm_id, amount_mib)?;
            host.get(&vm_id).map(|r| r.state)
        }
        ServerToHost::NewPeriod { vm_id, .. } => {
            host.new_period(&vm_id)?;
            host.get(&vm_id).map(|r| r.state)
        }
        ServerToHost::SessionBusy { vm_id, busy, .. } => {
            host.set_session_busy(&vm_id, busy)?;
            host.get(&vm_id).map(|r| r.state)
        }
        ServerToHost::RestoreBackup { vm_id, tier, image_version, device_name, disk_key, .. } => {
            let key = key(&disk_key)?;
            Some(host.restore_backup(RestoreVm { id: vm_id, tier, image_version, device_name, key })?.state)
        }
        ServerToHost::Backup { .. } => unreachable!("handled above"),
    };
    Ok(Applied { state, backup: None })
}

fn reply(cmd_id: String, result: Result<Applied>) -> HostToServer {
    match result {
        Ok(a) => HostToServer::Result { cmd_id, ok: true, error: None, state: a.state, backup: a.backup },
        Err(e) => HostToServer::Result { cmd_id, ok: false, error: Some(format!("{e:#}")), state: None, backup: None },
    }
}

pub fn capacity(host: &Host) -> Capacity {
    let vcpu = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1);
    let ram_mb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().trim_end_matches("kB").trim().parse::<u64>().ok()))
        .map(|kb| kb / 1024)
        .unwrap_or(0);
    let disk_gb = statvfs_gb(&host.cfg.data_dir).unwrap_or(0);
    Capacity { vcpu, ram_mb, disk_gb }
}

fn statvfs_gb(path: &std::path::Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.to_string_lossy().as_bytes()).ok()?;
    // SAFETY: statvfs into a zeroed struct.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_blocks as u64 * s.f_frsize as u64 / 1_000_000_000)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub async fn run(host: Arc<Host>, key: Arc<HostKey>) -> ! {
    let mut backoff = Duration::from_secs(1);
    loop {
        match session(&host, &key).await {
            Ok(()) => backoff = Duration::from_secs(1),
            Err(e) => log::warn!("server connection: {e:#}"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn session(host: &Arc<Host>, key: &Arc<HostKey>) -> Result<()> {
    let nonce = fresh_nonce()?;
    let mut gate = CommandGate::new(&host.cfg.server_public_key, nonce.clone())?;
    let (ws, _) = tokio_tungstenite::connect_async(host.cfg.server_url.as_str()).await?;
    let (mut tx, mut rx) = ws.split();
    let send = |msg: HostToServer| {
        let env = key.seal(&msg, now_ms());
        Message::Text(serde_json::to_string(&env).expect("serializes").into())
    };
    let vms = host.ids().into_iter().filter_map(|id| host.get(&id)).map(|r| VmSummary { vm_id: r.id, state: r.state }).collect();
    tx.send(send(HostToServer::Hello {
        host_id: host.cfg.host_id.clone(),
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").into(),
        public_key: key.public_hex(),
        nonce,
        capacity: capacity(host),
        vms,
    }))
    .await?;
    let mut meters = tokio::time::interval(Duration::from_secs(60));
    let (done_tx, mut done_rx) = tokio::sync::mpsc::unbounded_channel::<HostToServer>();
    loop {
        tokio::select! {
            Some(done) = done_rx.recv() => {
                tx.send(send(done)).await?;
            }
            msg = rx.next() => {
                let Some(msg) = msg else { return Ok(()) };
                let Message::Text(text) = msg? else { continue };
                // Unsigned, stale, replayed or other-connection frames are
                // dropped without a reply; the connection stays.
                let cmd: ServerToHost = match gate.open(text.as_str(), now_ms()) {
                    Ok(c) => c,
                    Err(e) => { log::warn!("refused server frame: {e:#}"); continue; }
                };
                let cmd_id = cmd.cmd_id().to_string();
                let h = host.clone();
                if cmd.in_background() {
                    // A dropped connection loses the reply; the scheduler
                    // re-asks after hello (the backup itself is idempotent).
                    let done = done_tx.clone();
                    tokio::spawn(async move {
                        let result = tokio::task::spawn_blocking(move || apply(&h, cmd)).await;
                        let result = result.map_err(anyhow::Error::from).and_then(|r| r);
                        let _ = done.send(reply(cmd_id, result));
                    });
                    continue;
                }
                let result = tokio::task::spawn_blocking(move || apply(&h, cmd)).await?;
                tx.send(send(reply(cmd_id, result))).await?;
            }
            _ = meters.tick() => {
                let h = host.clone();
                let reports = tokio::task::spawn_blocking(move || {
                    h.ids().iter().filter_map(|id| h.meter(id).ok()).collect::<Vec<_>>()
                }).await?;
                tx.send(send(HostToServer::Meters { reports })).await?;
                // The watchdog thread acts on its own; the server gets the audit rows here.
                let events = host.take_audit();
                if !events.is_empty() {
                    if let Err(e) = tx.send(send(HostToServer::Audit { events: events.clone() })).await {
                        host.requeue_audit(events);
                        return Err(e.into());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::testing::FakePlatform;

    #[test]
    fn commands_drive_the_host() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_config(dir.path(), true);
        let img = cfg.image_dir("v1");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("vmlinux"), b"k").unwrap();
        std::fs::write(img.join("rootfs.ext4"), b"r").unwrap();
        let p = Arc::new(FakePlatform::default());
        let host = Host::open(cfg, p.clone()).unwrap();
        let create = r#"{"type":"create","cmdId":"c1","vmId":"vm1","tier":"m","imageVersion":"v1","deviceName":"Cloud M","installToken":"expi_x","diskKey":"6b6579"}"#;
        assert_eq!(apply(&host, serde_json::from_str(create).unwrap()).unwrap().state, Some(VmState::Running));
        assert!(p.log().iter().any(|l| l.contains("\"vcpu_count\":2") && l.contains("\"mem_size_mib\":4096")));
        let suspend = r#"{"type":"suspend","cmdId":"c2","vmId":"vm1"}"#;
        assert_eq!(apply(&host, serde_json::from_str(suspend).unwrap()).unwrap().state, Some(VmState::Suspended));
        let busy = r#"{"type":"sessionBusy","cmdId":"c2b","vmId":"vm1","busy":true}"#;
        assert_eq!(apply(&host, serde_json::from_str(busy).unwrap()).unwrap().state, Some(VmState::Suspended));
        assert!(host.get("vm1").unwrap().session_busy);
        let delete = r#"{"type":"delete","cmdId":"c3","vmId":"vm1"}"#;
        assert_eq!(apply(&host, serde_json::from_str(delete).unwrap()).unwrap().state, None);
        let resume = r#"{"type":"resume","cmdId":"c4","vmId":"vm1","imageVersion":"v1","diskKey":""}"#;
        assert!(apply(&host, serde_json::from_str(resume).unwrap()).is_err(), "unknown vm");
    }
}
