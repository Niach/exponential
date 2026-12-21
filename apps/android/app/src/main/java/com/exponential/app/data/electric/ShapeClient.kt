package com.exponential.app.data.electric

import android.os.SystemClock
import com.exponential.app.data.db.ElectricOffsetDao
import com.exponential.app.data.db.ElectricOffsetEntity
import io.ktor.client.HttpClient
import io.ktor.client.plugins.timeout
import io.ktor.client.request.prepareGet
import io.ktor.client.request.header
import io.ktor.client.request.parameter
import io.ktor.client.statement.HttpResponse
import io.ktor.client.statement.bodyAsChannel
import io.ktor.client.statement.bodyAsText
import io.ktor.utils.io.jvm.javaio.toInputStream
import io.ktor.http.HttpStatusCode
import io.ktor.http.isSuccess
import kotlinx.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeToSequence
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.coroutines.coroutineContext
import kotlin.math.min

internal const val INITIAL_OFFSET = "-1"
private const val LIVE_TIMEOUT_MS = 60_000L
// Per-request connect budget. The client-wide default is 10s (HttpClientProvider)
// and a per-request `timeout {}` block does NOT inherit-and-override just the
// fields it sets — an unset connectTimeoutMillis here left the 10s default in
// place, which is exactly the "app shows stale state for ~10s, then everything
// updates at once" hang on open (EXP-264): a pooled connection killed by the
// radio going idle blocks the whole poll until the connect budget expires. 5s
// still covers an LTE radio wake while failing fast into the 500ms-backoff
// retry loop. Deliberately per-request: the client-wide value stays 10s for
// ordinary tRPC calls.
private const val CONNECT_TIMEOUT_MS = 5_000L
// A shape that succeeded this recently is already as fresh as a kick could make
// it — its brand-new live long-poll IS the newest state — so kicks inside this
// window are dropped. Anti-herd: an app-foreground kick on a healthy app costs
// zero requests. Also the slack term in SyncManager.refresh's satisfaction test.
internal const val KICK_FRESHNESS_MS = 1_500L
// Per-request HTTP budget for shape polls. MUST exceed the server's live
// long-poll hold window (~20s on prod Electric, up to ~60s per the
// long-poll-canary.md contract) or every idle live poll times out client-side
// and the loop degrades into error/backoff churn. iOS uses liveTimeout + 30s
// (ShapeClient.swift), desktop 90s (sync/client.rs LIVE_READ_TIMEOUT) — same
// figure here. The socket timeout must match: an idle hold sends zero bytes.
private const val REQUEST_TIMEOUT_MS = LIVE_TIMEOUT_MS + 30_000L
// EXP-656: budget for the NON-LIVE confirm poll — the one request that can
// land on a pooled socket the radio killed while the app was backgrounded, and
// the only one whose answer the user is waiting on (it is what makes the
// foreground state fresh). It holds nothing open server-side, so a 90s budget
// only means 90s of stale content when the socket is dead; 15s fails fast into
// the 500ms backoff and a fresh dial. This is our equivalent of the TS
// client's live-request watchdog. Snapshots and live polls keep
// [REQUEST_TIMEOUT_MS].
internal const val CONFIRM_TIMEOUT_MS = 15_000L
// Consecutive schema-class apply errors before a one-shot per-shape reset.
private const val SCHEMA_RESET_THRESHOLD = 3
// EXP-304: a DNS/connect-class failure means "the network isn't usable YET",
// not "the server is unhappy" — a radio waking, a VPN establishing, private DNS
// resolving. Those resolve in a second or two, so the first few retries are
// flat and short instead of feeding the 500ms→30s ladder, which used to park a
// shape for 4-30s AFTER the network had come back (nothing wakes it: the
// connectivity callback only fires on a network APPEARING, not on an
// already-"available" one becoming usable). Past the burst we fall back to the
// exponential ladder so a genuine outage still can't be hammered.
private const val NETWORK_UNREADY_RETRY_MS = 750L
private const val NETWORK_UNREADY_BURST = 6
// #ERR-54: decoded messages handed to onMessages at once. One response (an
// Electric chunk, up to ~10.5 MB) is applied in batches of this size inside one
// transaction, so at most one batch of decoded rows is alive per shape.
internal const val APPLY_BATCH = 500

/**
 * Thrown on HTTP 401/403 so the run loop can report it as an *auth* failure.
 * [status] is carried because only 401 (a bearer the server rejected) is a dead
 * session — a 403 is an authorization verdict on a LIVE one and must never sign
 * anyone out.
 */
private class ShapeAuthException(message: String, val status: Int) : Exception(message)

/**
 * Thrown on HTTP 426 (client below the server's minimum version, EXP-104). The
 * shared HTTP client's response validator has already latched the app-wide
 * update gate, so the run loop only needs to STOP: the blocking "Update
 * required" screen is up and retrying would just hammer the server.
 */
private class ShapeUpgradeException(message: String) : Exception(message)

/**
 * Thrown when [ShapeClient.kick] interrupts an in-flight poll. Not an error:
 * the run loop re-polls immediately from the saved offset (nothing was applied
 * and no offset was written, so the cancelled request loses nothing).
 */
private class KickException : Exception("kicked")

/**
 * Thrown when the app-lifecycle gate closes during a poll (REV2-38): the
 * process went to the background, so the in-flight long-poll is dropped instead
 * of holding a socket open for the rest of its 90s budget. Not an error — the
 * run loop parks at the top of the loop and re-polls from the saved offset once
 * the app is visible again.
 */
