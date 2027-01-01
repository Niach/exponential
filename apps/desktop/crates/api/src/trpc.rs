//! tRPC-over-HTTP client (masterplan-v3 §3.1/§5.7) — the desktop mirror of
//! the proven iOS `TrpcClient.swift`.
//!
//! Wire format, verified against `apps/web/src/lib/trpc.ts`
//! (`initTRPC.context<Context>().create()` — **no transformer**, so plain
//! JSON, never superjson) and the fetch adapter mounted at
//! `apps/web/src/routes/api/trpc/$.ts`:
//!
//! - **Query** procedures are `GET /api/trpc/<proc>`; an input rides as
//!   `?input=<raw JSON, percent-encoded>` (the NON-batched form — the batched
//!   `{"0":{…}}` shape is never used). POSTing to a query returns 405.
//! - **Mutation** procedures are `POST /api/trpc/<proc>` with the raw JSON
//!   input as the body.
//! - Success envelope: `{"result":{"data":<output>}}`.
//! - Error envelope: `{"error":{"message":…,"code":…,"data":{…}}}` with the
//!   HTTP status carrying the mapped tRPC code (401 = UNAUTHORIZED).
//!
//! Every request reads the bearer through the [`TokenProvider`] **at call
//! time** (§5.7) so a re-login is picked up by the very next request. A 401
//! maps to [`ApiError::Unauthorized`] — the caller feeds that into
//! [`crate::AuthStore::handle_unauthorized`] (route to login,
//! never silently degrade).
//!
//! Later phases extend this with the typed routers they need; the `awaitTxId`
//! Electric-echo gate (§4.1/Phase 3) sits on top of the `txid` values many
//! mutation outputs carry — decode them via your output type.

//!
//! #EDE-55: the HTTP half sits behind the [`Transport`] seam. [`HttpTransport`]
//! is today's client; a Local desktop (`elocal`) answers the same procedure
//! calls from its own store without a server, so the typed wrappers above
//! this file never know which one they talk to.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

use domain::client_version::{client_version_header_value, CLIENT_VERSION_HEADER};

use crate::encode::percent_encode;
use crate::error::{read_body, status_error_authed, transport_error, ApiError};
use crate::http;
use crate::login::normalize_instance_url;
use crate::TokenProvider;

/// EXP-637/EXP-1140: the header naming the `sessions` row (EXP-1292) a request is
/// made for (`lib/emcp/session-header.ts`). The launcher pins it into the
/// agent's MCP config and sends it itself on run-scoped calls
/// ([`TrpcClient::mutation_in_session`]).
pub const SESSION_HEADER: &str = "X-Exp-Session-Id";

/// Whole-request budget for [`TrpcClient::get_bytes`]: a blob is megabytes on
/// a slow link, where the shared 30 s JSON budget aborts it (same reasoning as
/// `ui::markdown::image_paste`'s attachment timeout).
const BLOB_TIMEOUT: Duration = Duration::from_secs(60);

/// EXP-1252: whole-request budget for a handoff package transfer
/// ([`TrpcClient::put_bytes`], [`TrpcClient::get_bytes_within`]) — up to
/// 64 MiB on a home uplink.
pub const TRANSFER_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Deserialize)]
struct Envelope<T> {
    result: EnvelopeResult<T>,
}

#[derive(Deserialize)]
struct EnvelopeResult<T> {
    data: T,
}

/// Query or mutation: the HTTP method on the wire, the dispatch key locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Query,
    Mutation,
}

/// #EDE-55: where a [`TrpcClient`]'s calls go. [`HttpTransport`] = the
/// instance over HTTP (today's client); `elocal`'s executor = a Local
/// desktop's store. `call` answers the procedure's OUTPUT as JSON text (what
/// the HTTP envelope's `result.data` holds), never the envelope.
pub trait Transport: Send + Sync {
    fn call(
        &self,
        kind: CallKind,
        path: &str,
        input: Option<&str>,
        session_id: Option<&str>,
    ) -> Result<String, ApiError>;
    /// A blob off a NON-tRPC route (`/api/attachments/{id}`).
    fn get_blob(&self, path: &str, timeout: Duration) -> Result<Blob, ApiError>;
    /// A blob written to `out` as it arrives, its length back. More than
    /// `limit` bytes is an error. The default holds it in memory.
    fn copy_blob(&self, path: &str, limit: u64, timeout: Duration, out: &mut dyn std::io::Write) -> Result<u64, ApiError> {
        copy_limited(&mut self.get_blob(path, timeout)?.bytes.as_slice(), limit, out)
    }
    /// PUT raw bytes to a NON-tRPC route (a handoff package).
    fn put_bytes(&self, path: &str, body: Vec<u8>, content_type: &str) -> Result<(), ApiError>;
    /// POST a JSON body to a NON-tRPC route (`/api/mcp`), the body back.
    fn post_json(&self, path: &str, body: &str, accept: &str, timeout: Duration) -> Result<String, ApiError>;
    /// The headers a request of this transport carries (for a call that does
    /// not go through it: the MCP client).
    fn auth_headers(&self) -> Vec<(String, String)>;
    /// The normalized instance base URL (a Local desktop names its own scheme).
    fn base_url(&self) -> &str;
}

