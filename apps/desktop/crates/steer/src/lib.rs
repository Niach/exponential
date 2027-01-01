//! `steer` — the desktop's live-session layer (masterplan-v3 §3.1 / §08),
//! on the team's ONLY tokio runtime (isolated from gpui's executors and the
//! blocking reqwest sync stack):
//!
//! - [`control_channel`] — the per-account device-presence socket to the
//!   steer relay: `online` registration, the `check_in` nudge, NEW-55 call
//!   rings and (VAPP-43) the relay's session-scoped `kill` / `interrupt` /
//!   `compact_request`, 15-minute disabled recheck, exponential backoff with
//!   the >60s-lived reset rule. EXP-1292: no starts (those are `queued`
//!   `sessions` rows, `coding::pickup`).
//! - [`publisher`] — the per-coding-session publisher: record the scrubbed
//!   [`activity`] stream (the [`journal`] + the [`history`] file), serve it
//!   to eNet viewers ([`enet_steer`]), route remote `input`/`answer`/
//!   `set_config` into the engine, and kill. VAPP-43: it never dials the
//!   relay. The relay carries no session content EXCEPT a Voice call's
//!   events and audio ([`call_host`], [`call_caller`]): #EXP-1941 seals
//!   them end to end ([`call_keys`], `enet_core::call_seal`) only when the
//!   server marks a call sealed, which needs both ends to seal: a call
//!   from or to an older app still crosses the relay readable, and until
//!   sealing is mandatory the server decides which calls are sealed.
//! - [`viewer`] (EXP-696) — the other end: watch and steer a session running
//!   on ANOTHER of the user's devices, over eNet to that device only. It
//!   joins `channel:'activity'`, turns the inbound stream into
//!   [`viewer::ViewerEvent`]s and sends messages/answers/keystrokes back. The
//!   pure feed model it drives is [`feed`] (a port of the web store's reducer
//!   + `agent-feed.ts`), and the composer's image template is
//!   [`image_message`]. Transport and model are deliberately split: the feed
//!   is testable with no socket, the socket with no UI.
//!
//! The steer frames are FROZEN (`apps/steer-relay/src/protocol.ts`,
//! `fixtures/steer-enet.json`) — [`frames`] mirrors them byte-for-byte. The
//! desktop is a control-ticket **consumer only** (server-minted over
//! `api::steer::mint_control_ticket`; it never signs, §8.0/§8.2).
//!
//! ## The seams other crates consume (stated for the §7/§8 hookup)
//!
//! The `coding` crate deliberately does not depend on `steer` (§3.1); the
//! app/ui layer (the coding-flow glue) wires both:
//!
//! 1. **Publisher attach** — the ACP engine's (`engine::lifecycle`): it
//!    calls [`publisher::publish`] with [`publisher::PublisherHooks`] wired
//!    to its own command channel, [`activity::AnswerLink`],
//!    [`activity::CommandLink`] and [`activity::ConfigLink`], and shuts the
//!    handle down with the run's outcome.
//! 2. **Control channel** — once per signed-in account, call
//!    [`control_channel::spawn_control_channel`] with the persistent
//!    [`persistent_device_id`] and `api::users::hostname()` as the label —
//!    presence, check-in, call rings and the session-scoped commands.
//!    EXP-1292: starts and messages reach the device as `sessions`/`messages`
//!    rows (`coding::pickup`), never over the relay.
//! 3. **Kill-switch** — EXP-1292: the synced `sessions` row flipping to
//!    `ended` is the pickup pass's `Kill` action (`coding::pickup`); it kills
//!    the engine, which stops the publisher and says a clean `bye`.
//! 4. **Viewer attach** (EXP-696) — for a session hosted ELSEWHERE, call
//!    [`viewer::spawn_viewer`] with an [`viewer::EnetViewerSource`] and a
//!    `flume` sender; drain the receiver on the UI side into a
//!    [`feed::SteerFeed`] and render it. The UI owns exactly two timers —
//!    the [`feed::ANSWER_ACK_TIMEOUT`] card lock and the EXP-656
//!    [`feed::REPLAY_QUIET`]/[`feed::REPLAY_MAX`] staged-replay fallback —
//!    and feeds the session's synced status back with
//!    [`viewer::ViewerHandle::note_session_ended`] so the redial loops stop
//!    chasing a publisher that is gone.

