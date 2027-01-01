//! Host ↔ apps/web (protocol 2): the host dials OUT over WebSocket and signs
//! every frame with its ed25519 host key (`cloud_hosts.public_key`). Its
//! hello carries a fresh per-connection `nonce`; every server frame is a
//! [`ServerEnvelope`] signed by the server key (`serverPublicKey`) over
//! `payload\nts\nseq\nnonce`, and [`CommandGate`] refuses unsigned, badly
//! signed, stale (> [`CLOCK_SKEW_MS`]), replayed or other-connection frames.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};

use crate::abuse::AuditEvent;
use crate::backup::BackupReport;
use crate::tier::Tier;
use crate::vm::{MeterReport, VmState};

pub const PROTOCOL_VERSION: u32 = 2;

/// How far a server frame's `ts` may be from the host's clock (the server
/// uses the same bound).
pub const CLOCK_SKEW_MS: u64 = 300_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerToHost {
    Create { cmd_id: String, vm_id: String, tier: Tier, image_version: String, device_name: String, install_token: String, disk_key: String },
    Suspend { cmd_id: String, vm_id: String },
    Resume { cmd_id: String, vm_id: String, image_version: String, disk_key: String },
    Reset { cmd_id: String, vm_id: String, image_version: String, install_token: String, disk_key: String },
    /// The VM, its disk and its backups; on any host when the device's host
    /// was lost (only the backups are left then).
    Delete { cmd_id: String, vm_id: String },
    ClearInstallToken { cmd_id: String, vm_id: String },
    SetBalloon { cmd_id: String, vm_id: String, amount_mib: u32 },
    NewPeriod { cmd_id: String, vm_id: String },
    /// Whether a session of the device is busy (a running turn or background
    /// tasks): the miner watchdog's exemption (#EXP-2367). Sent on every change
    /// and again after a reconnect.
    SessionBusy { cmd_id: String, vm_id: String, busy: bool },
    /// Nightly (#EXP-2368): snapshot the overlay to the device's restic
    /// repository, keep the newest 7. The result carries `backup`; an error
    /// starting `deferred:` = a running VM on a data dir without reflink,
    /// retry after its next suspend.
    Backup { cmd_id: String, vm_id: String, disk_key: String },
    /// Host lost (#EXP-2368): the next wake places the device on this host
    /// from its newest backup and boots it (no install token: the guest is
    /// registered). Fails when it has no backup (the scheduler resets).
    RestoreBackup { cmd_id: String, vm_id: String, tier: Tier, image_version: String, device_name: String, disk_key: String },
}

impl ServerToHost {
    /// Long transfers run beside the VM's other commands: a device wakes
    /// while its backup uploads.
    pub fn in_background(&self) -> bool {
        matches!(self, Self::Backup { .. } | Self::RestoreBackup { .. })
    }

    pub fn cmd_id(&self) -> &str {
        match self {
            Self::Create { cmd_id, .. }
            | Self::Suspend { cmd_id, .. }
            | Self::Resume { cmd_id, .. }
            | Self::Reset { cmd_id, .. }
            | Self::Delete { cmd_id, .. }
            | Self::ClearInstallToken { cmd_id, .. }
            | Self::SetBalloon { cmd_id, .. }
            | Self::NewPeriod { cmd_id, .. }
            | Self::SessionBusy { cmd_id, .. }
            | Self::Backup { cmd_id, .. }
            | Self::RestoreBackup { cmd_id, .. } => cmd_id,
        }
    }

