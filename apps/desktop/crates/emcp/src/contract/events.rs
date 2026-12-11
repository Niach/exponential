//! #EXP-2680 (event core P5): the hub forwards upstream notifications
//! (`packages/emcp/fixtures/hub.json` `events`) and the events extension's
//! advertisement (`upstream.json` `events.advertisedCases`). Pure: the
//! client (`client.rs`) feeds the wire into [`event_stream_step`], the
//! device host (steer's `upstream_events`) reopens with
//! [`reconnect_delay_ms`] and forwards with [`DEVICE_FORWARD_PROCEDURE`].

use serde_json::{json, Value};

/// upstream.json `events.extension`: the capability key both sides declare.
pub const EXTENSION: &str = "io.modelcontextprotocol/events";
/// The `_meta` key naming the stream a notification belongs to.
pub const SUBSCRIPTION_ID_META: &str = "io.modelcontextprotocol/subscriptionId";
/// hub.json `events.streamMethod`.
pub const STREAM_METHOD: &str = "events/stream";
/// hub.json `events.heartbeatMs`: asked for, and assumed until `active`.
pub const HEARTBEAT_MS: u64 = 30_000;
/// hub.json `events.deadAfterHeartbeats`.
pub const DEAD_AFTER_HEARTBEATS: u64 = 3;
/// hub.json `events.resyncMs`: how often the device re-reads its list.
pub const RESYNC_MS: u64 = 60_000;
/// hub.json `events.reconnect`.
pub const RECONNECT_BASE_MS: u64 = 1_000;
pub const RECONNECT_MAX_MS: u64 = 60_000;
/// upstream.json `events.device`.
pub const DEVICE_LIST_PROCEDURE: &str = "mcpServers.deviceEventSubscriptions";
pub const DEVICE_FORWARD_PROCEDURE: &str = "mcpServers.deviceEvents";
pub const DEVICE_BATCH_MAX: usize = 100;

/// hub.json `events.listenFilter` (the `subscriptions/listen` filter).
pub fn listen_filter() -> Value {
    json!({ "toolsListChanged": true, "eventsListChanged": true })
}

/// `listChangedAction(method)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListChangedAction {
    /// Drop the server's cached tool list (hub.rs `refresh`).
    RefreshTools,
    /// The host re-reads `events/list`.
    RefreshEvents,
}

impl ListChangedAction {
    pub fn as_str(self) -> &'static str {
        match self {
            ListChangedAction::RefreshTools => "refreshTools",
            ListChangedAction::RefreshEvents => "refreshEvents",
        }
    }
}

pub fn list_changed_action(method: &str) -> Option<ListChangedAction> {
    match method {
        "notifications/tools/list_changed" => Some(ListChangedAction::RefreshTools),
        "notifications/events/list_changed" => Some(ListChangedAction::RefreshEvents),
        _ => None,
    }
}

/// `reconnectDelayMs(attempt)` without the jitter: base x 2^attempt, at most
/// max. The host adds random jitter up to the same again.
pub fn reconnect_delay_ms(attempt: u32) -> u64 {
    let factor = 1u64.checked_shl(attempt).unwrap_or(u64::MAX);
    RECONNECT_BASE_MS.saturating_mul(factor).min(RECONNECT_MAX_MS)
}

/// `eventsAdvertised(capabilities)` = (advertised, listChanged): the
/// extension's entry must be an object.
pub fn events_advertised(capabilities: &Value) -> (bool, bool) {
    match capabilities.pointer("/extensions").and_then(|extensions| extensions.get(EXTENSION)).and_then(Value::as_object) {
        Some(entry) => (true, entry.get("listChanged").and_then(Value::as_bool).unwrap_or(false)),
        None => (false, false),
    }
}

/// How a stream ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamEnd {
    /// `notifications/events/terminated`: never reopened.
    Terminated,
    /// The request's final result: reopened from the cursor.
    Graceful,
    /// No notification for `deadAfterHeartbeats` heartbeats: reopened.
    Dead,
}

