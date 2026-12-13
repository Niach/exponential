//! HTTP transport + the per-shape long-poll loop (masterplan-v3 §5.3) —
//! the app's ONE shared blocking `reqwest` client over rustls (HTTP/2 where
//! the server offers it), one dedicated `std::thread` per shape.
//! gpui-free; a direct port of the proven iOS `ShapeClient.pollOnce`/`run`.
//!
//! Load-bearing rules baked in here (§5.6):
//!
//! * **No HTTP cache layer at all** (§5.6a). `reqwest` has no shared cache by
//!   default — exactly what we want. We never send `If-None-Match` /
//!   `If-Modified-Since`, never key anything by URL, and additionally send
//!   `Cache-Control: no-store` on every request as an explicit belt to the
//!   proxy's `cache-control: private, no-store` suspender. (A URL-keyed cache
//!   is what poisoned macOS `URLCache` with cross-auth empty snapshots.)
//! * **401 → hard Unauthorized, NEVER anonymous-degrade** (§5.6b), but only
//!   after the EXP-229 grace window: a prod deploy can answer a long-poll
//!   with a transient 401 (auth layer restarting), and instantly deleting the
//!   token on it logged users out mid-deploy. A thread that sees a 401 keeps
//!   retrying with the normal backoff until *uninterrupted consecutive* 401s
//!   have spanned [`UNAUTHORIZED_GRACE`] — any success or non-401 error
//!   resets the window, so a deploy's mixed 401/502/conn-refused stream can
//!   never accumulate into a logout. Once the grace is exceeded the rejection
//!   is terminal for the whole account pipeline: the first thread to reach it
//!   flips the shared stop flag (all 15 siblings exit at their next loop
//!   boundary), invokes the `on_unauthorized` callback (the app shell wires
//!   `AuthStore::handle_unauthorized` — it deletes the stored token), and
//!   emits [`ShapeDelta::Unauthorized`] exactly ONCE per account. No
//!   anonymous retry, ever.
//! * **409 / inline `must-refetch` → atomic refetch** (§5.6c). Mark the
//!   cursor (`offset=-1`, replacement handle when Electric sent one) WITHOUT
//!   touching table rows; the next poll re-snapshots and the batch gets a
//!   synthetic [`ShapeMessage::MustRefetch`] head so `apply_batch` runs the
//!   `DELETE FROM {table}` + fresh inserts in ONE commit — a reader never
//!   observes an empty table.
//! * **~90s read timeout on the live long-poll** — it MUST exceed the
//!   server's ~60s hold window, or every live request times out client-side
//!   and the loop degrades into a <1s hammering short-poll (the
//!   `long-poll-canary.md` failure mode). On top of that,
//!   [`MIN_LIVE_REPOLL`] guards the loop against a *misbehaving* server that
//!   answers live polls instantly: an idle live response never re-polls in
//!   under 1s.
//! * **Backoff** (§5.3): 500ms base, exponential, cap 30s, ±30% jitter per
//!   sleep, reset on the first success. Back off only on transport/5xx errors — never on `up-to-date`
//!   (that's the normal steady state).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::body::{for_each_message, DecodeError, ResponseBody, APPLY_BATCH};
use crate::protocol::{
    build_url, request_params, RowKey, ShapeMessage, ShapeResponseHeaders, ShapeState,
};
use crate::shapes::ShapeSpec;
use crate::store::{ShapeStore, StoreError};

/// Call-time token access (§5.7): evaluated at every request, never captured
/// once, so a re-login updates every in-flight loop's next request. `None`
/// parks the loop (signed out) — it never degrades to an anonymous request.
pub type TokenFn = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// The 401 report hook (§5.6b): the app shell passes
/// `AuthStore::unauthorized_handler_fn()` so the dead token is deleted and the
/// UI routes to login. Called with the account id, at most once per account.
pub type UnauthorizedFn = Arc<dyn Fn(&str) + Send + Sync>;

/// The 426 report hook (EXP-104): the app shell passes a closure that flips
/// the app into the blocking "Update required" state. Called at most once per
/// account pipeline. NO account id — the min-version gate is a property of the
/// whole binary, not one account (contrast [`UnauthorizedFn`]).
pub type UpgradeRequiredFn = Arc<dyn Fn() + Send + Sync>;

/// Read timeout for the blocking socket — MUST exceed the server's ~60s
/// long-poll hold window (§5.3; the `long-poll-canary.md` contract).
pub const LIVE_READ_TIMEOUT: Duration = Duration::from_secs(90);
/// EXP-533: read timeout for the catch-up poll a (re)started thread opens for
/// a shape that was ALREADY live — an offset-tail request the server answers
/// immediately, so holding 90s on one is pure dead time after a suspend, where
/// the h2 connection the request rode out on is already gone and only the
/// timeout will tell us. It does NOT cover snapshot-class polls (initial
/// snapshot, post-409 refetch): those are answered as fast as the bytes flow
/// and on a slow link legitimately outlast 30s, so they keep
/// [`LIVE_READ_TIMEOUT`] — cutting one short re-requests the same chunk
/// forever and the shape never progresses.
pub const CATCH_UP_TIMEOUT: Duration = Duration::from_secs(30);
/// TCP/TLS connect timeout.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Error backoff base / cap (§5.3).
pub const BACKOFF_BASE: Duration = Duration::from_millis(500);
pub const BACKOFF_CAP: Duration = Duration::from_secs(30);
/// EXP-229: how long *uninterrupted consecutive* 401s must persist before the
/// pipeline treats the token as dead (token deleted, login screen). A prod
/// deploy can bounce a long-poll off a restarting auth layer as a transient
/// 401; with the 500ms→30s backoff, 60s of nothing-but-401s is ~7 consecutive
/// rejections — far beyond any deploy blip, while a genuinely revoked session
/// still lands on the login screen within a minute.
pub const UNAUTHORIZED_GRACE: Duration = Duration::from_secs(60);
/// Pause after a 409/pending-refetch or a non-live no-progress poll (iOS
/// `pollOnce` "shouldPause" parity).
pub const REFETCH_PAUSE: Duration = Duration::from_millis(500);
/// #FEED-219: how long a [`ShapeSpec::may_be_absent`] shape waits after its
/// 404 before probing again (the server may deploy it meanwhile).
pub const NOT_SERVED_PARK: Duration = Duration::from_secs(300);
/// Park interval while signed out (no token yet).
pub const SIGNED_OUT_PARK: Duration = Duration::from_secs(2);
/// The <1s repeat guard (Phase-2 gate): an idle live poll (no row ops) never
/// re-polls in under this interval, even against a server that answers live
/// requests instantly instead of holding them.
pub const MIN_LIVE_REPOLL: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// Transport (trait-injected for tests, the shared reqwest client in production)
// ---------------------------------------------------------------------------

