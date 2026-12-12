//! #VAPP-325 (packages/eengine/fixtures/ports.json `inbound.relay`): the
//! device's half of a PUBLIC webhook. A service posts to the server
//! (`/api/apps/hooks/device/<device>.<token>/<path>`); the relay sends
//! `hook_call {callId}` down this device's control socket. Only the id
//! crosses it (VAPP-43: no content): the device CLAIMS the request over its
//! own authenticated API (`apps.claimDeviceHook`, as itself), hands it to
//! the host's handler (the local apps runtime: the same route, grant and
//! HMAC check as a loopback POST) and answers `hook_answer {callId, status,
//! code?}` up the same socket. A call that does not claim is dropped: the
//! server's wait times out and the sender gets 503.

use std::sync::{Arc, OnceLock, RwLock};

use serde::Deserialize;

use crate::control_channel::ControlApi;

/// One claimed request, as the host's handler takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HookRequest {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Answers a request with an HTTP status and a JSON body (`{error}` on a refusal).
pub type HookHandler = Arc<dyn Fn(HookRequest) -> (u16, String) + Send + Sync>;

fn slot() -> &'static RwLock<Option<HookHandler>> {
    static SLOT: OnceLock<RwLock<Option<HookHandler>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(None))
}

/// The host's handler (the desktop sets it once its local apps run).
pub fn set_handler(handler: HookHandler) {
    *slot().write().unwrap() = Some(handler);
}

fn handler() -> Option<HookHandler> {
    slot().read().unwrap().clone()
}

/// `{t:"hook_call", callId}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookCallFrame {
    pub call_id: String,
}

impl HookCallFrame {
    pub fn parse(text: &str) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire {
            t: String,
            call_id: String,
        }
        let wire: Wire = serde_json::from_str(text).ok()?;
        (wire.t == "hook_call" && !wire.call_id.is_empty() && wire.call_id.len() <= 64).then_some(HookCallFrame { call_id: wire.call_id })
    }
}

/// `{t:"hook_answer", callId, status, code?}`: `code` = the handler's `error`.
pub fn answer_frame(call_id: &str, status: u16, body: &str) -> String {
    let code = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| v["error"].as_str().map(|c| c.chars().take(64).collect::<String>()));
    let mut frame = serde_json::json!({ "t": "hook_answer", "callId": call_id, "status": status });
    if let Some(code) = code {
        frame["code"] = serde_json::Value::String(code);
    }
    frame.to_string()
}

/// The claim's `{path, headers, body}` → a request (`None` = malformed).
pub fn request_of(claimed: &serde_json::Value) -> Option<HookRequest> {
    let path = claimed["path"].as_str()?.to_string();
    let headers = claimed["headers"]
        .as_array()?
        .iter()
        .filter_map(|h| Some((h.get(0)?.as_str()?.to_string(), h.get(1)?.as_str()?.to_string())))
        .collect();
    let body = data_encoding::BASE64.decode(claimed["body"].as_str()?.as_bytes()).ok()?;
    path.starts_with("/hooks/").then_some(HookRequest { path, headers, body })
}

/// Claim, deliver and answer one call, on a blocking thread.
pub fn handle(call_id: &str, device_id: &str, api: &dyn ControlApi) -> Option<String> {
    let claimed = match api.claim_hook_call(call_id, device_id) {
        Ok(value) => value,
        Err(err) => {
            log::info!("steer control: hook_call {call_id} not claimed: {err}");
            return None;
        }
    };
    let Some(req) = request_of(&claimed) else {
        log::warn!("steer control: hook_call {call_id}: the claim does not parse");
        return None;
    };
    let (status, body) = match handler() {
        Some(h) => h(req),
        None => (503, r#"{"error":"offline"}"#.to_string()),
    };
    log::info!("steer control: hook_call {call_id} answered {status}");
    Some(answer_frame(call_id, status, &body))
}

/// [`handle`] off the socket loop; the answer goes up the socket it came down.
pub fn spawn(call_id: String, device_id: String, api: Arc<dyn ControlApi>, out_tx: flume::Sender<String>) {
    tokio::task::spawn_blocking(move || {
        if let Some(frame) = handle(&call_id, &device_id, api.as_ref()) {
            let _ = out_tx.send(frame);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::error::ApiError;
    use std::sync::Mutex;

    struct Claims(Mutex<Option<serde_json::Value>>);

    impl ControlApi for Claims {
        fn config_enabled(&self) -> Result<bool, ApiError> {
            Ok(true)
        }
        fn mint_control(&self) -> Result<Option<String>, ApiError> {
            Ok(None)
        }
        fn claim_hook_call(&self, call_id: &str, device_id: &str) -> Result<serde_json::Value, ApiError> {
            assert_eq!((call_id, device_id), ("c1", "dev-1"));
            self.0.lock().unwrap().take().ok_or(ApiError::Http { status: 404, message: "NOT_FOUND".into() })
        }
    }

    #[test]
    fn the_frame_parses_only_a_hook_call() {
        assert_eq!(HookCallFrame::parse(r#"{"t":"hook_call","callId":"c1"}"#), Some(HookCallFrame { call_id: "c1".into() }));
        assert_eq!(HookCallFrame::parse(r#"{"t":"upstream_call","callId":"c1"}"#), None);
        assert_eq!(HookCallFrame::parse(r#"{"t":"hook_call","callId":""}"#), None);
    }

    /// The claimed request reaches the handler byte-exact; its status (and
    /// refusal code) goes back; a second claim answers nothing.
    #[test]
    fn a_claimed_call_is_delivered_once_and_answered() {
        set_handler(Arc::new(|req: HookRequest| {
            assert_eq!(req.path, "/hooks/tok/shopify/orders-paid");
            assert_eq!(req.headers, vec![("x-shopify-hmac-sha256".to_string(), "c2ln".to_string())]);
            if req.body == br#"{"id":1}"# {
                (202, r#"{"ok":true,"fired":1}"#.into())
            } else {
                (401, r#"{"error":"badSignature"}"#.into())
            }
        }));
        let api = Claims(Mutex::new(Some(serde_json::json!({
            "path": "/hooks/tok/shopify/orders-paid", "headers": [["x-shopify-hmac-sha256", "c2ln"]], "body": data_encoding::BASE64.encode(br#"{"id":1}"#)
        }))));
        let frame: serde_json::Value = serde_json::from_str(&handle("c1", "dev-1", &api).unwrap()).unwrap();
        assert_eq!(frame, serde_json::json!({"t": "hook_answer", "callId": "c1", "status": 202}));
        assert_eq!(handle("c1", "dev-1", &api), None);
        let refused: serde_json::Value = serde_json::from_str(&answer_frame("c2", 401, r#"{"error":"badSignature"}"#)).unwrap();
        assert_eq!(refused["code"], "badSignature");
        assert_eq!(request_of(&serde_json::json!({"path": "/etc/passwd", "headers": [], "body": ""})), None);
    }
}