impl StreamEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            StreamEnd::Terminated => "terminated",
            StreamEnd::Graceful => "graceful",
            StreamEnd::Dead => "dead",
        }
    }
}

/// The reducer's state.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamState {
    /// The `events/stream` request id (number or string).
    pub subscription_id: Value,
    pub cursor: Option<String>,
    pub heartbeat_ms: u64,
    /// The clock (ms) of the last notification of this stream (or the open).
    pub last_at: u64,
    pub ended: Option<StreamEnd>,
    pub last_error: Option<String>,
    /// An `active` arrived (the host resets its reconnect attempts).
    pub active: bool,
}

impl StreamState {
    pub fn new(subscription_id: Value, cursor: Option<String>, opened_at: u64) -> StreamState {
        StreamState { subscription_id, cursor, heartbeat_ms: HEARTBEAT_MS, last_at: opened_at, ended: None, last_error: None, active: false }
    }
}

/// One input: a notification `{method, params}` (params with `_meta`), the
/// request's final result, or the clock.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamInput {
    Notification(Value),
    Result(Value),
    Tick,
}

/// `eventStreamStep(state, input)`: what to forward (hub.json items
/// `{kind: event|gap|terminated, …}`). An ended stream takes nothing more.
pub fn event_stream_step(state: &mut StreamState, at: u64, input: &StreamInput) -> Vec<Value> {
    if state.ended.is_some() {
        return Vec::new();
    }
    match input {
        StreamInput::Tick => {
            if at.saturating_sub(state.last_at) >= DEAD_AFTER_HEARTBEATS.saturating_mul(state.heartbeat_ms) {
                state.ended = Some(StreamEnd::Dead);
            }
            Vec::new()
        }
        StreamInput::Result(_) => {
            state.ended = Some(StreamEnd::Graceful);
            Vec::new()
        }
        StreamInput::Notification(notification) => {
            let params = &notification["params"];
            if params.pointer("/_meta").and_then(|meta| meta.get(SUBSCRIPTION_ID_META)) != Some(&state.subscription_id) {
                return Vec::new();
            }
            state.last_at = at;
            let cursor = params.get("cursor").and_then(Value::as_str).map(str::to_string);
            match notification["method"].as_str().unwrap_or_default() {
                "notifications/events/active" => {
                    state.active = true;
                    if let Some(cursor) = cursor.clone() {
                        state.cursor = Some(cursor);
                    }
                    if let Some(heartbeat) = params.get("heartbeatMs").and_then(Value::as_u64) {
                        state.heartbeat_ms = heartbeat;
                    }
                    if params.get("truncated") == Some(&Value::Bool(true)) {
                        return vec![json!({ "kind": "gap", "cursor": state.cursor })];
                    }
                    Vec::new()
                }
                "notifications/events/event" => {
                    if let Some(cursor) = cursor.clone() {
                        state.cursor = Some(cursor);
                    }
                    let field = |key: &str| params.get(key).cloned().unwrap_or(Value::Null);
                    vec![json!({
                        "kind": "event",
                        "eventId": field("eventId"),
                        "name": field("name"),
                        "timestamp": field("timestamp"),
                        "data": field("data"),
                        "cursor": cursor,
                    })]
                }
                "notifications/events/heartbeat" => {
                    if let Some(cursor) = cursor {
                        state.cursor = Some(cursor);
                    }
                    Vec::new()
                }
                "notifications/events/error" => {
                    state.last_error = params.pointer("/error/message").and_then(Value::as_str).map(str::to_string);
                    Vec::new()
                }
                "notifications/events/terminated" => {
                    state.ended = Some(StreamEnd::Terminated);
                    vec![json!({ "kind": "terminated", "error": params.get("error").cloned().unwrap_or(Value::Null) })]
                }
                _ => Vec::new(),
            }
        }
    }
}