/// A raw shape-proxy response. Non-2xx statuses come back as `Ok` responses —
/// only DNS/TCP/TLS/timeout failures are [`TransportError`]s — so the
/// 401/409 state machine lives in ONE place ([`ShapeClient::poll_once`]).
#[derive(Debug)]
pub struct TransportResponse {
    pub status: u16,
    /// Raw `(name, value)` pairs; names matched case-insensitively downstream.
    pub headers: Vec<(String, String)>,
    /// #ERR-54: spooled (a big body to a temp file), never one whole buffer.
    pub body: ResponseBody,
}

/// DNS / TCP / TLS / timeout — transient; the loop retries with backoff.
#[derive(Debug, Clone)]
pub struct TransportError(pub String);

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "transport: {}", self.0)
    }
}

impl std::error::Error for TransportError {}

/// The blocking HTTP seam (§5.3 testing guidance): production is
/// [`HttpTransport`]; tests inject an in-process server or a scripted impl.
///
/// Contract for implementors: **no caching of any kind** (§5.6a) — every
/// `fetch` must hit the network; and `timeout` must be honoured as given (the
/// caller passes [`LIVE_READ_TIMEOUT`] for a held long-poll, which MUST
/// exceed the server's ~60s hold window, and [`CATCH_UP_TIMEOUT`] for a poll
/// the server answers immediately).
pub trait ShapeTransport: Send + Sync {
    fn fetch(
        &self,
        url: &str,
        bearer: &str,
        timeout: Duration,
    ) -> Result<TransportResponse, TransportError>;
}

/// Production transport: the app's ONE shared blocking `reqwest` client over
/// rustls (§5.3 crate choice — no async runtime under gpui's executor;
/// reqwest's blocking client keeps its runtime on a private background thread).
/// **No cache middleware, ever.**
///
/// EXP-304: this used to be a `ureq::Agent`, which is HTTP/1.1-only and — with
/// ureq's default of ONE idle connection per host — had the 16 shape threads
/// re-dialling constantly. reqwest negotiates HTTP/2 via ALPN and multiplexes
/// all 15 long-polls (plus tRPC, which shares this client) onto one connection.
///
/// FEED-69: the client is read per poll, never stored, so a rebuilt one (dead
/// connection pool) reaches every shape thread at its next request.
pub struct HttpTransport {}

impl HttpTransport {
    pub fn new() -> Self {
        Self {}
    }
}

impl Default for HttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapeTransport for HttpTransport {
    fn fetch(
        &self,
        url: &str,
        bearer: &str,
        timeout: Duration,
    ) -> Result<TransportResponse, TransportError> {
        let client = api::http::shared().map_err(|e| TransportError(e.to_string()))?;
        let result = client
            .get(url)
            // The shared client's 30s default is for ordinary calls; a live
            // long-poll MUST outlast the server's ~60s hold or every idle poll
            // times out client-side and the loop degrades into a hammering
            // short-poll (the long-poll-canary.md failure mode). The caller
            // picks LIVE_READ_TIMEOUT or CATCH_UP_TIMEOUT per poll.
            .timeout(timeout)
            .header("Authorization", format!("Bearer {bearer}"))
            .header("Accept", "application/json")
            // Explicit no-cache discipline (§5.6a) — belt to the proxy's
            // `private, no-store` suspender. Never If-None-Match/-Modified.
            .header("Cache-Control", "no-store")
            // EXP-104: the client-version header so a stale build's shape polls
            // are 426-gated just like tRPC.
            .header(
                domain::client_version::CLIENT_VERSION_HEADER,
                domain::client_version::client_version_header_value(),
            )
            .send();
        // Non-2xx is a *response* (the 401/409 machine handles it), not a
        // transport failure — and unlike ureq, reqwest already models it that
        // way, so there is nothing to unwrap here.
        let response = match result {
            Ok(response) => response,
            Err(e) => {
                // FEED-69: the cause chain, not just "error sending request",
                // and one more strike against the pooled connection when the
                // failure is the connection's (a plain timeout is not).
                api::http::record_request_error(&e);
                return Err(TransportError(api::http::error_chain(&e)));
            }
        };
        api::http::record_success();
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    value.to_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        // #ERR-54: spool, never `bytes()`: a snapshot chunk is ~10.5 MB, and
        // after a handle rotation every shape thread held its whole chunk
        // (plus a copy, a Value tree and a Vec of messages) at once. The
        // read finishes here, so the store's writer is never held across
        // the network.
        let body = ResponseBody::spool(response)
            .map_err(|e| TransportError(format!("body read: {e}")))?;
        Ok(TransportResponse {
            status,
            headers,
            body,
        })
    }
}