private class PausedException : Exception("paused")

/**
 * ANDROID-49: one staged refetch swaps in at a time, process-wide (every
 * shape of every account). A swap's commit makes every screen observing the
 * table re-read it; two swaps landing together doubled those reads.
 */
private val refetchSwap = Mutex()

/** Default gate for call sites (and tests) with no lifecycle to observe. */
private val alwaysActive: StateFlow<Boolean> = MutableStateFlow(true)

class ShapeClient<T : Any>(
    private val client: HttpClient,
    private val baseUrlProvider: () -> String?,
    private val tokenProvider: () -> String?,
    private val shapeName: String,
    private val urlPath: String,
    private val valueSerializer: KSerializer<T>,
    private val offsetDao: ElectricOffsetDao,
    private val json: Json,
    private val onMessages: suspend (List<ShapeMessage<T>>) -> Unit,
    // Diagnostics hooks (no-ops by default).
    private val onPhase: (String) -> Unit = {},
    private val onApplied: (Int) -> Unit = {},
    // Reports a failed poll: (authFailure, message, schemaError). authFailure is
    // true for HTTP 401/403; schemaError is true for "no such column/table" and
    // constraint-violation class SQLite failures during apply.
    private val onError: (Boolean, String?, Boolean) -> Unit = { _, _, _ -> },
    // Reports a successful poll, so current-health error state can be cleared.
    private val onSuccess: () -> Unit = {},
    // EXP-304 diagnostics: (kind, wall-clock ms, rows applied) for a completed
    // poll. "how slow was it and what kind of request was it" is the question
    // the Sync Diagnostics screen could not answer.
    private val onPollTiming: (String, Long, Int) -> Unit = { _, _, _ -> },
    // A full-row insert was dropped because its payload failed to decode.
    private val onDecodeDrop: (String) -> Unit = {},
    // An auto-reset of this shape has begun (rows briefly empty until refetch).
    private val onRecovering: () -> Unit = {},
    // The server rejected this loop's bearer token (HTTP 401 only — see
    // ShapeAuthException). Wired to SessionInvalidator, which signs the account
    // out locally so the app routes to login instead of polling forever. Takes
    // the bearer the rejected poll PRESENTED: a stale 401 must never clear a
    // token the user signed in with after that poll left (compare-and-clear).
    private val onUnauthorized: (presentedToken: String) -> Unit = {},
    // Mark this shape for an atomic refetch, so the next poll re-snapshots.
    private val onReset: suspend () -> Unit = {},
    // Monotonic clock (SystemClock.elapsedRealtime in production). Injected so
    // JVM unit tests can drive the kick freshness window — the framework class
    // returns a constant 0 under `unitTests.isReturnDefaultValues`.
    private val nowMs: () -> Long = { SystemClock.elapsedRealtime() },
    // App-lifecycle gate (REV2-38): false from the moment the process leaves
    // the foreground (EXP-656 — no grace window). While closed the loop parks
    // instead of long-polling, and a poll already in flight is cancelled — a
    // cached (not yet frozen) process must not keep 16 shape connections per
    // account alive for data nobody can see. Reopening it wakes the loop
    // wherever it is waiting; see [run].
    private val active: StateFlow<Boolean> = alwaysActive,
    // #EXP-2744: query params every request of this loop carries (the
    // session children's stream reads `log=changes_only`: no snapshot, only
    // the changes from its cursor on; rows load as subsets, [SessionRows]).
    private val extraParams: Map<String, String> = emptyMap(),
    // #EXP-2744: where a fresh cursor starts. `-1` = the shape's snapshot;
    // the children's changes-only stream starts at `now` (from `-1` Electric
    // replays the shape's whole change log: 10.4 MB on a busy stack).
    private val initialOffset: String = INITIAL_OFFSET,
    // #ERR-54: runs one response's whole apply (every [onMessages] batch of
    // it) as ONE database transaction. SyncManager passes Room's
    // withTransaction; the default (tests) just runs the block.
    private val inTransaction: suspend (suspend () -> Unit) -> Unit = { it() },
) {

    // Wake-ups from [kick]. CONFLATED: several kicks arriving while the loop is
    // busy collapse into one — the loop only ever needs to know that it should
    // poll again now.
    private val kicks = Channel<Unit>(Channel.CONFLATED)

    // Seeded to NOW, not 0: the run loop always polls immediately on start, so
    // a kick inside the freshness window of construction is redundant by
    // definition. Seeding with 0 let the cold-launch ON_START kick cancel the
    // very first snapshot requests it raced (construction-to-first-success is
    // longer than the window on a cold start).
    @Volatile private var lastSuccessAtMs = nowMs()

    /**
     * EXP-304: the next poll must PROVE freshness rather than park in a live
     * hold. A resumed shape's first request would otherwise be `live=true`,
     * which Electric holds open by design — so nothing observes that we caught
     * up, `SyncStats.lastSuccessAtMs` never advances, and the "Syncing…" chip
     * clears on a 15s timer while pull-to-refresh always burns its full 5s.
     * While set, the poll omits `live` even though the cursor is live: a
     * non-live request at the current offset comes back in ONE round-trip with
     * either the pending delta or a bare `up-to-date`, stamps the success, and
     * the poll after it goes live as usual. Net zero extra requests — it
     * replaces the request that was going to be made anyway.
     *
     * Armed at construction and re-armed whenever we might have missed data:
     * a kick, and the lifecycle gate reopening after a park.
     */
    @Volatile private var confirmFreshness = true

    /**
     * Ask this shape to poll NOW: interrupts a backoff/pacing wait, and cancels
     * an in-flight long-poll so the request restarts against the current
     * network. Safe to call from any thread (a binder thread from the
     * connectivity callback, the main thread from the lifecycle observer).
     *
     * A shape that succeeded within [KICK_FRESHNESS_MS] is skipped: its live
     * long-poll is already the freshest possible state, so kicking it would
     * only throw away a good connection.
     */
    fun kick() {
        if (nowMs() - lastSuccessAtMs < KICK_FRESHNESS_MS) return
        // A kick exists because someone suspects we're behind, so the poll it
        // triggers has to come back with an answer instead of parking in a live
        // hold (see [confirmFreshness]).
        confirmFreshness = true
        kicks.trySend(Unit)
    }

    /**
     * The `electric-cursor` value the server last handed back, echoed as the
     * `cursor` query param on the next LIVE poll (desktop parity,
     * `sync/client.rs`). Purely a cache-buster for intermediaries: our own
     * proxy answers `no-store`, so it changes nothing today. TRANSIENT by
     * design — never persisted next to the offset/handle, because a cursor
     * resumed from disk describes a request that already happened.
     */
    @Volatile private var lastCursor: String? = null

    /**
     * ANDROID-49: a refetch (a 409/400, an inline must-refetch, a schema
     * reset) downloads the shape's whole new snapshot to spool files FIRST
     * and swaps it in with ONE transaction once it reached `up-to-date`
     * (wipe + every chunk), instead of wiping in its first chunk's
     * transaction. The old rows stay visible until the swap, every screen
     * re-reads the table once instead of once per chunk (a 17 MB messages
     * refetch was ~9 commits, each re-reading the open chat), and nothing
     * decoded is held while the chunks arrive. These are the chunks so far
     * and the cursor to continue from; in memory only, so a process that
     * dies mid-way restarts the refetch (its marker is still in Room).
     */
    private val staged = ArrayList<SpooledBody>()
    private var stagedHandle: String? = null
    private var stagedOffset: String? = null

    private fun dropStaged() {
        staged.forEach { runCatching { it.close() } }
        staged.clear()
        stagedHandle = null
        stagedOffset = null
    }

    /** Waits [ms], or returns early when kicked. True = it was a kick. */
    private suspend fun delayOrKick(ms: Long): Boolean =
        withTimeoutOrNull(ms) { kicks.receive() } != null

    /**
     * The run loop, plus the watcher that wakes it when the app-lifecycle gate
     * reopens (EXP-656).
     *
     * Parking cancels the in-flight poll, but a loop sitting in a WAIT —
     * anywhere on the backoff ladder, the DNS burst, the credentials wait, the
     * no-progress pacing — only notices the gate again when that wait expires,
     * which is up to 30s of visible staleness on a foregrounded app. The
     * false→true edge is therefore a self-kick: it arms [confirmFreshness] (the
     * resume must be a non-live catch-up, per the Electric client contract) and
     * drops a token that interrupts every one of those waits. It bypasses
     * [KICK_FRESHNESS_MS] deliberately — the gate edge is not a guess that we
     * might be behind, it is the fact that we stopped polling. `pollOnce`
     * drains queued kicks before its request, so a token queued while parked
     * can never cancel the very poll it asked for.
     */
    suspend fun run() = coroutineScope {
        val resumeWatcher = launch {
            var previous = active.value
            active.collect { open ->
                if (open && !previous) {
                    confirmFreshness = true
                    kicks.trySend(Unit)
                }
                previous = open
            }
        }
        try {
            runLoop()
        } finally {
            resumeWatcher.cancel()
            dropStaged()
        }
    }

    private suspend fun runLoop() {
        var backoffMs = 500L
        var consecutiveSchemaErrors = 0
        var consecutiveNetworkErrors = 0
        var didAutoReset = false

        // Wait out a failed poll. DNS/connect-class failures get a short flat
        // burst (the network is still coming up); everything else rides the
        // exponential ladder. Local fun so both catch sites share one policy.
        suspend fun waitAfter(error: Throwable) {
            if (isNetworkUnready(error)) {
                consecutiveNetworkErrors++
                if (consecutiveNetworkErrors <= NETWORK_UNREADY_BURST) {
                    delayOrKick(NETWORK_UNREADY_RETRY_MS)
                    backoffMs = 500L
                    return
                }
            } else {
                consecutiveNetworkErrors = 0
            }
            backoffMs = if (delayOrKick(backoffMs)) 500L else min(backoffMs * 2, 30_000L)
        }

        while (coroutineContext.isActive) {
            // Park while the app is backgrounded (REV2-38). The per-shape
            // offsets in Room make the resume a cheap catch-up poll, not a
            // re-snapshot, so nothing is lost by not polling meanwhile —
            // background awareness is what push notifications are for.
            if (!active.value) {
                active.first { it }
                backoffMs = 500L
                consecutiveNetworkErrors = 0
                // Anything could have landed while we were parked, and the
                // radio we come back on is usually a different one. Prove
                // freshness with a non-live poll rather than reopening a live
                // hold nobody can observe.
                confirmFreshness = true
                continue
            }
            var presentedToken: String? = null
            try {
                val baseUrl = baseUrlProvider()
                val token = tokenProvider()
                presentedToken = token
                if (baseUrl == null || token == null) {
                    delayOrKick(2_000)
                    continue
                }
                val pollStartedAt = nowMs()
                val outcome = pollOnce(baseUrl, token)
                onPollTiming(outcome.kind, nowMs() - pollStartedAt, outcome.rows)
                if (outcome.completed) {
                    // A refetch-marker write is NOT a completed poll: the data
                    // on disk is still the stale pre-rotation set, so it must
                    // not count as "caught up" (SyncManager.refresh waits on
                    // the stats stamp) nor arm the kick freshness window.
                    lastSuccessAtMs = nowMs()
                    onSuccess()
                    // Freshness is now established (this poll returned from the
                    // current offset), so the next one may take the live hold.
                    confirmFreshness = false
                }
                consecutiveSchemaErrors = 0
                consecutiveNetworkErrors = 0
                if (outcome.backOff) {
                    // EXP-2399 (desktop: EXP-2394): a 400 resnapshot is not a
                    // success. The refetch marker stays, but the loop waits
                    // the same exponential ladder as a transport error (and
                    // keeps climbing it) so a server that keeps answering 400
                    // isn't hammered; only a real success resets it.
                    backoffMs = if (delayOrKick(backoffMs)) 500L else min(backoffMs * 2, 30_000L)
                    continue
                }
                backoffMs = 500L
                // Pace the loop when a non-live poll made no progress, so a
                // response that never reaches up-to-date can't spin-request.
                if (outcome.pause) delayOrKick(500)
            } catch (cancel: CancellationException) {
                // Only exit for a REAL cancellation of this loop's own job
                // (sign-out / pipeline reconcile). HTTP engines can surface
                // request-level failures as CancellationExceptions too (an
                // engine-level timeout cancels the call job) — before the
                // HttpTimeout plugin was installed, that silently killed this
                // loop forever and froze sync (EXP-61). Treat any cancellation
                // that arrives while our job is still active as a transient
                // transport error: report, back off, keep polling.
                coroutineContext.ensureActive()
                // An engine may wrap an OOM in the cancellation: never a retry.
                cancel.rethrowIfFatal()
                android.util.Log.w("ShapeClient", "[$shapeName] request cancelled: ${cancel.message}", cancel)
                onError(false, describe(cancel.cause ?: cancel), false)
                consecutiveSchemaErrors = 0
                waitAfter(cancel.cause ?: cancel)
            } catch (kick: KickException) {
                // Not a failure: someone (app foreground, network return, push,
                // pull-to-refresh) asked for fresh data mid-request. Re-poll
                // immediately from the saved offset, no error reported.
                backoffMs = 500L
            } catch (paused: PausedException) {
                // The app went to the background mid-poll: not a failure and
                // not reported. The loop head parks until it comes back.
                backoffMs = 500L
            } catch (upgrade: ShapeUpgradeException) {
                // Client is below the server minimum: the update gate is already
                // latched (via the HTTP response validator) and the blocking
                // screen is up. Exit the loop entirely — nothing this build can
                // sync until the user updates, and retrying only hammers the
                // server. A fresh app version restarts sync from scratch.
                android.util.Log.w("ShapeClient", "[$shapeName] upgrade required: ${upgrade.message}")
                return
            } catch (auth: ShapeAuthException) {
                android.util.Log.w("ShapeClient", "[$shapeName] auth error: ${auth.message}")
                onError(true, auth.message, false)
                // 401 ONLY: the bearer this loop presented was rejected, which
                // is the dead-session signal that signs the account out (the
                // pipeline is then cancelled by SyncManager's reconcile). A 403
                // is a live session without access and keeps backing off.
                if (auth.status == HttpStatusCode.Unauthorized.value) presentedToken?.let(onUnauthorized)
                consecutiveSchemaErrors = 0
                // Keep backing off (don't hammer) — an auth failure on a
                // requireAuth shape won't fix itself by retrying immediately.
                backoffMs = if (delayOrKick(backoffMs)) 500L else min(backoffMs * 2, 30_000L)
            } catch (error: Throwable) {
                // #ERR-54: an OOM (any VM error) is not retryable: re-polling
                // re-downloads the chunk that ran the heap out (ANDROID-43).
                // It crashes instead; the cursor of every committed response
                // survives, so the next launch resumes, not re-snapshots.
                error.rethrowIfFatal()
                val schema = isSchemaError(error)
                android.util.Log.w("ShapeClient", "[$shapeName] error: ${describe(error)}", error)
                onError(false, describe(error), schema)
                if (schema) {
                    consecutiveSchemaErrors++
                    // A local table that drifted past what tolerant-apply can
                    // absorb: reset this shape once per run so a fresh snapshot
                    // repopulates it instead of the batch refailing forever.
                    if (consecutiveSchemaErrors >= SCHEMA_RESET_THRESHOLD && !didAutoReset) {
                        didAutoReset = true
                        onRecovering()
                        android.util.Log.w("ShapeClient", "[$shapeName] auto-resetting after repeated schema errors")
                        runNonFatal { onReset() }
                        consecutiveSchemaErrors = 0
                    }
                } else {
                    consecutiveSchemaErrors = 0
                }
                waitAfter(error)
            }
        }
    }

    /**
     * Does this failure mean "the network isn't usable yet" rather than "the
     * server said no"? DNS resolution failures, refused/unroutable connects and
     * connect/socket timeouts all clear on their own within a second or two
     * once the radio, the VPN tunnel or the DNS resolver is up. Walks the cause
     * chain, since ktor wraps engine exceptions.
     */
    private fun isNetworkUnready(error: Throwable): Boolean {
        var t: Throwable? = error
        while (t != null) {
            val unready = when (t) {
                is java.nio.channels.UnresolvedAddressException,
                is java.net.UnknownHostException,
                is java.net.ConnectException,
                is java.net.NoRouteToHostException,
                is java.net.PortUnreachableException,
                // NB: ktor's io.ktor.client.network.sockets.SocketTimeoutException
                // is a JVM typealias for java.net's, so it is already covered
                // here — only ConnectTimeoutException is a distinct class, and
                // it is the one the field reports showed ("Connect timeout has
                // expired" on all 18 shapes at once).
                is java.net.SocketTimeoutException,
                is io.ktor.client.network.sockets.ConnectTimeoutException,
                -> true
                else -> false
            }
            if (unready) return true
            t = t.cause
        }
        return false
    }

    // Some transport exceptions carry no message at all (e.g. a DNS
    // UnresolvedAddressException) — the diagnostics row then read "null".
    // Always fall back to the exception's class name.
    private fun describe(error: Throwable): String =
        error.message ?: error.javaClass.simpleName

    /**
     * A schema-drift failure the tolerant-apply path couldn't absorb — the
     * signal that triggers the one-shot shape reset above.
     *
     * CONSTRAINT violations count (REV-7, iOS parity). A partial update carrying
     * a NULL for a column the local schema still marks NOT NULL — the shape's
     * server column went nullable, or an ON DELETE SET NULL fired — fails the
     * apply transaction BEFORE the offset advances, so the identical batch comes
     * back on every poll and the shape stalls forever. Naming it schema drift
     * caps that at [SCHEMA_RESET_THRESHOLD] strikes: the resnapshot replays the
     * rows as full-row inserts, which the decoder either accepts or drops
     * individually. Losing a row beats losing the shape.
     */
    private fun isSchemaError(error: Throwable): Boolean {
        var t: Throwable? = error
        while (t != null) {
            val msg = t.message?.lowercase()
            if (msg != null &&
                ("no such column" in msg || "no such table" in msg || "has no column named" in msg ||
                    "constraint failed" in msg || "datatype mismatch" in msg)
            ) {
                return true
            }
            t = t.cause
        }
        return false
    }

    /**
     * One poll's effect on the run loop. [completed] is false when the poll
     * only wrote a refetch marker (409/400, inline must-refetch): the local
     * data is still the stale pre-rotation set, so the loop must not stamp it
     * as a success. [pause] paces no-progress polls (see run()). [backOff]
     * (a 400 resnapshot) waits the error backoff ladder instead. [kind] and
     * [rows] feed the diagnostics timing row.
     */
    private class PollOutcome(
        val completed: Boolean,
        val pause: Boolean,
        val backOff: Boolean = false,
        val kind: String = "live",
        val rows: Int = 0,
    )

    private suspend fun pollOnce(baseUrl: String, token: String): PollOutcome {
        // A kick that arrived BEFORE this poll started is satisfied by this
        // poll — draining first keeps it from cancelling the very request it
        // asked for.
        while (kicks.tryReceive().isSuccess) { /* drain */ }

        val saved = offsetDao.get(shapeName)
        // The shape is marked for an atomic refetch (409/400, an inline
        // must-refetch, or a schema auto-reset): re-snapshot from offset=-1 but
        // leave the stale rows in place — they stay visible until the refetch
        // batch replaces them in one transaction.
        val refetching = saved?.needsRefetch == true
        val isSnapshot = saved == null || refetching
        // ANDROID-49: a refetch stages its chunks and swaps them in at
        // up-to-date ([staged]); a first snapshot (nothing to keep on
        // screen) applies chunk by chunk as before.
        if (!refetching && staged.isNotEmpty()) dropStaged()
        val stage = refetching
        val continuing = stage && stagedOffset != null
        // Only long-poll live once the snapshot completed (up-to-date seen);
        // catch-up polls stay non-live per the Electric protocol. Sending
        // live=true from a mid-snapshot offset is rejected by Electric, and a
        // refetch must re-earn live from scratch.
        val wasLive = !refetching && (saved?.isLive ?: false)
        // ...but a live cursor may still take ONE non-live poll first, to come
        // back with an answer instead of disappearing into a hold nobody can
        // observe (see [confirmFreshness]). The phase still reports "live" —
        // the shape IS live, this is a freshness check, and reporting "catchup"
        // here would flash the "Syncing…" chip on every foreground.
        val goLive = wasLive && !confirmFreshness
        onPhase(if (saved == null) "initial" else if (wasLive) "live" else "catchup")
        val kind = when {
            isSnapshot -> "snapshot"
            goLive -> "live"
            wasLive -> "confirm"
            else -> "catchup"
        }
        // The confirm poll gets the short budget (EXP-656) — it is the request
        // that rides a possibly-dead pooled socket on resume, and it holds
        // nothing open, so waiting 90s for it only prolongs stale content.
        val budgetMs = if (kind == "confirm") CONFIRM_TIMEOUT_MS else REQUEST_TIMEOUT_MS
        val response: Fetched = withTimeoutOrNull(budgetMs + 30_000L) {
            // Race the request against a kick. Cancelling mid-request loses
            // nothing: the offset is written only after a successful response
            // and the batch is applied in one db.withTransaction, so an
            // interrupted poll leaves the cursor exactly where it was.
            coroutineScope {
                val kicked = java.util.concurrent.atomic.AtomicBoolean(false)
                val paused = java.util.concurrent.atomic.AtomicBoolean(false)
                val call = async {
                    // #ERR-54: prepareGet + execute STREAMS the body. A plain
                    // client.get() returns only after ktor's SaveBody has read
                    // the whole response into one ByteArray: a 10.5 MB array
                    // (plus its growing copies) per in-flight snapshot chunk,
                    // the 10486414-byte allocations of the OOM. The body is
                    // spooled inside the block, so the read stays part of this
                    // kickable, pausable, time-boxed call.
                    client.prepareGet("$baseUrl$urlPath") {
                        // Long-poll budget — overrides the client-wide 30s
                        // default, which would kill the idle live hold (see
                        // REQUEST_TIMEOUT_MS). connect is set explicitly: this
                        // block replaces the whole per-request timeout config
                        // rather than overriding single fields (EXP-264).
                        timeout {
                            requestTimeoutMillis = budgetMs
                            connectTimeoutMillis = CONNECT_TIMEOUT_MS
                            socketTimeoutMillis = budgetMs
                        }
                        // Authenticate the shape request so the server scopes data to
                        // this user (not just public teams). Mirrors TrpcClient /
                        // AuthApi / IssueImagesApi. Without this, every shape polled
                        // anonymously and only public rows synced — the root cause of
                        // missing teams/boards and the 401 on team_invites.
                        header("Authorization", "Bearer $token")
                        for ((name, value) in extraParams) parameter(name, value)
                        if (continuing) {
                            // The staged refetch's next chunk (non-live).
                            parameter("offset", stagedOffset!!)
                            parameter("handle", stagedHandle!!)
                        } else if (isSnapshot) {
                            parameter("offset", initialOffset)
                            // Electric wants the rotated handle back on a
                            // must-refetch snapshot; a fresh shape has none.
                            if (refetching && saved!!.handle.isNotEmpty()) {
                                parameter("handle", saved.handle)
                            }
                        } else {
                            parameter("offset", saved!!.offset)
                            parameter("handle", saved.handle)
                            if (goLive) {
                                parameter("live", "true")
                                // Echo the server's own cursor back (desktop
                                // parity) so an intermediary can't answer a
                                // live poll from cache.
                                lastCursor?.let { parameter("cursor", it) }
                            }
                        }
                    }.execute { fetched -> Fetched.read(fetched, shapeName, toFile = stage) }
                }
                val watcher = launch {
                    kicks.receive()
                    kicked.set(true)
                    call.cancel()
                }
                // A live hold outlives the ON_STOP that parked us by up to the
                // full 90s budget, so drop the socket the moment the gate
                // closes instead of leaving a connection dangling server-side.
                val pauseWatcher = launch {
                    active.first { !it }
                    paused.set(true)
                    call.cancel()
                }
                try {
                    call.await()
                } catch (cancelled: CancellationException) {
                    // Our own job dying (sign-out, pipeline reconcile) must
                    // still exit the loop.
                    coroutineContext.ensureActive()
                    // Only OUR cancellation is a kick: the HTTP engine also
                    // reports request-level failures as CancellationException
                    // (ktor CIO's engine timeout), and those are real errors
                    // the run loop has to report and back off from (EXP-61).
                    if (paused.get()) throw PausedException()
                    if (!kicked.get()) throw cancelled
                    throw KickException()
                } finally {
                    watcher.cancel()
                    pauseWatcher.cancel()
                }
            }
        } ?: throw IOException("Shape $shapeName request timed out")

        // 409 = Electric must-refetch (stale/rotated handle). 400 = a
        // deterministic definition error — most notably "shape definition and
        // handle do not match" after the server-derived where clause rotated
        // under a persisted handle (membership change). Neither will EVER
        // succeed by retrying the identical request; both recover by dropping
        // the cursor and re-snapshotting from scratch.
        if (response.status == HttpStatusCode.Conflict ||
            response.status == HttpStatusCode.BadRequest
        ) {
            // A staged refetch's handle rotated too: start it over.
            dropStaged()
            if (response.status == HttpStatusCode.BadRequest) {
                android.util.Log.w(
                    "ShapeClient",
                    "[$shapeName] HTTP 400 — resetting shape: ${response.errorText}"
                )
            }
            // Mark, don't wipe: deleting the rows here emptied the local table
            // for as long as the fresh snapshot took to arrive, so every list
            // on screen blanked mid-session. The marker makes the NEXT poll a
            // snapshot whose batch carries the wipe, so DELETE + INSERT land in
            // one transaction and Room's flows never observe an empty table.
            offsetDao.upsert(
                ElectricOffsetEntity(
                    shape = shapeName,
                    handle = response.headers["electric-handle"] ?: "",
                    offset = INITIAL_OFFSET,
                    isLive = false,
                    needsRefetch = true,
                )
            )
            // EXP-2399: a 400 resnapshots at backoff; a 409 re-polls at once.
            return PollOutcome(
                completed = false,
                pause = false,
                backOff = response.status == HttpStatusCode.BadRequest,
            )
        }
        // 426 = client below the server's minimum version (EXP-104). Stop the
        // run loop; the shared client's validator already raised the update gate.
        if (response.status.value == 426) {
            throw ShapeUpgradeException("Upgrade required syncing $shapeName (HTTP 426)")
        }
        if (response.status == HttpStatusCode.Unauthorized ||
            response.status == HttpStatusCode.Forbidden
        ) {
            throw ShapeAuthException(
                "Unauthorized syncing $shapeName (HTTP ${response.status.value})",
                status = response.status.value,
            )
        }
        if (!response.status.isSuccess()) {
            throw IOException("Shape $shapeName HTTP ${response.status.value}")
        }

        val handle = response.headers["electric-handle"]
        val offset = response.headers["electric-offset"]
        // Absent on a response that carries none — an older cursor is no more
        // useful than none at all.
        lastCursor = response.headers["electric-cursor"]
        // #ERR-54: the body is already on disk (a small one in memory), and it
        // is decoded and applied a bounded batch at a time inside ONE
        // transaction. A response is an Electric chunk of up to ~10.5 MB, and
        // after a handle rotation every shape re-snapshots at once: holding
        // each shape's whole chunk (as bytes, then as decoded rows) while it
        // waited for Room's single writer filled the 256 MB heap within
        // seconds of a cold start (ANDROID-42/43). Now a waiting shape holds a
        // file, not rows.
        val body = response.body ?: throw IOException("Shape $shapeName HTTP ${response.status.value} without a body")
        if (stage) {
            if (handle == null || offset == null) {
                body.close()
                throw IOException("Shape $shapeName refetch chunk without a cursor")
            }
            staged.add(body)
            stagedHandle = handle
            stagedOffset = offset
            // Electric marks a caught-up response with this header and ends
            // its body with `up-to-date`; either one says the snapshot is
            // whole. A wrong guess only means a swap that is not live yet:
            // the next poll then catches up from its cursor as usual.
            if (response.headers["electric-up-to-date"] == null && !body.endsUpToDate()) {
                return PollOutcome(completed = false, pause = false, kind = kind)
            }
        }
        val applied = try {
            if (stage) {
                val chunks = ArrayList(staged)
                staged.clear()
                stagedHandle = null
                stagedOffset = null
                try {
                    refetchSwap.withLock { applyBodies(chunks, wipe = true) }
                } finally {
                    chunks.forEach { runCatching { it.close() } }
                }
            } else {
                body.use { applyBodies(listOf(it), wipe = isSnapshot) }
            }
        } catch (refetch: SnapshotRefetch) {
            // A must-refetch inside a snapshot's body: the transaction rolled
            // back, the old rows stay, and the marker below re-snapshots.
            Applied(upToDate = false, mustRefetch = true, rows = 0, messages = 0)
        }

        // An inline must-refetch inside a 200 body (iOS ShapeClient.swift
        // parity): strip it rather than forwarding the wipe, and mark the shape
        // so the next poll re-snapshots atomically. Rows stay put meanwhile.
        if (applied.mustRefetch) {
            if (applied.rows > 0) onApplied(applied.rows)
            offsetDao.upsert(
                ElectricOffsetEntity(
                    shape = shapeName,
                    handle = "",
                    offset = INITIAL_OFFSET,
                    isLive = false,
                    needsRefetch = true,
                )
            )
            return PollOutcome(completed = false, pause = true)
        }

        val sawUpToDate = applied.upToDate
        if (applied.rows > 0) onApplied(applied.rows)

        if (handle != null && offset != null) {
            offsetDao.upsert(
                ElectricOffsetEntity(
                    shape = shapeName,
                    handle = handle,
                    offset = offset,
                    // wasLive is forced false while refetching, so a refetch
                    // only goes live once it has seen its own up-to-date.
                    isLive = sawUpToDate || wasLive,
                    needsRefetch = false,
                )
            )
        }

        return PollOutcome(
            completed = true,
            // Keyed on goLive, not wasLive: a freshness-confirming poll is
            // non-live too, so if one ever came back empty without up-to-date
            // it must be paced like any other no-progress poll rather than
            // spin-requesting.
            pause = !goLive && !sawUpToDate && applied.messages == 0,
            kind = kind,
            rows = applied.rows,
        )
    }

    /**
     * #ERR-54: one response, read inside ktor's execute block (so nothing
     * saves its body): the status, the headers, and either the spooled body
     * (2xx), the start of an error text (400), or nothing.
     */
    private class Fetched(
        val status: HttpStatusCode,
        val headers: io.ktor.http.Headers,
        val body: SpooledBody?,
        val errorText: String?,
    ) {
        companion object {
            suspend fun read(response: HttpResponse, label: String, toFile: Boolean = false): Fetched = Fetched(
                status = response.status,
                headers = response.headers,
                body = if (response.status.isSuccess()) {
                    kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                        SpooledBody.of(response.bodyAsChannel().toInputStream(), label, toFile = toFile)
                    }
                } else null,
                errorText = if (response.status == HttpStatusCode.BadRequest) response.bodyAsText().take(300) else null,
            )
        }
    }

    /** What one response's apply did: the control messages seen, data ops applied, messages decoded. */
    private class Applied(val upToDate: Boolean, val mustRefetch: Boolean, val rows: Int, val messages: Int)

    /** A must-refetch inside a snapshot's body: aborts (rolls back) its transaction. */
    private class SnapshotRefetch : Exception("must-refetch inside a snapshot")

    /**
     * #ERR-54: decodes [bodies] one message at a time and hands them to
     * [onMessages] in batches of at most [APPLY_BATCH], all inside ONE
     * [inTransaction]: a response (a staged refetch: all of its chunks) is
     * still an atomic write (a decode error half way rolls it all back, and a
     * snapshot's wipe and its rows land together), but at most one batch of
     * decoded rows is alive.
     *
     * [wipe]: the wipe rides IN FRONT of the snapshot rows, so the
     * transaction does DELETE-then-INSERT atomically. A first snapshot (no
     * cursor at all) wipes too: the batch is applied before its cursor is
     * written, so a process that dies in between (or an older build that never
     * stored this shape's cursor) leaves rows without one, and a later delete
     * on the server never reaches them — a deleted conversation's messages
     * showed twice next to the new one.
     */
    private suspend fun applyBodies(bodies: List<SpooledBody>, wipe: Boolean): Applied {
        var upToDate = false
        var mustRefetch = false
        var rows = 0
        var messages = 0
        inTransaction {
            val batch = ArrayList<ShapeMessage<T>>()
            if (wipe) batch.add(ShapeMessage.MustRefetch)
            for (body in bodies) body.open().use { stream ->
                val decoded = decodeIterator(stream)
                while (decodeNext(decoded)) {
                    val message = mapMessage(decodeFailures { decoded.next() }) ?: continue
                    messages++
                    when (message) {
                        ShapeMessage.MustRefetch -> {
                            mustRefetch = true
                            if (wipe) throw SnapshotRefetch()
                            continue
                        }
                        ShapeMessage.UpToDate -> upToDate = true
                        // Only an up-to-date with no rows after it counts.
                        else -> { rows++; upToDate = false }
                    }
                    batch.add(message)
                    if (batch.size >= APPLY_BATCH) {
                        onMessages(ArrayList(batch))
                        batch.clear()
                    }
                }
            }
            if (batch.isNotEmpty()) onMessages(ArrayList(batch))
        }
        return Applied(upToDate, mustRefetch, rows, messages)
    }

    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    private fun decodeIterator(body: java.io.InputStream): Iterator<RawMessage> {
        val input = java.io.BufferedInputStream(body, 64 * 1024)
        // A blank body = no messages (never a decode error).
        while (true) {
            input.mark(1)
            val b = input.read()
            if (b == -1) return emptyList<RawMessage>().iterator()
            if (b != ' '.code && b != '\n'.code && b != '\r'.code && b != '\t'.code) {
                input.reset()
                break
            }
        }
        return decodeFailures {
            json.decodeToSequence(input, RawMessage.serializer(), kotlinx.serialization.json.DecodeSequenceMode.ARRAY_WRAPPED)
                .iterator()
        }
    }

    /** [Iterator.hasNext] of a decode, a mangled body failing as a poll error. */
    private fun decodeNext(decoded: Iterator<RawMessage>): Boolean = decodeFailures { decoded.hasNext() }

    // A 200 whose body won't decode (proxy/CDN mangling, a header/body
    // mismatch like the dev bridge's gzip bug) must be a poll ERROR, never an
    // empty batch: returning nothing let pollOnce persist the response's new
    // offset and stamp success, permanently skipping every row in the batch
    // (REV-15). Throwing routes it through the run loop's report/backoff path,
    // which retries from the SAME saved offset; the transaction rolls back.
    private inline fun <R> decodeFailures(block: () -> R): R = try {
        block()
    } catch (error: IllegalArgumentException) {
        // SerializationException is one; kotlinx's lazy sequence reports some
        // malformed input as a plain IllegalArgumentException too.
        throw IOException("Shape $shapeName body decode failed: ${error.message}", error)
    }

    /** Every message of a whole body (tests). */
    internal fun decodeMessages(body: String): List<ShapeMessage<T>> {
        val out = ArrayList<ShapeMessage<T>>()
        val decoded = decodeIterator(body.byteInputStream())
        while (decodeNext(decoded)) mapMessage(decodeFailures { decoded.next() })?.let(out::add)
        return out
    }

    private fun mapMessage(msg: RawMessage): ShapeMessage<T>? {
        val control = (msg.headers["control"] as? JsonElement)?.jsonPrimitive?.contentOrNull
        if (control != null) {
            return when (control) {
                "up-to-date" -> ShapeMessage.UpToDate
                "must-refetch" -> ShapeMessage.MustRefetch
                // Chunk boundary of a multi-response snapshot — carries no
                // data; liveness is gated on up-to-date, never snapshot-end.
                "snapshot-end" -> null
                else -> null
            }
        }
        val operation = (msg.headers["operation"] as? JsonElement)?.jsonPrimitive?.contentOrNull
        val key = msg.key ?: return null
        val valueJson = msg.value
        // EXP-985: an `update` is NEVER decoded into T. Electric ships only the
        // changed columns (plus the PK) on an update, and kotlinx defaults make
        // that partial decode "successfully" into a full entity whose absent
        // columns are blank — the draft entity (every column defaulted) lost
        // its board_id to a timestamp-only update and dropped out of the list.
        // The raw column bag goes to the column-wise apply instead.
        val decodedValue: T? = if (operation != "update" && valueJson is JsonObject) {
            try {
                json.decodeFromJsonElement(valueSerializer, valueJson)
            } catch (error: SerializationException) {
                android.util.Log.w("ShapeClient", "[$shapeName] value decode failed: ${error.message}")
                null
            }
        } else null

        return when (operation) {
            // A full-row insert that won't decode used to vanish silently; surface
            // it (the row still arrives on the next refetch).
            "insert" -> decodedValue?.let { ShapeMessage.Insert(key, it) }
                ?: run { onDecodeDrop(key); null }
            "update" -> (valueJson as? JsonObject)?.let { ShapeMessage.PartialUpdate(key, it.toString()) }
            "delete" -> ShapeMessage.Delete(key, decodedValue)
            else -> null
        }
    }
}
