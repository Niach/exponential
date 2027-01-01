//! The outbound connection to apps/web: hello (with a fresh nonce), then
//! signed commands in (each through the connection's `CommandGate`) and
//! signed results out, meters (+ audit rows) every minute, reconnect with
//! backoff. Host operations block (snapshots, cryptsetup, a wait for a
//! backup), so they run on the blocking pool and the connection goes on.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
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

/// How often the server hears the meters; also the host's sign of life
/// (it is lost after `hostLostMinutes` without one).
const METERS_EVERY: Duration = Duration::from_secs(60);
/// VMs worked on side by side (each LUKS open takes up to 1 GiB of RAM).
const PARALLEL: usize = 4;
/// A new connection waits this long for the old one's commands, so that its
/// hello already shows what they did.
const SETTLE: Duration = Duration::from_secs(30);

/// Runs commands beside the connection, which never waits for one: a VM's
/// commands in the order they came, different VMs side by side.
struct Commands {
    host: Arc<Host>,
    /// The newest command per VM; the next one starts after it.
    last: HashMap<String, JoinHandle<()>>,
    slots: Arc<Semaphore>,
}

impl Commands {
    fn new(host: Arc<Host>) -> Self {
        Self { host, last: HashMap::new(), slots: Arc::new(Semaphore::new(PARALLEL)) }
    }

    /// `done` belongs to the connection the command came on. Once it is
    /// closed, a command that has not started is dropped: the server has
    /// settled it without a result. It asks again for what follows from the
    /// device's state (create, suspend, resume, the regular jobs), not for a
    /// person's reset, delete or restart.
    fn start(&mut self, cmd: ServerToHost, done: UnboundedSender<HostToServer>) {
        let host = self.host.clone();
        if cmd.in_background() {
            // A dropped connection loses the reply; the scheduler re-asks
            // after hello (the backup itself is idempotent).
            tokio::spawn(execute(host, cmd, done));
            return;
        }
        self.last.retain(|_, job| !job.is_finished());
        let vm_id = cmd.vm_id().to_string();
        let before = self.last.remove(&vm_id);
        // A delete may wait for the VM's running backup: it takes no slot.
        let slots = (!matches!(cmd, ServerToHost::Delete { .. })).then(|| self.slots.clone());
        let job = tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let _slot = match slots {
                Some(s) => s.acquire_owned().await.ok(),
                None => None,
            };
            if !done.is_closed() {
                execute(host, cmd, done).await;
            }
        });
        self.last.insert(vm_id, job);
    }

    /// Wait for the running commands, at most `max`.
    async fn settle(&mut self, max: Duration) {
        let _ = tokio::time::timeout(max, async {
            for job in self.last.values_mut().filter(|j| !j.is_finished()) {
                let _ = job.await;
            }
        })
        .await;
        self.last.retain(|_, job| !job.is_finished());
    }
}

async fn execute(host: Arc<Host>, cmd: ServerToHost, done: UnboundedSender<HostToServer>) {
    let cmd_id = cmd.cmd_id().to_string();
    let result = tokio::task::spawn_blocking(move || apply(&host, cmd)).await;
    let result = result.map_err(anyhow::Error::from).and_then(|r| r);
    let _ = done.send(reply(cmd_id, result));
}

