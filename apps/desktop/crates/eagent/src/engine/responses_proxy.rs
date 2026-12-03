//! Loopback proxy for Codex Responses requests sent to backends which accept
//! ordinary function tools but not Codex's `namespace` extension.
//!
//! Bind it to loopback only. The caller owns the returned task and should
//! stop it when the corresponding custom-model session ends.

use std::{convert::Infallible, error::Error, net::SocketAddr, sync::mpsc, thread};

use bytes::Bytes;
use futures_util::{StreamExt, stream};
use http::{HeaderName, HeaderValue, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full, StreamBody, combinators::BoxBody};
use hyper::{body::Frame, service::service_fn};
use hyper_util::rt::TokioIo;
use serde_json::Value;

use super::responses_tools::{ToolNames, flatten_request, restore_response};

type ProxyBody = BoxBody<Bytes, Box<dyn Error + Send + Sync>>;

/// A running loopback proxy. `base_url` is suitable for Codex's Responses
/// provider `base_url`; its caller must retain this handle for the session.
pub struct ResponsesProxy {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

/// A session-scoped proxy running on its own small Tokio thread. Dropping the
/// handle stops the listener and joins that thread.
pub struct ResponsesProxyHandle {
    base_url: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl ResponsesProxyHandle {
    pub fn base_url(&self) -> &str { &self.base_url }

    /// Start a proxy without requiring the caller to already be inside Tokio.
    pub fn start_background(upstream: impl Into<String>) -> std::io::Result<Self> {
        let upstream = upstream.into();
        let (stop, stop_rx) = tokio::sync::oneshot::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new().name("codex-responses-proxy".into()).spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => { let _ = ready_tx.send(Err(std::io::Error::other(error))); return; }
            };
            runtime.block_on(async move {
                let proxy = match ResponsesProxy::bind(upstream).await {
                    Ok(proxy) => proxy,
                    Err(error) => { let _ = ready_tx.send(Err(error)); return; }
                };
                let _ = ready_tx.send(Ok(proxy.base_url()));
                let _ = stop_rx.await;
                drop(proxy);
            });
        })?;
        match ready_rx.recv() {
            Ok(Ok(base_url)) => Ok(Self { base_url, stop: Some(stop), thread: Some(thread) }),
            Ok(Err(error)) => { let _ = thread.join(); Err(error) }
            Err(_) => Err(std::io::Error::other("Responses proxy stopped before starting")),
        }
    }
}

impl Drop for ResponsesProxyHandle {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() { let _ = stop.send(()); }
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

impl ResponsesProxy {
    /// Start a proxy for an OpenAI-compatible Responses endpoint. `upstream`
    /// is the backend's Responses BASE URL, the same value a Codex provider's
    /// `base_url` holds (for example `http://127.0.0.1:8080/v1` or a gateway
    /// route `https://gw.example/route/v1`). The proxy serves `/v1/<rest>` and
    /// forwards it to `<upstream>/<rest>`.
    pub async fn bind(upstream: impl Into<String>) -> std::io::Result<Self> {
        // Keep this client on the workspace's shared crypto-provider setup.
        let upstream = upstream.into().trim_end_matches('/').to_owned();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let client = exp_http::client()
            .no_proxy()
            .build()
            .map_err(std::io::Error::other)?;
        let task = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { break };
                let client = client.clone();
                let upstream = upstream.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        proxy_request(client.clone(), upstream.clone(), request)
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(socket), service)
                        .with_upgrades()
                        .await;
                });
            }
        });
        Ok(Self { addr, task })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }
}

