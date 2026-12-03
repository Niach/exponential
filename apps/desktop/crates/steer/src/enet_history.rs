//! #EXP-2343 CROSS-DEVICE HISTORY over eNet (`sessions-history.json`
//! `fanout`; the frame is `steer-enet.json` `search` with `history`).
//! Transcripts travel device to device only: never the server, never the
//! sealed relay tunnel.
//!
//! * ASKER ([`EnetHistoryPeers`], the `coding::history_peers` carrier the
//!   install node sets): one `search {requestId, history}` per peer, its
//!   `search_result` routed back by `requestId` ([`take_answers`], ahead of
//!   any viewer subscription).
//! * HOLDER ([`receive`], from `enet.rs`): an envelope of history asks is
//!   answered off this device's history index (`coding::history_peers::serve`)
//!   to the asker alone, never through a live room or STORED REPLAY.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use coding::history_peers::{fanout, HistoryPeers, Install, Peer};
use enet_core::{EndpointId, Node};
use serde_json::{json, Value};

use crate::enet::InstallNode;
use crate::enet_steer::{envelope_overhead, parse_envelope, send_envelope, CHAT_MAX_BYTES};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A viewer → device frame that is a history ask.
pub fn is_ask(frame: &Value) -> bool {
    frame.get("t").and_then(Value::as_str) == Some("search") && frame.get("history").is_some_and(Value::is_object)
}

// ---------------------------------------------------------------------------
// Asker
// ---------------------------------------------------------------------------

type Pending = HashMap<String, flume::Sender<Value>>;

fn pending() -> &'static Mutex<Pending> {
    static PENDING: OnceLock<Mutex<Pending>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

/// The viewer half's router: takes the `search_result`s that answer a
/// pending history ask out of `frames` (they never reach a viewer).
pub(crate) fn take_answers(frames: &mut Vec<Value>) {
    let mut pending = lock(pending());
    if pending.is_empty() {
        return;
    }
    frames.retain(|frame| {
        if frame.get("t").and_then(Value::as_str) != Some("search_result") {
            return true;
        }
        let Some(id) = frame.get("requestId").and_then(Value::as_str) else { return true };
        match pending.remove(id) {
            // A build without history answers a plain search: Null, unreached.
            Some(tx) => {
                let _ = tx.send(frame.get("history").cloned().unwrap_or(Value::Null));
                false
            }
            None => true,
        }
    });
}

/// One ask to `peer`: its `history` answer, None when none came in time.
async fn ask_one(node: &Node, peer: &str, session_id: &str, body: Value, timeout: Duration) -> Option<Value> {
    let endpoint = crate::enet::parse_endpoint(peer)?;
    let request_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = flume::bounded(1);
    lock(pending()).insert(request_id.clone(), tx);
    let frame = json!({ "t": "search", "requestId": request_id, "history": body }).to_string();
    let got = tokio::time::timeout(timeout, async {
        send_envelope(node, endpoint, session_id, &[frame]).await.ok()?;
        rx.recv_async().await.ok()
    })
    .await
    .ok()
    .flatten();
    lock(pending()).remove(&request_id);
    got.filter(|answer| !answer.is_null())
}

/// The carrier the gateway asks through: this install's node.
pub struct EnetHistoryPeers {
    install: InstallNode,
    runtime: tokio::runtime::Handle,
}

impl EnetHistoryPeers {
    pub fn new(install: InstallNode, runtime: tokio::runtime::Handle) -> Self {
        Self { install, runtime }
    }
}

impl HistoryPeers for EnetHistoryPeers {
    fn user_id(&self) -> String {
        self.install.user_id().to_string()
    }

    fn own_device_id(&self) -> Option<String> {
        self.install.device_id()
    }

    fn self_endpoint(&self) -> Option<String> {
        self.install.node().map(|node| crate::enet::endpoint_hex(&node.endpoint_id()))
    }

    fn installs(&self) -> Vec<Install> {
        self.install
            .installs()
            .into_iter()
            .map(|entry| Install {
                endpoint_id: entry.endpoint_id,
                user_id: entry.user_id,
                kind: entry.kind,
                device_id: entry.device_id,
                last_seen_at: entry.last_seen_at,
            })
            .collect()
    }

