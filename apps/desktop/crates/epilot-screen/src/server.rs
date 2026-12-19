//! The `screen` MCP endpoint, served by the `emcp` crate: Streamable HTTP
//! on loopback, one listener per process, each run admitted by its own
//! bearer token. The one tool is [`crate::tool`]'s.

use std::sync::Arc;

use serde_json::Value;

/// Answers a `tools/call` (name, arguments) as an MCP call result.
pub(crate) type Call = Arc<dyn Fn(&str, &Value) -> Value + Send + Sync>;

/// #EXP-2818: may this run (session id, label) read the stored screen now?
/// `Err` = the refusal it reads. Asked before EVERY call: the frames are
/// the person's screen, so they go out only under the same yes as seeing
/// it ([`epilot::screen_memory_gate`]).
pub(crate) type Gate = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;

struct Provider {
    call: Call,
    gate: Gate,
}

impl emcp::ToolProvider for Provider {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(crate::tool::tools().as_array().cloned().unwrap_or_default())
    }

    fn call(&self, caller: &emcp::Caller, name: &str, arguments: Value) -> Value {
        if let Err(refusal) = (self.gate)(caller.session_id.as_str(), &caller.label) {
            return serde_json::json!({ "content": [{ "type": "text", "text": refusal }], "isError": true });
        }
        (self.call)(name, &arguments)
    }
}

/// Bind loopback and serve `call` behind `gate`; grants and revokes go
/// through the returned server.
pub(crate) fn serve(call: Call, gate: Gate) -> Result<emcp::Server, String> {
    let info = emcp::ServerInfo { name: crate::SERVER_NAME.into(), version: env!("CARGO_PKG_VERSION").into(), instructions: None };
    emcp::Server::serve(info, Arc::new(Provider { call, gate }))
        .map_err(|err| format!("Could not start the screen-memory server: {err}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    pub(crate) fn client(url: &str, token: &str) -> Result<emcp::Client, emcp::ClientError> {
        let upstream = emcp::Upstream {
            name: "screen".into(),
            url: url.to_string(),
            headers: vec![("Authorization".into(), emcp::ecore::bearer_header(token))],
        };
        emcp::Client::connect(&upstream, "test", Duration::from_secs(10))
    }

    /// A gate that lets every run read.
    pub(crate) fn open() -> Gate {
        Arc::new(|_: &str, _: &str| Ok(()))
    }

    /// ATTACK (#EXP-2818): a run whose yes the gate refuses gets no frame
    /// through the tool: the call never reaches the store, and the run
    /// reads why. The gate is asked for the run that calls, at every call.
    #[test]
    fn a_run_the_gate_refuses_gets_no_frame_through_the_tool() {
        let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (calls, gate_asked) = (reached.clone(), asked.clone());
        let server = serve(
            Arc::new(move |_: &str, _: &Value| {
                calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                json!({ "content": [{ "type": "image", "data": "a frame", "mimeType": "image/webp" }] })
            }),
            Arc::new(move |session: &str, label: &str| {
                gate_asked.lock().unwrap().push((session.to_string(), label.to_string()));
                if session == "allowed" { Ok(()) } else { Err("The person did not allow this run on their screen.".to_string()) }
            }),
        )
        .unwrap();
        let wait = Duration::from_secs(10);
        let refused = client(server.url(), server.grant(&id("refused"), "EXP-1").as_str()).unwrap();
        for _ in 0..2 {
            let reply = refused.call("get_screenshots", json!({}), wait).unwrap();
            assert_eq!(reply["isError"], true);
            assert_eq!(reply["content"][0]["text"], "The person did not allow this run on their screen.");
            assert!(reply["content"].as_array().unwrap().iter().all(|item| item["type"] != "image"));
        }
        assert_eq!(reached.load(std::sync::atomic::Ordering::Acquire), 0, "the store was never read");
        let allowed = client(server.url(), server.grant(&id("allowed"), "Assistant").as_str()).unwrap();
        assert_eq!(allowed.call("get_screenshots", json!({}), wait).unwrap()["content"][0]["type"], "image");
        assert_eq!(reached.load(std::sync::atomic::Ordering::Acquire), 1);
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked, [("refused".to_string(), "EXP-1".to_string()), ("refused".to_string(), "EXP-1".to_string()), ("allowed".to_string(), "Assistant".to_string())]);
    }

    fn id(session_id: &str) -> emcp::SessionId {
        emcp::SessionId::new(session_id).unwrap()
    }

    #[test]
    fn the_endpoint_lists_the_one_tool_and_wants_the_runs_token() {
        let server = serve(Arc::new(|name: &str, _: &Value| json!({ "content": [{ "type": "text", "text": name }] })), open()).unwrap();
        let old = server.grant(&id("s1"), "s1");
        let token = server.grant(&id("s1"), "s1");
        assert!(matches!(client(server.url(), "nope"), Err(emcp::ClientError::Unauthorized)));
        assert!(matches!(client(server.url(), old.as_str()), Err(emcp::ClientError::Unauthorized)));
        let live = client(server.url(), token.as_str()).unwrap();
        let names: Vec<String> =
            live.list_tools(Duration::from_secs(10)).unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["get_screenshots"]);
        let result = live.call("get_screenshots", json!({}), Duration::from_secs(10)).unwrap();
        assert_eq!(result["content"][0]["text"], "get_screenshots");
        server.revoke(&id("s1"));
        assert!(matches!(client(server.url(), token.as_str()), Err(emcp::ClientError::Unauthorized)));
    }
}