impl Drop for ResponsesProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn proxy_request(
    client: reqwest::Client,
    upstream: String,
    request: Request<hyper::body::Incoming>,
) -> Result<Response<ProxyBody>, Infallible> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path_and_query().map_or("/", |path| path.as_str());
    // Codex calls `<base_url>/responses`; the base here is `/v1`.
    let path = path.strip_prefix("/v1").filter(|rest| rest.is_empty() || rest.starts_with(['/', '?'])).unwrap_or(path);
    let body = match body.collect().await {
        Ok(body) => body.to_bytes(),
        Err(error) => return Ok(error_response(StatusCode::BAD_REQUEST, error.to_string())),
    };

    let mut names = ToolNames::new();
    let request_body = match serde_json::from_slice::<Value>(&body) {
        Ok(mut json) => {
            names = flatten_request(&mut json).unwrap_or_default();
            match serde_json::to_vec(&json) {
                Ok(bytes) => bytes,
                Err(error) => return Ok(error_response(StatusCode::BAD_REQUEST, error.to_string())),
            }
        }
        Err(_) => body.to_vec(),
    };

    let mut outgoing = client.request(parts.method, format!("{upstream}{path}")).body(request_body);
    for (name, value) in &parts.headers {
        // The JSON rewrite can change the length; reqwest sets the correct
        // value for the new body.
        if !is_hop_header(name) && name != header::HOST && name != header::CONTENT_LENGTH {
            outgoing = outgoing.header(name, value);
        }
    }
    let response = match outgoing.send().await {
        Ok(response) => response,
        Err(error) => return Ok(error_response(StatusCode::BAD_GATEWAY, error.to_string())),
    };
    let status = response.status();
    let headers = response.headers().clone();
    let is_event_stream = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));

    let mut builder = Response::builder().status(status);
    for (name, value) in &headers {
        if !is_hop_header(name) && name != header::CONTENT_LENGTH {
            builder = builder.header(name, value);
        }
    }

    if is_event_stream {
        let bytes = response.bytes_stream();
        let lines = stream::unfold((bytes, Vec::<u8>::new(), names), |(mut input, mut pending, names)| async move {
            loop {
                if let Some(newline) = pending.iter().position(|byte| *byte == b'\n') {
                    let mut line: Vec<u8> = pending.drain(..=newline).collect();
                    restore_sse_data_line(&mut line, &names);
                    return Some((Ok::<_, Box<dyn Error + Send + Sync>>(Frame::data(Bytes::from(line))), (input, pending, names)));
                }
                match input.next().await {
                    Some(Ok(chunk)) => pending.extend_from_slice(&chunk),
                    Some(Err(error)) => return Some((Err(Box::new(error) as Box<dyn Error + Send + Sync>), (input, pending, names))),
                    None if !pending.is_empty() => {
                        let mut line = std::mem::take(&mut pending);
                        restore_sse_data_line(&mut line, &names);
                        return Some((Ok(Frame::data(Bytes::from(line))), (input, pending, names)));
                    }
                    None => return None,
                }
            }
        });
        return Ok(builder.body(BodyExt::boxed(StreamBody::new(lines))).unwrap_or_else(|error| error_response(StatusCode::BAD_GATEWAY, error.to_string())));
    }

    match response.bytes().await {
        Ok(bytes) => {
            let mut bytes = bytes.to_vec();
            if !names.is_empty() {
                if let Ok(mut json) = serde_json::from_slice::<Value>(&bytes) {
                    restore_response(&mut json, &names);
                    if let Ok(restored) = serde_json::to_vec(&json) { bytes = restored; }
                }
            }
            let body = Full::new(Bytes::from(bytes)).map_err(|never| -> Box<dyn Error + Send + Sync> { match never {} }).boxed();
            Ok(builder.body(body).unwrap_or_else(|error| error_response(StatusCode::BAD_GATEWAY, error.to_string())))
        }
        Err(error) => Ok(error_response(StatusCode::BAD_GATEWAY, error.to_string())),
    }
}

fn restore_sse_data_line(line: &mut Vec<u8>, names: &ToolNames) {
    let content_end = line.iter().position(|byte| *byte == b'\n').unwrap_or(line.len());
    let content_end = if content_end > 0 && line[content_end - 1] == b'\r' { content_end - 1 } else { content_end };
    let Some(data) = line.get(5..content_end).filter(|_| line.starts_with(b"data:")) else { return };
    let data = data.strip_prefix(b" ").unwrap_or(data);
    let Ok(mut value) = serde_json::from_slice::<Value>(data) else { return };
    restore_response(&mut value, names);
    let Ok(restored) = serde_json::to_vec(&value) else { return };
    let prefix = if line.starts_with(b"data: ") { b"data: ".as_slice() } else { b"data:".as_slice() };
    let suffix = line[content_end..].to_vec();
    line.clear();
    line.extend_from_slice(prefix);
    line.extend_from_slice(&restored);
    line.extend_from_slice(&suffix);
}

