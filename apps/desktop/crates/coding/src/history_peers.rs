//! #EXP-2343 CROSS-DEVICE HISTORY (`sessions-history.json` `fanout`): the
//! seam between the MCP gateway (here, in `coding`) and the eNet node that
//! reaches the owner's other devices (`steer::enet_history`, which sets the
//! [`HistoryPeers`] carrier at node start). Both halves of one ask:
//!
//! * the ASKER ([`ask_all`]): one history frame body per peer, in parallel,
//!   each answered or silent within [`fanout::FANOUT_TIMEOUT_MS`];
//! * the HOLDER ([`serve`]): one peer's ask answered off this device's
//!   history index, over the sessions [`fanout::holder_kept`] admits.
//!
//! Transcripts only ever travel device to device: nothing here reaches the
//! server. Without an index on this host there is no fan-out at all (the
//! `historyIndex` switch runs the tailer that notes the index).

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub use history_index::fanout;
use history_index::history;
pub use history_index::fanout::{Install, Peer};
use serde_json::{json, Value};

/// What the gateway needs from this install's eNet node.
pub trait HistoryPeers: Send + Sync {
    /// This install's user.
    fn user_id(&self) -> String;
    /// This machine's `devices.device_id`, when it has one.
    fn own_device_id(&self) -> Option<String>;
    /// This install's endpoint (hex), once the node is up.
    fn self_endpoint(&self) -> Option<String>;
    /// The installs on the last allowlist.
    fn installs(&self) -> Vec<Install>;
    /// Sends each `(peer, history body)` as one `search` frame of
    /// `session_id`'s envelope and waits at most `timeout` for every
    /// `search_result`: per ask, its `history` object, or None.
    fn ask(&self, session_id: &str, asks: Vec<(Peer, Value)>, timeout: Duration) -> Vec<Option<Value>>;
}

fn slot() -> &'static Mutex<Option<Arc<dyn HistoryPeers>>> {
    static SLOT: OnceLock<Mutex<Option<Arc<dyn HistoryPeers>>>> = OnceLock::new();
    SLOT.get_or_init(Default::default)
}

/// Sets (or, with None, clears at sign-out) this process's carrier.
pub fn set(carrier: Option<Arc<dyn HistoryPeers>>) {
    *slot().lock().unwrap_or_else(|p| p.into_inner()) = carrier;
}

/// The carrier, when this process runs an eNet node.
pub fn carrier() -> Option<Arc<dyn HistoryPeers>> {
    slot().lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// PEERS for `device` (the agent's argument), with this machine's id.
pub fn peers(carrier: &dyn HistoryPeers, device: Option<&str>) -> (Option<String>, Vec<Peer>) {
    let own = carrier.own_device_id();
    let Some(self_endpoint) = carrier.self_endpoint() else { return (own, Vec::new()) };
    let found = fanout::peers(&carrier.installs(), &carrier.user_id(), own.as_deref(), &self_endpoint, device);
    (own, found)
}

/// One ask per peer, in parallel, through the carrier.
pub fn ask_all(carrier: &dyn HistoryPeers, session_id: &str, asks: Vec<(Peer, Value)>) -> Vec<Option<Value>> {
    if asks.is_empty() {
        return Vec::new();
    }
    let session_id = if session_id.is_empty() { "history" } else { session_id };
    let n = asks.len();
    let mut got = carrier.ask(session_id, asks, Duration::from_millis(fanout::FANOUT_TIMEOUT_MS));
    got.resize(n, None);
    got
}

/// The `history` body of a reach ask.
pub fn reach_ask(args: &Value) -> Value {
    json!({ "phase": "reach", "args": args })
}

/// The `history` body of an answer ask over `kept`.
pub fn answer_ask(args: &Value, kept: &[String]) -> Value {
    json!({ "phase": "answer", "args": args, "kept": kept })
}

/// HOLDER: one peer's `history` body answered off this device's index.
/// `asker_is_owner` = the asking install is this install's own user's;
/// `allowed(session)` = the steer access rule over its synced row (None =
/// no row here). Returns `{reach}`, `{answer}` or `{error}`.
pub fn serve(ask: &Value, asker_is_owner: bool, allowed: &dyn Fn(&str) -> Option<bool>) -> Value {
    serve_at(history::shared_index().as_deref(), ask, asker_is_owner, allowed)
}

/// [`serve`] off the index at `path` (None = this host keeps none).
pub fn serve_at(path: Option<&Path>, ask: &Value, asker_is_owner: bool, allowed: &dyn Fn(&str) -> Option<bool>) -> Value {
    match serve_inner(path, ask, asker_is_owner, allowed) {
        Ok(out) => out,
        Err(error) => json!({ "error": error }),
    }
}

fn serve_inner(path: Option<&Path>, ask: &Value, asker_is_owner: bool, allowed: &dyn Fn(&str) -> Option<bool>) -> Result<Value, String> {
    if !asker_is_owner {
        return Err(fanout::REFUSED_ERROR.to_string());
    }
    let args = ask.get("args").cloned().unwrap_or_else(|| json!({}));
    let parsed = history::parse(&args)?;
    let path = path.ok_or_else(|| history::NO_INDEX.to_string())?;
    let mut conn = history::open_read_only(&path).map_err(|err| format!("history: the index could not be opened ({err})."))?;
    match ask.get("phase").and_then(Value::as_str) {
        Some("reach") => {
            let reach = history::reach(&conn, &parsed)?;
            Ok(json!({ "reach": fanout::holder_kept(true, &reach, allowed)? }))
        }
        Some("answer") => {
            let asked: Vec<String> = ask
                .get("kept")
                .and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            let kept = fanout::holder_kept(true, &asked, allowed)?;
            // No server hits travel: the asker merges the server's once.
            let server = json!({ "mode": parsed.mode.as_str(), "hits": [], "more": false, "reach": kept });
            Ok(json!({ "answer": history::answer(&mut conn, &parsed, &server)? }))
        }
        _ => Err("history: unknown phase.".to_string()),
    }
}