/// The instance over HTTP: the wire format at the top of this file.
pub struct HttpTransport {
    base_url: String,
    token_provider: Arc<dyn TokenProvider>,
}

/// Blocking tRPC client bound to one [`Transport`]: an instance URL + one
/// account's token provider ([`TrpcClient::new`]), or a Local desktop
/// ([`TrpcClient::with_transport`]). Cheap to clone-per-account; share one
/// per (account, app).
pub struct TrpcClient {
    transport: Arc<dyn Transport>,
}

/// A blob off a NON-tRPC route ([`TrpcClient::get_blob`]).
#[derive(Clone, Debug, Default)]
pub struct Blob {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
    pub content_disposition: Option<String>,
}

impl TrpcClient {
    /// `instance_url` is normalized ([`normalize_instance_url`]); the token
    /// provider is evaluated per request (never captured once).
    pub fn new(instance_url: &str, token_provider: Arc<dyn TokenProvider>) -> Self {
        Self::with_transport(Arc::new(HttpTransport::new(instance_url, token_provider)))
    }

    /// #EDE-55: a client over any transport (a Local desktop's executor).
    pub fn with_transport(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }

    /// The normalized instance base URL this client talks to.
    pub fn base_url(&self) -> &str {
        self.transport.base_url()
    }

    /// EXP-1492: the headers [`HttpTransport::authorize`] puts on a request
    /// (the client-version header and the bearer read NOW), for a call that
    /// does not go through this client's HTTP stack (the MCP client).
    pub fn auth_headers(&self) -> Vec<(String, String)> {
        self.transport.auth_headers()
    }

    /// GET an input-less `query` procedure (e.g. `users.listPersonalApiKeys`).
    pub fn query<O: DeserializeOwned>(&self, path: &str) -> Result<O, ApiError> {
        decode(path, self.transport.call(CallKind::Query, path, None, None)?)
    }

    /// GET a `query` procedure with an input (`?input=<raw JSON>`,
    /// percent-encoded so the JSON delimiters survive — no `+`-as-space).
    pub fn query_with_input<I: Serialize, O: DeserializeOwned>(
        &self,
        path: &str,
        input: &I,
    ) -> Result<O, ApiError> {
        let json = serde_json::to_string(input)
            .map_err(|e| ApiError::Decode(format!("{path} input: {e}")))?;
        decode(path, self.transport.call(CallKind::Query, path, Some(&json), None)?)
    }

    /// POST a `mutation` procedure with an input.
    pub fn mutation<I: Serialize, O: DeserializeOwned>(
        &self,
        path: &str,
        input: &I,
    ) -> Result<O, ApiError> {
        let body = serde_json::to_string(input)
            .map_err(|e| ApiError::Decode(format!("{path} input: {e}")))?;
        decode(path, self.transport.call(CallKind::Mutation, path, Some(&body), None)?)
    }

    /// EXP-1140: [`Self::mutation`] made FROM INSIDE a coding session — the
    /// request carries [`SESSION_HEADER`] naming the `sessions` row,
    /// the same header the agent's own MCP config carries. The server binds
    /// run-scoped procedures to it (`mcpServers.resolveForLaunch` hands out
    /// credentials only for that row's own pick); the id grants nothing by
    /// itself, ownership is checked server-side against the bearer.
    pub fn mutation_in_session<I: Serialize, O: DeserializeOwned>(
        &self,
        path: &str,
        input: &I,
        session_id: &str,
    ) -> Result<O, ApiError> {
        let body = serde_json::to_string(input)
            .map_err(|e| ApiError::Decode(format!("{path} input: {e}")))?;
        decode(path, self.transport.call(CallKind::Mutation, path, Some(&body), Some(session_id))?)
    }