pub async fn run(host: Arc<Host>, key: Arc<HostKey>) -> ! {
    let mut backoff = Duration::from_secs(1);
    let mut commands = Commands::new(host.clone());
    loop {
        match session(&host, &key, &mut commands, METERS_EVERY).await {
            Ok(()) => backoff = Duration::from_secs(1),
            Err(e) => log::warn!("server connection: {e:#}"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn session(host: &Arc<Host>, key: &Arc<HostKey>, commands: &mut Commands, meters_every: Duration) -> Result<()> {
    commands.settle(SETTLE).await;
    let nonce = fresh_nonce()?;
    let mut gate = CommandGate::new(&host.cfg.server_public_key, nonce.clone())?;
    let (ws, _) = tokio_tungstenite::connect_async(host.cfg.server_url.as_str()).await?;
    let (mut tx, mut rx) = ws.split();
    let send = |msg: HostToServer| {
        let env = key.seal(&msg, now_ms());
        Message::Text(serde_json::to_string(&env).expect("serializes").into())
    };
    let vms = host.states().into_iter().map(|(vm_id, state)| VmSummary { vm_id, state }).collect();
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
    let mut meters = tokio::time::interval(meters_every);
    let (done_tx, mut done_rx) = unbounded_channel::<HostToServer>();
    let (read_tx, mut read_rx) = unbounded_channel::<()>();
    let mut reading = false;
    // Nothing in this loop may wait for a VM: a silent host counts as lost.
    loop {
        let report = tokio::select! {
            Some(done) = done_rx.recv() => {
                tx.send(send(done)).await?;
                false
            }
            msg = rx.next() => {
                let Some(msg) = msg else { return Ok(()) };
                let Message::Text(text) = msg? else { continue };
                // Unsigned, stale, replayed or other-connection frames are
                // dropped without a reply; the connection stays.
                match gate.open(text.as_str(), now_ms()) {
                    Ok(cmd) => commands.start(cmd, done_tx.clone()),
                    Err(e) => log::warn!("refused server frame: {e:#}"),
                }
                false
            }
            _ = meters.tick() => {
                // A reading that takes longer than a tick: the last one goes
                // out again.
                let late = reading;
                if !reading {
                    reading = true;
                    let (h, read) = (host.clone(), read_tx.clone());
                    tokio::task::spawn_blocking(move || {
                        h.refresh_meters();
                        let _ = read.send(());
                    });
                }
                late
            }
            Some(()) = read_rx.recv() => {
                reading = false;
                true
            }
        };
        if !report {
            continue;
        }
        // Built here, not in the reading: a state is never older than a
        // result already sent.
        tx.send(send(HostToServer::Meters { reports: host.reports() })).await?;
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

    use crate::protocol::{hex, server_signed_bytes, Envelope, ServerEnvelope};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use tokio_tungstenite::WebSocketStream;

    struct Server {
        listener: tokio::net::TcpListener,
        pair: Ed25519KeyPair,
    }

    struct Conn {
        ws: WebSocketStream<tokio::net::TcpStream>,
        nonce: String,
        seq: u64,
        hello: Vec<VmSummary>,
    }

    impl Conn {
        async fn next(&mut self) -> HostToServer {
            loop {
                let msg = tokio::time::timeout(Duration::from_secs(10), self.ws.next()).await.expect("the host went silent");
                if let Message::Text(t) = msg.unwrap().unwrap() {
                    let env: Envelope = serde_json::from_str(&t).unwrap();
                    return serde_json::from_str(&env.payload).unwrap();
                }
            }
        }
        async fn meters(&mut self) -> Vec<crate::vm::MeterReport> {
            loop {
                if let HostToServer::Meters { reports } = self.next().await {
                    return reports;
                }
            }
        }
        async fn result(&mut self) -> (String, bool) {
            loop {
                if let HostToServer::Result { cmd_id, ok, .. } = self.next().await {
                    return (cmd_id, ok);
                }
            }
        }
        async fn send(&mut self, server: &Server, payload: &str) {
            self.seq += 1;
            let ts = now_ms();
            let sig = server.pair.sign(&server_signed_bytes(payload, ts, self.seq, &self.nonce));
            let env = ServerEnvelope { payload: payload.into(), ts, seq: self.seq, sig: hex(sig.as_ref()) };
            self.ws.send(Message::Text(serde_json::to_string(&env).unwrap().into())).await.unwrap();
        }
    }

    impl Server {
        async fn accept(&self) -> Conn {
            let (tcp, _) = tokio::time::timeout(Duration::from_secs(10), self.listener.accept()).await.expect("no connection").unwrap();
            let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let mut conn = Conn { ws, nonce: String::new(), seq: 0, hello: vec![] };
            let HostToServer::Hello { nonce, vms, .. } = conn.next().await else { panic!("hello first") };
            conn.nonce = nonce;
            conn.hello = vms;
            conn
        }
    }

    async fn connected() -> (tempfile::TempDir, Arc<FakePlatform>, Arc<Host>, Arc<HostKey>, Server) {
        let doc = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let server = Server {
            listener: tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(),
            pair: Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap(),
        };
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = test_config(dir.path(), true);
        cfg.server_url = format!("ws://{}", server.listener.local_addr().unwrap());
        cfg.server_public_key = hex(server.pair.public_key().as_ref());
        let img = cfg.image_dir("v1");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("vmlinux"), b"k").unwrap();
        std::fs::write(img.join("rootfs.ext4"), b"r").unwrap();
        let key = Arc::new(HostKey::load_or_create(&dir.path().join("host.key")).unwrap());
        let p = Arc::new(FakePlatform::default());
        let host = Arc::new(Host::open(cfg, p.clone()).unwrap());
        for vm in ["vm1", "vm2"] {
            let create = format!(r#"{{"type":"create","cmdId":"c0","vmId":"{vm}","tier":"s","imageVersion":"v1","deviceName":"Cloud S","installToken":"expi_x","diskKey":"6b"}}"#);
            apply(&host, serde_json::from_str(&create).unwrap()).unwrap();
        }
        (dir, p, host, key, server)
    }

    const TICK: Duration = Duration::from_millis(50);

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_long_job_never_silences_the_host_or_stops_another_vm() {
        let (_d, p, host, key, server) = connected().await;
        let h = host.clone();
        let client = tokio::spawn(async move {
            let mut commands = Commands::new(h.clone());
            session(&h, &key, &mut commands, TICK).await
        });
        let mut conn = server.accept().await;
        assert_eq!(conn.hello.len(), 2);

        // vm1's upload hangs with its gate held; its delete waits for it.
        p.hold_exec("/usr/local/bin/restic");
        conn.send(&server, r#"{"type":"suspend","cmdId":"s1","vmId":"vm1"}"#).await;
        assert_eq!(conn.result().await, ("s1".into(), true));
        conn.send(&server, r#"{"type":"backup","cmdId":"b1","vmId":"vm1","diskKey":"6b"}"#).await;
        p.wait_held().await;
        conn.send(&server, r#"{"type":"delete","cmdId":"d1","vmId":"vm1"}"#).await;
        // The other VM's commands and complete meters go on.
        conn.send(&server, r#"{"type":"suspend","cmdId":"s2","vmId":"vm2"}"#).await;
        assert_eq!(conn.result().await, ("s2".into(), true));
        for _ in 0..3 {
            let states: Vec<_> = conn.meters().await.into_iter().map(|r| (r.vm_id, r.state)).collect();
            assert_eq!(states, [("vm1".to_string(), VmState::Suspended), ("vm2".to_string(), VmState::Suspended)]);
        }
        p.release_exec();
        assert_eq!(conn.result().await, ("b1".into(), true));
        assert_eq!(conn.result().await, ("d1".into(), true));
        assert_eq!(conn.meters().await.len(), 1);
        client.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_locked_by_its_own_job_is_still_reported_and_its_commands_keep_their_order() {
        let (_d, p, host, key, server) = connected().await;
        let h = host.clone();
        let client = tokio::spawn(async move {
            let mut commands = Commands::new(h.clone());
            session(&h, &key, &mut commands, TICK).await
        });
        let mut conn = server.accept().await;
        // The suspend holds vm1's record while it closes the disk.
        p.hold_exec("cryptsetup close exp-vm1");
        conn.send(&server, r#"{"type":"suspend","cmdId":"s1","vmId":"vm1"}"#).await;
        p.wait_held().await;
        conn.send(&server, r#"{"type":"resume","cmdId":"r1","vmId":"vm1","imageVersion":"v1","diskKey":"6b"}"#).await;
        for _ in 0..3 {
            assert_eq!(conn.meters().await.len(), 2);
        }
        // A new VM still gets a slot of its own.
        conn.send(&server, r#"{"type":"create","cmdId":"c3","vmId":"vm3","tier":"s","imageVersion":"v1","deviceName":"Cloud S","installToken":"expi_x","diskKey":"6b"}"#).await;
        assert_eq!(conn.result().await, ("c3".into(), true));
        assert_eq!(host.get("vm3").unwrap().slot, 2);
        // The watchdog's pass skips the held VM instead of waiting for it.
        let watched = host.clone();
        tokio::time::timeout(Duration::from_secs(10), tokio::task::spawn_blocking(move || watched.watch_all())).await.unwrap().unwrap();
        p.release_exec();
        assert_eq!(conn.result().await, ("s1".into(), true));
        assert_eq!(conn.result().await, ("r1".into(), true));
        assert_eq!(host.get("vm1").unwrap().state, VmState::Running);
        client.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn commands_that_had_not_started_go_with_their_connection() {
        let (_d, p, host, _key, _server) = connected().await;
        let mut commands = Commands::new(host.clone());
        let (done, results) = unbounded_channel();
        p.hold_exec("cryptsetup close exp-vm1");
        commands.start(serde_json::from_str(r#"{"type":"suspend","cmdId":"s1","vmId":"vm1"}"#).unwrap(), done.clone());
        p.wait_held().await;
        commands.start(serde_json::from_str(r#"{"type":"delete","cmdId":"d1","vmId":"vm1"}"#).unwrap(), done);
        drop(results);
        commands.settle(TICK).await;
        assert_eq!(commands.last.len(), 1, "a long job does not hold up the next connection");
        p.release_exec();
        commands.settle(Duration::from_secs(10)).await;
        assert!(commands.last.is_empty());
        assert_eq!(host.get("vm1").unwrap().state, VmState::Suspended, "the started one finished, the delete was dropped");
    }
}
