package com.exponential.app.data.steer

import android.net.Uri
import android.os.SystemClock
import android.util.Log
import com.exponential.app.data.api.IssueImagesApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.COMPACTION_TIMEOUT_MS
import com.exponential.app.domain.CompactionState
import com.exponential.app.domain.ComposerSend
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.HISTORY_PAGE_LIMIT
import com.exponential.app.domain.HistoryState
import com.exponential.app.domain.INLINE_IMAGE_CONTENT_TYPES
import com.exponential.app.domain.MAX_STEER_ATTACHMENTS
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.TURN_STATE_STARTED
import com.exponential.app.domain.TailEvent
import com.exponential.app.domain.adoptRowIds
import com.exponential.app.domain.appendUserMessage
import com.exponential.app.domain.applyActivityEvent
import com.exponential.app.domain.buildSteerMessage
import com.exponential.app.domain.steerAttachmentRefusal
import com.exponential.app.domain.uploadedImageIds
import com.exponential.app.domain.uploadedSteerFiles
import com.exponential.app.domain.canonicalContentType
import com.exponential.app.domain.clearCompaction
import com.exponential.app.domain.clearQueue
import com.exponential.app.domain.clearTurn
import com.exponential.app.domain.failUnacknowledged
import com.exponential.app.domain.feedItemBytes
import com.exponential.app.domain.lockAnswer
import com.exponential.app.domain.locksCard
import com.exponential.app.domain.trimmed
import com.exponential.app.domain.withId
import kotlin.math.pow
import kotlin.random.Random
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.withContext
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ChannelResult
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.onTimeout
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

// Viewer side of the steer ACTIVITY channel (EXP-32 — the mobile "Agent
// session" chat view; apps/steer-relay/src/protocol.ts frames, carried over
// eNet since VAPP-33 and ONLY over eNet since VAPP-43): the feed joins with {"t":"join","channel":"activity"} and receives scrubbed
// {t:'activity', event} frames (narration / tool headlines / questions /
// subagents / worktree diffs). The PTY mirror is gone (EXP-249) — a stray
// BINARY frame from an old desktop is dropped by the transport. Steering is
// message-shaped and fully seamless (EXP-312 — no operator claim, no
// view/steer perm split; the device's access rule decides, so a live
// connection just steers): chunked input + a separate \r; answers are ALWAYS semantic
// {t:'answer'} frames keyed by the card's wire id (EXP-672 retired the
// raw-keystroke fallback — an id-less card from a pre-EXP-249 desktop renders
// read-only).
//
// EXP-621: all of this lives in an app singleton keyed by coding session
// ([SteerConnectionStore]), NOT in the screen's ViewModel — the socket, the
// feed and the composer draft have to survive a back-navigation and a
// rotation, so reopening a session re-attaches to what is already running
// instead of replaying the whole log behind a "Connecting…" spinner.
//
// EXP-625: the dial loop is the connection's only source of truth about
// whether it has a future. Every wait it takes is BOUNDED and interruptible,
// nothing but our own cancellation may end it, and the single revival entry
// [SteerConnection.kick] asks the loop (not the phase) what to do. A
// connection stuck on "Connecting…" after a background trip was a loop that
// had silently died under a phase no revival path would touch.

private const val TAG = "SteerConnection"

// The relay protocol caps input frames at 8 KiB; chunk pastes well under that.
private const val INPUT_CHUNK_CHARS = 4096

/** How long an unacknowledged answer keeps its card locked (EXP-249): the
 *  desktop confirms injection with `answer_ack`, and a silently dropped frame
 *  must not strand the card as un-answerable forever. Derived from the
 *  desktop's worst-case ack budget (EXP-347): ANSWER_RETRY_TTL 4s +
 *  ANSWER_SETTLE 2s + PLAN_SUBMIT_PROBE 0.5s + ~1.5s tick/relay margin —
 *  web/iOS parity, move all three in lockstep. */
private const val ANSWER_ACK_TIMEOUT_MS = 8_000L

/** Shown when the session's row no longer exists — a swept row (or one that
 *  left this client's sync scope) is over as far as any client can tell, and
 *  nothing about it is retryable. */
private const val SESSION_GONE_DETAIL = "This session is no longer available."

/** Shown when a joined feed says nothing at all: it opens with its held
 *  replay, so silence means a dead feed, not a slow one. */
private const val NO_ANSWER_DETAIL = "The live connection dropped."

/** Echo-FIFO bounds (EXP-78): a mid-turn steered message can take a while to
 *  hit the transcript, but an unmatched echo must not swallow an identical
 *  message sent much later. */
private const val ECHO_CAP = 8
private const val ECHO_TTL_MS = 300_000L

/** EXP-773: the `bye` outcomes (and error codes) that carry NO caption of
 *  their own. `ended` is the ordinary close; `history` is an ENDED row's
 *  stored journal closing itself out once the transcript has been delivered
 *  (VAPP-43), so the feed simply keeps the plain ended caption;
 *  `history_unavailable` and `device_offline` are the retired relay codes,
 *  kept so the set stays the cross-client one.
 *  Byte-equal on iOS (`SteerOutcome.silentEndOutcomes`) and the web
 *  (`steer-session-store.ts`). */
internal val SILENT_END_OUTCOMES = setOf(
    "ended",
    "history",
    "history_unavailable",
    "device_offline",
)

/** The end banner's caption for a `bye` outcome or error code — null means the
 *  plain "Session ended". A protocol word is never shown to a human; anything
 *  else the device coins is better shown than swallowed. */
internal fun steerEndDetail(outcome: String?): String? =
    outcome?.takeIf { it.isNotEmpty() && it !in SILENT_END_OUTCOMES }

/**
 * Every wait the dial loop takes (EXP-625). All of them are bounded: an
 * unbounded one is how a viewer ends up parked on "Connecting…" forever.
 *
 * [joinAckMs] bounds a joined feed that then says nothing.
 * [liveStaleMs] is how long a nominally-live socket may stay silent before a
 * revival kick treats it as dead. There is no pong to probe with, so the
 * probe is a silent redial. The device sends every joined viewer a
 * `keepalive` frame every 30s (EXP-648, fixtures/steer-enet.json), so 90s
 * is three missed ticks: a quiet agent (parked on a question or a plan
 * approval) no longer reads as a dead socket.
 */
data class SteerTimings(
    /** Redial cadence while no feed is up yet (the Starting state): #EXP-1678
     *  the BASE of the contract's equal-jitter backoff (`fallback.startingRetry`). */
    val startingRetryMs: Long = STEER_STARTING_RETRY_BASE_MS,
    /** #EXP-1678: the backoff's cap. */
    val startingRetryMaxMs: Long = STEER_STARTING_RETRY_MAX_MS,
    /** Auto-reconnect backoff after an unexpected drop (EXP-243): jittered
     *  exponential 3s→30s, mirroring the web viewer's starting retry — the
     *  jitter desyncs a herd of viewers all foregrounding at once. */
    val reconnectBaseMs: Long = 3_000,
    val reconnectMaxMs: Long = 30_000,
    val joinAckMs: Long = 15_000,
    /** 3x the viewer keepalive interval (fixtures/steer-enet.json `keepaliveMs`). */
    val liveStaleMs: Long = 90_000,
    /**
     * EXP-656: how long a staged join replay may stay quiet before it is
     * committed anyway. The device marks the end of its replay with
     * `activity_synced`, so this only covers a publisher-driven republish (it
     * marks no end for one) — long enough that a chunky replay does not
     * commit in halves, short enough that the feed is never visibly late.
     */
    val replayQuietMs: Long = 400,
    /** Hard cap on a staged replay: a stream that never goes quiet commits
     *  what it has (and then appends normally) rather than staging forever. */
    val replayMaxMs: Long = 3_000,
    /** VAPP-169: the device-offline ended's redial cadence while it shows
     *  (fixtures/steer-enet.json `staleMs`). */
    val offlineRedialMs: Long = SteerEnetTimings().staleMs,
    /** EXP-1487: fixtures/steer-enet.json `lostBanner` ([steerShowConnectionLost]). */
    val lostGraceMs: Long = STEER_LOST_GRACE_MS,
    val lostFailedRedials: Int = STEER_LOST_FAILED_REDIALS,
)

/**
 * One live viewer connection to a coding session's steer feed.
 *
 * Created and owned by [SteerConnectionStore]; the screen's ViewModel is a
 * façade over it. Everything the user would hate to lose on a back-tap lives
 * here: the socket, the activity feed, the pending images and the composer
 * draft.
 */