    /// POST a `mutation` procedure that takes no input. The body is `{}`,
    /// never empty: tRPC parses the body of any procedure declaring an
    /// `.input()` (even an `.optional()` one) and an empty body fails that
    /// parse with a 400 (`notifications.markAllRead` gained `{teamId?}` and
    /// the IDE's Mark all read silently did nothing).
    pub fn mutation_no_input<O: DeserializeOwned>(&self, path: &str) -> Result<O, ApiError> {
        decode(path, self.transport.call(CallKind::Mutation, path, Some("{}"), None)?)
    }

    /// GET raw bytes from a NON-tRPC route on the same instance (`path` starts
    /// with `/`), carrying the same call-time bearer — EXP-511: attachment
    /// blobs live on `/api/attachments/{id}`, and the response
    /// `Content-Type` is the only place their type is stated, so it comes
    /// back alongside the body. Blocking; background executor only (§3.5).
    pub fn get_bytes(&self, path: &str) -> Result<(Vec<u8>, Option<String>), ApiError> {
        self.get_bytes_within(path, BLOB_TIMEOUT)
    }

    /// [`Self::get_bytes`] with an explicit whole-request budget — EXP-1252:
    /// a handoff package is up to 64 MiB ([`TRANSFER_TIMEOUT`]).
    pub fn get_bytes_within(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<(Vec<u8>, Option<String>), ApiError> {
        self.transport.get_blob(path, timeout).map(|blob| (blob.bytes, blob.content_type))
    }

    /// FEED-180: [`Self::get_bytes`] with the response's
    /// `Content-Disposition` too (an attachment's server filename).
    pub fn get_blob(&self, path: &str) -> Result<Blob, ApiError> {
        self.transport.get_blob(path, BLOB_TIMEOUT)
    }

    /// A stored file written to `out` as it arrives ([`TRANSFER_TIMEOUT`]),
    /// its length back; more than `limit` bytes is an error. Blocking.
    pub fn copy_blob(&self, path: &str, limit: u64, out: &mut dyn std::io::Write) -> Result<u64, ApiError> {
        self.transport.copy_blob(path, limit, TRANSFER_TIMEOUT, out)
    }

    /// EXP-1252: PUT raw bytes to a NON-tRPC route on the same instance
    /// (`path` starts with `/`) with the same call-time bearer — a session's
    /// handoff package (`/api/sessions/{id}/handoff`). The status passes the
    /// AUTHED policy (401 = [`ApiError::Unauthorized`]); the body of a 2xx is
    /// ignored. Blocking; background executor only.
    pub fn put_bytes(&self, path: &str, body: Vec<u8>, content_type: &str) -> Result<(), ApiError> {
        self.transport.put_bytes(path, body, content_type)
    }

    /// POST a raw JSON body to a NON-tRPC route on the same instance (`path`
    /// starts with `/`) with the same call-time bearer, and hand back the
    /// response body once the status passed the AUTHED policy (401 =
    /// [`ApiError::Unauthorized`], 426 = upgrade). EXP-1110: the CLI's
    /// `/api/mcp` tool calls ride this (`crate::mcp_tools`). `accept` is the
    /// `Accept` header verbatim — the MCP transport refuses a request that
    /// does not list both JSON and SSE.
    pub fn post_json(
        &self,
        path: &str,
        body: &str,
        accept: &str,
        timeout: Duration,
    ) -> Result<String, ApiError> {
        self.transport.post_json(path, body, accept, timeout)
    }
}

/// `from` into `out`, at most `limit` bytes.
fn copy_limited(from: &mut dyn std::io::Read, limit: u64, out: &mut dyn std::io::Write) -> Result<u64, ApiError> {
    use std::io::Read as _;
    let copied = std::io::copy(&mut from.take(limit.saturating_add(1)), out).map_err(|err| ApiError::Io(err.to_string()))?;
    if copied > limit {
        return Err(ApiError::Decode("the file is longer than listed".into()));
    }
    Ok(copied)
}

/// The procedure's output text into the caller's type.
fn decode<O: DeserializeOwned>(path: &str, data: String) -> Result<O, ApiError> {
    serde_json::from_str(&data).map_err(|e| ApiError::Decode(format!("{path} output: {e}")))
}

impl HttpTransport {
    pub fn new(instance_url: &str, token_provider: Arc<dyn TokenProvider>) -> Self {
        Self {
            base_url: normalize_instance_url(instance_url),
            token_provider,
        }
    }

