//! The live feed to the phone (#ARC-6 "RunSink"), steer-style: every frame
//! carries a sequence number, the last [`KEPT`] are kept, and a phone that
//! subscribes with the last `seq` it saw gets what it missed, then
//! everything new. Frames are JSON (the turn's state, the transcript, the
//! reply, needs-you asks and eagent's `ActivityEvent`s), so the app shows
//! what the agent does while the ARC shows only its words.
//!
//! On eNet chat a feed message is [`MAGIC`] ‖ JSON (relay envelopes are
//! CBOR maps, pairing messages start with tags 1–4, so neither is taken for
//! one). Phone → endpoint: `{"t":"subscribe","since":n}` | `{"t":"unsubscribe"}`.
//! Endpoint → phone: `{"seq":n,"at":ms,"t":…}`. Nothing is sent to a phone
//! that never subscribed.

use std::collections::{BTreeSet, VecDeque};

use serde_json::{json, Value};

/// The prefix of a feed message on eNet chat.
pub const MAGIC: &[u8] = b"AF1";
/// Frames kept for catch-up.
pub const KEPT: usize = 256;

/// A phone's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Subscribe { since: u64 },
    Unsubscribe,
}

/// Whether a chat message is a feed message.
pub fn is_feed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn decode_request(bytes: &[u8]) -> Option<Request> {
    let v: Value = serde_json::from_slice(bytes.strip_prefix(MAGIC)?).ok()?;
    match v.get("t")?.as_str()? {
        "subscribe" => Some(Request::Subscribe {
            since: v.get("since").and_then(Value::as_u64).unwrap_or(0),
        }),
        "unsubscribe" => Some(Request::Unsubscribe),
        _ => None,
    }
}

pub fn encode(frame: &Value) -> Vec<u8> {
    [MAGIC, &serde_json::to_vec(frame).unwrap_or_default()].concat()
}

#[derive(Default)]
pub struct Publisher {
    seq: u64,
    ring: VecDeque<Value>,
    subscribers: BTreeSet<String>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Publisher {
    /// Publishes `{t, …fields}`; returns (peer, message) for each subscriber.
    pub fn publish(&mut self, t: &str, fields: Value) -> Vec<(String, Vec<u8>)> {
        self.seq += 1;
        let mut frame = json!({ "seq": self.seq, "at": now_ms(), "t": t });
        if let (Some(f), Value::Object(extra)) = (frame.as_object_mut(), fields) {
            for (k, v) in extra {
                f.entry(k).or_insert(v);
            }
        }
        let bytes = encode(&frame);
        self.ring.push_back(frame);
        while self.ring.len() > KEPT {
            self.ring.pop_front();
        }
        self.subscribers.iter().map(|p| (p.clone(), bytes.clone())).collect()
    }

    /// A phone's request; returns the catch-up for a subscribe.
    pub fn request(&mut self, peer: &str, req: Request) -> Vec<Vec<u8>> {
        match req {
            Request::Unsubscribe => {
                self.subscribers.remove(peer);
                vec![]
            }
            Request::Subscribe { since } => {
                self.subscribers.insert(peer.to_string());
                self.ring
                    .iter()
                    .filter(|f| f["seq"].as_u64().is_some_and(|s| s > since))
                    .map(encode)
                    .collect()
            }
        }
    }

    /// A phone went away.
    pub fn drop_peer(&mut self, peer: &str) {
        self.subscribers.remove(peer);
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catch_up_then_live() {
        let mut p = Publisher::default();
        assert!(p.publish("state", json!({"s": "idle"})).is_empty(), "nobody subscribed");
        p.publish("reply", json!({"turn": 1, "text": "hi"}));
        let req = decode_request(&encode(&json!({"t": "subscribe", "since": 1}))).unwrap();
        let catch_up = p.request("phone", req);
        assert_eq!(catch_up.len(), 1);
        let f: Value = serde_json::from_slice(&catch_up[0][MAGIC.len()..]).unwrap();
        assert_eq!(
            (f["seq"].as_u64(), f["t"].as_str(), f["text"].as_str()),
            (Some(2), Some("reply"), Some("hi"))
        );
        assert_eq!(p.publish("state", json!({"s": "thinking"})).len(), 1);
        p.request("phone", Request::Unsubscribe);
        assert!(p.publish("state", json!({"s": "idle"})).is_empty());
        assert!(!is_feed(&[0xa3, 1]));
    }
}