pub mod call_caller;
pub mod call_host;
pub mod call_keys;
pub mod activity;
// EXP-1426: the login-screen scrapers live in the agent core now.
pub use eagent::login_screen as agent_login_driver;
// EXP-1426 part 4d: pure, moved to the agent runtime with the engine host.
pub use eagent::wire::answer_tap;
pub use eagent::codex_login_picker;
pub mod commands;
pub mod conn_stats;
pub mod control_channel;
pub mod enet;
pub mod enet_catchup;
pub mod enet_history;
pub mod enet_steer;
/// EXP-846: the contract's `expToolDisplay` lookup (our MCP tools' rows).
pub mod exp_tool;
/// EXP-948: the rule that keeps a run of OUR calls visible, and its caption.
pub mod exp_tool_group;
pub mod feed;
/// #FEED-295: device-to-device file transfers between one person's machines.
pub mod file_transfer;
pub mod frames;
pub mod held_gone;
pub mod history;
pub mod install_trust;
// EXP-825: the image-message shape lives in `domain` now (the launcher
// parses start-prompt embeds with it); re-exported so `steer::image_message`
// and the flat re-exports below keep resolving.
pub use domain::image_message;
pub mod journal;
pub use eagent::login_picker;
pub mod publisher;
/// #EDE-96: the device answers a transcript search over its journal.
pub mod search;
pub mod seal_keys;
/// EXP-1279: the code-mode Script card model.
pub mod script_card;
pub mod task_queue;
pub mod tool_diff;
pub mod tool_output;
pub mod tool_group_summary;
pub mod trace;
pub mod tunnel;
pub mod upstream_call;
/// #VAPP-325: a public webhook claimed and delivered to the local apps.
pub mod hook_call;
pub mod upstream_events;
pub mod viewer;
// #EXP-2900: smaller viewing copies of a message's images for Codex.
pub mod view_copy;
/// VAPP-167: the daemon proxies a CLI's viewer over its local socket.
#[cfg(unix)]
pub mod viewer_proxy;
/// EXP-1240: THE Work card model (workflow, task list, subagent).
pub mod work_card;
/// EXP-850 §3/§7: the `workflow` payload and the shared caption.
pub mod workflow;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};