// ---------------------------------------------------------------------------
// Outward deltas (the gpui-free boundary — §5.8)
// ---------------------------------------------------------------------------

/// What a shape thread emits over the `flume::Sender<ShapeDelta>` after each
/// batch commits (§5.8). The collections layer (the only gpui seam) drains
/// these on a foreground task and re-hydrates from the read-only SQLite
/// connection — the channel carries change *notifications*, not row data.
#[derive(Debug, Clone)]
pub enum ShapeDelta {
    /// A batch committed to SQLite for `shape`.
    Applied {
        account_id: String,
        /// Shape/table name (snake_case, == [`ShapeSpec::name`]).
        shape: &'static str,
        /// The row keys this batch upserted/deleted. Empty for a pure
        /// `up-to-date` heartbeat.
        keys: Vec<RowKey>,
        /// The batch atomically replaced the WHOLE table (§5.6c refetch) —
        /// re-hydrate the table wholesale, point reads are not enough.
        full_replace: bool,
        /// The batch carried `up-to-date` — the shape is at head (feeds
        /// `wait_for_first_sync`, §5.10).
        up_to_date: bool,
    },
    /// The session token was rejected (hard 401). Emitted at
    /// most ONCE per account; the pipeline is already tearing itself down.
    /// The UI must route this account to the login screen — never render an
    /// empty board, never retry anonymously.
    Unauthorized { account_id: String },
    /// A poll failed transiently (transport / non-2xx HTTP / store) and the
    /// loop is backing off — feeds the EXP-501 offline health tracker. NOT
    /// emitted for 401s (the EXP-229 grace / [`ShapeDelta::Unauthorized`] own
    /// that story) nor 426 (the EXP-104 update gate owns the whole window).
    PollFailed {
        account_id: String,
        shape: &'static str,
        /// The [`ShapeError`] display string, for diagnostics.
        error: String,
    },
    /// EXP-533: the account's pipeline was torn down and rebuilt
    /// ([`crate::SyncManager::restart_account`]) — by the wake watchdog, the
    /// offline banner's Retry, a window activation, or a membership change.
    /// Emitted by the MANAGER, not a shape thread, so every restart path
    /// stamps the catch-up exactly once.
    PipelineRestarted { account_id: String },
}