    /// The process-wide client, read per request: same connection pool as
    /// sync (tRPC rides the HTTP/2 connection it already has open), and a
    /// rebuilt client (FEED-69) is picked up by the very next call.
    fn client(&self) -> Result<reqwest::blocking::Client, ApiError> {
        http::shared().map_err(ApiError::from)
    }

    fn get_blob_within(&self, path: &str, timeout: Duration) -> Result<Blob, ApiError> {
        let url = format!("{}{path}", self.base_url);
        let response = self
            .authorize(self.client()?.get(&url))
            .timeout(timeout)
            .send()
            .map_err(transport_error)?;
        http::record_success();
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let content_disposition = response
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        if !(200..300).contains(&status) {
            let body = read_body(response)?;
            return Err(status_error_authed(status, &body));
        }
        Ok(Blob {
            bytes: response.bytes().map_err(transport_error)?.to_vec(),
            content_type,
            content_disposition,
        })
    }

    /// Attach the bearer read **at call time** (§5.7). No token → the request
    /// goes out unauthenticated and the server answers 401 for authed procs —
    /// which correctly surfaces as [`ApiError::Unauthorized`].
    fn authorize(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> reqwest::blocking::RequestBuilder {
        // EXP-104: every request carries the client-version header so the
        // server can 426-gate stale builds (authed and unauthed alike).
        let request = request.header(CLIENT_VERSION_HEADER, client_version_header_value());
        match self.token_provider.token() {
            Some(token) => request.header("Authorization", format!("Bearer {token}")),
            None => request,
        }
    }

    /// Send, map a non-2xx status through the AUTHED policy (401 is the reauth
    /// signal), then decode the tRPC envelope down to its `result.data` text.
    /// reqwest hands back `Ok` for error statuses, so the check has to be
    /// explicit — unlike ureq, where it arrived as an `Err`.
    fn send(&self, request: reqwest::blocking::RequestBuilder, path: &str) -> Result<String, ApiError> {
        let response = request
            .timeout(http::DEFAULT_TIMEOUT)
            .send()
            .map_err(transport_error)?;
        http::record_success();
        let status = response.status().as_u16();
        let body = read_body(response)?;
        if !(200..300).contains(&status) {
            return Err(status_error_authed(status, &body));
        }
        let envelope: Envelope<serde_json::Value> = serde_json::from_str(&body)
            .map_err(|e| ApiError::Decode(format!("{path} envelope: {e}")))?;
        serde_json::to_string(&envelope.result.data)
            .map_err(|e| ApiError::Decode(format!("{path} envelope: {e}")))
    }
}

impl Transport for HttpTransport {
    fn call(
        &self,
        kind: CallKind,
        path: &str,
        input: Option<&str>,
        session_id: Option<&str>,
    ) -> Result<String, ApiError> {
        crate::member_spaces::refuse(path)?;
        match kind {
            CallKind::Query => {
                let url = match input {
                    Some(json) => format!("{}/api/trpc/{path}?input={}", self.base_url, percent_encode(json)),
                    None => format!("{}/api/trpc/{path}", self.base_url),
                };
                let request = self.authorize(self.client()?.get(&url).header("Accept", "application/json"));
                self.send(request, path)
            }
            CallKind::Mutation => {
                let url = format!("{}/api/trpc/{path}", self.base_url);
                let mut request = self
                    .client()?
                    .post(&url)
                    .header("Accept", "application/json")
                    .header("Content-Type", "application/json");
                if let Some(session_id) = session_id {
                    request = request.header(SESSION_HEADER, session_id);
                }
                let request = self.authorize(request).body(input.unwrap_or("{}").to_string());
                self.send(request, path)
            }
        }
    }

    fn get_blob(&self, path: &str, timeout: Duration) -> Result<Blob, ApiError> {
        self.get_blob_within(path, timeout)
    }

    fn copy_blob(&self, path: &str, limit: u64, timeout: Duration, out: &mut dyn std::io::Write) -> Result<u64, ApiError> {
        let url = format!("{}{path}", self.base_url);
        let mut response = self.authorize(self.client()?.get(&url)).timeout(timeout).send().map_err(transport_error)?;
        http::record_success();
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let body = read_body(response)?;
            return Err(status_error_authed(status, &body));
        }
        copy_limited(&mut response, limit, out)
    }