pub use api::steer::{MintTicketResult, MintedTicket, SteerConfig};
pub use control_channel::{
    spawn_control_channel, CheckInFn, ControlApi, ControlChannelHandle, DeviceIdentity,
};
pub use activity::{
    clamp_config_state, normalize_compaction_trigger, stop_now, synthetic_question_id, truncate,
    truncate_marked, worktree_diff, AgentBusyForwarder, AgentBusyHook, AnswerLink,
    CaptionSignal, CommandLink,
    normalize_agent_title, AgentTitleForwarder, AgentTitleHook, AgentTitleSignal, AGENT_TITLE_MAX,
    AGENT_TITLE_RETRY_INTERVAL,
    ConfigChange, ConfigLink,
    BlockedForwarder, BlockedHook, DiffPace, DiffSlots, DiffSnapshots, NeedsInputForwarder, NeedsInputHook, Redactor,
    RemoteAnswer, SessionAgent, SessionBlocked, SessionBlockedReport, StatusForwarder, StatusHook, blocked_wall_expired,
    iso_from_unix_millis,
    now_unix_millis,
    TurnSignal, ANSWER_RETRY_TTL, CONFIG_CATEGORY_MAX, CONFIG_COMMANDS_MAX,
    CONFIG_DESCRIPTION_MAX, CONFIG_HINT_MAX, CONFIG_ID_MAX, CONFIG_LABEL_MAX, CONFIG_MODES_MAX,
    CONFIG_OPTIONS_MAX, CONFIG_VALUES_MAX, DIFF_CONCURRENCY, DIFF_IDLE_INTERVAL, DIFF_INTERVAL, POLL_INTERVAL, QUESTION_OPTIONS_MAX,
    STOP_GRACE, TRUNCATION_MARKER, RESUMED_IDLE_CAPTION,
};
pub use feed::{
    active_question_ids, answer_key, collect_subagents, group_feed_row_specs,
    group_feed_row_specs_from, group_feed_row_specs_into, group_feed_rows, summarize_subagent_row, transcript_gap, AnswerState, AnswerStatus,
    FeedItem, FeedItemId, FeedKind, FeedRow,
    FeedRowSpec, Gap, QuestionCard, RowClass,
    SessionConfig, SessionRateLimit, SessionUsage, SteerFeed, StreamSlots, SubagentSummary, ANSWER_ACK_TIMEOUT, ECHO_CAP,
    FEED_BYTE_CAP, FEED_ITEM_CAP, REPLAY_MAX, REPLAY_QUIET,
};
pub use frames::{
    rate_limit_clears, rate_limit_expired, rate_limit_is_wall, ActivityEvent, BackgroundTask,
    BackgroundTaskKind, ClientFrame, CompactRefusal, CompactVerdict, ContextSegment,
    ContextSegmentKey, ContextSegmentSource, QueuedMessage, CONTEXT_SEGMENT_DETAIL_MAX, QUEUE_MAX,
    QUEUE_TEXT_MAX,
    ConfigCommand, ConfigMode, ConfigOption, ConfigValue, QuestionOption, ServerFrame,
    SubagentStatus, ToolKind, ToolPreview,
    TaskListEntry, TaskListStatus, ThoughtState, ToolUpdateStatus, TurnState,
    ViewerFrame, ACTIVITY_CHANNEL, BACKGROUND_TASKS_MAX, TASK_LIST_MAX, CLOSE_REPLACED,
    TOOL_PREVIEW_TEXT_MAX, EntityRef, TOOL_PREVIEW_MAX_REFS,
};
pub use workflow::{
    workflow_caption, WorkflowAgent, WorkflowAgentState, WorkflowPhase, WorkflowState,
    WorkflowStatus, WORKFLOW_AGENTS_MAX, WORKFLOW_CAPTION_SEPARATOR, WORKFLOW_PHASES_MAX,
};
pub use tool_diff::{truncate_unified_diff, unified_diff, TOOL_DIFF_MAX_BYTES, TOOL_DIFF_MAX_LINES};
pub use tool_output::{truncate_output, TOOL_OUTPUT_MAX_BYTES, TOOL_OUTPUT_MAX_LINES};
pub use image_message::{
    build_steer_image_message, build_steer_message, image_marker, insert_image_marker,
    parse_steer_message, renumber_image_markers, ParsedSteerMessage, SteerFile,
    MAX_STEER_ATTACHMENTS,
};
pub use history::{
    history_chunk_frame, journal_dir, journal_path, prune_journals, prune_session_history,
    read_journal, read_journal_page, read_journal_seq, remove_journal, replay_tail, JournalWriter,
    HISTORY_PAGE_MAX, REPLAY_TAIL, JOURNAL_FILE_CAP, JOURNAL_CAP_NOTICE,
};
pub use enet_steer::{StoredJournals, StoredSession};
pub use journal::{ActivityJournal, JOURNAL_BYTE_CAP, JOURNAL_EVENT_CAP};
pub use tool_group_summary::{tool_group_summary, ToolCallSummary, TOOL_GROUP_SUMMARY_SEPARATOR};
pub use exp_tool::{computer_tool_caption, exp_tool_display, exp_tool_row, exp_tool_subject_key, ExpToolDisplay};
pub use exp_tool_group::{
    exp_tool_group_caption, exp_tool_run_end, is_exp_tool_call, ExpToolGroupCall,
};
pub use publisher::{
    attachment_localizer, has_attachment_embed, has_image_embed, image_localizer, localize_message, publish, ActivitySender, AttachmentHook,
    CompactHook, CompactReply, ControlCmd, ImageEmbeds, KillSignal, PublishSpec, PublisherHandle, PublisherHooks,
};
pub use viewer::{
    chunk_input, spawn_viewer, spawn_viewer_with, EnetViewerSource, InstallViewerSource, ViewerEvent, ViewerHandle, ViewerPhase,
    ViewerTimings, INPUT_CHUNK_UTF16,
};

// ---------------------------------------------------------------------------
// The isolated tokio runtime (§3.5: "the only tokio in the whole desktop
// team lives in the steer crate … on its own runtime")
// ---------------------------------------------------------------------------

/// Owns the steer subsystem's tokio runtime. Create ONE per app process and
/// share it (`Arc`) between the control channel and all publishers. Dropping
/// it shuts the runtime down in the background (never blocks the foreground).
pub struct SteerRuntime {
    runtime: tokio::runtime::Runtime,
}

impl SteerRuntime {
    pub fn new() -> std::io::Result<Arc<Self>> {
        // #PERF-12: every hosted run's engine work lands here too (the ACP
        // connection, its drains, its reports), so the blocking pool is the
        // engine's: bounded, its threads kept rather than re-made.
        let runtime = eagent::engine::runtime::configure(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(eagent::engine::runtime::WORKER_THREADS)
                .thread_name("steer-ws"),
        )
        .enable_all()
        .build()?;
        Ok(Arc::new(Self { runtime }))
    }

