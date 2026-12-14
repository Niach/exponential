//! #EXP-2343 CROSS-DEVICE HISTORY (`sessions-history.json` `fanout`, whose
//! `$comment` is the spec): the pure rules of the gateway's fan-out to the
//! owner's other devices over eNet. Which installs are asked ([`peers`]),
//! the `reach` sent up ([`union_reach`]), how the answers merge
//! ([`merge`]) and what a holder keeps of the sessions it is asked about
//! ([`holder_kept`]). The carrier lives in `steer::enet_history`, the round
//! trip in `coding::mcp_gateway`.

use std::cmp::Ordering;

use serde_json::{json, Map, Value};

use crate::history::{Mode, REACH_MAX, SEARCH_LIMIT, SEARCH_LIMIT_MAX};

/// At most this many other devices are asked.
pub const FANOUT_DEVICES_MAX: usize = 8;
/// A peer that has not answered a phase by then is unreached.
pub const FANOUT_TIMEOUT_MS: u64 = 4000;
/// A remote read or query whose device did not answer (`{device}`).
pub const UNREACHED_ERROR: &str =
    "history: the device {device} did not answer (offline, or its build has no cross-device history).";
/// A holder asked by anyone but its own user's installs.
pub const REFUSED_ERROR: &str = "history: only the owner's own devices may ask this device.";
/// A holder's answer over the chat cap.
pub const TOO_LARGE_ERROR: &str = "history: the answer is too large to send across devices; narrow the query or lower limit.";

/// The install kinds that keep a history index (phones and the web never).
const INDEX_KINDS: [&str; 3] = ["desktop", "daemon", "space"];

/// One install on the allowlist, as the fan-out sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub endpoint_id: String,
    pub user_id: String,
    pub kind: String,
    pub device_id: Option<String>,
    pub last_seen_at: Option<String>,
}

/// One device to ask: the install that answers for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub endpoint_id: String,
    pub device_id: String,
}

/// PEERS: the owner's other index-keeping devices, one install each,
/// newest first, at most [`FANOUT_DEVICES_MAX`]; `device` = only that one.
pub fn peers(installs: &[Install], user_id: &str, own_device_id: Option<&str>, self_endpoint: &str, device: Option<&str>) -> Vec<Peer> {
    let mut picked: Vec<&Install> = Vec::new();
    for install in installs {
        let Some(device_id) = install.device_id.as_deref() else { continue };
        if install.user_id != user_id
            || !INDEX_KINDS.contains(&install.kind.as_str())
            || install.endpoint_id == self_endpoint
            || Some(device_id) == own_device_id
            || device.is_some_and(|wanted| wanted != device_id)
        {
            continue;
        }
        match picked.iter_mut().find(|p| p.device_id.as_deref() == Some(device_id)) {
            Some(slot) => {
                if newer(install, slot) == Ordering::Less {
                    *slot = install;
                }
            }
            None => picked.push(install),
        }
    }
    picked.sort_by(|a, b| newer(a, b));
    picked
        .into_iter()
        .take(FANOUT_DEVICES_MAX)
        .map(|i| Peer { endpoint_id: i.endpoint_id.clone(), device_id: i.device_id.clone().unwrap_or_default() })
        .collect()
}

/// Newest `lastSeenAt` first (null = oldest), ties by endpoint ascending.
fn newer(a: &Install, b: &Install) -> Ordering {
    match (&a.last_seen_at, &b.last_seen_at) {
        (Some(x), Some(y)) => y.cmp(x),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.endpoint_id.cmp(&b.endpoint_id))
}

