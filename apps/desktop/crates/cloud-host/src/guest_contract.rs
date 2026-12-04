//! The guest-facing contract between the host daemon (#EXP-2364) and the
//! cloud image (#EXP-2365). ONE place: the image's first-boot login, its
//! overlay init and its resume listener read these exact values, and
//! `GUEST_CONTRACT.md` (next to this crate's Cargo.toml) says the same in
//! prose. A change here is a change to both packages.

use serde::{Deserialize, Serialize};

use crate::tier::Tier;

/// Version of this contract; the MMDS document and every vsock message carry it.
pub const CONTRACT_VERSION: u32 = 1;

/// MMDS: Firecracker's metadata service, version 2 (session tokens):
/// `PUT http://169.254.169.254/latest/api/token` with
/// `X-metadata-token-ttl-seconds`, then `GET http://169.254.169.254/exponential`
/// with `X-metadata-token` and `Accept: application/json`.
pub const MMDS_IPV4: &str = "169.254.169.254";
pub const MMDS_VERSION: &str = "V2";
/// The top-level MMDS key the document lives under.
pub const MMDS_KEY: &str = "exponential";

/// vsock: the guest's context id, and the port the guest daemon LISTENS on.
/// After every snapshot restore the host connects (Firecracker's
/// host-initiated `CONNECT <port>\n` on the VM's vsock socket) and sends one
/// [`VsockMessage::Resumed`] line; the guest steps its clock, answers
/// [`VsockMessage::Ack`] and reconnects its server WebSocket at once.
pub const GUEST_CID: u32 = 3;
pub const RESUME_VSOCK_PORT: u32 = 5264;
/// How long the host waits for the ack (none = logged, not fatal).
pub const RESUME_ACK_TIMEOUT_MS: u64 = 5_000;

/// Drives: `vda` = the read-only base image (`root=/dev/vda ro`), `vdb` = the
/// per-user overlay, plain ext4 as the guest sees it (the host decrypts LUKS
/// and runs mkfs on create with this label). The image's overlay init mounts
/// vdb at /overlay, overlays `/` with `/overlay/{upper,work}` and execs
/// `/sbin/init`, so an image update keeps the user's files.
pub const OVERLAY_LABEL: &str = "exp-overlay";
pub const OVERLAY_INIT: &str = "/sbin/exp-overlay-init";

/// The guest's side of the tap link (the same in every VM's netns).
pub const GUEST_IP: &str = "172.16.0.2";
pub const GATEWAY_IP: &str = "172.16.0.1";
pub const GUEST_NETMASK: &str = "255.255.255.252";
pub const GUEST_MAC: &str = "06:00:ac:10:00:02";

/// The document under [`MMDS_KEY`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MmdsDocument {
    pub v: u32,
    /// One-time `expi_` install token (15 minutes). The host sets it to
    /// `null` once the device registered: `null` = already registered.
    pub install_token: Option<String>,
    pub server_url: String,
    pub device_name: String,
    pub cloud_device_id: String,
    pub tier: Tier,
    pub image_version: String,
    /// The only DNS server the egress policy lets through.
    pub nameserver: String,
}

impl MmdsDocument {
    /// The whole MMDS tree (`PUT /mmds` body).
    pub fn tree(&self) -> serde_json::Value {
        serde_json::json!({ (MMDS_KEY): self })
    }

    /// The `PATCH /mmds` body that burns the install token.
    pub fn clear_install_token_patch() -> serde_json::Value {
        serde_json::json!({ (MMDS_KEY): { "install_token": null } })
    }
}

/// One JSON line each way on the resume connection. Unknown types are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum VsockMessage {
    Resumed { v: u32, host_unix_ms: u64 },
    Ack { v: u32 },
}

impl VsockMessage {
    pub fn line(&self) -> String {
        let mut s = serde_json::to_string(self).expect("vsock message serializes");
        s.push('\n');
        s
    }
}

/// The kernel command line for a normal boot. `init` is overridable for tests.
pub fn boot_args(init: &str) -> String {
    format!(
        "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init={init} ip={GUEST_IP}::{GATEWAY_IP}:{GUEST_NETMASK}::eth0:off"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> MmdsDocument {
        MmdsDocument {
            v: CONTRACT_VERSION,
            install_token: Some("expi_abc".into()),
            server_url: "https://exponential.example".into(),
            device_name: "Cloud S".into(),
            cloud_device_id: "0b6c5f0e-1f8a-4a52-9d0a-3f0c2b7f9e11".into(),
            tier: Tier::S,
            image_version: "2026.12.03".into(),
            nameserver: "10.199.0.1".into(),
        }
    }

    #[test]
    fn mmds_tree_is_keyed_and_spelled_as_documented() {
        let tree = doc().tree();
        assert_eq!(
            tree,
            serde_json::json!({"exponential": {
                "v": 1,
                "install_token": "expi_abc",
                "server_url": "https://exponential.example",
                "device_name": "Cloud S",
                "cloud_device_id": "0b6c5f0e-1f8a-4a52-9d0a-3f0c2b7f9e11",
                "tier": "s",
                "image_version": "2026.12.03",
                "nameserver": "10.199.0.1"
            }})
        );
        assert_eq!(
            MmdsDocument::clear_install_token_patch(),
            serde_json::json!({"exponential": {"install_token": null}})
        );
    }

    #[test]
    fn vsock_lines_match_the_guest() {
        assert_eq!(
            VsockMessage::Resumed { v: 1, host_unix_ms: 1764786000000 }.line(),
            "{\"type\":\"resumed\",\"v\":1,\"host_unix_ms\":1764786000000}\n"
        );
        let ack: VsockMessage = serde_json::from_str("{\"type\":\"ack\",\"v\":1}").unwrap();
        assert_eq!(ack, VsockMessage::Ack { v: 1 });
    }

    #[test]
    fn boot_args_name_both_drives_and_the_static_ip() {
        assert_eq!(
            boot_args(OVERLAY_INIT),
            "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro init=/sbin/exp-overlay-init ip=172.16.0.2::172.16.0.1:255.255.255.252::eth0:off"
        );
    }
}