    /// The runtime's handle (the eNet node and the tests spawn on it).
    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.runtime.handle()
    }
}

// ---------------------------------------------------------------------------
// Persistent deviceId (§8.2) — file-based per the §5.7 store posture
// ---------------------------------------------------------------------------

/// The install-persistent `deviceId` (§8.2): ONE id per install, shared with
/// the §7.7 Trust & Run device identity (`{data_dir}/settings.json`,
/// `deviceId` key — file-based, never keyring). A stable id lets the relay's
/// replace-on-reconnect evict the stale socket (`CLOSE_REPLACED`) instead of
/// accumulating ghost devices in the phone picker.
pub use api::device_identity::device_id as persistent_device_id;

// ---------------------------------------------------------------------------
// Backoff (shared by control channel + publisher)
// ---------------------------------------------------------------------------

/// Exponential backoff with full jitter: each failure doubles the bound
/// (base → cap); [`Backoff::next_delay`] returns a uniform sample in
/// `[0, bound]`. Reset on sustained success (§8.3 #5 / §8.6).
pub struct Backoff {
    base: Duration,
    cap: Duration,
    current: Duration,
    rng: XorShift64,
}

impl Backoff {
    pub fn new(base: Duration, cap: Duration) -> Self {
        Self {
            base,
            cap,
            current: base,
            rng: XorShift64::seeded(),
        }
    }

    /// The §8.3 control-channel policy: 250ms base, 30s cap.
    pub fn control() -> Self {
        Self::new(Duration::from_millis(250), Duration::from_secs(30))
    }

    /// The §8.6 publisher policy: 250ms base, 15s cap (reconnect promptly —
    /// the relay's `staleTimer` bounds the room's grace window).
    pub fn publisher() -> Self {
        Self::new(Duration::from_millis(250), Duration::from_secs(15))
    }

    /// The EXP-696 viewer policy: 3s base, 30s cap — the web store's
    /// `startingRetryDelay` and the natives' reconnect backoff, to the
    /// millisecond. Pair it with [`Backoff::next_delay_equal_jitter`].
    pub fn viewer() -> Self {
        Self::new(Duration::from_secs(3), Duration::from_secs(30))
    }

    /// Current un-jittered bound (test/observability surface).
    pub fn bound(&self) -> Duration {
        self.current
    }

    /// Equal jitter: half the bound fixed, half random (`bound/2 + rand *
    /// bound/2`). Desynchronizes clients that started waiting together while
    /// keeping a FLOOR on the delay — full jitter can sample ~0 and redial
    /// instantly, which is right for a publisher racing to resume its room
    /// and wrong for a herd of viewers waiting on a desktop that is still
    /// starting. Mirrors the web/iOS/Android viewer backoff.
    pub fn next_delay_equal_jitter(&mut self) -> Duration {
        let bound = self.current;
        self.current = (self.current * 2).min(self.cap);
        let nanos = bound.as_nanos() as u64;
        if nanos == 0 {
            return Duration::ZERO;
        }
        // #EXP-1678 (`startingRetry`): a delay in [bound/2, bound).
        let half = nanos / 2;
        Duration::from_nanos(half + self.rng.next() % (nanos - half))
    }

    /// Sample the next delay (full jitter over the current bound), then
    /// double the bound toward the cap.
    pub fn next_delay(&mut self) -> Duration {
        let bound = self.current;
        self.current = (self.current * 2).min(self.cap);
        let nanos = bound.as_nanos() as u64;
        if nanos == 0 {
            return Duration::ZERO;
        }
        Duration::from_nanos(self.rng.next() % (nanos + 1))
    }

    /// Back to base — call after a connection proves itself (§8.3 #5: a
    /// socket that outlived the 60s ticket window is a genuine success).
    pub fn reset(&mut self) {
        self.current = self.base;
    }
}

/// A connection that lived at least this long resets its channel's backoff
/// (the ">60s-lived" rule — outliving the ticket window proves the path).
pub const BACKOFF_RESET_AFTER: Duration = Duration::from_secs(60);

/// Tiny xorshift64* PRNG for jitter — NOT cryptographic (jitter only).
struct XorShift64(u64);

impl XorShift64 {
    fn seeded() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e3779b97f4a7c15);
        Self(nanos ^ ((std::process::id() as u64) << 32) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545f4914f6cdd1d)
    }
}