/// The `reach` sent up: this device's, then each peer's new sessions in
/// peer order, at most `max` ([`REACH_MAX`]).
pub fn union_reach(local: &[String], peers: &[Vec<String>], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in local.iter().chain(peers.iter().flatten()) {
        if out.len() >= max {
            break;
        }
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

/// [`union_reach`] at [`REACH_MAX`].
pub fn reach_of(local: &[String], peers: &[Vec<String>]) -> Vec<String> {
    union_reach(local, peers, REACH_MAX)
}

/// What one peer said in the answer phase.
#[derive(Clone, Debug, PartialEq)]
pub enum PeerAnswer {
    Answer(Value),
    Error(String),
    /// No answer in time.
    Silent,
}

/// The error a remote read or query fails with when `device` was silent.
pub fn unreached_error(device: &str) -> String {
    UNREACHED_ERROR.replace("{device}", device)
}

fn hit_at(hit: &Value) -> Option<&str> {
    hit.get("at").and_then(Value::as_str)
}

fn hit_device(hit: &Value) -> Option<&str> {
    hit.get("device").and_then(Value::as_str)
}

fn hit_ref(hit: &Value) -> &str {
    hit.get("ref").and_then(Value::as_str).unwrap_or_default()
}

/// Newest `at` first (null last), then no device, then device ascending,
/// then ref ascending.
fn hit_order(a: &Value, b: &Value) -> Ordering {
    let at = match (hit_at(a), hit_at(b)) {
        (Some(x), Some(y)) => y.cmp(x),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    let device = match (hit_device(a), hit_device(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => x.cmp(y),
    };
    at.then(device).then_with(|| hit_ref(a).cmp(hit_ref(b)))
}

fn is_transcript(hit: &Value) -> bool {
    hit.get("source").and_then(Value::as_str) == Some("transcript")
}

/// MERGE: `local` = this device's answer (None for a remote read/query),
/// `peers` = (deviceId, what it said) of every peer asked, in peer order.
/// `Err` = the call fails with that text.
pub fn merge(mode: Mode, limit: Option<usize>, local: Option<Value>, peers: &[(String, PeerAnswer)]) -> Result<Value, String> {
    if mode != Mode::Search {
        let Some((device, said)) = peers.first() else {
            return local.ok_or_else(|| "history: nothing answered.".to_string());
        };
        return match said {
            PeerAnswer::Answer(answer) => {
                let mut answer = answer.clone();
                if let Some(o) = answer.as_object_mut() {
                    o.insert("device".into(), json!(device));
                }
                Ok(answer)
            }
            PeerAnswer::Error(text) => Err(text.clone()),
            PeerAnswer::Silent => Err(unreached_error(device)),
        };
    }
    let limit = limit.unwrap_or(SEARCH_LIMIT).clamp(1, SEARCH_LIMIT_MAX);
    let mut out = match local {
        Some(Value::Object(o)) => o,
        _ => {
            let mut o = Map::new();
            o.insert("mode".into(), json!("search"));
            o.insert("untrusted".into(), json!(crate::history::UNTRUSTED));
            o
        }
    };
    let mut more = out.get("more").and_then(Value::as_bool).unwrap_or(false);
    let (mut transcript, server): (Vec<Value>, Vec<Value>) =
        out.get("hits").and_then(Value::as_array).cloned().unwrap_or_default().into_iter().partition(is_transcript);
    let mut unreached: Vec<String> = Vec::new();
    for (device, said) in peers {
        match said {
            PeerAnswer::Answer(answer) => {
                more |= answer.get("more").and_then(Value::as_bool).unwrap_or(false);
                for hit in answer.get("hits").and_then(Value::as_array).into_iter().flatten() {
                    if !is_transcript(hit) {
                        continue;
                    }
                    let mut hit = hit.clone();
                    if let Some(o) = hit.as_object_mut() {
                        o.insert("device".into(), json!(device));
                    }
                    transcript.push(hit);
                }
            }
            PeerAnswer::Error(_) | PeerAnswer::Silent => unreached.push(device.clone()),
        }
    }
    transcript.sort_by(hit_order);
    if transcript.len() > limit {
        more = true;
        transcript.truncate(limit);
    }
    transcript.extend(server);
    out.insert("hits".into(), Value::Array(transcript));
    out.insert("more".into(), json!(more));
    if !unreached.is_empty() {
        unreached.sort();
        out.insert("unreached".into(), json!(unreached));
    }
    Ok(Value::Object(out))
}

/// HOLDER: of `asked`, the sessions this device may answer `asker` about.
/// `asker_is_owner` = the asking install is this install's own user's;
/// `allowed(id)` = the steer access rule over the synced row (None = no row).
pub fn holder_kept(asker_is_owner: bool, asked: &[String], allowed: &dyn Fn(&str) -> Option<bool>) -> Result<Vec<String>, String> {
    if !asker_is_owner {
        return Err(REFUSED_ERROR.to_string());
    }
    Ok(asked.iter().filter(|id| allowed(id) == Some(true)).cloned().collect())
}
