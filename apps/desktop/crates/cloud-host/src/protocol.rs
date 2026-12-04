//! Host ↔ apps/web: the host dials OUT over WebSocket and signs every frame
//! with its ed25519 host key (`cloud_hosts.public_key`). A STUB until
//! package 5 (#EXP-2289 scheduler + host protocol) lands the server half and
//! pins the frames in a fixture; until then this is the shape it starts from.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};

use crate::abuse::AuditEvent;
use crate::backup::BackupReport;
use crate::tier::Tier;
use crate::vm::{MeterReport, VmState};

pub const PROTOCOL_VERSION: u32 = 1;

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
    /// Long transfers run beside the command loop: one VM's backup never
    /// holds up another VM's wake.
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
    Hello { host_id: String, protocol: u32, version: String, public_key: String, capacity: Capacity, vms: Vec<VmSummary> },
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
