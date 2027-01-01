package com.exponential.app.data.outbox

import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.transportKind
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.domain.TransportErrors
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json

/**
 * #EXP-2937 (transport-errors.json THE ANSWER OUTBOX): every answer, decision
 * and dismiss of a waiting card goes through here. It is written to [file]
 * BEFORE it is sent and leaves it only when the server took or refused it; the
 * send runs on [scope], so a closed screen cancels nothing. The app's one
 * instance is [AnswerOutboxModule]'s.
 */
class AnswerOutbox(
    private val file: File,
    private val scope: CoroutineScope,
    private val send: suspend (accountId: String, input: AnswerInput) -> Unit,
    /** The accounts signed in now: another account's entries are dropped. */
    private val signedIn: () -> Set<String>,
    /** The card's own row before a LATER try, read from the server when this
     *  phone holds none any more (a sealed card's answer is sealed from it). */
    private val card: suspend (accountId: String, messageId: String) -> Card = { _, _ -> Card.Waiting },
    /** Something waits: have the OS wake the app for it. */
    private val wake: () -> Unit = {},
    /** A failure of ours, or what really stopped an answer while the phone had a network. */
    private val report: (message: String, error: Throwable) -> Unit = { _, _ -> },
) {
    @Serializable
    data class Entry(
        val id: String,
        val accountId: String,
        /** The toast's words: `the question`, `the plan`, `the card`. */
        val thing: String,
        val input: AnswerInput,
        /** An earlier try got no answer: it may have landed. */
        val tried: Boolean = false,
    ) {
        val verb: String get() = if (input.dismissed == true) "dismiss" else "answer"
    }

    /** `Answered` = an earlier try landed, or somebody else answered. */
    enum class Card { Waiting, Answered, Gone }

    sealed class Result {
        data object Sent : Result()

        /** On the device; it goes out by itself. */
        data class Kept(val kind: TransportErrors.Kind) : Result()
    }

    sealed class Notice {
        data class Kept(val kind: TransportErrors.Kind) : Notice()

        /** A later try the server refused: the entry is gone. */
        data class Refused(val verb: String, val thing: String, val message: String) : Notice()
    }

    private val lock = Mutex()
    private var entries: List<Entry> = emptyList()
    private var loaded = false
    /** Answered from here, their rows not synced yet (this run of the app). */
    private var landed: Set<String> = emptySet()
    private val inFlight = ConcurrentHashMap.newKeySet<String>()
    private val kicks = Channel<Unit>(Channel.CONFLATED)
    private var loop = false

    private val _locked = MutableStateFlow<Set<String>>(emptySet())

    /** The cards (message ids) an answer waits for or was just sent for. */
    val locked: StateFlow<Set<String>> = _locked.asStateFlow()

    private val refused = Channel<Notice>(Channel.BUFFERED)
    private val kept = MutableSharedFlow<Notice>(extraBufferCapacity = 4)

    /** For the app's one toaster: a refusal waits for the app to open, a kept
     *  answer is news only while the member is in it. */
    val notices: Flow<Notice> = merge(refused.receiveAsFlow(), kept)

    /** At launch: what an earlier run left behind goes again. */
    fun start() {
        scope.launch {
            val waiting = lock.withLock {
                load()
                publish()
                entries.isNotEmpty()
            }
            if (waiting) {
                ensureLoop()
                kick()
            }
        }
    }

    /** The network is back, or the app is: try now. */
    fun kick() {
        kicks.trySend(Unit)
    }

    /** Send [input]; throws what the server refused, and only that. */
    suspend fun answer(accountId: String, input: AnswerInput, thing: String): Result {
        val entry = Entry(UUID.randomUUID().toString(), accountId, thing, input)
        // Held before it is stored: a pass of the loop never sends it too.
        inFlight.add(entry.id)
        // Caught inside: a refusal is the caller's, it never fails [scope].
        return scope.async {
            runCatching {
                val stored = lock.withLock {
                    load()
                    val before = entries
                    entries = entries.filterNot { it.accountId == accountId && it.input.messageId == input.messageId } + entry
                    runCatching { save() }.onFailure {
                        entries = before
                        report("answer not stored", it)
                    }.isSuccess.also { publish() }
                }
                // A device that can't store it still sends it, once.
                if (!stored) {
                    inFlight.remove(entry.id)
                    send(accountId, input)
                    return@runCatching Result.Sent
                }
                when (val out = held(entry)) {
                    is Attempt.Done -> Result.Sent
                    is Attempt.Refused -> throw out.error
                    is Attempt.Kept -> {
                        kept.tryEmit(Notice.Kept(out.kind))
                        ensureLoop()
                        runCatching(wake).onFailure { report("answer wake not scheduled", it) }
                        Result.Kept(out.kind)
                    }
                }
            }
        }.await().getOrThrow()
    }

    /** One pass over what waits (the OS job); true = nothing is left. */
    suspend fun flush(): Boolean {
        val waiting = lock.withLock {
            load()
            val accounts = signedIn()
            if (entries.any { it.accountId !in accounts }) {
                entries = entries.filter { it.accountId in accounts }
                persist()
            }
            publish()
            entries
        }
        for (entry in waiting) {
            // Another pass sends it right now: that one settles it.
            if (!inFlight.add(entry.id)) continue
            val out = held(entry)
            if (out is Attempt.Refused) {
                refused.trySend(Notice.Refused(entry.verb, entry.thing, trpcErrorMessage(out.error, "")))
            }
        }
        return lock.withLock { entries.isEmpty() }
    }

    private sealed class Attempt {
        data object Done : Attempt()
        data class Kept(val kind: TransportErrors.Kind) : Attempt()
        data class Refused(val error: Throwable) : Attempt()
    }

    /** One try of an entry this pass holds ([inFlight]). */
    private suspend fun held(entry: Entry): Attempt {
        try {
            // It may have gone while an earlier entry of this pass was sent.
            val now = lock.withLock { entries.firstOrNull { it.id == entry.id } } ?: return Attempt.Done
            val error = try {
                when (if (now.tried) card(now.accountId, now.input.messageId) else Card.Waiting) {
                    Card.Waiting -> send(now.accountId, now.input)
                    Card.Answered -> Unit
                    Card.Gone -> throw TrpcException(CARD_GONE)
                }
                null
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                t
            }
            val transport = transportKind(error)
            val refusal = error as? TrpcException
            val outcome = when {
                error == null -> TransportErrors.Outcome.Done
                transport != null -> TransportErrors.outcome(status = null, code = null, retry = now.tried)
                // Refused here (a locked card), not by a server.
                refusal?.status == null -> TransportErrors.Outcome.Refuse
                else -> TransportErrors.outcome(refusal.status.value, refusal.code, retry = now.tried)
            }
            return when (outcome) {
                TransportErrors.Outcome.Done -> {
                    settle(now, landed = true)
                    Attempt.Done
                }
                TransportErrors.Outcome.Refuse -> {
                    settle(now, landed = false)
                    Attempt.Refused(error!!)
                }
                TransportErrors.Outcome.Keep -> {
                    val kind = transport ?: TransportErrors.Kind.Unreachable
                    if (!now.tried) {
                        lock.withLock {
                            entries = entries.map { if (it.id == now.id) it.copy(tried = true) else it }
                            persist()
                        }
                        // Offline is no news; with a network the cause is.
                        if (kind != TransportErrors.Kind.Offline) report("answer kept: ${kind.name}", error!!)
                    }
                    Attempt.Kept(kind)
                }
            }
        } finally {
            inFlight.remove(entry.id)
        }
    }

    private suspend fun settle(entry: Entry, landed: Boolean) = lock.withLock {
        entries = entries.filterNot { it.id == entry.id }
        if (landed) this.landed += entry.input.messageId
        persist()
        publish()
    }

    /** One retry loop while anything waits. */
    private suspend fun ensureLoop() {
        lock.withLock {
            if (loop) return
            loop = true
        }
        scope.launch {
            var round = 0
            try {
                while (true) {
                    val seconds = TransportErrors.RETRY_SECONDS[round.coerceAtMost(TransportErrors.RETRY_SECONDS.lastIndex)]
                    withTimeoutOrNull(seconds * 1_000L) { kicks.receive() }
                    round++
                    flush()
                    // Decided under the lock: an entry kept meanwhile starts its own loop.
                    val done = lock.withLock { entries.isEmpty().also { if (it) loop = false } }
                    if (done) return@launch
                }
            } catch (t: Throwable) {
                loop = false
                throw t
            }
        }
    }

    // ── the file (under [lock]) ─────────────────────────────────────────────

    private fun load() {
        if (loaded) return
        loaded = true
        if (!file.exists()) return
        // An earlier run may have died after sending any of them.
        runCatching { entries = JSON.decodeFromString(ListSerializer(Entry.serializer()), file.readText()).map { it.copy(tried = true) } }
            .onFailure { report("answer outbox unreadable", it) }
    }

    private fun persist() {
        runCatching { save() }.onFailure { report("answer outbox not stored", it) }
    }

    private fun save() {
        if (entries.isEmpty()) {
            file.delete()
            return
        }
        file.parentFile?.mkdirs()
        val next = File(file.path + ".tmp")
        next.outputStream().use { out ->
            out.write(JSON.encodeToString(ListSerializer(Entry.serializer()), entries).toByteArray())
            out.fd.sync()
        }
        check(next.renameTo(file)) { "rename failed" }
    }

    private fun publish() {
        _locked.value = landed + entries.map { it.input.messageId }
    }

    private companion object {
        const val CARD_GONE = "The card is no longer there."
        val JSON = Json { ignoreUnknownKeys = true }
    }
}