    fn put_bytes(&self, path: &str, body: Vec<u8>, content_type: &str) -> Result<(), ApiError> {
        let url = format!("{}{path}", self.base_url);
        let response = self
            .authorize(self.client()?.put(&url).header("Content-Type", content_type))
            .body(body)
            .timeout(TRANSFER_TIMEOUT)
            .send()
            .map_err(transport_error)?;
        http::record_success();
        let status = response.status().as_u16();
        let body = read_body(response)?;
        if !(200..300).contains(&status) {
            return Err(status_error_authed(status, &body));
        }
        Ok(())
    }

    fn post_json(&self, path: &str, body: &str, accept: &str, timeout: Duration) -> Result<String, ApiError> {
        let url = format!("{}{path}", self.base_url);
        let response = self
            .authorize(
                self.client()?
                    .post(&url)
                    .header("Accept", accept)
                    .header("Content-Type", "application/json"),
            )
            .body(body.to_string())
            .timeout(timeout)
            .send()
            .map_err(transport_error)?;
        http::record_success();
        let status = response.status().as_u16();
        let body = read_body(response)?;
        if !(200..300).contains(&status) {
            return Err(status_error_authed(status, &body));
        }
        Ok(body)
    }

    fn auth_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![(CLIENT_VERSION_HEADER.to_string(), client_version_header_value())];
        if let Some(token) = self.token_provider.token() {
            headers.push(("Authorization".to_string(), format!("Bearer {token}")));
        }
        headers
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    /// One-shot canned HTTP server: accepts a single connection, captures the
    /// full request (head + body), answers with `status` + `body`. Returns
    /// (base_url, captured-request receiver).
    pub(crate) fn one_shot_server(
        status: u16,
        body: &'static str,
    ) -> (String, flume::Receiver<String>) {
        one_shot_server_typed(status, "application/json", body)
    }

