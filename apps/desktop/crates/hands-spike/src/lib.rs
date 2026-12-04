//! #EXP-2373 phase 0 spike (throwaway). The wire: ALPN `exp/enet/mcp/1`, one
//! QUIC bidi stream per JSON-RPC request: the request JSON, FIN; the
//! response JSON, FIN. Notifications are not forwarded (the spike's tools
//! never stream progress).

use std::{path::Path, str::FromStr, time::Duration};

use enet_core::{EndpointId, Identity, NetConfig, Node, Ticket};
use iroh::endpoint::Connection;

pub const MCP_ALPN: &[u8] = b"exp/enet/mcp/1";
/// Largest request or response (a screenshot is ~100 KB).
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// The head's (or the hands') key, kept in a file so the endpoint id is stable.
pub fn load_identity(path: &Path) -> Identity {
    if let Ok(hex) = std::fs::read_to_string(path) {
        let bytes = data_encoding::HEXLOWER.decode(hex.trim().as_bytes()).expect("key file: hex");
        return Identity::from_slice(&bytes).expect("key file: 32 bytes");
    }
    let id = Identity::generate();
    std::fs::write(path, data_encoding::HEXLOWER.encode(&id.to_bytes())).expect("write key file");
    id
}

pub fn read_ticket(arg: &str) -> Ticket {
    let text = if Path::new(arg).exists() { std::fs::read_to_string(arg).expect("ticket file") } else { arg.to_string() };
    Ticket::from_str(text.trim()).expect("ticket")
}

pub fn ticket_peer(ticket: &Ticket) -> EndpointId {
    ticket.to_addr().id
}

pub fn head_config(relay_only: bool) -> NetConfig {
    NetConfig { relay_only, ..NetConfig::default() }
}

pub async fn dial(node: &Node, peer: EndpointId) -> Result<Connection, String> {
    tokio::time::timeout(Duration::from_secs(15), node.endpoint().connect(peer, MCP_ALPN))
        .await
        .map_err(|_| "hands_offline: dial timed out after 15 s".to_string())?
        .map_err(|e| format!("hands_offline: {e}"))
}

/// One request on its own stream; the raw response bytes.
pub async fn round_trip(conn: &Connection, request: &[u8]) -> Result<Vec<u8>, String> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| format!("hands_offline: {e}"))?;
    send.write_all(request).await.map_err(|e| format!("hands_offline: {e}"))?;
    send.finish().map_err(|e| format!("hands_offline: {e}"))?;
    recv.read_to_end(MAX_FRAME).await.map_err(|e| format!("hands_offline: {e}"))
}

pub fn path_name(node: &Node, peer: &EndpointId) -> &'static str {
    node.path_kind(peer).map(|p| p.as_str()).unwrap_or("none")
}
