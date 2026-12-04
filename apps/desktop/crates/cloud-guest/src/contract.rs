//! The host ⇄ guest wire contract (#EXP-2364 defines it in
//! `crates/cloud-host/GUEST_CONTRACT.md`; this is the guest's copy, and
//! the tests below pin every literal so a drift on either side is a red
//! test, not a silent mismatch).
//!
//! - **MMDS** (Firecracker V2): `PUT /latest/api/token` with
//!   `X-metadata-token-ttl-seconds`, then `GET /exponential` with
//!   `X-metadata-token` and `Accept: application/json` →
//!   [`MmdsConfig`]. The host nulls `install_token` once the device
//!   registered: null = "already registered".
//! - **vsock**: the guest listens on CID any, port [`RESUME_PORT`]; after
//!   every snapshot restore the host connects and sends ONE line
//!   [`ResumeMessage::Resumed`]; the guest steps its clock, answers
//!   `{"type":"ack","v":1}` and makes the daemon reconnect at once.
//!   Unknown types are ignored (no answer).

use serde::Deserialize;

/// MMDS's link-local address (Firecracker's default `ipv4_address`).
pub const MMDS_ADDR: &str = "169.254.169.254:80";
/// The MMDS object path the host writes.
pub const MMDS_PATH: &str = "/exponential";
/// The MMDS V2 session token's lifetime we ask for (seconds).
pub const MMDS_TOKEN_TTL_SECS: u32 = 60;
/// The contract version the guest understands.
pub const CONTRACT_VERSION: u32 = 1;
/// The vsock port the guest listens on for the host's resume ping.
pub const RESUME_PORT: u32 = 5264;

/// `/exponential` in MMDS.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct MmdsConfig {
    pub v: u32,
    /// One-time `expi_…` token (15 min); `None` once the device registered.
    #[serde(default)]
    pub install_token: Option<String>,
    pub server_url: String,
    pub device_name: String,
    pub cloud_device_id: String,
    pub tier: String,
    pub image_version: String,
    /// The host's resolver: the only DNS the egress policy lets through.
    /// Absent = the gateway from `ip=` on the kernel cmdline.
    #[serde(default)]
    pub nameserver: Option<String>,
}

impl MmdsConfig {
    pub fn parse(body: &str) -> anyhow::Result<Self> {
        let config: Self = serde_json::from_str(body)?;
        anyhow::ensure!(
            config.v == CONTRACT_VERSION,
            "MMDS contract v{} (this guest speaks v{CONTRACT_VERSION})",
            config.v
        );
        anyhow::ensure!(!config.server_url.trim().is_empty(), "MMDS has no server_url");
        Ok(config)
    }

    /// The install token, blank = none.
    pub fn install_token(&self) -> Option<&str> {
        self.install_token.as_deref().map(str::trim).filter(|token| !token.is_empty())
    }

    /// What the guest keeps on disk (`/etc/exponential/cloud-guest.json`):
    /// everything but the token. The CLI reads this file to register as
    /// kind `cloud`.
    pub fn marker_json(&self) -> serde_json::Value {
        serde_json::json!({
            "v": self.v,
            "serverUrl": self.server_url,
            "deviceName": self.device_name,
            "cloudDeviceId": self.cloud_device_id,
            "tier": self.tier,
            "imageVersion": self.image_version,
        })
    }
}

/// One line from the host on the resume port.
#[derive(Debug, PartialEq, Eq)]
pub enum ResumeMessage {
    Resumed { host_unix_ms: u64 },
    /// An unknown type or version: ignored, no answer.
    Other,
}

#[derive(Deserialize)]
struct RawResume {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    v: u32,
    #[serde(default)]
    host_unix_ms: Option<u64>,
}

impl ResumeMessage {
    pub fn parse(line: &str) -> anyhow::Result<Self> {
        let raw: RawResume = serde_json::from_str(line.trim())?;
        Ok(match (raw.kind.as_str(), raw.v, raw.host_unix_ms) {
            ("resumed", CONTRACT_VERSION, Some(host_unix_ms)) => Self::Resumed { host_unix_ms },
            _ => Self::Other,
        })
    }
}

/// The guest's answer to [`ResumeMessage::Resumed`], newline included.
pub const ACK_LINE: &str = "{\"type\":\"ack\",\"v\":1}\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_literals_match_the_host_contract() {
        assert_eq!(MMDS_ADDR, "169.254.169.254:80");
        assert_eq!(MMDS_PATH, "/exponential");
        assert_eq!(RESUME_PORT, 5264);
        assert_eq!(ACK_LINE, "{\"type\":\"ack\",\"v\":1}\n");
    }

    fn sample(token: &str) -> String {
        format!(
            r#"{{"v":1,"install_token":{token},"server_url":"https://app.example","device_name":"Cloud S","cloud_device_id":"0b6f3c3e-5d1e-4a43-9a52-0e3d3f9f1a11","tier":"s","image_version":"2026.12.1","nameserver":"10.200.0.1"}}"#
        )
    }

    #[test]
    fn a_fresh_device_has_its_token() {
        let config = MmdsConfig::parse(&sample("\"expi_abc\"")).unwrap();
        assert_eq!(config.install_token(), Some("expi_abc"));
        assert_eq!(config.nameserver.as_deref(), Some("10.200.0.1"));
    }

    #[test]
    fn a_nulled_or_blank_token_means_registered() {
        assert_eq!(MmdsConfig::parse(&sample("null")).unwrap().install_token(), None);
        assert_eq!(MmdsConfig::parse(&sample("\"  \"")).unwrap().install_token(), None);
    }

    #[test]
    fn the_marker_never_carries_the_token() {
        let marker = MmdsConfig::parse(&sample("\"expi_secret\"")).unwrap().marker_json();
        assert!(!marker.to_string().contains("expi_secret"));
        assert_eq!(marker["cloudDeviceId"], "0b6f3c3e-5d1e-4a43-9a52-0e3d3f9f1a11");
    }

    #[test]
    fn another_contract_version_is_refused() {
        let body = sample("null").replacen("\"v\":1", "\"v\":2", 1);
        assert!(MmdsConfig::parse(&body).is_err());
    }

    #[test]
    fn resume_lines() {
        assert_eq!(
            ResumeMessage::parse("{\"type\":\"resumed\",\"v\":1,\"host_unix_ms\":1764792000123}\n").unwrap(),
            ResumeMessage::Resumed { host_unix_ms: 1_764_792_000_123 }
        );
        assert_eq!(ResumeMessage::parse("{\"type\":\"hello\",\"v\":1}").unwrap(), ResumeMessage::Other);
        assert_eq!(
            ResumeMessage::parse("{\"type\":\"resumed\",\"v\":2,\"host_unix_ms\":1}").unwrap(),
            ResumeMessage::Other
        );
        assert!(ResumeMessage::parse("not json").is_err());
    }
}