/// #FEED-245: fold a backlog of deltas into one batch per (account, shape).
///
/// The foreground drain applies deltas one at a time, each with a hop to the
/// background executor and back. Under a congested main thread (a dozen live
/// agent sessions) every shape's idle `up-to-date` beat alone outran it: the
/// queue grew to minutes, the collections (and the pickup that plans from
/// them) lagged with it, and a new `queued` session waited ~8 minutes for
/// its device while direct (eNet) messages still arrived at once. An
/// `Applied` delta only NOTIFIES (its rows are re-read from SQLite), so a run
/// of them merges losslessly: the union of keys (first seen first), any full
/// replace, any `up-to-date`. Every other delta stays where it was and splits
/// the runs, so a 401 or a restart is still seen in order.
pub fn coalesce_deltas(deltas: impl IntoIterator<Item = ShapeDelta>) -> Vec<ShapeDelta> {
    let mut out: Vec<ShapeDelta> = Vec::new();
    // Index into `out` of each (account, shape) batch of the current run.
    let mut run: std::collections::HashMap<(String, &'static str), usize> = std::collections::HashMap::new();
    let mut seen: std::collections::HashMap<usize, std::collections::HashSet<RowKey>> = std::collections::HashMap::new();
    for delta in deltas {
        let ShapeDelta::Applied { account_id, shape, keys, full_replace, up_to_date } = delta else {
            run.clear();
            seen.clear();
            out.push(delta);
            continue;
        };
        match run.get(&(account_id.clone(), shape)) {
            Some(&at) => {
                let known = seen.entry(at).or_default();
                if let ShapeDelta::Applied {
                    keys: merged,
                    full_replace: merged_full,
                    up_to_date: merged_up,
                    ..
                } = &mut out[at]
                {
                    for key in keys {
                        if known.insert(key.clone()) {
                            merged.push(key);
                        }
                    }
                    *merged_full |= full_replace;
                    *merged_up |= up_to_date;
                }
            }
            None => {
                let at = out.len();
                let mut known = std::collections::HashSet::with_capacity(keys.len());
                let keys: Vec<RowKey> = keys.into_iter().filter(|key| known.insert(key.clone())).collect();
                seen.insert(at, known);
                run.insert((account_id.clone(), shape), at);
                out.push(ShapeDelta::Applied { account_id, shape, keys, full_replace, up_to_date });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Poll errors / outcome
// ---------------------------------------------------------------------------

/// One poll's failure modes (iOS `ShapeError` parity).
#[derive(Debug)]
pub enum ShapeError {
    /// Hard 401 — terminal for the account pipeline (§5.6b).
    Unauthorized,
    /// HTTP 426 — the min-version gate (EXP-104). Terminal like the 401 path
    /// (stop polling), but the token is left intact.
    UpgradeRequired,
    /// Any other non-2xx status — transient, retried with backoff.
    Http(u16),
    Transport(TransportError),
    Store(StoreError),
    /// #ERR-54: the body broke half way (a cut connection, a truncated
    /// spool); its transaction rolled back and the cursor stays put.
    Decode(String),
}

impl From<StoreError> for ShapeError {
    fn from(e: StoreError) -> Self {
        ShapeError::Store(e)
    }
}

impl std::fmt::Display for ShapeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShapeError::Unauthorized => write!(f, "unauthorized (session token rejected)"),
            ShapeError::UpgradeRequired => write!(f, "client upgrade required (426)"),
            ShapeError::Http(status) => write!(f, "http {status}"),
            ShapeError::Transport(e) => write!(f, "{e}"),
            ShapeError::Store(e) => write!(f, "store: {e}"),
            ShapeError::Decode(e) => write!(f, "decode: {e}"),
        }
    }
}

impl std::error::Error for ShapeError {}

/// What one successful poll tells the loop about pacing.
struct PollOutcome {
    /// Pause [`REFETCH_PAUSE`] before the next poll: a refetch is pending
    /// (409 / inline must-refetch) or a non-live poll made no progress
    /// (iOS `pollOnce` return-bool parity).
    pause: bool,
    /// This was a live long-poll that carried no row ops — subject to the
    /// [`MIN_LIVE_REPOLL`] <1s repeat guard.
    idle_live: bool,
    /// EXP-2394: the server refused the request (400) and the shape was
    /// marked for a resnapshot. Not a success: the loop waits out the capped
    /// exponential error backoff (and keeps climbing it) instead of the flat
    /// [`REFETCH_PAUSE`], so a server that keeps answering 400 isn't hammered.
    back_off: bool,
}

// ---------------------------------------------------------------------------
// ShapeClient
// ---------------------------------------------------------------------------

/// Everything one shape thread needs. Built by the `SyncManager` (one per
/// shape per account); `unauthorized_reported` is shared by all 15 threads of
/// an account so the 401 signal fires exactly once.
pub struct ShapeClientConfig {
    pub account_id: String,
    /// Normalized instance base URL (`https://app.exponential.at`).
    pub base_url: String,
    pub spec: &'static ShapeSpec,
    pub store: Arc<ShapeStore>,
    pub token: TokenFn,
    pub transport: Arc<dyn ShapeTransport>,
    pub deltas: flume::Sender<ShapeDelta>,
    /// Per-ACCOUNT dedupe flag for the 401 signal (§5.6b: 15 threads may all
    /// 401 at the same instant; exactly one reports).
    pub unauthorized_reported: Arc<AtomicBool>,
    /// The app-shell hook that deletes the stored token + routes to login
    /// (`AuthStore::handle_unauthorized`). Optional so headless tests can
    /// observe the delta alone.
    pub on_unauthorized: Option<UnauthorizedFn>,
    /// Per-ACCOUNT dedupe flag for the 426 signal (EXP-104), mirroring
    /// `unauthorized_reported`: the shape threads may all 426 at once; exactly
    /// one reports.
    pub upgrade_required_reported: Arc<AtomicBool>,
    /// The app-shell hook that flips the app into the blocking "Update
    /// required" state (EXP-104). Optional so headless tests can assert the
    /// loop teardown alone.
    pub on_upgrade_required: Option<UpgradeRequiredFn>,
    /// EXP-229: uninterrupted consecutive 401s must span this window before
    /// the pipeline tears down (production: [`UNAUTHORIZED_GRACE`]).
    /// `Duration::ZERO` restores the legacy first-401-is-terminal behavior
    /// (tests).
    pub unauthorized_grace: Duration,
}

/// One shape's blocking long-poll engine. [`ShapeClient::run`] is the thread
/// body; everything else is the §5.3 poll state machine.
pub struct ShapeClient {
    cfg: ShapeClientConfig,
}

impl ShapeClient {
    pub fn new(cfg: ShapeClientConfig) -> Self {
        Self { cfg }
    }

    /// The §5.3 poll loop — runs until `stop` flips or a hard 401 (past the
    /// EXP-229 grace window) tears the account pipeline down. Cooperative
    /// cancellation: the flag is checked before every request and between
    /// every sleep slice; an in-flight live read can linger up to
    /// [`LIVE_READ_TIMEOUT`], but its result is discarded (checked again
    /// before apply) and the thread exits at the next boundary.
    pub fn run(&self, stop: &Arc<AtomicBool>) {
        let mut backoff = BACKOFF_BASE;
        // EXP-229: start of the current uninterrupted 401 streak — `None`
        // while the last outcome was anything but a 401.
        let mut unauthorized_since: Option<Instant> = None;
        // Transient `electric-cursor` echo (§5.2) — per-loop memory, never
        // persisted.
        let mut cursor: Option<String> = None;
        // EXP-533: `is_live` is PERSISTED, so a thread that starts against an
        // already-live shape would open a 90s held long-poll as its FIRST
        // request. After a suspend (or any restart) that request rides the
        // dead h2 connection this pipeline was just rebuilt to escape, and we
        // learn nothing until it times out. The first poll of every
        // (re)started thread is therefore a plain catch-up: non-live, short
        // timeout, answered immediately. Nothing is persisted — `after_apply`
        // re-derives liveness from `up-to-date` exactly as before.
        let mut catch_up_first = true;
        while !stop.load(Ordering::Relaxed) {
            let Some(token) = (self.cfg.token)() else {
                // Signed out / token not yet resolved: park, NEVER go
                // anonymous (§5.6b; requireAuth shapes would hard-401).
                sleep_with_stop(stop, SIGNED_OUT_PARK);
                continue;
            };
            let started = Instant::now();
            match self.poll_once(&token, &mut cursor, stop, catch_up_first) {
                Ok(outcome) if outcome.back_off => {
                    // EXP-2394: a 400 resnapshot — same capped, jittered
                    // backoff as a transport error; only a real success
                    // resets it.
                    unauthorized_since = None;
                    catch_up_first = false;
                    sleep_with_stop(stop, api::http::jittered(backoff));
                    backoff = (backoff * 2).min(BACKOFF_CAP);
                }
                Ok(outcome) => {
                    backoff = BACKOFF_BASE; // reset on success (§5.3)
                    unauthorized_since = None;
                    catch_up_first = false;
                    if outcome.pause {
                        sleep_with_stop(stop, REFETCH_PAUSE);
                    } else if outcome.idle_live {
                        // <1s repeat guard: a live poll that came back idle
                        // in under MIN_LIVE_REPOLL waits out the remainder —
                        // the loop can never degrade into a tight spin even
                        // against a server that answers instantly.
                        let elapsed = started.elapsed();
                        if elapsed < MIN_LIVE_REPOLL {
                            sleep_with_stop(stop, MIN_LIVE_REPOLL - elapsed);
                        }
                    }
                }
                Err(ShapeError::Unauthorized) => {
                    // EXP-229: retry within the grace window — a deploy can
                    // 401 transiently and instant teardown deleted the token.
                    // `>=` with `get_or_insert_with` makes `Duration::ZERO`
                    // fire on the very first 401 (the legacy semantics the
                    // teardown tests pin).
                    let since = *unauthorized_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= self.cfg.unauthorized_grace {
                        // §5.6b: terminal for the whole account pipeline.
                        self.report_unauthorized(stop);
                        return;
                    }
                    log::warn!(
                        "[sync {}::{}] 401 within grace ({:?} elapsed) — retrying",
                        self.cfg.account_id,
                        self.cfg.spec.name,
                        since.elapsed()
                    );
                    sleep_with_stop(stop, api::http::jittered(backoff));
                    backoff = (backoff * 2).min(BACKOFF_CAP);
                }
                Err(ShapeError::UpgradeRequired) => {
                    // EXP-104: terminal like the 401 path — stop polling — but
                    // the token is left intact (the session is fine; the build
                    // is stale).
                    self.report_upgrade_required(stop);
                    return;
                }
                Err(ShapeError::Http(404)) if self.cfg.spec.may_be_absent() => {
                    // #FEED-219: a server that predates this shape — not an
                    // outage, so no PollFailed; probe again later.
                    log::info!(
                        "[sync {}::{}] not served yet (404); parking",
                        self.cfg.account_id,
                        self.cfg.spec.name
                    );
                    unauthorized_since = None;
                    backoff = BACKOFF_BASE;
                    sleep_with_stop(stop, NOT_SERVED_PARK);
                }
                Err(err) => {
                    log::warn!(
                        "[sync {}::{}] {err}",
                        self.cfg.account_id,
                        self.cfg.spec.name
                    );
                    self.emit_poll_failed(&err);
                    unauthorized_since = None; // a non-401 outcome breaks the streak
                    // Jittered: every shape thread of every client fails in
                    // the same instant on a deploy, and must not come back so.
                    sleep_with_stop(stop, api::http::jittered(backoff));
                    backoff = (backoff * 2).min(BACKOFF_CAP); // cap 30s (§5.3)
                }
            }
        }
    }

    /// Direct port of iOS `ShapeClient.pollOnce` (§5.3/§5.6). One request,
    /// one applied batch, one cursor persist — all driven by the *persisted*
    /// [`ShapeState`] so a quit between a 409 and its refetch still resumes
    /// into the atomic replacement.
    fn poll_once(
        &self,
        token: &str,
        cursor: &mut Option<String>,
        stop: &Arc<AtomicBool>,
        catch_up: bool,
    ) -> Result<PollOutcome, ShapeError> {
        let spec = self.cfg.spec;
        let mut saved = self
            .cfg
            .store
            .shape_state(spec.name)
            .map_err(ShapeError::Store)?;
        // Read BEFORE the catch-up override below clears `is_live`: was this
        // shape already live (and not mid-refetch) when the thread (re)started?
        // Only then is the first poll a plain offset-tail the server answers
        // immediately, and only then may it take the short timeout.
        let saved_was_live = saved
            .as_ref()
            .is_some_and(|s| s.is_live && !s.needs_refetch);
        if catch_up {
            // EXP-533: force THIS poll non-live. In-memory only — the store
            // keeps its persisted `is_live`, and `after_apply` below reads
            // the same (cleared) value, so a catch-up that reaches
            // `up-to-date` goes live immediately and one that doesn't stays
            // in catch-up. Nothing else observes the flag.
            if let Some(state) = saved.as_mut() {
                state.is_live = false;
            }
        }
        let saved = saved;
        let refetching = saved.as_ref().is_some_and(|s| s.needs_refetch);
        let was_live = saved.as_ref().is_some_and(|s| s.is_live) && !refetching;

        // The client sends ONLY offset/handle/live/cursor — NEVER `where` or
        // `columns` (§5.2, load-bearing: sorted-where identity + the
        // issue_subscribers email exclusion are inherited from the proxy).
        let params = request_params(saved.as_ref(), cursor.as_deref());
        let url = build_url(&self.cfg.base_url, spec.path, &params);
        // Dev-only request trace (§5.11 runtime gates 3/6: cursor resume +
        // long-poll cadence are verified off this line). Env-gated, never on
        // by default; the URL carries no secrets (the bearer is a header).
        if std::env::var_os("EXP_SYNC_LOG").is_some() {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            eprintln!("[sync-log {ts}] {} GET {url}", spec.name);
        }
        // EXP-533: only the catch-up poll of an already-live shape is a
        // guaranteed-immediate answer; everything else (a live long-poll the
        // server HOLDS, and every snapshot-class transfer) needs the full read
        // window.
        let timeout = poll_timeout(catch_up, saved_was_live);
        let response = self
            .cfg
            .transport
            .fetch(&url, token, timeout)
            .map_err(ShapeError::Transport)?;

        // Stopped while the read was in flight (sign-out/quit): discard the
        // result without touching the store.
        if stop.load(Ordering::Relaxed) {
            return Ok(PollOutcome {
                pause: false,
                idle_live: false,
                back_off: false,
            });
        }

        let headers = ShapeResponseHeaders::from_pairs(
            response
                .headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        );

        if response.status == 401 {
            return Err(ShapeError::Unauthorized);
        }
        if response.status == 426 {
            // EXP-104 min-version gate — before the generic non-2xx path so a
            // stale build tears down instead of backing off forever.
            return Err(ShapeError::UpgradeRequired);
        }
        if response.status == 409 {
            // The shape rotated (§5.6c step 1): persist the refetch marker
            // with Electric's replacement handle — do NOT delete table rows;
            // stale rows stay visible until the refetch replaces them
            // atomically.
            self.cfg
                .store
                .mark_needs_refetch(spec.name, headers.handle.as_deref())
                .map_err(ShapeError::Store)?;
            *cursor = None;
            return Ok(PollOutcome {
                pause: true,
                idle_live: false,
                back_off: false,
            });
        }
        if response.status == 400 {
            // EXP-624: a 400 here is DETERMINISTIC — the offset/handle pair we
            // resumed with is one this Electric no longer understands (a shape
            // definition or handle mismatch a future Electric may report as
            // 400 rather than 409). Retrying it at backoff would wedge the
            // shape forever on a request that can never succeed, so take the
            // 409 path instead: mark the refetch, drop the cursor, and let the
            // next poll resnapshot from scratch. Stale rows stay visible until
            // that refetch replaces them atomically. EXP-2394: but at backoff —
            // a server that keeps answering 400 (a bad column, a deploy in
            // progress) must not get a resnapshot every 500ms from every client.
            log::warn!(
                "sync {}: 400 from the shape endpoint — resnapshotting",
                spec.name
            );
            self.cfg
                .store
                .mark_needs_refetch(spec.name, headers.handle.as_deref())
                .map_err(ShapeError::Store)?;
            *cursor = None;
            return Ok(PollOutcome {
                pause: true,
                idle_live: false,
                back_off: true,
            });
        }
        if !(200..300).contains(&response.status) {
            return Err(ShapeError::Http(response.status));
        }

        // #ERR-54: decode the (spooled) body ONE message at a time and apply
        // it APPLY_BATCH at a time, all inside the response's ONE transaction
        // (rows + cursor, §5.4): a shape thread holds one batch, not a
        // decoded chunk.
        let mut body = response.body;
        let streamed = self.cfg.store.with_batch(spec, |tx| -> Result<(Streamed, bool), ShapeError> {
            let mut s = Streamed::default();
            let mut pending: Vec<ShapeMessage> = Vec::with_capacity(APPLY_BATCH);
            let reader = body
                .reader()
                .map_err(|e| ShapeError::Transport(TransportError(format!("body read: {e}"))))?;
            let decoded = for_each_message(reader, spec.composite_keys(), |msg| -> Result<(), Halt> {
                match &msg {
                    ShapeMessage::MustRefetch => {
                        // Inline must-refetch (§5.6c). Inside a refetch the
                        // wipe is already in this transaction: roll it all
                        // back, the stale rows stay, and the marker below
                        // re-snapshots. Otherwise the rows riding alongside
                        // still apply.
                        s.inline_refetch = true;
                        return if refetching { Err(Halt::Refetch) } else { Ok(()) };
                    }
                    ShapeMessage::UpToDate => s.saw_up_to_date = true,
                    ShapeMessage::Insert { key, .. }
                    | ShapeMessage::Update { key, .. }
                    | ShapeMessage::Delete { key } => s.keys.push(key.clone()),
                }
                // Post-409/inline refetch: THIS response is the fresh
                // snapshot. The synthetic MustRefetch head runs DELETE + the
                // fresh INSERTs inside one commit (§5.6c step 2) — a reader
                // never observes an empty table.
                if refetching && s.messages == 0 {
                    pending.push(ShapeMessage::MustRefetch);
                }
                s.messages += 1;
                pending.push(msg);
                if pending.len() >= APPLY_BATCH {
                    tx.apply(&pending).map_err(Halt::Store)?;
                    pending.clear();
                }
                Ok(())
            });
            match decoded {
                Ok(summary) => s.snapshot_end = summary.snapshot_end,
                Err(DecodeError::Sink(Halt::Refetch)) => return Ok((s, false)),
                Err(DecodeError::Sink(Halt::Store(e))) => return Err(ShapeError::Store(e)),
                Err(DecodeError::Json(e)) => return Err(ShapeError::Decode(e)),
            }
            if refetching && s.messages == 0 {
                // §5.6c hardening: a refetch response that decoded to ZERO
                // messages must NOT blindly run the DELETE head or adopt the
                // response cursor: that would persist an empty table AND
                // clear the refetch marker — the "all issues vanished"
                // symptom, made durable. The ONE legitimate zero-message form
                // is a genuinely empty snapshot, which live Electric (1.6.9)
                // sends as a LONE `snapshot-end` control (no rows, no
                // `up-to-date` — that only arrives on the follow-up poll).
                // Only that form may complete the swap; anything else
                // (empty/malformed body) keeps the marker and stale rows and
                // retries after the pause.
                if !s.snapshot_end {
                    s.kept_marker = true;
                    return Ok((s, false));
                }
                pending.push(ShapeMessage::MustRefetch);
            }
            if !pending.is_empty() {
                tx.apply(&pending)?;
            }
            // The dead handle/offset of an inline must-refetch response is
            // never persisted. Otherwise rows + cursor commit together; a
            // response without handle/offset applies its rows and leaves the
            // cursor (at-least-once + idempotent upserts). Only up-to-date
            // flips the shape live (§5.2 — snapshot-end never does).
            if !s.inline_refetch {
                if let Some(state) = ShapeState::after_apply(&headers, saved.as_ref(), s.saw_up_to_date) {
                    tx.set_state(&state)?;
                }
            }
            Ok((s, true))
        })?;

        if streamed.inline_refetch {
            // Inline must-refetch (§5.6c): whatever rode alongside is applied
            // (outside a refetch), then the refetch is marked (no replacement
            // handle — the inline case carries none).
            if !refetching && !streamed.keys.is_empty() {
                self.emit_applied(streamed.keys, false, false);
            }
            self.cfg
                .store
                .mark_needs_refetch(spec.name, None)
                .map_err(ShapeError::Store)?;
            *cursor = None;
            return Ok(PollOutcome {
                pause: true,
                idle_live: false,
                back_off: false,
            });
        }
        if streamed.kept_marker {
            return Ok(PollOutcome {
                pause: true,
                idle_live: false,
                back_off: false,
            });
        }

        let saw_up_to_date = streamed.saw_up_to_date;
        let progressed = streamed.messages > 0 || refetching;
        let keys = streamed.keys;
        let has_row_ops = !keys.is_empty() || refetching;
        if has_row_ops || saw_up_to_date {
            self.emit_applied(keys, refetching, saw_up_to_date);
        }

        // Transient cursor echo for the next live poll (§5.2).
        *cursor = headers.cursor.clone();

        Ok(PollOutcome {
            // iOS parity: pace when a NON-live poll made no progress, so a
            // response that never reaches up-to-date can't spin-request.
            pause: !was_live && !saw_up_to_date && !progressed,
            idle_live: was_live && !has_row_ops,
            back_off: false,
        })
    }

    fn emit_applied(&self, keys: Vec<RowKey>, full_replace: bool, up_to_date: bool) {
        let _ = self.cfg.deltas.send(ShapeDelta::Applied {
            account_id: self.cfg.account_id.clone(),
            shape: self.cfg.spec.name,
            keys,
            full_replace,
            up_to_date,
        });
    }

    fn emit_poll_failed(&self, err: &ShapeError) {
        let _ = self.cfg.deltas.send(ShapeDelta::PollFailed {
            account_id: self.cfg.account_id.clone(),
            shape: self.cfg.spec.name,
            error: err.to_string(),
        });
    }

    /// §5.6b, once per ACCOUNT: flip the shared stop flag (all 15 sibling
    /// threads exit at their next loop boundary — none keeps polling with the
    /// dead token), run the app-shell hook (deletes the stored token, routes
    /// to login), emit [`ShapeDelta::Unauthorized`].
    fn report_unauthorized(&self, stop: &Arc<AtomicBool>) {
        stop.store(true, Ordering::Relaxed);
        if !self.cfg.unauthorized_reported.swap(true, Ordering::SeqCst) {
            log::warn!(
                "[sync {}::{}] hard 401 — tearing down the account pipeline",
                self.cfg.account_id,
                self.cfg.spec.name
            );
            if let Some(hook) = &self.cfg.on_unauthorized {
                hook(&self.cfg.account_id);
            }
            let _ = self.cfg.deltas.send(ShapeDelta::Unauthorized {
                account_id: self.cfg.account_id.clone(),
            });
        }
    }

    /// EXP-104, once per ACCOUNT: flip the shared stop flag (all sibling
    /// threads exit at their next loop boundary — none keeps polling a build
    /// the server refuses) and run the app-shell hook (flips the app into the
    /// blocking "Update required" state). Mirrors [`Self::report_unauthorized`]
    /// but emits NO delta and NEVER touches the stored token — the session is
    /// valid; only the binary is stale.
    fn report_upgrade_required(&self, stop: &Arc<AtomicBool>) {
        stop.store(true, Ordering::Relaxed);
        if !self
            .cfg
            .upgrade_required_reported
            .swap(true, Ordering::SeqCst)
        {
            log::warn!(
                "[sync {}::{}] HTTP 426 — client too old; stopping polling and gating the app",
                self.cfg.account_id,
                self.cfg.spec.name
            );
            if let Some(hook) = &self.cfg.on_upgrade_required {
                hook();
            }
        }
    }
}

/// #ERR-54: what one streamed response held, beside the rows it applied.
#[derive(Default)]
struct Streamed {
    /// The row keys it upserted/deleted (controls carry none).
    keys: Vec<RowKey>,
    /// Messages applied (controls included, the synthetic head not).
    messages: usize,
    saw_up_to_date: bool,
    snapshot_end: bool,
    /// It carried an inline `must-refetch`.
    inline_refetch: bool,
    /// A refetch response with nothing to swap in: rolled back, marker kept.
    kept_marker: bool,
}

/// Why the streamed apply stopped early.
enum Halt {
    /// An inline must-refetch inside a refetch: roll the response back.
    Refetch,
    Store(StoreError),
}

/// EXP-533: which read timeout one poll takes. The short [`CATCH_UP_TIMEOUT`]
/// is ONLY for the first poll of a (re)started thread whose shape was already
/// live and is not refetching — an offset-tail request the server answers at
/// once, where a stale post-suspend connection would otherwise burn 90s. Every
/// other poll takes [`LIVE_READ_TIMEOUT`]: a live long-poll because the server
/// HOLDS it ~60s, and a snapshot-class poll (initial snapshot, post-409
/// refetch chunk) because it streams for as long as the link needs — timing
/// one out leaves the store untouched and the next poll re-requests the very
/// same chunk, so a bandwidth-bound shape would never progress.
pub(crate) fn poll_timeout(catch_up: bool, saved_was_live: bool) -> Duration {
    if catch_up && saved_was_live {
        CATCH_UP_TIMEOUT
    } else {
        LIVE_READ_TIMEOUT
    }
}

/// Sleep `total` in short slices, returning early the moment `stop` flips —
/// keeps sign-out/quit teardown inside ~100ms even mid-backoff (§5.3).
pub(crate) fn sleep_with_stop(stop: &Arc<AtomicBool>, total: Duration) {
    const SLICE: Duration = Duration::from_millis(50);
    let deadline = Instant::now() + total;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        std::thread::sleep(SLICE.min(deadline - now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(account: &str, shape: &'static str, keys: &[&str], full_replace: bool, up_to_date: bool) -> ShapeDelta {
        ShapeDelta::Applied {
            account_id: account.into(),
            shape,
            keys: keys.iter().map(|key| RowKey::Single((*key).into())).collect(),
            full_replace,
            up_to_date,
        }
    }

    fn summary(deltas: &[ShapeDelta]) -> Vec<String> {
        deltas
            .iter()
            .map(|delta| match delta {
                ShapeDelta::Applied { account_id, shape, keys, full_replace, up_to_date } => {
                    let keys: Vec<String> = keys
                        .iter()
                        .map(|key| match key {
                            RowKey::Single(id) => id.clone(),
                            RowKey::Pair(a, b) => format!("{a}/{b}"),
                        })
                        .collect();
                    format!("{account_id}:{shape}[{}]{}{}", keys.join(","), if *full_replace { " full" } else { "" }, if *up_to_date { " live" } else { "" })
                }
                ShapeDelta::Unauthorized { account_id } => format!("401 {account_id}"),
                ShapeDelta::PollFailed { account_id, shape, .. } => format!("failed {account_id}:{shape}"),
                ShapeDelta::PipelineRestarted { account_id } => format!("restarted {account_id}"),
            })
            .collect()
    }

    /// #FEED-245: a new `queued` session queued behind minutes of idle
    /// beats is ONE batch of its shape, not the tail of a backlog.
    #[test]
    fn a_backlog_folds_into_one_batch_per_shape() {
        let mut backlog = Vec::new();
        for _ in 0..200 {
            for shape in ["messages", "events", "sessions", "issues"] {
                backlog.push(applied("a", shape, &[], false, true));
            }
        }
        backlog.push(applied("a", "sessions", &["new-root"], false, false));
        backlog.push(applied("a", "messages", &["m1", "m2"], false, false));
        backlog.push(applied("a", "sessions", &["new-root", "child"], false, true));
        let folded = coalesce_deltas(backlog);
        assert_eq!(
            summary(&folded),
            ["a:messages[m1,m2] live", "a:events[] live", "a:sessions[new-root,child] live", "a:issues[] live"]
        );
    }

    #[test]
    fn a_full_replace_wins_and_accounts_stay_apart() {
        let folded = coalesce_deltas([
            applied("a", "sessions", &["s1"], false, false),
            applied("b", "sessions", &["s9"], false, false),
            applied("a", "sessions", &[], true, false),
        ]);
        assert_eq!(summary(&folded), ["a:sessions[s1] full", "b:sessions[s9]"]);
    }

    #[test]
    fn other_deltas_keep_their_place_and_split_the_runs() {
        let folded = coalesce_deltas([
            applied("a", "sessions", &["s1"], false, false),
            ShapeDelta::PollFailed { account_id: "a".into(), shape: "sessions", error: "timeout".into() },
            applied("a", "sessions", &["s2"], false, true),
            applied("a", "sessions", &["s3"], false, false),
            ShapeDelta::Unauthorized { account_id: "a".into() },
            applied("a", "sessions", &["s4"], false, false),
        ]);
        assert_eq!(
            summary(&folded),
            ["a:sessions[s1]", "failed a:sessions", "a:sessions[s2,s3] live", "401 a", "a:sessions[s4]"]
        );
    }

    #[test]
    fn sleep_with_stop_returns_early_on_stop() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let started = Instant::now();
            sleep_with_stop(&stop2, Duration::from_secs(10));
            started.elapsed()
        });
        std::thread::sleep(Duration::from_millis(120));
        stop.store(true, Ordering::Relaxed);
        let elapsed = handle.join().unwrap();
        assert!(elapsed < Duration::from_secs(1), "returned in {elapsed:?}");
    }

    #[test]
    fn read_timeout_exceeds_the_server_hold_window() {
        // §5.3: 90s read > ~60s server hold — below it, every live request
        // times out client-side and the loop degrades into a hammering
        // short-poll (the long-poll-canary failure).
        assert!(LIVE_READ_TIMEOUT >= Duration::from_secs(75));
        assert!(MIN_LIVE_REPOLL >= Duration::from_secs(1));
        // EXP-533: a catch-up poll is answered immediately — it must NOT
        // inherit the hold-window timeout, or a restart after a suspend waits
        // 90s on the dead connection it was meant to escape.
        assert!(CATCH_UP_TIMEOUT < LIVE_READ_TIMEOUT);
        assert!(CATCH_UP_TIMEOUT > CONNECT_TIMEOUT);
    }

    #[test]
    fn only_an_already_live_catch_up_takes_the_short_timeout() {
        // The one case the short timeout exists for: a (re)started thread's
        // first poll on a shape that was live before the suspend.
        assert_eq!(poll_timeout(true, true), CATCH_UP_TIMEOUT);
        // A cold initial snapshot and a post-409 refetch are catch-up polls
        // too, but they TRANSFER — cutting them at 30s re-requests the same
        // chunk forever (and the failure streak flips the offline banner on a
        // perfectly reachable server).
        assert_eq!(poll_timeout(true, false), LIVE_READ_TIMEOUT);
        // Steady-state polls are unchanged: held long-polls and mid-snapshot
        // continuations alike keep the full read window.
        assert_eq!(poll_timeout(false, true), LIVE_READ_TIMEOUT);
        assert_eq!(poll_timeout(false, false), LIVE_READ_TIMEOUT);
    }
}