fn is_hop_header(name: &HeaderName) -> bool {
    matches!(name.as_str(), "connection" | "keep-alive" | "proxy-authenticate" | "proxy-authorization" | "te" | "trailers" | "transfer-encoding" | "upgrade")
}

fn error_response(status: StatusCode, message: String) -> Response<ProxyBody> {
    let body = Full::new(Bytes::from(message)).map_err(|never| -> Box<dyn Error + Send + Sync> { match never {} }).boxed();
    Response::builder().status(status).header(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"))
        .body(body).expect("fixed proxy error response is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;
    use serde_json::json;
    use tokio::net::TcpListener;

    fn client() -> reqwest::Client {
        exp_http::client().build().unwrap()
    }

    async fn fake_backend(response: String, content_type: &'static str) -> String {
        fake_backend_at(response, content_type, "/v1").await
    }

    /// A backend serving Responses under `base` (its origin + `base` is the
    /// provider's `base_url`).
    async fn fake_backend_at(response: String, content_type: &'static str, base: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let service = service_fn(move |request: Request<hyper::body::Incoming>| {
                let expected = response.clone();
                async move {
                    assert_eq!(request.uri().path(), format!("{base}/responses"));
                    let body = request.into_body().collect().await.unwrap().to_bytes();
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(request["tools"][0]["name"], "mcp__demo__issue_get");
                    let reply = Response::builder().header(header::CONTENT_TYPE, content_type)
                        .body(Full::new(Bytes::from(expected))).unwrap();
                    Ok::<_, Infallible>(reply)
                }
            });
            hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(socket), service).await.unwrap();
        });
        format!("http://{addr}{base}")
    }

    fn request() -> Value {
        json!({"model":"test","input":[],"tools":[{"type":"namespace","name":"mcp__demo","tools":[{"type":"function","name":"issue_get"}]}]})
    }

    #[tokio::test]
    async fn proxy_flattens_requests_and_restores_final_responses() {
        let upstream = fake_backend(
            json!({"output":[{"type":"function_call","name":"mcp__demo__issue_get","call_id":"c1"}]}).to_string(),
            "application/json",
        ).await;
        let proxy = ResponsesProxy::bind(upstream).await.unwrap();
        let response = client().post(format!("{}/responses", proxy.base_url()))
            .header(header::CONTENT_TYPE, "application/json").body(serde_json::to_vec(&request()).unwrap())
            .send().await.unwrap();
        let response: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(response["output"][0]["name"], "issue_get");
        assert_eq!(response["output"][0]["namespace"], "mcp__demo");
    }

    /// #EXP-2312: a gateway route's base URL is not always `<origin>/v1`.
    #[tokio::test]
    async fn proxy_forwards_under_the_providers_own_base_path() {
        let upstream = fake_backend_at(
            json!({"output":[{"type":"function_call","name":"mcp__demo__issue_get","call_id":"c1"}]}).to_string(),
            "application/json",
            "/route/v9",
        ).await;
        let proxy = ResponsesProxy::bind(upstream).await.unwrap();
        let response = client().post(format!("{}/responses", proxy.base_url()))
            .header(header::CONTENT_TYPE, "application/json").body(serde_json::to_vec(&request()).unwrap())
            .send().await.unwrap();
        let response: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(response["output"][0]["namespace"], "mcp__demo");
    }

    #[tokio::test]
    async fn proxy_restores_streamed_output_item_events() {
        let event = format!("data: {}\n\n", json!({"type":"response.output_item.added","item":{"type":"function_call","name":"mcp__demo__issue_get","call_id":"c1"}}));
        let upstream = fake_backend(event, "text/event-stream").await;
        let proxy = ResponsesProxy::bind(upstream).await.unwrap();
        let response = client().post(format!("{}/responses", proxy.base_url()))
            .header(header::CONTENT_TYPE, "application/json").body(serde_json::to_vec(&request()).unwrap())
            .send().await.unwrap();
        let text = response.text().await.unwrap();
        assert!(text.contains("\"name\":\"issue_get\""), "{text}");
        assert!(text.contains("\"namespace\":\"mcp__demo\""), "{text}");
    }
}