    /// [`one_shot_server`] with an explicit response `Content-Type` — the
    /// EXP-511 blob GET reads the type off the response, so its tests need to
    /// serve something other than JSON.
    pub(crate) fn one_shot_server_typed(
        status: u16,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, flume::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = flume::bounded::<String>(1);
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut captured = Vec::new();
            let mut buf = [0u8; 4096];
            // Read the head, then any Content-Length body.
            let (mut head_end, mut content_length) = (None, 0usize);
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                captured.extend_from_slice(&buf[..n]);
                if head_end.is_none() {
                    if let Some(pos) = find_head_end(&captured) {
                        head_end = Some(pos);
                        let head = String::from_utf8_lossy(&captured[..pos]);
                        content_length = head
                            .lines()
                            .find_map(|l| {
                                let (name, value) = l.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse().ok())?
                            })
                            .unwrap_or(0);
                    }
                }
                if let Some(pos) = head_end {
                    if captured.len() >= pos + content_length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            let _ = tx.send(String::from_utf8_lossy(&captured).into_owned());
        });
        (format!("http://127.0.0.1:{port}"), rx)
    }

    /// Case-insensitive header-line check. hyper writes header NAMES in
    /// lowercase on the wire, so `request.contains("Authorization: …")` is a
    /// trap — but the URL/body assertions around it are case-sensitive on
    /// purpose (percent-encoded JSON), so lowercasing the whole request is
    /// not an option either.
    pub(crate) fn has_header(request: &str, header: &str) -> bool {
        request
            .to_ascii_lowercase()
            .contains(&header.to_ascii_lowercase())
    }

    fn find_head_end(bytes: &[u8]) -> Option<usize> {
        bytes
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|p| p + 4)
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Widget {
        id: String,
        count: i64,
    }

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(crate::StaticToken("tok-1".to_string())))
    }

    #[test]
    fn query_decodes_result_data_envelope() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"id":"w1","count":3}}}"#,
        );
        let out: Widget = client(&base).query("widgets.get").unwrap();
        assert_eq!(
            out,
            Widget {
                id: "w1".to_string(),
                count: 3
            }
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/widgets.get HTTP/1.1"));
        assert!(has_header(&request, "Authorization: Bearer tok-1"));
        // EXP-104: the client-version header rides every request.
        assert!(
            request.to_ascii_lowercase().contains("x-client-version: desktop/"),
            "missing client-version header: {request}"
        );
    }

    #[test]
    fn http_426_maps_to_upgrade_required() {
        // The min-version gate (EXP-104): a stale build is stopped, and this
        // must NOT be mistaken for Unauthorized (which would clear the token).
        let (base, _captured) = one_shot_server(
            426,
            r#"{"error":"client_upgrade_required","platform":"desktop","min":"0.9.0"}"#,
        );
        let result: Result<Widget, ApiError> = client(&base).query("widgets.get");
        assert!(matches!(result, Err(ApiError::UpgradeRequired)));
    }

    #[test]
    fn query_with_input_percent_encodes_raw_json() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":true}}"#);
        #[derive(Serialize)]
        struct Input {
            id: String,
        }
        let ok: bool = client(&base)
            .query_with_input(
                "issues.byId",
                &Input {
                    id: "a b".to_string(),
                },
            )
            .unwrap();
        assert!(ok);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // Raw JSON input (non-batched), RFC-3986 percent-encoded.
        assert!(
            request.starts_with(
                "GET /api/trpc/issues.byId?input=%7B%22id%22%3A%22a%20b%22%7D HTTP/1.1"
            ),
            "unexpected request line: {}",
            request.lines().next().unwrap_or_default()
        );
    }

    #[test]
    fn mutation_posts_raw_json_body() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"w2","count":1}}}"#);
        let out: Widget = client(&base)
            .mutation("widgets.create", &serde_json::json!({"name":"x"}))
            .unwrap();
        assert_eq!(out.id, "w2");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/widgets.create HTTP/1.1"));
        assert!(has_header(&request, "Content-Type: application/json"));
        assert!(request.ends_with(r#"{"name":"x"}"#), "body missing: {request}");
    }

    #[test]
    fn http_401_maps_to_unauthorized() {
        // The reauth signal, never an anonymous retry.
        let (base, _captured) = one_shot_server(
            401,
            r#"{"error":{"message":"UNAUTHORIZED","code":-32001,"data":{"code":"UNAUTHORIZED","httpStatus":401}}}"#,
        );
        let result: Result<Widget, ApiError> = client(&base).query("widgets.get");
        assert!(matches!(result, Err(ApiError::Unauthorized)));
    }

    #[test]
    fn http_error_carries_trpc_message() {
        let (base, _captured) = one_shot_server(
            403,
            r#"{"error":{"message":"Owner role required","code":-32003,"data":{"code":"FORBIDDEN","httpStatus":403}}}"#,
        );
        let result: Result<Widget, ApiError> = client(&base).query("widgets.get");
        match result {
            Err(ApiError::Http { status, message }) => {
                assert_eq!(status, 403);
                assert_eq!(message, "Owner role required");
            }
            other => panic!("expected Http error, got {other:?}"),
        }
    }

    #[test]
    fn malformed_envelope_is_decode_error() {
        let (base, _captured) = one_shot_server(200, r#"{"data":{"id":"w1","count":3}}"#);
        let result: Result<Widget, ApiError> = client(&base).query("widgets.get");
        assert!(matches!(result, Err(ApiError::Decode(_))));
    }

    #[test]
    fn get_bytes_returns_the_body_and_content_type() {
        // EXP-511: the attachment blob GET is a plain authenticated GET on a
        // non-tRPC path — no envelope, and the type rides the response header.
        let (base, captured) = one_shot_server_typed(200, "image/png", "PNGBYTES");
        let (bytes, content_type) = client(&base).get_bytes("/api/attachments/att-1").unwrap();
        assert_eq!(bytes, b"PNGBYTES");
        assert_eq!(content_type.as_deref(), Some("image/png"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/attachments/att-1 HTTP/1.1"));
        assert!(has_header(&request, "Authorization: Bearer tok-1"));
    }

    #[test]
    fn get_bytes_maps_a_dead_session_to_unauthorized() {
        let (base, _captured) = one_shot_server(401, r#"{"message":"Unauthorized"}"#);
        let result = client(&base).get_bytes("/api/attachments/att-1");
        assert!(matches!(result, Err(ApiError::Unauthorized)));
    }

    #[test]
    fn no_token_sends_no_authorization_header() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":true}}"#);
        let provider: Arc<dyn TokenProvider> = Arc::new(|| None);
        let client = TrpcClient::new(&base, provider);
        let _: bool = client.query("public.ping").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!has_header(&request, "Authorization:"));
    }
}