    fn ask(&self, session_id: &str, asks: Vec<(Peer, Value)>, timeout: Duration) -> Vec<Option<Value>> {
        let mut out = vec![None; asks.len()];
        let Some(node) = self.install.node() else { return out };
        let (tx, rx) = flume::unbounded();
        for (index, (peer, body)) in asks.into_iter().enumerate() {
            let (node, tx, session_id) = (Arc::clone(&node), tx.clone(), session_id.to_string());
            self.runtime.spawn(async move {
                let got = ask_one(&node, &peer.endpoint_id, &session_id, body, timeout).await;
                let _ = tx.send((index, got));
            });
        }
        drop(tx);
        // The gateway's thread waits; the asks run on the steer runtime.
        let deadline = Instant::now() + timeout + Duration::from_millis(250);
        while let Ok((index, got)) = rx.recv_deadline(deadline) {
            out[index] = got;
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Holder
// ---------------------------------------------------------------------------

/// Who asks, as the holder sees it: whether the endpoint is an install of
/// this install's own user, and the steer access rule per session (None =
/// no synced row here).
pub struct Asker {
    pub is_owner: bool,
    pub allowed: Box<dyn Fn(&str) -> Option<bool> + Send>,
}

/// One chat message from `from`: when it is an envelope of history asks
/// only, each is answered (`asker` is built only then) and true is
/// returned; anything else is left to `enet_steer`.
pub fn receive(node: &Arc<Node>, from: EndpointId, body: &[u8], asker: impl FnOnce() -> Asker) -> bool {
    let Some(envelope) = parse_envelope(body) else { return false };
    if !envelope.frames.iter().all(is_ask) {
        return false;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        log::debug!("enet history: an ask outside the node's runtime; dropped");
        return true;
    };
    let asker = asker();
    let node = Arc::clone(node);
    let session_id = envelope.session_id;
    let frames = envelope.frames;
    runtime.clone().spawn(async move {
        let answered = runtime
            .spawn_blocking(move || {
                frames
                    .iter()
                    .map(|frame| {
                        let request_id = frame.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
                        let history = coding::history_peers::serve(&frame["history"], asker.is_owner, &*asker.allowed);
                        result_frame(&request_id, history)
                    })
                    .collect::<Vec<String>>()
            })
            .await;
        let Ok(answered) = answered else { return };
        let overhead = envelope_overhead(&session_id);
        for frame in answered {
            let frame = if overhead + frame.len() > CHAT_MAX_BYTES {
                let request_id = serde_json::from_str::<Value>(&frame)
                    .ok()
                    .and_then(|v| v.get("requestId").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                result_frame(&request_id, json!({ "error": fanout::TOO_LARGE_ERROR }))
            } else {
                frame
            };
            if let Err(err) = send_envelope(&node, from, &session_id, &[frame]).await {
                log::debug!("enet history: answer to {} failed: {err}", crate::enet::endpoint_hex(&from));
            }
        }
    });
    true
}

/// The `search_result` carrying one history answer.
fn result_frame(request_id: &str, history: Value) -> String {
    json!({ "t": "search_result", "requestId": request_id, "hits": [], "done": true, "scannedToSeq": 0, "history": history })
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_search_with_history_is_an_ask() {
        assert!(is_ask(&json!({ "t": "search", "requestId": "r", "history": { "phase": "reach", "args": {} } })));
        assert!(!is_ask(&json!({ "t": "search", "requestId": "r", "query": "x", "limit": 5 })));
        assert!(!is_ask(&json!({ "t": "history_page", "requestId": "r", "history": {} })));
    }

    #[test]
    fn answers_are_routed_by_request_id_and_a_plain_result_reads_unreached() {
        let (tx, rx) = flume::bounded(1);
        lock(pending()).insert("h-1".into(), tx);
        let (old_tx, old_rx) = flume::bounded(1);
        lock(pending()).insert("h-2".into(), old_tx);
        let mut frames = vec![
            json!({ "t": "search_result", "requestId": "h-1", "hits": [], "done": true, "scannedToSeq": 0, "history": { "reach": ["s1"] } }),
            json!({ "t": "search_result", "requestId": "h-2", "hits": [], "done": true, "scannedToSeq": 0 }),
            json!({ "t": "search_result", "requestId": "viewer", "hits": [], "done": true, "scannedToSeq": 0 }),
        ];
        take_answers(&mut frames);
        assert_eq!(frames.len(), 1, "a viewer's own result still reaches it");
        assert_eq!(rx.try_recv().unwrap(), json!({ "reach": ["s1"] }));
        assert_eq!(old_rx.try_recv().unwrap(), Value::Null);
    }

    #[test]
    fn an_answer_frame_keeps_the_search_result_shape() {
        let frame: Value = serde_json::from_str(&result_frame("r", json!({ "error": "x" }))).unwrap();
        assert_eq!(frame["t"], "search_result");
        assert_eq!(frame["done"], true);
        assert_eq!(frame["hits"], json!([]));
        assert_eq!(frame["history"]["error"], "x");
    }
}