class SteerConnection internal constructor(
    val codingSessionId: String,
    private val transport: SteerTransport,
    /** The synced coding_sessions row, already account-scoped by the store. */
    sessionFlow: Flow<SessionEntity?>,
    private val json: Json,
    /** Only the image path needs these two. They default to null so the
     *  dial-loop tests can build a connection without an Android-backed
     *  account store: such a connection refuses image sends and behaves
     *  identically in every other respect. */
    private val issueImagesApi: IssueImagesApi? = null,
    private val auth: AuthRepository? = null,
    /** #EXP-2782: the server this session lives on (null = the default). */
    private val accountId: String? = null,
    dispatcher: CoroutineDispatcher = Dispatchers.Main.immediate,
    /** Monotonic clock (SystemClock.elapsedRealtime in production), injected
     *  because the framework class returns a constant 0 in JVM tests. */
    private val nowMs: () -> Long = { SystemClock.elapsedRealtime() },
    private val timings: SteerTimings = SteerTimings(),
    /** EXP-1522: where a committed replay is folded (Default in the app);
     *  null folds inline, which keeps the dial-loop tests deterministic. */
    private val foldDispatcher: CoroutineDispatcher? = null,
    /** EXP-1529: connection analytics (fixtures/steer-enet.json `connStats`); null = none. */
    stats: SteerConnStatsSink? = null,
    version: String = "",
    private val settleAfterMs: Long = SteerConnStatsSpec.SETTLE_AFTER_MS,
    /** #EDE-114 (chat-store.json OPEN): the account's chat store, fed with
     *  every event this view receives and paged from first; null = none. */
    private val store: SteerFeedStore? = null,
) {

    /** The connection's own lifetime — outlives every screen that attaches. */
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)

    /** Log prefix: enough of the session id to follow one connection through
     *  a log without dumping the whole id on every line. */
    private val sid = codingSessionId.take(8)

    /** Screens currently attached (EXP-621). Read and written only under the
     *  store's lock, which is what decides when a connection may be reaped. */
    internal var refCount = 0

    /** The synced coding_sessions row — flips to ended via Electric. Shared
     *  EAGERLY: the redial loop reads it while no screen is subscribed, and a
     *  frozen row would keep it dialing a session that already finished. */
    val session: StateFlow<SessionEntity?> =
        sessionFlow.stateIn(scope, SharingStarted.Eagerly, null)

    private val _phase = MutableStateFlow<AgentPhase>(AgentPhase.Idle)
    val phase: StateFlow<AgentPhase> = _phase

    /**
     * Whether a socket is actually up right now — true from the join frame
     * until the socket goes away, independent of [phase].
     *
     * The two differ during a silent liveness redial (it deliberately HOLDS
     * the Live phase, so the header doesn't flicker). The composer needs the honest answer: without it its
     * send button stayed enabled over a dead socket and a tap no-oped in
     * silence.
     */
    private val _connected = MutableStateFlow(false)
    val connected: StateFlow<Boolean> = _connected

    /** #EXP-1678: a join replay has landed in [activity] (at least once):
     *  the chat's child probe reads a Queue only once it is there. */
    private val _replayed = MutableStateFlow(false)
    val replayed: StateFlow<Boolean> = _replayed

    /** #FEED-327 (steer-enet.json OPEN WAIT): this install's stored tail of
     *  the session is still being read ([SteerConnectionStore.acquire]). */
    private val _tailReading = MutableStateFlow(false)
    val tailReading: StateFlow<Boolean> = _tailReading

    internal fun tailRead(reading: Boolean) {
        _tailReading.value = reading
    }

    /**
     * EXP-773: why an ENDED run shows no transcript. VAPP-43: the device that
     * ran it replays its stored journal over eNet; when no endpoint answers
     * this is [HistoryState.DeviceOffline] (the transcript lives on that
     * machine). Null on a live session and once the transcript arrives.
     */
    private val _history = MutableStateFlow<HistoryState?>(null)
    val history: StateFlow<HistoryState?> = _history

    // The feed survives reconnects, navigation and the session end. Since
    // EXP-656 an `activity_reset` no longer empties it either: the replay that
    // follows is STAGED and swapped in as one emission, so a reader parked in
    // the middle of a plan never sees the list collapse (which is what used to
    // dispose the LazyColumn's scroll state and yank them to the bottom).
    private val _activity = MutableStateFlow(ActivityFeedState())
    val activity: StateFlow<ActivityFeedState> = _activity

    /**
     * The replay being staged, or null when nothing is staging (EXP-656). Holds
     * each `{t:'activity'}` frame's `event` payload, in arrival order; the
     * committed feed is folded from them in one go.
     */
    private var stagedFrames: MutableList<StagedFrame>? = null

    /** #PERF-9 / #EDE-114: [activity] holds the chat store's tail painted on
     *  open, not yet replaced by a join's replay ([seedStoredTail]). */
    private var showingStoredTail = false
    /** #EDE-114: the painted store tail was cut (the store holds older
     *  events): Load earlier pages them in without a feed. */
    private var storeOlder = false
    /** #EDE-114: the store had nothing below [storeCursor]: Load earlier asks
     *  the device (reset by every replay, which may have stored more). */
    private var storeEmptyBelow = false
    /** #EDE-114: the lowest seq a store page reached (its rows may fold to none). */
    private var storeCursor: Long? = null
    private var storePaging: Job? = null
    /** EXP-783: the `history_page` ask in flight — a chunk for any other id is
     *  not ours; whether the device said its log is a TAIL (so there IS older
     *  transcript to ask the device for); and whether a page came back with
     *  nothing new (stop asking). */
    private var historyRequest: String? = null
    private var historyRequests = 0
    /** #EDE-96: the `search` in flight — a result for any other id is not ours. */
    private var searchRequest: Pair<String, CompletableDeferred<SteerSearchResult?>>? = null
    private var searchRequests = 0
    private var historyTruncated = false
    private var historyExhausted = false

    /** Messages this client sent WHILE staging: the replay predates them, so
     *  they are re-appended after the fold or they'd vanish on commit. */
    private val stagedLocalEchoes = mutableListOf<String>()

    /** EXP-1522: the off-thread replay fold in flight ([commitStaging]). */
    private var commitJob: Job? = null

    /** Commit deadlines: [SteerTimings.replayQuietMs] since the last staged
     *  frame, and [SteerTimings.replayMaxMs] since the reset. */
    private var stageQuietJob: Job? = null
    private var stageCapJob: Job? = null
    private var stageStartedAtMs = 0L

    /** #FEED-327 (steer-enet.json JOIN REPLAY COMMIT): a `join` went out and
     *  its `activity_reset` has not arrived yet. */
    private var joinReplayDue = false

    /** #FEED-327: the staging answers this viewer's join, so only its marker
     *  (or a keepalive) commits it ([steerReplayCommits]). */
    private var stagingKind = SteerReplayKind.Republish

    /** Images and files picked for the next steer message (EXP-511, wave D),
     *  capped at [MAX_STEER_ATTACHMENTS] together (#EXP-2900); uploaded to the session
     *  on send. */
    private val _pendingImages = MutableStateFlow<List<PendingAttachment>>(emptyList())
    val pendingImages: StateFlow<List<PendingAttachment>> = _pendingImages

    /** True while the pending images upload — the composer disables sending. */
    private val _steerSending = MutableStateFlow(false)
    val steerSending: StateFlow<Boolean> = _steerSending

    /** A rejected pick or a failed upload — rendered as a banner. */
    private val _steerImageError = MutableStateFlow<String?>(null)
    val steerImageError: StateFlow<String?> = _steerImageError

    /** The composer's typed text (EXP-621) — it lives with the connection, so
     *  a half-written message survives a reconnect, a back-tap and a rotation,
     *  and is dropped ONLY once the message actually goes out. */
    private val _draft = MutableStateFlow("")
    val draft: StateFlow<String> = _draft

    /** Pending ack deadlines, one per locked card. */
    private val ackTimeouts = mutableMapOf<String, Job>()

    /** EXP-724: the deadline for a compaction whose `ended` never arrives (a
     *  dropped frame, a stale replayed start). A strip stuck up forever is
     *  worse than one that vanishes a little early. */
    private var compactionTimeoutJob: Job? = null

    /** Locally-echoed sent messages awaiting their transcript-derived
     *  `user_message` event (EXP-78 dedupe): text → sent-at millis. */
    private val recentEchoes = ArrayDeque<Pair<String, Long>>()
    private var ws: SteerSocket? = null
    private var connectJob: Job? = null

    /** Torn down for good by [close]: the scope is gone, so nothing may
     *  pretend this connection can still be revived (EXP-625). */
    private var closed = false

    /** Monotonic stamp of the last frame received on the current socket, the
     *  only liveness signal this engine offers (EXP-625: an outgoing Ping is
     *  not a probe here, it is a self-inflicted 1011 close). */
    private var lastFrameAtMs = 0L

    /** Wake-ups for the loop's retry waits (EXP-625). CONFLATED, like the
     *  shape loops' kicks: several kicks landing during one wait collapse into
     *  the one thing the loop needs to know: redial now. */
    private val wake = Channel<Unit>(Channel.CONFLATED)

    /** Consecutive failed reconnect dials — indexes the backoff curve; reset
     *  on a successful (live) connection and on an explicit connect(). */
    private var reconnectAttempts = 0
    /** #EXP-1678: consecutive NO FEED redials (the starting backoff's n). */
    private var startingRetries = 0

    /** Android 0.14.134 (ROW WAKE): the synced row said the device has the
     *  session now since the last NO FEED wait; the next one is skipped and
     *  the backoff restarts at n = 0. */
    private val rowWoke = java.util.concurrent.atomic.AtomicBoolean(false)

    /** EXP-1487: when a LIVE feed dropped (null = no drop in progress) and how
     *  many redials since then failed. While [steerShowConnectionLost] says
     *  no, the loop redials silently under the held phase; a join resets. */
    private var droppedAtMs: Long? = null
    private var failedRedialsSinceDrop = 0

    /** Set once the synced row has actually been observed — [session] starts
     *  null (nothing loaded yet), so only a null AFTER a real row proves the
     *  row is gone rather than still on its way. */
    private var sawSessionRow = false

    /** Nothing left to dial: the store may reap an unreferenced connection in
     *  this state instead of holding its feed forever. */
    internal val isFinished: Boolean
        get() = closed ||
            _phase.value.let { it is AgentPhase.Ended || (it is AgentPhase.Closed && !it.reconnecting) }

    /** VAPP-169: the device-offline ended (an ended row, NO FEED). Finished
     *  for the reaper (nobody shows it = no timer), revivable for [kick]. */
    internal val isDeviceOffline: Boolean
        get() = !closed && _phase.value is AgentPhase.Ended && _history.value == HistoryState.DeviceOffline

    /** EXP-1529: the open `steer.view`; the carriers report fallbacks and failures into it. */
    private val viewStats = stats?.let { SteerViewStats(it, version, nowMs, background = { background }) }
    private var settleJob: Job? = null

    /** EXP-1529: when the last dial's carriers were both down (the lostBanner clock), when it knew. */
    private var lastDownSinceMs: Long? = null

    /** The app is in the background ([setBackground]): a feed that goes down parks instead of redialing. */
    @Volatile private var background = false

    /** #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY): the viewer's
     *  presence read of the host (the synced devices row, [noteHostOffline]):
     *  a live row's NO FEED then redials every staleMs, not on the backoff. */
    @Volatile private var hostOffline = false

    /** #EXP-1703: the host device is offline in presence and the row is live. */
    fun noteHostOffline(offline: Boolean) {
        hostOffline = offline
    }

    init {
        (transport as? FallbackSteerTransport)?.listener = viewStats
        // VAPP-173: a feed that answered while the row still read ended landed
        // on Ended ("row ended"); the run came back (fixtures/steer-enet.json
        // OFFLINE REDIAL: "a run that came back = live"), so the row flipping
        // running under that open feed promotes it. Keepalives alone (an idle
        // run's joined viewer) never re-evaluate the phase.
        // Android 0.14.134 (fixtures/steer-enet.json ROW WAKE): the synced
        // row saying the device has it now (the claim, a turn starting, a
        // move) cuts a Starting backoff short: a session opened the moment
        // it was sent dials before its device publishes, and must not then
        // sit out a long backoff while the run streams.
        scope.launch {
            var seen: SteerWakeRow? = null
            session.collect { row ->
                if (row == null || closed) return@collect
                val next = SteerWakeRow(row.status, row.busy, row.deviceId)
                val wakes = steerRowWakes(seen, next)
                seen = next
                if (!wakes) return@collect
                rowWoke.set(true)
                if (_phase.value == AgentPhase.Starting && connectJob?.isActive == true) {
                    Log.i(TAG, "[$sid] row ${row.status} busy=${row.busy}: cut the starting backoff short")
                    wake.trySend(Unit)
                }
            }
        }
        scope.launch {
            session.collect { row ->
                if (row == null || row.isEnded || closed) return@collect
                if (_connected.value && _phase.value is AgentPhase.Ended && _history.value == null) {
                    setPhase(AgentPhase.Live, "row running")
                    reconnectAttempts = 0
                }
            }
        }
    }

    fun setDraft(text: String) {
        _draft.value = text
    }

    /**
     * The ONE revival entry (EXP-625): a screen attaching, the app coming
     * back, a sync kick. What it does is decided by [steerRevivalAction] off
     * the LOOP's liveness rather than the phase. The old phase-gated pair
     * (connectIfIdle + reconnectNow) could not touch a connection whose dial
     * had died while it read Connecting, which is exactly the state a
     * backgrounded viewer came back to.
     */
    fun kick(reason: String) {
        val dialActive = connectJob?.isActive == true
        val sinceFrame = nowMs() - lastFrameAtMs
        val stale = _connected.value && sinceFrame > timings.liveStaleMs
        val action = if (droppedAtMs != null && dialActive && !isFinished) {
            // EXP-1487: a silent drop holds Live while it waits out a backoff.
            SteerRevivalAction.WakeRetry
        } else {
            steerRevivalAction(
                phase = _phase.value,
                dialActive = dialActive,
                finished = isFinished,
                socketStale = stale,
                deviceOffline = isDeviceOffline,
            )
        }
        // sinceFrame is the number the "it reconnects every 30s" reports turn
        // on (EXP-656): a stale verdict is only ever as good as it.
        Log.i(
            TAG,
            "[$sid] kick($reason) phase=${_phase.value} dial=$dialActive " +
                "stale=$stale sinceFrame=${sinceFrame}ms -> $action",
        )
        when (action) {
            // VAPP-169: an offline redial holds the Ended phase.
            SteerRevivalAction.Dial -> connect(silent = isDeviceOffline)
            SteerRevivalAction.WakeRetry -> wake.trySend(Unit)
            SteerRevivalAction.RedialSilently -> connect(silent = true)
            SteerRevivalAction.Nothing -> Unit
        }
    }

    /**
     * Start a fresh dial loop, replacing any running one.
     *
     * [silent] seeds the loop's silent flag so an externally-triggered redial
     * dials at once and holds the current phase, Live included. A liveness redial of a socket that turns out to be fine must
     * not flash "Reconnecting…" at the user.
     */
    fun connect(silent: Boolean = false) {
        if (closed) return
        connectJob?.cancel()
        reconnectAttempts = 0
        startingRetries = 0
        clearDrop()
        openView()
        Log.i(TAG, "[$sid] connect(silent=$silent)")
        connectJob = scope.launch {
            val me = currentCoroutineContext()[Job]
            // Set by a silent revival: the next dial must not touch the phase.
            var quiet = silent
            var dials = 0
            while (isActive) {
                // A dial must never take the loop down with it (EXP-625): the
                // only throw that ends this loop is our own cancellation.
                val outcome = try {
                    dialOnce(quiet, ++dials)
                } catch (t: Throwable) {
                    ensureActive()
                    Log.w(TAG, "[$sid] dial failed: ${t.message}")
                    DialOutcome.Closed(t.message)
                }
                quiet = false
                // In the background the OS froze us or cut our sockets: every
                // redial (and the relay fallback) would only fail on it and
                // count as `no_endpoint` / `ticket_failed`. Park instead; the
                // foreground redials (prod, 2026-11-01: 13 of 19 Android views).
                if (background && (outcome == DialOutcome.RetryStarting || (outcome is DialOutcome.Closed && outcome.retryable))) {
                    Log.i(TAG, "[$sid] feed down in the background: park")
                    park()
                    return@launch
                }
                when (outcome) {
                    DialOutcome.RetryStarting -> if (droppedAtMs != null) {
                        // EXP-1487: NO FEED on the redial of a dropped live
                        // feed is a failed redial, not a Starting row.
                        failedRedialsSinceDrop++
                        quiet = holdThroughDrop(null)
                        delayOrWake(reconnectDelayMs(reconnectAttempts++))
                        if (connectJob !== me) return@launch
                        quiet = holdThroughDrop(null)
                    } else {
                        // No feed yet (VAPP-43: no eNet endpoint answered, and
                        // there is no relay behind it). Keep redialing while
                        // the synced row still says running; a row that ended
                        // meanwhile gets one more dial, which replays its
                        // stored journal or lands on the device-offline line.
                        setPhase(AgentPhase.Starting, "no feed")
                        // Android 0.14.134 (ROW WAKE): the device took the
                        // session (or a turn started) while that dial was
                        // out: redial at once, the backoff from n = 0.
                        if (rowWoke.getAndSet(false)) {
                            startingRetries = 0
                        } else {
                            // #EXP-1703: an away host redials on the device-offline
                            // cadence (presence online / a wakeup cut it short).
                            delayOrWake(
                                if (hostOffline) {
                                    timings.offlineRedialMs
                                } else {
                                    steerStartingRetryDelayMs(startingRetries++, timings.startingRetryMs, timings.startingRetryMaxMs)
                                },
                            )
                            if (rowWoke.getAndSet(false)) startingRetries = 0
                        }
                        if (connectJob !== me) return@launch
                    }
                    is DialOutcome.Ended -> {
                        clearDrop()
                        setPhase(AgentPhase.Ended(outcome.detail), "ended")
                        return@launch
                    }
                    DialOutcome.DeviceOffline -> {
                        // VAPP-169: not terminal. Redial every staleMs while
                        // the copy shows (a revival cuts it short), holding
                        // the phase; NO FEED again lands back here.
                        clearDrop()
                        setPhase(AgentPhase.Ended(), "device offline")
                        delayOrWake(timings.offlineRedialMs)
                        if (connectJob !== me) return@launch
                        quiet = true
                    }
                    is DialOutcome.Closed -> {
                        if (!outcome.retryable) {
                            clearDrop()
                            setPhase(AgentPhase.Closed(outcome.detail), "terminal")
                            return@launch
                        }
                        // EXP-1487: a LIVE feed that drops redials silently
                        // (the phase holds) until [steerShowConnectionLost];
                        // every later failure counts against it.
                        if (droppedAtMs != null) {
                            failedRedialsSinceDrop++
                        } else if (_phase.value == AgentPhase.Live) {
                            // EXP-1529: from the moment NEITHER carrier was active.
                            droppedAtMs = lastDownSinceMs?.coerceAtMost(nowMs()) ?: nowMs()
                            failedRedialsSinceDrop = 0
                        }
                        // Never park on a dead socket behind a manual button
                        // (EXP-243) — auto-redial on backoff; the phase
                        // carries the reconnecting flag so the UI shows
                        // "Reconnecting…" instead of a Reconnect action.
                        quiet = holdThroughDrop(outcome.detail)
                        if (!quiet) setPhase(AgentPhase.Closed(outcome.detail, reconnecting = true), "drop")
                        delayOrWake(reconnectDelayMs(reconnectAttempts++))
                        if (connectJob !== me) return@launch
                        if (sessionIsOver()) {
                            clearDrop()
                            setPhase(AgentPhase.Ended(), "row ended")
                            return@launch
                        }
                        quiet = holdThroughDrop(outcome.detail)
                    }
                }
            }
        }
    }

    /**
     * Background park (EXP-621): drop the socket, keep everything the user can
     * see — feed, draft, pending images. A parked connection reads as Idle
     * with no live loop, so [kick] revives it through the ordinary dial path;
     * a finished one has nothing to park.
     */
    internal fun park() {
        if (isDeviceOffline) {
            // VAPP-169: no stale timer in the background; keep the copy, the
            // foreground kick redials.
            Log.i(TAG, "[$sid] park (device offline)")
            connectJob?.cancel()
            connectJob = null
            return
        }
        if (isFinished) return
        Log.i(TAG, "[$sid] park")
        closeView()
        connectJob?.cancel()
        connectJob = null
        runCatching { ws?.cancel() }
        ws = null
        _connected.value = false
        discardStaging()
        // A page asked for on that socket is not coming either (EXP-795):
        // the device drops the ask with the viewer, so a new one may go out.
        historyRequest = null
        clearDrop()
        setPhase(AgentPhase.Idle, "park")
    }

    /**
     * VAPP-169: the session device's presence flipped ([online] = it came
     * back). [steerOfflineRedial] decides: the device-offline ended redials,
     * a Starting backoff is cut short, the rest stays put.
     */
    fun presenceChanged(online: Boolean) {
        val phase = when {
            isDeviceOffline -> SteerRedialPhase.Offline
            _phase.value is AgentPhase.Ended -> SteerRedialPhase.Ended
            _phase.value == AgentPhase.Starting -> SteerRedialPhase.Starting
            else -> return
        }
        val trigger = if (online) SteerRedialTrigger.PresenceOnline else SteerRedialTrigger.PresenceOffline
        if (steerOfflineRedial(phase, trigger)) kick("presence-online")
    }

    /**
     * The app left (true) or came back to (false) the foreground. While in
     * the background the carriers open no relay leg, do not redial and
     * count no failure, and a feed that goes down parks at once.
     */
    internal fun setBackground(on: Boolean) {
        background = on
        (transport as? FallbackSteerTransport)?.paused = on
    }

    /** Come back to the foreground: whatever state the connection is in, ask
     *  the revival policy what it needs. */
    internal fun resume() {
        // EXP-1529: a feed on its fallback re-evaluates eNet at once.
        ws?.wake()
        kick("foreground")
    }

    /** Tear the connection down for good — sign-out, account switch, or the
     *  store reaping a finished session nothing is looking at. */
    internal fun close() {
        val wasFinished = isFinished
        closed = true
        Log.i(TAG, "[$sid] close")
        closeView()
        connectJob?.cancel()
        connectJob = null
        runCatching { ws?.cancel() }
        ws = null
        _connected.value = false
        discardStaging()
        // A page asked for on that socket is not coming either (EXP-795):
        // the device drops the ask with the viewer, so a new one may go out.
        historyRequest = null
        searchRequest?.second?.complete(null)
        searchRequest = null
        // The phase is state a ViewModel still holding this connection reads;
        // leaving it on Connecting behind a cancelled scope stranded the
        // screen on a spinner nothing could clear (EXP-625).
        if (!wasFinished) setPhase(AgentPhase.Closed(reconnecting = false), "close")
        scope.cancel()
    }

    /** Every phase write goes through here: one log line per transition is
     *  what makes a wedged viewer diagnosable from a bug report (EXP-625). */
    private fun setPhase(next: AgentPhase, why: String) {
        val prev = _phase.value
        if (prev == next) return
        Log.i(TAG, "[$sid] phase $prev -> $next ($why)")
        _phase.value = next
        // EXP-724: the run is over — whatever it was compacting, it is not
        // compacting now, and the strip must not outlive the session.
        // EXP-848: the same for the turn slot — a run that ended mid-turn must
        // not keep reading as working. EXP-861: and the queue — a run that is
        // over delivers nothing it was holding.
        if (next is AgentPhase.Ended) {
            _activity.value = _activity.value.clearCompaction().clearTurn().clearQueue()
            armCompactionTimeout(null)
        }
    }

    /** (Re)arm the [COMPACTION_TIMEOUT_MS] backstop for [compacting], or drop
     *  it when nothing is in flight (EXP-724). */
    private fun armCompactionTimeout(compacting: CompactionState?) {
        compactionTimeoutJob?.cancel()
        compactionTimeoutJob = null
        if (compacting == null) return
        // A replayed `started` from long ago expires at once instead of
        // holding the strip for the full window (web/iOS/desktop parity).
        val age = compacting.startedAtMs?.let { (System.currentTimeMillis() - it).coerceAtLeast(0L) } ?: 0L
        compactionTimeoutJob = scope.launch {
            delay((COMPACTION_TIMEOUT_MS - age).coerceAtLeast(0L))
            _activity.value = _activity.value.clearCompaction()
        }
    }

    /** EXP-1529: a viewer OPEN of the feed begins one `steer.view` (idempotent across redials). */
    private fun openView() {
        val view = viewStats ?: return
        if (view.isOpen) return
        view.open()
        settleJob?.cancel()
        settleJob = scope.launch {
            delay(settleAfterMs)
            view.settleTimeout()
        }
    }

    private fun closeView() {
        settleJob?.cancel()
        settleJob = null
        viewStats?.close()
    }

    private fun clearDrop() {
        droppedAtMs = null
        failedRedialsSinceDrop = 0
    }

    /**
     * EXP-1487: true while a dropped live feed is still inside its silent
     * window (the next dial must hold the phase); once [steerShowConnectionLost]
     * says so, the "Connection lost" banner shows (Closed, reconnecting).
     */
    private fun holdThroughDrop(detail: String?): Boolean {
        val since = droppedAtMs ?: return false
        val downMs = nowMs() - since
        if (!steerShowConnectionLost(downMs, failedRedialsSinceDrop, timings.lostGraceMs, timings.lostFailedRedials)) {
            return true
        }
        setPhase(
            AgentPhase.Closed(detail, reconnecting = true),
            "connection lost (${downMs}ms, $failedRedialsSinceDrop failed)",
        )
        return false
    }

    /** Wait [ms], or return early when [kick] wakes us. A token left over from
     *  a kick that arrived while we were dialing is drained first: it has
     *  already been served by the dial it asked for. */
    private suspend fun delayOrWake(ms: Long): Boolean {
        while (wake.tryReceive().isSuccess) { /* drain */ }
        return withTimeoutOrNull(ms) { wake.receive() } != null
    }

    /**
     * Whether the session is over as far as this client can tell: an
     * explicitly `ended` row, or a row that VANISHED (stale coding_sessions
     * rows get swept, and a row can also leave this client's sync scope). A
     * deleted row can never report `ended` itself, and that status is the only
     * other exit from the retry loops — so treating its disappearance as
     * "still running" would keep them dialing a session that no longer exists.
     */
    private fun sessionIsOver(): Boolean {
        val row = session.value
        if (row != null) {
            sawSessionRow = true
            return row.isEnded
        }
        return sawSessionRow
    }

    /** Equal-jitter exponential backoff (web parity): half the capped
     *  exponential delay fixed, half random. */
    private fun reconnectDelayMs(attempt: Int): Long {
        val capped = minOf(
            timings.reconnectMaxMs.toDouble(),
            timings.reconnectBaseMs * 2.0.pow(attempt),
        )
        return (capped / 2 + Random.nextDouble() * (capped / 2)).toLong()
    }

    private sealed interface DialOutcome {
        /** No feed (VAPP-43) or no_such_session while the synced row says
         *  running — auto-retry. */
        data object RetryStarting : DialOutcome
        data class Ended(val detail: String? = null) : DialOutcome

        /** VAPP-169: NO FEED on an ended row, redialed on staleMs. */
        data object DeviceOffline : DialOutcome
        data class Closed(val detail: String? = null, val retryable: Boolean = true) : DialOutcome
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    private suspend fun dialOnce(silent: Boolean, dial: Int): DialOutcome {
        // Hold the Starting / reconnecting-Closed phase steady across
        // auto-retry redials — flipping to Connecting per attempt made the
        // header flicker every ~3s while the desktop was still dialing its
        // publisher (and would flicker the reconnect banner the same way). A
        // silent (liveness) redial holds whatever phase it had, Live
        // included.
        val held = _phase.value
        if (!silent && held != AgentPhase.Starting && !(held is AgentPhase.Closed && held.reconnecting)) {
            setPhase(AgentPhase.Connecting, "dial#$dial")
        }

        // `bye` / no_such_session must win over the generic close handler.
        var sawEnd = false
        var retryStarting = false
        var detail: String? = null

        var opened: SteerSocket? = null
        var sawFirstFrame = false
        lastDownSinceMs = null
        try {
            val startedAt = nowMs()
            // VAPP-33: the install running the session (or holding its stored
            // journal), joined over eNet and bounded by its own join timeout;
            // EXP-1529: the sealed relay tunnel when eNet stalls or has no
            // feed. Null = NO FEED on both carriers.
            val socket = transport.open(codingSessionId) ?: return noFeed(dial)
            Log.i(TAG, "[$sid] dial#$dial opened")
            opened = socket
            if (!currentCoroutineContext().isActive) {
                // Cancelled while the handshake was in flight: the socket we
                // just got has no owner left.
                runCatching { socket.cancel() }
                throw CancellationException()
            }
            ws = socket
            Log.i(TAG, "[$sid] dial#$dial joined in ${nowMs() - startedAt}ms")
            // The feed is NOT wiped here (EXP-249): the device sends an explicit
            // {t:'activity_reset'} immediately before replaying the room's log,
            // so a dial that never reaches a replay leaves the visible history
            // alone. After a reconnect the replayed transcript event is the
            // ONLY copy of a sent message — no stale echo may swallow it.
            recentEchoes.clear()
            joinReplayDue = true
            socket.send("""{"t":"join","channel":"activity"}""")
            _connected.value = true
            // Staleness is measured from the join, not from the previous
            // socket's last frame, so a silent redial does not read stale
            // the instant it opens.
            lastFrameAtMs = nowMs()
            // NOT Live yet: the phase flips to Live on the first confirming
            // frame (the joined feed opens with activity_reset), so the
            // Starting retry loop never flashes the Live header/composer/empty
            // state.

            var awaitingJoinAck = true
            while (true) {
                val received = if (awaitingJoinAck) {
                    // A joined feed opens with its held replay, so silence
                    // here is a dead feed (EXP-625). select, not withTimeoutOrNull around a
                    // receive: the latter can lose a frame it raced.
                    select<ChannelResult<String>?> {
                        socket.incoming.onReceiveCatching { it }
                        onTimeout(timings.joinAckMs) { null }
                    }
                } else {
                    socket.incoming.receiveCatching()
                }
                if (received == null) {
                    Log.w(TAG, "[$sid] dial#$dial join-ack timeout")
                    // Nothing to learn from a close reason that will never come.
                    return DialOutcome.Closed(NO_ANSWER_DETAIL)
                }
                awaitingJoinAck = false
                val text = received.getOrNull() ?: break
                lastFrameAtMs = nowMs()
                val result = handleControlFrame(text) ?: continue
                // EXP-848: `live` means a ROOM answered the join — never that
                // the agent is mid-turn. The turn slot stays ENDED until a
                // `turn` event (replayed or fresh) says `started`, so nothing
                // pulses just because the socket came up.
                if (result.live) {
                    if (!sawFirstFrame) {
                        sawFirstFrame = true
                        viewStats?.firstFrame(socket.path)
                    }
                    // A feed answered, so any earlier no-feed line is over:
                    // what arrives next IS the transcript.
                    _history.value = null
                    // EXP-1487: a successful join ends any drop.
                    clearDrop()
                    reconnectAttempts = 0
                    startingRetries = 0
                    rowWoke.set(false)
                    if (sessionIsOver()) {
                        // VAPP-43: the device replays an ENDED row's stored
                        // journal and then says `bye {outcome:"history"}`;
                        // an open feed on an ended row is not a live run.
                        // The synced row decides.
                        if (_phase.value !is AgentPhase.Ended) setPhase(AgentPhase.Ended(), "row ended")
                        reconnectAttempts = 0
                    } else if (_phase.value != AgentPhase.Live) {
                        setPhase(AgentPhase.Live, "joined")
                        reconnectAttempts = 0
                    }
                }
                sawEnd = sawEnd || result.sawEnd
                result.detail?.let { detail = it }
                if (result.retryStarting) {
                    retryStarting = true
                    break
                }
            }
            // The incoming channel drained: the feed ended. A `break` above
            // left it open, so there is no reason to ask it why.
            if (!retryStarting) {
                // EXP-656: the reason names WHO hung up.
                Log.i(TAG, "[$sid] dial#$dial closed reason=${opened.closeReason()}")
            } else {
                Log.i(TAG, "[$sid] dial#$dial device: no_such_session")
            }
        } catch (t: Throwable) {
            // Only OUR cancellation ends the loop (EXP-625). A transport can
            // surface a foreign CancellationException when the peer goes away
            // first; that is an ordinary drop, and treating it as
            // cancellation is what killed the dial coroutine silently, with
            // the phase left wherever it stood.
            if (t is CancellationException && !currentCoroutineContext().isActive) throw t
            if (t is CancellationException) {
                Log.w(TAG, "[$sid] dial#$dial foreign cancellation: ${t.message}")
                if (detail == null) detail = "The live connection dropped."
            }
            if (detail == null) detail = t.message ?: "Connection failed"
        } finally {
            // Only the CURRENT socket's owner may clear the shared fields: a
            // superseded dial unwinding late used to null out the socket its
            // replacement had just installed, and flip `connected` false under
            // a live connection (EXP-625).
            if (ws === opened) {
                ws = null
                _connected.value = false
                // A replay this socket never finished delivering (EXP-656):
                // drop the buffer, keep what the reader can see. Guarded like
                // the fields above — a superseded dial unwinding late must not
                // discard its replacement's staging.
                discardStaging()
                // A page asked for on that feed is not coming either (EXP-795):
                // the device drops the ask with the viewer, so a new one may go out.
                historyRequest = null
            }
            lastDownSinceMs = opened?.downSinceMs()
            runCatching { opened?.cancel() }
        }

        return when {
            sawEnd -> DialOutcome.Ended(detail)
            // Heartbeat-stale rows don't warrant a redial (EXP-153) — the row
            // is a phantom, not a session that's still starting.
            retryStarting && session.value?.let { !it.isEnded } == true ->
                DialOutcome.RetryStarting
            // A feed that ended under an ended (or vanished) row has nothing
            // left to redial (the plain ended caption, never a drop's
            // detail); anything else is an ordinary drop on backoff.
            sessionIsOver() -> DialOutcome.Ended()
            else -> DialOutcome.Closed(detail)
        }
    }

    /**
     * VAPP-43: no eNet feed (no node, no endpoint, every endpoint refused, or
     * no `activity_synced` in time) and no relay behind it — the viewer shows
     * its EXISTING states (fixtures/steer-enet.json "NO FEED"). A row still
     * alive = Starting, redialed on its cadence; an ended row = Ended with
     * the device-offline line ([HistoryState.DeviceOffline], VAPP-169:
     * redialed, not terminal); a row that vanished = gone.
     */
    private fun noFeed(dial: Int): DialOutcome {
        val row = session.value
        Log.i(TAG, "[$sid] dial#$dial no eNet feed (row=${row?.status})")
        return when {
            row == null && sessionIsOver() -> DialOutcome.Ended(SESSION_GONE_DETAIL)
            row?.isEnded == true -> {
                _history.value = HistoryState.DeviceOffline
                DialOutcome.DeviceOffline
            }
            else -> {
                // A run that came back is not the offline copy any more.
                _history.value = null
                DialOutcome.RetryStarting
            }
        }
    }

    private data class FrameResult(
        val sawEnd: Boolean = false,
        val detail: String? = null,
        val retryStarting: Boolean = false,
        /** The frame proves the join succeeded — the feed is up. */
        val live: Boolean = false,
    )

    private fun handleControlFrame(raw: String): FrameResult? =
        com.exponential.app.domain.perfTrace("SteerConnection.frame") { handleControlFrameTraced(raw) }

    private fun handleControlFrameTraced(raw: String): FrameResult? {
        // A join replay is hundreds of `activity` frames arriving on this
        // (main) thread: while staging they are buffered UNDECODED and parsed
        // on the fold's dispatcher with the rest of the burst. Only the exact
        // serialized prefix qualifies (never `activity_synced`); anything else
        // takes the full parse below.
        if (stagedFrames != null && raw.startsWith(ACTIVITY_FRAME_PREFIX)) {
            stageFrame(StagedFrame(raw = raw))
            return FrameResult(live = true)
        }
        val obj = runCatching { json.parseToJsonElement(raw).jsonObject }.getOrNull() ?: return null
        return when ((obj["t"] as? JsonPrimitive)?.contentOrNull) {
            "activity" -> {
                val event = obj["event"] as? JsonObject
                // EXP-783: the publisher's monotonic index, echoed by the
                // device — on every activity frame the protocol carries.
                val seq = (obj["seq"] as? JsonPrimitive)?.longOrNull
                if (stagedFrames != null) stageFrame(StagedFrame(event = event, seq = seq))
                else handleActivityEvent(event, seq)
                FrameResult(live = true)
            }
            // The uniform "clear your feed now" signal (EXP-249) — sent
            // to every activity viewer right before its join replay, and fanned
            // out whenever the publisher resets the log. Since EXP-656 it opens
            // a STAGING buffer instead of wiping: the visible feed only changes
            // when the replay is committed, all at once.
            "activity_reset" -> {
                beginStaging(if (joinReplayDue) SteerReplayKind.Join else SteerReplayKind.Republish)
                joinReplayDue = false
                FrameResult(live = true)
            }
            // EXP-656: the end-of-replay marker, sent right after the
            // join replay. A publisher-driven republish gets none (the device
            // has no end-of-burst signal for it) and commits on the quiet
            // timer instead.
            // EXP-783: it also names the SPAN it replayed, so the commit
            // keeps the pages the reader had already scrolled back to load,
            // and `truncated` says whether older transcript exists at all.
            "activity_synced" -> {
                historyTruncated = (obj["truncated"] as? JsonPrimitive)?.booleanOrNull == true
                commitStaging("marker", (obj["firstSeq"] as? JsonPrimitive)?.longOrNull, SteerReplayTrigger.Marker)
                FrameResult(live = true)
            }
            // EXP-783: one page of OLDER transcript, answering this viewer's
            // `history_page`. PREPENDED, never appended.
            "history_chunk" -> {
                val requestId = (obj["requestId"] as? JsonPrimitive)?.contentOrNull
                if (requestId == null || requestId != historyRequest) return null
                if ((obj["done"] as? JsonPrimitive)?.booleanOrNull == true) {
                    historyRequest = null
                }
                val events = runCatching {
                    obj["events"]!!.jsonArray.mapNotNull { it as? JsonObject }
                }.getOrDefault(emptyList())
                val seqs = runCatching {
                    obj["seqs"]!!.jsonArray.mapNotNull { (it as? JsonPrimitive)?.longOrNull }
                }.getOrDefault(emptyList())
                // #EDE-114: a page the device sent is stored like the feed.
                store?.record(events.mapIndexed { index, event -> TailEvent(event, seqs.getOrNull(index)) })
                if (prependPage(events, seqs) == false) historyExhausted = true
                null
            }
            // #EDE-96: the answer to this viewer's `search`, to it only.
            "search_result" -> {
                val requestId = (obj["requestId"] as? JsonPrimitive)?.contentOrNull
                val pending = searchRequest
                if (pending == null || requestId != pending.first) return null
                searchRequest = null
                pending.second.complete(parseSteerSearchResult(obj))
                null
            }
            // The device's liveness beat to joined viewers (EXP-648). Already
            // counted: the receive loop stamped lastFrameAtMs before handing
            // the frame here. Never a phase change, never a feed change — but
            // its 15s cadence does prove a staged replay burst is over.
            "keepalive" -> {
                if (stagedFrames != null) commitStaging("keepalive", trigger = SteerReplayTrigger.Keepalive)
                null
            }
            // The run ended (or, VAPP-43, an ENDED row's stored journal was
            // delivered: `history`) and the device dropped the viewer.
            "bye" -> {
                val outcome = (obj["outcome"] as? JsonPrimitive)?.contentOrNull
                FrameResult(sawEnd = true, detail = steerEndDetail(outcome))
            }
            "error" -> {
                val code = (obj["code"] as? JsonPrimitive)?.contentOrNull
                if (code == "no_such_session") {
                    // The device no longer runs it nor holds its journal. With
                    // the synced row still running this flips into the
                    // auto-retrying Starting phase.
                    FrameResult(
                        detail = "The live stream isn't up yet. The desktop may still be connecting.",
                        retryStarting = true,
                    )
                } else {
                    FrameResult(
                        detail = (obj["message"] as? JsonPrimitive)?.contentOrNull
                            ?: steerEndDetail(code),
                    )
                }
            }
            else -> null // input/answer/kill/legacy presence — not activity-viewer-relevant
        }
    }

    private fun handleActivityEvent(event: JsonObject?, seq: Long? = null) {
        if (event == null) return
        // #EDE-114: every event received goes into the chat store (an
        // echoed `user_message` too: the store keeps the wire).
        store?.record(listOf(TailEvent(event, seq)))
        val before = _activity.value
        val after = before.applyActivityEvent(event, { consumeEcho(it) }, seq)
        if (after === before) return
        // A settled lock — acknowledged, or released by its card resolving —
        // has no pending deadline left to guard.
        ackTimeouts.keys.toList().forEach { key ->
            if (after.answerLocks[key] != AnswerState.Sending) ackTimeouts.remove(key)?.cancel()
        }
        _activity.value = after
        // EXP-724: a compaction that started needs a deadline; one that ended
        // (or was replaced) has no deadline left to guard.
        if (after.compacting != before.compacting) armCompactionTimeout(after.compacting)
    }

    // ── Staged replay (EXP-656) ──────────────────────────────────────────────
    //
    // The device answers EVERY viewer join with `activity_reset` + a full replay
    // of the room log, and a publisher reconnect fans out the same thing. Doing
    // what the frame literally says — empty the feed, then re-append N events —
    // collapsed the LazyColumn to nothing for the length of the burst, which
    // disposed its scroll state, its follow flag and the focused subagent tab,
    // and dumped a reader parked mid-plan at the bottom of the replay. So the
    // burst is buffered and swapped in as ONE emission instead: same result,
    // no intermediate empty state, and the row keys the reader is anchored on
    // survive it.

    /** Open (or restart) the staging buffer. The VISIBLE feed is untouched. */
    private fun beginStaging(kind: SteerReplayKind = SteerReplayKind.Republish) {
        commitJob?.cancel()
        commitJob = null
        stageQuietJob?.cancel()
        stageQuietJob = null
        stageCapJob?.cancel()
        stagedFrames = mutableListOf()
        stagedLocalEchoes.clear()
        stageStartedAtMs = nowMs()
        stagingKind = kind
        // A republish that never goes quiet still has to land eventually.
        // #FEED-327: a JOIN replay never commits at the cap: a slow link
        // swapped the painted tail for the replay's oldest stretch. Its
        // marker ends it (a dead join discards the staging).
        if (!steerReplayCommits(kind, SteerReplayTrigger.Cap)) return
        stageCapJob = scope.launch {
            delay(timings.replayMaxMs)
            commitStaging("cap", trigger = SteerReplayTrigger.Cap)
        }
    }

    /** Buffer one replayed event and push the quiet deadline out. */
    private fun stageFrame(frame: StagedFrame) {
        val staged = stagedFrames ?: return
        if (frame.raw != null || frame.event != null) staged.add(frame)
        stageQuietJob?.cancel()
        // #FEED-327: a join replay pausing mid-burst is not over.
        if (!steerReplayCommits(stagingKind, SteerReplayTrigger.Quiet)) return
        stageQuietJob = scope.launch {
            delay(timings.replayQuietMs)
            commitStaging("quiet", trigger = SteerReplayTrigger.Quiet)
        }
    }

    /**
     * Swap the staged replay in as the feed — ONE `_activity` write.
     *
     * The replay is authoritative (same reasoning as `dialOnce`'s
     * `recentEchoes.clear()`), so it is folded with `isEcho = { false }` from a
     * fresh [ActivityFeedState]: ids restart at 0, which is what keeps the
     * replayed prefix on the SAME LazyColumn keys the reader is anchored to.
     * Two things are then carried across the swap: messages this client sent
     * during the window (the replay predates them) and answer locks still
     * awaiting their ack, whose cards came back in the replay — the tap that
     * locked them may be only milliseconds old.
     */
    private fun commitStaging(why: String, markerFirstSeq: Long? = null, trigger: SteerReplayTrigger = SteerReplayTrigger.Marker) {
        if (stagedFrames == null || !steerReplayCommits(stagingKind, trigger)) return
        com.exponential.app.domain.perfTrace("SteerConnection.commitStaging") { commitStagingTraced(why, markerFirstSeq) }
    }

    private fun commitStagingTraced(why: String, markerFirstSeq: Long?) {
        val staged = stagedFrames ?: return
        // EXP-1522: a fold is already running; it takes whatever was staged
        // since, so this trigger has nothing left to do.
        if (commitJob?.isActive == true) return
        stageQuietJob?.cancel()
        stageQuietJob = null
        stageCapJob?.cancel()
        stageCapJob = null

        val previous = _activity.value
        // EXP-783: everything this client holds BELOW the replay's oldest
        // sequence is a prefix the replay does not restate — pages a reader
        // scrolled back to load, which the full swap used to throw away.
        //
        // The join marker names that span. A commit that fires WITHOUT one
        // (the quiet/cap/keepalive timers, and every publisher-driven
        // republish, which is never marked) reads it off the burst
        // itself: `seq` rides every activity frame. Only an EMPTY burst has no
        // span to splice onto, and that swap is total, as it always was. A row
        // with no `seq` cannot be proved older than the replay — that is a
        // locally echoed message, never a replayed one — so it ends the
        // retained prefix.
        val firstSeq = markerFirstSeq ?: staged.firstNotNullOfOrNull { it.decoded(json)?.second }
        // #PERF-9: a painted stored tail is REPLACED, never kept as a prefix.
        val retained = if (firstSeq == null || showingStoredTail) {
            emptyList()
        } else {
            previous.feed.takeWhile { it.seq != null && it.seq!! < firstSeq }
        }
        val seed = if (retained.isEmpty()) {
            ActivityFeedState()
        } else {
            // The retained prefix keeps its rows AND its ids; the replay
            // continues numbering above them, so no row identity is reused.
            ActivityFeedState(
                feed = retained,
                feedBytes = retained.sumOf { feedItemBytes(it) },
                nextEventId = retained.last().id + 1,
            )
        }
        val dispatcher = foldDispatcher
        if (dispatcher == null) {
            finishCommit(why, seed, folded = emptyList())
            return
        }
        // EXP-1522: a long replay (thousands of events, re-sent to every
        // viewer each time the run resumes) froze the main thread for seconds
        // when folded here. The burst so far is folded on [dispatcher]; staging
        // stays open meanwhile, so frames, local echoes and answer taps keep
        // landing where they always did, and [finishCommit] folds that short
        // tail and swaps the result in on this thread. A restarted or dropped
        // staging cancels the job (its result is stale).
        val batch = staged.toList()
        staged.clear()
        commitJob = scope.launch {
            val folded = withContext(dispatcher) { foldReplay(seed, batch) }
            if (stagedFrames === staged) finishCommit(why, folded, folded = batch)
        }
    }

    private fun foldReplay(seed: ActivityFeedState, frames: List<StagedFrame>): ActivityFeedState =
        com.exponential.app.domain.perfTrace("SteerConnection.foldReplay") { foldStaged(seed, frames, json) }

    /** The commit's second half, on the connection's thread: the frames still
     *  staged on top of [base], the carried echoes and locks, ONE write. */
    private fun finishCommit(why: String, base: ActivityFeedState, folded: List<StagedFrame>) {
        val staged = stagedFrames ?: return
        stageQuietJob?.cancel()
        stageQuietJob = null
        stageCapJob?.cancel()
        stageCapJob = null
        stagedFrames = null
        commitJob = null
        val echoes = stagedLocalEchoes.toList()
        stagedLocalEchoes.clear()
        val previous = _activity.value
        var next = foldStaged(base, staged, json)
        // The desktop may have published a message we echoed locally before the
        // burst ended, so only re-append the ones the replay does not carry.
        for (text in echoes) {
            val alreadyThere = next.feed.asReversed().take(echoes.size + 1).any { item ->
                item is AgentFeedItem.UserMessage && item.text.trim() == text.trim()
            }
            if (!alreadyThere) next = next.appendUserMessage(text)
        }
        // A card that survived the replay keeps its in-flight lock (and the
        // labels the stepper renders for it); everything else is released.
        val liveKeys = next.feed.filterIsInstance<AgentFeedItem.Question>()
            .mapTo(mutableSetOf()) { it.wireId }
        val carried = previous.answerLocks
            .filterKeys { it in liveKeys }
            .filterValues { it == AnswerState.Sending }
        next = next.copy(
            answerLocks = next.answerLocks + carried,
            answerLabels = next.answerLabels + previous.answerLabels.filterKeys { it in carried },
        )
        // What `resetActivity` used to do on the reset frame, at commit time:
        // an ack deadline whose lock did not carry over guards nothing.
        ackTimeouts.keys.toList().forEach { key ->
            if (key !in carried) ackTimeouts.remove(key)?.cancel()
        }
        // #PERF-9: the replay replaces a painted stored tail in this ONE
        // write; the rows both hold keep the tail's ids (the reader's anchor).
        if (showingStoredTail) {
            next = next.adoptRowIds(previous.feed)
            showingStoredTail = false
        }
        _activity.value = next
        // #EDE-114: the whole replay goes into the chat store (deduped there
        // by seq; decoded already by the fold), and the store may hold more
        // below it now.
        store?.let { feedStore ->
            feedStore.record((folded + staged).mapNotNull { frame -> frame.decoded(json)?.let { (event, seq) -> TailEvent(event, seq) } })
            storeOlder = false
            storeEmptyBelow = false
            storeCursor = null
        }
        _replayed.value = true
        // EXP-724: the swap re-derived the compaction state from the replay —
        // arm the backstop for a start it carried, drop it otherwise. The
        // other slots (`turn`, `background_tasks`, `rate_limit`, EXP-861's
        // `queue` and EXP-927's `task_list`) were re-derived the same way: the
        // fold started from a fresh state, so whatever the replay did not
        // restate is gone.
        armCompactionTimeout(next.compacting)
        Log.i(
            TAG,
            "[$sid] replay committed (why=$why frames=${folded.size + staged.size} " +
                "ms=${nowMs() - stageStartedAtMs})",
        )
    }

    /**
     * #PERF-9 (steer-enet.json STORED TAIL): paint the tail this install kept
     * as the transcript while discovery and the join run. Only onto an empty
     * feed that no replay has reached yet; the join's replay replaces it.
     */
    internal fun seedStoredTail(state: ActivityFeedState, truncated: Boolean = false) {
        if (closed || state.feed.isEmpty() || _replayed.value || _activity.value.feed.isNotEmpty()) return
        com.exponential.app.domain.perfTrace("SteerConnection.storedTail") {
            showingStoredTail = true
            storeOlder = truncated && store != null
            _activity.value = state
        }
        Log.i(TAG, "[$sid] stored tail painted (rows=${state.feed.size})")
    }

    /** Drop a staged replay that will never be completed — a socket that died
     *  mid-burst, a park, a close. The VISIBLE feed stays exactly as it is:
     *  the last complete picture beats a half-replayed one. */
    private fun discardStaging() {
        if (stagedFrames == null) return
        commitJob?.cancel()
        commitJob = null
        stageQuietJob?.cancel()
        stageQuietJob = null
        stageCapJob?.cancel()
        stageCapJob = null
        stagedFrames = null
        stagedLocalEchoes.clear()
        Log.i(TAG, "[$sid] replay discarded")
    }

    /** Whether an incoming `user_message` matches a recent local echo —
     *  consumes the matched entry (and evicts expired ones); true = skip it. */
    private fun consumeEcho(text: String): Boolean {
        val now = System.currentTimeMillis()
        recentEchoes.removeAll { now - it.second > ECHO_TTL_MS }
        val needle = text.trim()
        val match = recentEchoes.firstOrNull { it.first == needle } ?: return false
        recentEchoes.remove(match)
        return true
    }

    // ── Steering (message-shaped; owner-only — the mint refuses others) ──────

    /**
     * Send one message to the agent: the text (chunked ≤4 KiB), then a
     * SEPARATE `\r` frame — bundled into one write TUI apps treat the
     * trailing return as a paste, which inserts instead of submitting.
     *
     * Returns whether the message went out — false means nothing was sent and
     * the caller must keep the composition intact (EXP-621).
     */
    fun sendMessage(text: String): Boolean {
        if (text.isEmpty()) return false
        val socket = ws ?: return false
        // EXP-861: sent while the agent is mid-turn or compacting, the DEVICE
        // holds the message and publishes it in the `queue` slot; the real
        // `user_message` row lands when it is delivered. No local echo then
        // (and no echo entry, or the delivered row would be swallowed as a
        // duplicate). The raw slot values, NOT the working predicate.
        val held = _activity.value.let {
            it.turnState == TURN_STATE_STARTED || it.compacting != null
        }
        if (!held) {
            // Local echo (EXP-78): show the sent message immediately; its
            // transcript-derived `user_message` event is deduped via the FIFO.
            recentEchoes.addLast(text.trim() to System.currentTimeMillis())
            while (recentEchoes.size > ECHO_CAP) recentEchoes.removeFirst()
            _activity.value = _activity.value.appendUserMessage(text)
            // Sent mid-replay (EXP-656): the staged log predates it, so record
            // it to be re-appended when the swap lands, or it disappears on
            // commit.
            stagedFrames?.let { stagedLocalEchoes.add(text) }
        }
        scope.launch {
            runCatching {
                var i = 0
                while (i < text.length) {
                    val chunk = text.substring(i, minOf(i + INPUT_CHUNK_CHARS, text.length))
                    val frame = buildJsonObject {
                        put("t", "input")
                        put("data", chunk)
                    }
                    socket.send(json.encodeToString(JsonObject.serializer(), frame))
                    i += INPUT_CHUNK_CHARS
                }
                socket.send("""{"t":"input","data":"\r"}""")
            }
        }
        return true
    }

    /** Attach a picked image or file to the next steer message (EXP-511,
     *  wave D: any type). Images ≤ 10 MB × 4, files ≤ 50 MB × 4; a refusal
     *  reports the ONE ×4 copy through [steerImageError]. */
    fun addPendingImage(uri: Uri, bytes: ByteArray, filename: String, mime: String) {
        val contentType = canonicalContentType(mime)
        val isImage = contentType in INLINE_IMAGE_CONTENT_TYPES
        val current = _pendingImages.value
        val refusal = steerAttachmentRefusal(
            imageCount = current.count { it.isImage },
            fileCount = current.count { !it.isImage },
            isImage = isImage,
            sizeBytes = bytes.size.toLong(),
        )
        if (refusal != null) {
            _steerImageError.value = refusal
            return
        }
        _steerImageError.value = null
        _pendingImages.value = current +
            PendingAttachment(uri, bytes, filename, contentType, isImage = isImage)
    }

    /** A pick refused before its bytes were read (wave D: over the cap). */
    fun refusePendingAttachment(message: String) {
        _steerImageError.value = message
    }

    /** Stamp [entry]'s landed upload (EXP-1291 `sessions.send` path), so a
     *  retry after a failed send uploads only what has not landed. Matched by
     *  identity: a removal mid-send never stamps the wrong entry. */
    fun stampPendingUpload(entry: PendingAttachment, id: String, name: String?) {
        _pendingImages.value = _pendingImages.value.map {
            if (it.key == entry.key) it.copy(uploadedId = id, uploadedName = name) else it
        }
    }

    /**
     * EXP-1537: apply a settled send to the draft and the pending files
     * ([ComposerSend.settle]): [sentText] / [sent] = the composer when Send
     * was pressed. Runs even after the screen is gone — this connection
     * outlives it, and so does its draft.
     */
    fun settleSend(outcome: ComposerSend.Outcome, sentText: String, sent: List<PendingAttachment>) {
        val after = ComposerSend.settle(outcome, sentText, sent, _draft.value, _pendingImages.value)
        _draft.value = after.text
        _pendingImages.value = after.attachments
    }

    fun removePendingImage(index: Int) {
        val current = _pendingImages.value
        if (index !in current.indices) return
        _pendingImages.value = current.filterIndexed { i, _ -> i != index }
    }

    /**
     * Send the composed draft — the typed text plus any pending images
     * (EXP-511): upload each image to the SESSION (EXP-698 — not to its
     * issue; a batch, action or chat run has none), then send ONE
     * message whose text carries an `![image](/api/attachments/…)` embed per
     * upload — the host swaps those for local file paths so the agent reads
     * the file directly.
     *
     * The draft and the thumbnails are dropped ONLY once the message is
     * actually out (EXP-621). A failed upload keeps both: already-uploaded
     * entries hold their id, so retrying uploads only what is left.
     */
    fun sendDraft() {
        val text = _draft.value
        val images = _pendingImages.value
        if (text.isBlank() && images.isEmpty()) return
        if (_steerSending.value) return
        if (images.isEmpty()) {
            // EXP-820: the draft is ALWAYS a plain steer message. A pending
            // question or plan hides the composer and takes its free text in
            // an inline field on the card (`sendQuestionAnswer` /
            // `answerThenSend`), so nothing typed here answers a card.
            if (sendMessage(text)) settleSend(ComposerSend.Outcome.Sent, text, images)
            return
        }
        scope.launch {
            val uploads = issueImagesApi
            if (ws == null || uploads == null) {
                // EXP-698: images upload against the SESSION, so a batch,
                // action or chat run can be shown one too — this only guards a
                // session that ended mid-compose.
                _steerImageError.value = "Attachments can't be sent right now"
                return@launch
            }
            val accountId = this@SteerConnection.accountId ?: auth?.defaultAccountId?.value
            if (accountId == null) {
                _steerImageError.value = "You are signed out"
                return@launch
            }
            _steerSending.value = true
            _steerImageError.value = null
            try {
                var sent = images
                for ((index, image) in images.withIndex()) {
                    if (image.uploadedId != null) continue
                    val uploaded = try {
                        uploads.uploadSessionImage(
                            accountId,
                            codingSessionId,
                            image.bytes,
                            image.filename,
                            image.contentType,
                        )
                    } catch (cancel: CancellationException) {
                        throw cancel
                    } catch (t: Throwable) {
                        // A 412 already reads "Team storage is full." (the API's copy).
                        _steerImageError.value = trpcErrorMessage(
                            t,
                            if (image.isImage) "The image could not be uploaded" else "The file could not be uploaded",
                        )
                        return@launch
                    }
                    sent = sent.mapIndexed { i, entry ->
                        if (i == index) entry.copy(uploadedId = uploaded.id, uploadedName = uploaded.filename) else entry
                    }
                    stampPendingUpload(image, uploaded.id, uploaded.filename)
                }
                if (sendMessage(buildSteerMessage(text, sent.uploadedImageIds(), sent.uploadedSteerFiles()))) {
                    settleSend(ComposerSend.Outcome.Sent, text, sent)
                }
            } finally {
                _steerSending.value = false
            }
        }
    }

    /**
     * Answer a question card that carries a wire id (EXP-249): ONE semantic
     * `answer` frame — the desktop owns the mapping onto its TUI and confirms
     * the injection with `answer_ack`. The card locks the moment the frame
     * goes out (no double-tap) and unlocks only if nothing comes back within
     * [ANSWER_ACK_TIMEOUT_MS]. Returns whether the frame went out (a locked
     * card or a dead socket sends nothing).
     */
    fun sendQuestionAnswer(
        questionId: String,
        askId: String?,
        keys: List<String>,
        /** EXP-513: the typed reply for a `freeText` option. */
        text: String? = null,
        /** EXP-588: the picked labels, shown for the step until the desktop
         *  resolves the ask. */
        labels: List<String> = emptyList(),
    ): Boolean {
        if (keys.isEmpty()) return false
        if (_activity.value.answerLocks[questionId].locksCard()) return false
        val socket = ws ?: return false
        lockAnswer(questionId, labels)
        scope.launch {
            runCatching {
                val frame = buildJsonObject {
                    put("t", "answer")
                    put("questionId", questionId)
                    if (askId != null) put("askId", askId)
                    putJsonArray("keys") { keys.forEach { add(JsonPrimitive(it)) } }
                    if (text != null) put("text", text)
                }
                socket.send(json.encodeToString(JsonObject.serializer(), frame))
            }
        }
        return true
    }

    /**
     * EXP-820: reject a plan WITH feedback. The card's reject key goes out as
     * its `answer` frame (the engine resolves a plan approval on the key alone
     * and ignores `text`), then the typed feedback follows as the NEXT
     * message, which the agent reads back in planning mode — iOS/web parity.
     * Nothing is sent when the answer itself cannot go out (a locked card, a
     * dead socket); the two frames share one FIFO dispatcher, so the answer
     * always precedes the message on the wire.
     */
    fun answerThenSend(
        questionId: String,
        askId: String?,
        keys: List<String>,
        labels: List<String>,
        text: String,
    ): Boolean {
        if (!sendQuestionAnswer(questionId, askId, keys, null, labels)) return false
        return sendMessage(text)
    }

    /**
     * EXP-790: stop the turn in flight without ending the run — the Stop glyph
     * the composer's send button turns into while the agent works and the
     * field is empty. Fire-and-forget: the engine cancels the
     * turn and the feed shows the agent stopping; nothing locks or waits.
     */
    fun interrupt() {
        val socket = ws ?: return
        scope.launch {
            runCatching { socket.send("""{"t":"interrupt"}""") }
        }
        restoreQueueToDraft()
    }

    /**
     * EXP-873 / EXP-1342: a Stop drops every message the agent has not read
     * yet (the queue bar, held and sent alike — the CLI's own
     * `cancel_queued`), so their text goes back into the composer, in order,
     * instead of vanishing; the device's empty `queue` event confirms. A draft
     * in progress keeps its place, the queued text lands after a blank line
     * (web `noteStopped`, iOS `restoreQueueToDraft`).
     *
     * Needs no socket: EVERY Stop takes the queue back — [interrupt] over the
     * feed, and the `sessions.stop` paths (the chat header's Stop, the
     * composer's Stop while disconnected) that never send a frame.
     * Returns whether anything was handed back, so a failed stop can put the
     * draft back the way it was.
     */
    fun restoreQueueToDraft(): Boolean {
        val current = _activity.value
        if (current.queue.isEmpty()) return false
        val held = current.queue.joinToString("\n") { it.text }
        _activity.value = current.clearQueue()
        _draft.value = if (_draft.value.isBlank()) held else "${_draft.value}\n\n$held"
        return true
    }

    /**
     * EXP-861: revoke a message the device is holding for the agent's next
     * turn — the X on the queue bar. Fire-and-forget like [interrupt]: the
     * next `queue` event is the confirmation, but the line goes at once so
     * the tap reads. An EMPTY draft takes the text back so it can be edited
     * (the CLI's "edit queued message"); a draft in progress is never
     * clobbered. Unknown ids (already delivered or revoked) send nothing.
     */
    fun unqueue(id: String) {
        val socket = ws ?: return
        val current = _activity.value
        val entry = current.queue.firstOrNull { it.id == id } ?: return
        _activity.value = current.copy(queue = current.queue.filterNot { it.id == id })
        if (_draft.value.isBlank()) _draft.value = entry.text
        val frame = buildJsonObject {
            put("t", "unqueue")
            put("id", id)
        }
        scope.launch {
            runCatching { socket.send(json.encodeToString(JsonObject.serializer(), frame)) }
        }
    }

    /**
     * EXP-866: drop the live rate-limit slot the moment the person switches
     * account. The wall belongs to the login being left; the continuation
     * publishes its own `rate_limit` if the other login is limited too, and
     * until then nothing may keep reading as walled.
     */
    fun clearRateLimit() {
        val current = _activity.value
        if (current.rateLimit != null) _activity.value = current.copy(rateLimit = null)
    }

    /** EXP-783 — whether there is transcript BELOW the oldest row on screen
     *  that this client can still ask the device for. Drives the transcript's
     *  "Load earlier" affordance together with the rendered window.
     *
     *  EXP-796: it also takes an OPEN viewer feed: pages flow until the feed
     *  really closes (an ENDED row's stored replay signs off with `bye`), and
     *  once it has, there is nothing to ask. */
    fun canLoadEarlier(): Boolean = storeOlder || (historyTruncated && !historyExhausted && ws != null)

    /** #FEED-327 (ask-dock.json HELD CARDS): older transcript exists above
     *  the feed (the store or the device holds it), reachable now or after
     *  a redial: a dropped socket never turns held cards into a head pile. */
    fun hasOlderTranscript(): Boolean = storeOlder || (historyTruncated && !historyExhausted)

    /** EXP-783 — one `history_page` ask, at most one in flight.
     *
     *  A viewer that joined a long-running session holds only the device's
     *  replay TAIL (`truncated` on `activity_synced` is how it knows), and the
     *  pages below it exist only in the device's journal. */
    fun loadEarlier(): Boolean {
        // #EDE-114 (chat-store.json OPEN): older events come from the store
        // first; only once it holds none below the oldest row is the device asked.
        val feedStore = store
        if (feedStore != null && (storeOlder || (historyTruncated && !storeEmptyBelow))) {
            if (storePaging?.isActive == true) return false
            val oldest = _activity.value.feed.firstNotNullOfOrNull { it.seq }
            val before = listOfNotNull(oldest, storeCursor).minOrNull()
            if (before != null && before > 0L) {
                storePaging = scope.launch {
                    val page = runCatching { feedStore.older(before, HISTORY_PAGE_LIMIT) }.getOrNull().orEmpty()
                    val lowest = page.mapNotNull { it.seq }.minOrNull()
                    if (lowest == null || lowest >= before) {
                        storeOlder = false
                        storeEmptyBelow = true
                        loadEarlierFromDevice()
                        return@launch
                    }
                    // Ignored while a replay stages (it decides the prefix): asked again later.
                    if (prependPage(page.map { it.event }, page.map { it.seq ?: -1L }) != null) storeCursor = lowest
                }
                return true
            }
            storeOlder = false
        }
        return loadEarlierFromDevice()
    }

    private fun loadEarlierFromDevice(): Boolean {
        if (historyRequest != null || historyExhausted || !historyTruncated) return false
        val before = _activity.value.feed.firstNotNullOfOrNull { it.seq }
        if (before == null || before == 0L) {
            historyExhausted = true
            return false
        }
        val socket = ws ?: return false
        historyRequests += 1
        val requestId = "p$historyRequests"
        historyRequest = requestId
        scope.launch {
            runCatching {
                val frame = buildJsonObject {
                    put("t", "history_page")
                    put("requestId", requestId)
                    put("beforeSeq", before)
                    put("limit", HISTORY_PAGE_LIMIT)
                }
                socket.send(json.encodeToString(JsonObject.serializer(), frame))
            }
        }
        return true
    }

    /** #EDE-96 (fixtures/steer-enet.json SEARCH) — ask the device that holds
     *  the journal to search the transcript, newest first below [beforeSeq]
     *  (null = from the newest event). ONE search in flight: a newer ask
     *  settles the older one with null. Null = no socket, superseded, or no
     *  answer within the send timeout. */
    suspend fun search(query: String, beforeSeq: Long? = null): SteerSearchResult? {
        searchRequest?.second?.complete(null)
        searchRequest = null
        val socket = ws ?: return null
        searchRequests += 1
        val requestId = "s$searchRequests"
        val answer = CompletableDeferred<SteerSearchResult?>()
        searchRequest = requestId to answer
        val frame = steerSearchFrame(requestId, query, beforeSeq)
        runCatching { socket.send(json.encodeToString(JsonObject.serializer(), frame)) }
        val result = withTimeoutOrNull(STEER_SEARCH_TIMEOUT_MS) { answer.await() }
        if (searchRequest?.first == requestId) searchRequest = null
        return result
    }

    /** EXP-783 — PREPEND one older page, oldest first.
     *
     *  The page is transcript from BELOW everything on screen, so it is folded
     *  through the SAME reducer over a fresh state and its rows are spliced in
     *  front: every visible row keeps its id (its LazyColumn key), its answer
     *  state and its position. A page overlapping what is already held is
     *  trimmed against the oldest sequence on screen — a re-asked page must
     *  never double the transcript. Ignored while a replay is staging: the
     *  replay is authoritative and is about to decide what the prefix is. */
    /** Null = ignored (a replay is staging, or nothing came); false = the
     *  page held no row older than the oldest on screen. */
    private fun prependPage(events: List<JsonObject>, seqs: List<Long>): Boolean? {
        if (stagedFrames != null || events.isEmpty()) return null
        val current = _activity.value
        val oldest = current.feed.firstNotNullOfOrNull { it.seq }
        var page = ActivityFeedState()
        events.forEachIndexed { index, event ->
            val seq = seqs.getOrNull(index)
            if (oldest != null && seq != null && seq >= oldest) return@forEachIndexed
            page = page.applyActivityEvent(event, { false }, seq)
        }
        if (page.feed.isEmpty()) return false
        // The prepended rows take ids BELOW every id on screen, so ordering by
        // id stays the ordering of the transcript.
        val base = (current.feed.firstOrNull()?.id ?: page.feed.size.toLong()) - page.feed.size
        val renumbered = page.feed.mapIndexed { offset, item ->
            item.withId(base + offset)
        }
        _activity.value = current.copy(
            feed = renumbered + current.feed,
            feedBytes = current.feedBytes + renumbered.sumOf { feedItemBytes(it) },
        ).trimmed()
        return true
    }

    private fun lockAnswer(lockKey: String, labels: List<String> = emptyList()) {
        _activity.value = _activity.value.lockAnswer(lockKey, labels)
        ackTimeouts.remove(lockKey)?.cancel()
        ackTimeouts[lockKey] = scope.launch {
            delay(ANSWER_ACK_TIMEOUT_MS)
            ackTimeouts.remove(lockKey)
            // Nothing came back — free the card WITH a retry hint (EXP-334).
            _activity.value = _activity.value.failUnacknowledged(lockKey)
        }
    }
}