    pub fn vm_id(&self) -> &str {
        match self {
            Self::Create { vm_id, .. }
            | Self::Suspend { vm_id, .. }
            | Self::Resume { vm_id, .. }
            | Self::Reset { vm_id, .. }
            | Self::Delete { vm_id, .. }
            | Self::ClearInstallToken { vm_id, .. }
            | Self::SetBalloon { vm_id, .. }
            | Self::NewPeriod { vm_id, .. }
            | Self::SessionBusy { vm_id, .. }
            | Self::Backup { vm_id, .. }
            | Self::RestoreBackup { vm_id, .. } => vm_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    pub vcpu: u32,
    pub ram_mb: u64,
    pub disk_gb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VmSummary {
    pub vm_id: String,
    pub state: VmState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HostToServer {
    Hello {
        host_id: String,
        protocol: u32,
        version: String,
        public_key: String,
        /// 32 fresh random bytes (64 lowercase hex) per connection: every
        /// server frame on this connection signs over it.
        nonce: String,
        capacity: Capacity,
        vms: Vec<VmSummary>,
    },
    Result {
        cmd_id: String,
        ok: bool,
        error: Option<String>,
        state: Option<VmState>,
        /// A finished `backup`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backup: Option<BackupReport>,
    },
    Meters { reports: Vec<MeterReport> },
    /// Abuse actions the host took (miner watchdog, egress cap): the server
    /// writes one audit row each (#EXP-2367).
    Audit { events: Vec<AuditEvent> },
}

/// What goes on the wire: the payload as a string, a timestamp, and the
/// signature over `payload + "\n" + ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub payload: String,
    pub ts: u64,
    pub sig: String,
}

/// A server → host frame: the command as a string, the server's clock, a
/// strictly increasing sequence number, and the server key's signature over
/// `payload + "\n" + ts + "\n" + seq + "\n" + nonce`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerEnvelope {
    pub payload: String,
    pub ts: u64,
    pub seq: u64,
    pub sig: String,
}

/// What the server signs for one frame on the connection whose hello carried `nonce`.
pub fn server_signed_bytes(payload: &str, ts: u64, seq: u64, nonce: &str) -> Vec<u8> {
    format!("{payload}\n{ts}\n{seq}\n{nonce}").into_bytes()
}

/// A fresh connection nonce: 32 random bytes as 64 lowercase hex.
pub fn fresh_nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow!("no randomness for the connection nonce"))?;
    Ok(hex(&bytes))
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// One connection's check on incoming server frames: only frames signed by
/// the server key for this connection's nonce, within the clock skew, with a
/// sequence number above the last accepted one, become commands.
pub struct CommandGate {
    server_key: Vec<u8>,
    nonce: String,
    last_seq: u64,
}

impl CommandGate {
    /// `server_public_hex` = the raw ed25519 public key (64 hex); `nonce` =
    /// the one this connection's hello carries.
    pub fn new(server_public_hex: &str, nonce: String) -> Result<Self> {
        if !is_hex(server_public_hex, 64) {
            bail!("the server public key is not 64 hex");
        }
        Ok(Self { server_key: unhex(server_public_hex)?, nonce, last_seq: 0 })
    }

    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// Check one text frame; on success the sequence advances and the
    /// payload is the command.
    pub fn open(&mut self, text: &str, now_ms: u64) -> Result<ServerToHost> {
        let env: ServerEnvelope = serde_json::from_str(text).map_err(|e| anyhow!("not a signed server frame: {e}"))?;
        if !is_hex(&env.sig, 128) {
            bail!("the signature is not 128 hex");
        }
        let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &self.server_key);
        key.verify(&server_signed_bytes(&env.payload, env.ts, env.seq, &self.nonce), &unhex(&env.sig)?)
            .map_err(|_| anyhow!("bad server signature"))?;
        if now_ms.abs_diff(env.ts) > CLOCK_SKEW_MS {
            bail!("stale server frame (ts {}, now {now_ms})", env.ts);
        }
        if env.seq <= self.last_seq {
            bail!("replayed server frame (seq {} after {})", env.seq, self.last_seq);
        }
        self.last_seq = env.seq;
        serde_json::from_str(&env.payload).context("bad command")
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Result<Vec<u8>> {
    if s.len() % 2 != 0 {
        bail!("odd hex length");
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| anyhow!("hex: {e}"))).collect()
}

pub struct HostKey {
    pair: Ed25519KeyPair,
}

impl HostKey {
    /// Load the PKCS#8 key, or make one (0600) on first start.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if !path.exists() {
            let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| anyhow!("keygen failed"))?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            use std::os::unix::fs::OpenOptionsExt;
            use std::io::Write;
            std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(doc.as_ref())?;
        }
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let pair = Ed25519KeyPair::from_pkcs8(&bytes).map_err(|_| anyhow!("{} is not an ed25519 PKCS#8 key", path.display()))?;
        Ok(Self { pair })
    }

    pub fn public_hex(&self) -> String {
        hex(self.pair.public_key().as_ref())
    }

    pub fn seal(&self, msg: &HostToServer, ts: u64) -> Envelope {
        let payload = serde_json::to_string(msg).expect("serializes");
        let sig = self.pair.sign(format!("{payload}\n{ts}").as_bytes());
        Envelope { payload, ts, sig: hex(sig.as_ref()) }
    }
}