// ---------------------------------------------------------------------------
// Dialing (§8.7 — ws AND wss, never force TLS)
// ---------------------------------------------------------------------------

/// How long a single WebSocket connect may take before it counts as a
/// failure. Also bounds the §8.7 mint→dial budget (dial immediately; the
/// ticket window is ~60s).
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Why a dial failed. The relay rejects a bad/expired ticket with an HTTP 401
/// at upgrade time (`apps/steer-relay/src/index.ts`), which is the §8.7
/// "expired on arrival" signal — distinct from transport failures.
#[derive(Debug)]
pub(crate) enum DialError {
    /// HTTP 401 at upgrade: ticket expired/bad — re-mint once, then surface
    /// the clock-skew error (§8.7).
    Unauthorized,
    Other(String),
}

/// Dial the server-provided ticket URL **as-is** (§8.2 — never reconstruct
/// it; the relay reads `?ticket=` from the query string). `connect_async`
/// branches on the URL scheme itself: `ws://` plain TCP (LAN self-host),
/// `wss://` rustls with native roots (cloud). Self-signed relay certs are a
/// deliberate non-goal for now (§8.7 open question — no
/// `danger_accept_invalid_certs` escape hatch by default).
///
/// NEW-93: `TCP_NODELAY` on (`disable_nagle`). Every steer frame is a small
/// JSON line written right behind another one (`hello` then
/// `activity_reset`, a message's text then its `\r`), and Nagle held each
/// second write until the first was ACKed: on Linux loopback the delayed
/// ACK parked a publisher's `activity_reset` behind its `hello` long enough
/// for a viewer to join in between and stage the republish with no marker.
pub(crate) async fn dial(url: &str) -> Result<WsStream, DialError> {
    let connect = tokio_tungstenite::connect_async_with_config(url, None, true);
    match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
        Ok(Ok((stream, _response))) => Ok(stream),
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(response)))
            if response.status().as_u16() == 401 =>
        {
            Err(DialError::Unauthorized)
        }
        Ok(Err(err)) => Err(DialError::Other(redact_ticket(&err.to_string()))),
        Err(_elapsed) => Err(DialError::Other(format!(
            "connect timed out after {CONNECT_TIMEOUT:?}"
        ))),
    }
}

/// Keep tickets out of logs/errors: URLs carry `?ticket=<sensitive>`.
pub(crate) fn redact_ticket(message: &str) -> String {
    match message.find("ticket=") {
        Some(at) => {
            let end = message[at..]
                .find(['&', ' ', '"'])
                .map(|rel| at + rel)
                .unwrap_or(message.len());
            format!("{}ticket=<redacted>{}", &message[..at], &message[end..])
        }
        None => message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_to_cap_and_resets() {
        let mut backoff = Backoff::control();
        assert_eq!(backoff.bound(), Duration::from_millis(250));
        let mut bounds = Vec::new();
        for _ in 0..10 {
            bounds.push(backoff.bound());
            let delay = backoff.next_delay();
            assert!(delay <= *bounds.last().unwrap(), "jitter within the bound");
        }
        assert_eq!(bounds[0], Duration::from_millis(250));
        assert_eq!(bounds[1], Duration::from_millis(500));
        assert_eq!(bounds[2], Duration::from_secs(1));
        assert_eq!(*bounds.last().unwrap(), Duration::from_secs(30), "capped");
        backoff.reset();
        assert_eq!(backoff.bound(), Duration::from_millis(250));
    }

    #[test]
    fn publisher_backoff_caps_at_15s() {
        let mut backoff = Backoff::publisher();
        for _ in 0..12 {
            backoff.next_delay();
        }
        assert_eq!(backoff.bound(), Duration::from_secs(15));
    }

    #[test]
    fn device_id_is_stable_per_install() {
        // Identity is owned by api::device_identity (§7.7); steer only requires
        // stability — the relay's replace-on-reconnect depends on it (§8.2).
        let dir = std::env::temp_dir().join(format!(
            "exp-steer-device-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = persistent_device_id(&dir);
        let second = persistent_device_id(&dir);
        assert_eq!(first, second, "one UUID per install");
        assert!(uuid::Uuid::parse_str(&first).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redacts_tickets_from_error_text() {
        assert_eq!(
            redact_ticket("connect ws://relay.lan/ws?ticket=abc.def failed"),
            "connect ws://relay.lan/ws?ticket=<redacted> failed"
        );
        assert_eq!(redact_ticket("plain error"), "plain error");
    }

}