/** How a serialized `{t:"activity"}` frame starts (every carrier writes `t`
 *  first, without spaces); a frame that does not is simply parsed in full. */
private const val ACTIVITY_FRAME_PREFIX = "{\"t\":\"activity\","

/** One staged replay frame: decoded already ([event]/[seq]), or still the
 *  raw `activity` frame ([raw]), decoded off the main thread at commit. */
private class StagedFrame(val raw: String? = null, val event: JsonObject? = null, val seq: Long? = null) {
    private var cached: Pair<JsonObject, Long?>? = null

    /** The frame's (event, seq); null = an activity frame without an event object (skipped, as before). */
    fun decoded(json: kotlinx.serialization.json.Json): Pair<JsonObject, Long?>? {
        cached?.let { return it }
        val text = raw ?: return event?.let { it to seq }
        val obj = runCatching { json.parseToJsonElement(text).jsonObject }.getOrNull() ?: return null
        val event = obj["event"] as? JsonObject ?: return null
        return (event to (obj["seq"] as? JsonPrimitive)?.longOrNull).also { cached = it }
    }
}

/** EXP-1522 + large chats: decode and fold a staged burst in one pass. */
private fun foldStaged(seed: ActivityFeedState, frames: List<StagedFrame>, json: kotlinx.serialization.json.Json): ActivityFeedState =
    frames.fold(seed) { state, frame ->
        val (event, seq) = frame.decoded(json) ?: return@fold state
        state.applyActivityEvent(event, { false }, seq)
    }