/// The server's check (package 5 mirrors it in TS).
pub fn verify(public_hex: &str, env: &Envelope) -> Result<()> {
    let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, unhex(public_hex)?);
    key.verify(format!("{}\n{}", env.payload, env.ts).as_bytes(), &unhex(&env.sig)?)
        .map_err(|_| anyhow!("bad host signature"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_signed_and_tamper_evident() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.key");
        let key = HostKey::load_or_create(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let again = HostKey::load_or_create(&path).unwrap();
        assert_eq!(key.public_hex(), again.public_hex(), "the key is kept");
        let env = key.seal(&HostToServer::Result { cmd_id: "c1".into(), ok: true, error: None, state: Some(VmState::Running), backup: None }, 42);
        assert_eq!(env.payload, r#"{"type":"result","cmdId":"c1","ok":true,"error":null,"state":"running"}"#);
        verify(&key.public_hex(), &env).unwrap();
        let mut bad = env.clone();
        bad.ts = 43;
        assert!(verify(&key.public_hex(), &bad).is_err());
    }

    #[test]
    fn server_commands_parse() {
        let c: ServerToHost = serde_json::from_str(
            r#"{"type":"resume","cmdId":"c9","vmId":"vm1","imageVersion":"2026.12.03","diskKey":"00ff"}"#,
        )
        .unwrap();
        assert_eq!(c.cmd_id(), "c9");
        let c: ServerToHost = serde_json::from_str(r#"{"type":"sessionBusy","cmdId":"c10","vmId":"vm1","busy":true}"#).unwrap();
        assert_eq!(c, ServerToHost::SessionBusy { cmd_id: "c10".into(), vm_id: "vm1".into(), busy: true });
        let audit = HostToServer::Audit {
            events: vec![AuditEvent { vm_id: "vm1".into(), at_ms: 5, kind: "miner".into(), action: "suspended".into(), detail: "load 10000‰ while throttled".into() }],
        };
        assert_eq!(
            serde_json::to_string(&audit).unwrap(),
            r#"{"type":"audit","events":[{"vmId":"vm1","atMs":5,"kind":"miner","action":"suspended","detail":"load 10000‰ while throttled"}]}"#
        );
        assert_eq!(unhex("00ff").unwrap(), vec![0, 255]);
        let b: ServerToHost = serde_json::from_str(r#"{"type":"backup","cmdId":"c10","vmId":"vm1","diskKey":"00ff"}"#).unwrap();
        assert!(b.in_background() && !c.in_background());
        let r: ServerToHost = serde_json::from_str(
            r#"{"type":"restoreBackup","cmdId":"c11","vmId":"vm1","tier":"s","imageVersion":"v1","deviceName":"Cloud S","diskKey":"00ff"}"#,
        )
        .unwrap();
        assert_eq!(r.cmd_id(), "c11");
    }

    fn server_key() -> Ed25519KeyPair {
        let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap()
    }

    const NOW: u64 = 1_800_000_000_000;
    const SUSPEND: &str = r#"{"type":"suspend","cmdId":"c1","vmId":"vm1"}"#;

    fn frame(key: &Ed25519KeyPair, payload: &str, ts: u64, seq: u64, nonce: &str) -> ServerEnvelope {
        let sig = key.sign(&server_signed_bytes(payload, ts, seq, nonce));
        ServerEnvelope { payload: payload.into(), ts, seq, sig: hex(sig.as_ref()) }
    }

    fn text(env: &ServerEnvelope) -> String {
        serde_json::to_string(env).unwrap()
    }

    fn gate(key: &Ed25519KeyPair, nonce: &str) -> CommandGate {
        CommandGate::new(&hex(key.public_key().as_ref()), nonce.into()).unwrap()
    }

    #[test]
    fn the_gate_accepts_a_signed_frame() {
        let key = server_key();
        let nonce = fresh_nonce().unwrap();
        assert!(nonce.len() == 64 && nonce.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert_ne!(nonce, fresh_nonce().unwrap(), "fresh per connection");
        let mut g = gate(&key, &nonce);
        let cmd = g.open(&text(&frame(&key, SUSPEND, NOW, 1, &nonce)), NOW + 1_000).unwrap();
        assert_eq!(cmd, ServerToHost::Suspend { cmd_id: "c1".into(), vm_id: "vm1".into() });
        // Gaps are fine; the sequence only has to rise.
        g.open(&text(&frame(&key, SUSPEND, NOW, 7, &nonce)), NOW).unwrap();
        // The envelope as the server writes it.
        let wire = format!(r#"{{"payload":{},"ts":{NOW},"seq":8,"sig":"{}"}}"#, serde_json::to_string(SUSPEND).unwrap(), frame(&key, SUSPEND, NOW, 8, &nonce).sig);
        g.open(&wire, NOW).unwrap();
    }

    #[test]
    fn the_gate_refuses_unsigned_and_badly_signed_frames() {
        let key = server_key();
        let nonce = fresh_nonce().unwrap();
        let mut g = gate(&key, &nonce);
        assert!(g.open(SUSPEND, NOW).is_err(), "plain unsigned command");
        let other = server_key();
        assert!(g.open(&text(&frame(&other, SUSPEND, NOW, 1, &nonce)), NOW).is_err(), "wrong key");
        let mut tampered = frame(&key, SUSPEND, NOW, 1, &nonce);
        tampered.payload = r#"{"type":"delete","cmdId":"c1","vmId":"vm1"}"#.into();
        assert!(g.open(&text(&tampered), NOW).is_err(), "tampered payload");
        let mut tampered = frame(&key, SUSPEND, NOW, 1, &nonce);
        tampered.ts += 1;
        assert!(g.open(&text(&tampered), NOW).is_err(), "tampered ts");
        let mut tampered = frame(&key, SUSPEND, NOW, 1, &nonce);
        tampered.seq = 2;
        assert!(g.open(&text(&tampered), NOW).is_err(), "tampered seq");
        let mut tampered = frame(&key, SUSPEND, NOW, 1, &nonce);
        tampered.sig = "00".repeat(64);
        assert!(g.open(&text(&tampered), NOW).is_err(), "zero signature");
        let elsewhere = fresh_nonce().unwrap();
        assert!(g.open(&text(&frame(&key, SUSPEND, NOW, 1, &elsewhere)), NOW).is_err(), "another connection's nonce");
        // None of the refusals moved the sequence.
        g.open(&text(&frame(&key, SUSPEND, NOW, 1, &nonce)), NOW).unwrap();
    }

    #[test]
    fn the_gate_refuses_stale_frames() {
        let key = server_key();
        let nonce = fresh_nonce().unwrap();
        let mut g = gate(&key, &nonce);
        assert!(g.open(&text(&frame(&key, SUSPEND, NOW - CLOCK_SKEW_MS - 1, 1, &nonce)), NOW).is_err(), "past");
        assert!(g.open(&text(&frame(&key, SUSPEND, NOW + CLOCK_SKEW_MS + 1, 1, &nonce)), NOW).is_err(), "future");
        g.open(&text(&frame(&key, SUSPEND, NOW - CLOCK_SKEW_MS, 1, &nonce)), NOW).unwrap();
        g.open(&text(&frame(&key, SUSPEND, NOW + CLOCK_SKEW_MS, 2, &nonce)), NOW).unwrap();
    }

    #[test]
    fn the_gate_refuses_replays() {
        let key = server_key();
        let nonce = fresh_nonce().unwrap();
        let mut g = gate(&key, &nonce);
        assert!(g.open(&text(&frame(&key, SUSPEND, NOW, 0, &nonce)), NOW).is_err(), "seq starts at 1");
        let five = text(&frame(&key, SUSPEND, NOW, 5, &nonce));
        g.open(&five, NOW).unwrap();
        assert!(g.open(&five, NOW).is_err(), "the same frame twice");
        assert!(g.open(&text(&frame(&key, SUSPEND, NOW, 4, &nonce)), NOW).is_err(), "a lower seq");
        g.open(&text(&frame(&key, SUSPEND, NOW, 6, &nonce)), NOW).unwrap();
    }

    #[test]
    fn the_gate_needs_a_real_server_key() {
        assert!(CommandGate::new("11", "n".into()).is_err());
        assert!(CommandGate::new(&"zz".repeat(32), "n".into()).is_err());
        assert_eq!(CommandGate::new(&"11".repeat(32), "n".into()).unwrap().nonce(), "n");
    }

    #[test]
    fn hello_carries_the_nonce() {
        let hello = HostToServer::Hello {
            host_id: "h1".into(),
            protocol: PROTOCOL_VERSION,
            version: "0.1.0".into(),
            public_key: "aa".into(),
            nonce: "bb".into(),
            capacity: Capacity { vcpu: 1, ram_mb: 2, disk_gb: 3 },
            vms: vec![],
        };
        assert_eq!(
            serde_json::to_string(&hello).unwrap(),
            r#"{"type":"hello","hostId":"h1","protocol":2,"version":"0.1.0","publicKey":"aa","nonce":"bb","capacity":{"vcpu":1,"ramMb":2,"diskGb":3},"vms":[]}"#
        );
    }

    #[test]
    fn a_backup_result_carries_the_report() {
        let report = BackupReport { snapshot_id: "6e60".into(), at_ms: 5, data_added: 7, total_bytes: 9, keep: 7 };
        let msg = HostToServer::Result { cmd_id: "c1".into(), ok: true, error: None, state: Some(VmState::Suspended), backup: Some(report) };
        assert_eq!(
            serde_json::to_string(&msg).unwrap(),
            r#"{"type":"result","cmdId":"c1","ok":true,"error":null,"state":"suspended","backup":{"snapshotId":"6e60","atMs":5,"dataAdded":7,"totalBytes":9,"keep":7}}"#
        );
    }
}
