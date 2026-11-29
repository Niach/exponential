package com.exponential.app.data.steer

import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.sealed.OpenedBody
import com.exponential.app.data.sealed.OpenedCard
import com.exponential.app.data.sealed.SealedCrypto
import com.exponential.app.data.sealed.SealedFfi
import com.exponential.app.data.sealed.TreeKey
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.TailEvent
import com.exponential.app.domain.adoptRowIds
import com.exponential.app.domain.foldStoredTail
import java.io.File
import java.nio.file.Files
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * #PERF-9: fixtures/steer-enet.json STORED TAIL, the old on-disk tail (sealed
 * for a keyed tree, never in clear) that #EDE-114's chat store reads in once
 * (ChatStoreManagerTest); and the session view's side of the chat store: the
 * store's tail painted on open until the join's replay replaces it, every
 * received event recorded, Load earlier paging the store before the device.
 */
class SteerStoredTailTest {
    private val dir: File = Files.createTempDirectory("steer-tail").toFile()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)

    @After
    fun tearDown() {
        scope.cancel()
        dir.deleteRecursively()
    }

    private fun narration(i: Int): JsonObject = buildJsonObject {
        put("kind", "narration")
        put("text", "reply number $i, with a secret word")
        put("messageId", "m$i")
    }

    private fun events(range: IntRange) = range.map { TailEvent(narration(it), it.toLong()) }

    @Test
    fun theCapIsTheFixtures() {
        val path = System.getProperty("exponential.steer.enetFixture") ?: error("exponential.steer.enetFixture is not set")
        val fixture = Json.parseToJsonElement(File(path).readText()).jsonObject
        assertEquals(fixture.getValue("storedTail").jsonPrimitive.int, STEER_STORED_TAIL)
        assertEquals(fixture.getValue("storedTailMaxSessions").jsonPrimitive.int, STEER_STORED_TAIL_MAX_SESSIONS)
        assertEquals(fixture.getValue("storedTailMaxAgeDays").jsonPrimitive.int, STEER_STORED_TAIL_MAX_AGE_DAYS)
    }

    @Test
    fun aKeyedTreesTailRoundTripsSealed() {
        val key = SealedFfi.generateTreeKey()
        val tree = TailTree("root-1", key.publicKey, 3)
        val clear = StoredTailCodec.encode("s-1", events(1..5))
        val stored = StoredTailCodec.seal(clear, tree, SealedFfi)
        assertNotNull(stored)
        assertTrue(stored!!.startsWith("exp-sealed:v1:3:"))
        assertFalse("the tail is never on disk in clear", stored.contains("secret word"))

        val opened = StoredTailCodec.open(stored, tree, mapOf(3 to key.secret), SealedFfi)
        assertEquals(clear, opened)
        val decoded = StoredTailCodec.decode(opened!!, "s-1")!!
        assertEquals((1L..5L).toList(), decoded.map { it.seq })
        assertEquals(narration(4), decoded[3].event)
        // Another session's tail is not this one's.
        assertNull(StoredTailCodec.decode(opened, "s-2"))
    }

    @Test
    fun aTailThatDoesNotOpenIsNotShown() {
        val key = SealedFfi.generateTreeKey()
        val tree = TailTree("root-1", key.publicKey, 1)
        val stored = StoredTailCodec.seal(StoredTailCodec.encode("s-1", events(1..2)), tree, SealedFfi)!!
        // No key here yet.
        assertNull(StoredTailCodec.open(stored, tree, emptyMap(), SealedFfi))
        // Another tree's key.
        val other = SealedFfi.generateTreeKey()
        assertNull(StoredTailCodec.open(stored, tree, mapOf(1 to other.secret), SealedFfi))
        // Malformed.
        assertNull(StoredTailCodec.open("exp-sealed:v1:1:garbage", tree, mapOf(1 to key.secret), SealedFfi))
        assertNull(StoredTailCodec.decode("{not json", "s-1"))
    }

    @Test
    fun aKeyedTreeIsNeverStoredOrShownInClear() {
        val clear = StoredTailCodec.encode("s-1", events(1..2))
        // A seal that fails, or hands back anything but an envelope, writes nothing.
        val failing = FakeCrypto(seal = { error("no seal") })
        val echoing = FakeCrypto(seal = { it })
        val tree = TailTree("root-1", "pk", 1)
        assertNull(StoredTailCodec.seal(clear, tree, failing))
        assertNull(StoredTailCodec.seal(clear, tree, echoing))
        // A clear file on a keyed tree does not open.
        assertNull(StoredTailCodec.open(clear, tree, emptyMap(), SealedFfi))
        // A keyless tree's tail is stored as is.
        val keyless = TailTree("root-1", null, 1)
        assertEquals(clear, StoredTailCodec.seal(clear, keyless, failing))
        assertEquals(clear, StoredTailCodec.open(clear, keyless, emptyMap(), failing))
    }

    private val day = 24L * 60L * 60L * 1000L
    private val now = 1_800_000_000_000L

    /** Writes `s-<i>` for each entry, last used `daysAgo` days before [now]. */
    private fun tails(files: SteerTailFiles, account: String, vararg daysAgo: Double) {
        daysAgo.forEachIndexed { i, ago ->
            assertTrue(files.write(account, "s-$i", "tail", files.generation(account)))
            files.touch(account, "s-$i", now - (ago * day).toLong())
        }
    }

    private fun kept(files: SteerTailFiles, account: String, count: Int) =
        (0 until count).filter { files.read(account, "s-$it") != null }

    @Test
    fun pruningDropsTailsNotOpenedWithin30Days() {
        val files = SteerTailFiles(dir)
        tails(files, "acct", 0.0, 29.9, 30.1, 400.0)
        tails(files, "other", 400.0)
        assertEquals(setOf("s-2", "s-3"), files.prune("acct", now).toSet())
        assertEquals(listOf(0, 1), kept(files, "acct", 4))
        // Per account: another account's tails are its own.
        assertEquals(listOf(0), kept(files, "other", 1))
    }

    @Test
    fun pruningKeepsOnlyThe100MostRecentlyOpened() {
        val files = SteerTailFiles(dir)
        // 120 fresh tails, s-0 the most recently opened.
        tails(files, "acct", *DoubleArray(120) { it * 0.01 })
        files.prune("acct", now)
        assertEquals((0 until 100).toList(), kept(files, "acct", 120))
    }

    @Test
    fun whicheverRuleKeepsFewerWins() {
        val files = SteerTailFiles(dir)
        // 150 tails, only 40 opened within the 30 days: the age rule keeps fewer.
        tails(files, "acct", *DoubleArray(150) { if (it < 40) it * 0.1 else 31.0 + it })
        files.prune("acct", now)
        assertEquals((0 until 40).toList(), kept(files, "acct", 150))
    }

    @Test
    fun openingASessionStampsItsLastUse() {
        val files = SteerTailFiles(dir)
        tails(files, "acct", *DoubleArray(101) { it.toDouble() * 0.1 })
        // s-100 is the oldest: opening it makes it the newest, s-99 goes instead.
        files.touch("acct", "s-100", now)
        files.prune("acct", now)
        assertNotNull(files.read("acct", "s-100"))
        assertNull(files.read("acct", "s-99"))
        assertEquals(100, kept(files, "acct", 101).size)
    }

    @Test
    fun signingOutDeletesTheTailsAndDropsALateWrite() {
        val files = SteerTailFiles(dir)
        val generation = files.generation("acct")
        assertTrue(files.write("acct", "s-1", "tail", generation))
        assertTrue(files.write("other", "s-1", "theirs", files.generation("other")))
        assertEquals("tail", files.read("acct", "s-1"))
        files.forget("acct")
        assertNull(files.read("acct", "s-1"))
        // A write already on its way for the signed-out account lands nowhere.
        assertFalse(files.write("acct", "s-1", "late", generation))
        assertNull(files.read("acct", "s-1"))
        assertEquals("theirs", files.read("other", "s-1"))
        // Signed in again: tails are kept again.
        assertTrue(files.write("acct", "s-1", "again", files.generation("acct")))
    }

    /** #EDE-114: what a session view hands the chat store, and the store's pages. */
    private class FakeFeedStore(private val held: List<TailEvent> = emptyList()) : SteerFeedStore {
        val recorded = mutableListOf<TailEvent>()
        val asked = mutableListOf<Long>()

        override fun record(events: List<TailEvent>) {
            recorded += events
        }

        override suspend fun older(beforeSeq: Long, limit: Int): List<TailEvent> {
            asked += beforeSeq
            return held.filter { (it.seq ?: 0) < beforeSeq }.takeLast(limit)
        }
    }

    @Test
    fun theReplayReplacesThePaintedTailAndEverythingGoesToTheStore() = runBlocking {
        val store = FakeFeedStore()
        val transport = OneSocketTransport()
        val connection = SteerConnection(
            codingSessionId = "s-1",
            transport = transport,
            sessionFlow = MutableStateFlow(runningRow()),
            json = Json { ignoreUnknownKeys = true },
            dispatcher = Dispatchers.Unconfined,
            nowMs = { System.currentTimeMillis() },
            store = store,
        )
        try {
            // The store's tail (seqs 300..309) paints at once.
            val painted = foldStoredTail(events(300..309))
            connection.seedStoredTail(painted)
            assertEquals((300L..309L).toList(), connection.activity.value.feed.map { it.seq })
            val paintedIds = connection.activity.value.feed.associate { it.seq to it.id }

            connection.connect()
            val socket = transport.awaitOpen()
            socket.emit("""{"t":"activity_reset"}""")
            // The replay (seqs 1..310): older rows, the tail's, one newer.
            for (i in 1..310) {
                socket.emit("""{"t":"activity","seq":$i,"event":${narration(i)}}""")
            }
            // Staging: the painted tail stays on screen, no placeholder frame.
            assertEquals(10, connection.activity.value.feed.size)
            socket.emit("""{"t":"activity_synced","firstSeq":1,"lastSeq":310}""")
            waitUntil("the replay commit") { connection.activity.value.feed.size == 310 }

            val feed = connection.activity.value.feed
            assertEquals((1L..310L).toList(), feed.map { it.seq })
            // The rows both held keep the tail's ids: the reader's anchor holds.
            for (seq in 300L..309L) assertEquals(paintedIds[seq], feed.first { it.seq == seq }.id)
            assertEquals(feed.map { it.id }.sorted(), feed.map { it.id })
            assertEquals(feed.size, feed.map { it.id }.toSet().size)
            // The WHOLE replay went to the store, with its seqs.
            assertEquals((1L..310L).toList(), store.recorded.map { it.seq })

            // A live event too; a later reset + replay goes in as it came.
            socket.emit("""{"t":"activity","seq":311,"event":${narration(311)}}""")
            assertEquals(311L, store.recorded.last().seq)
            socket.emit("""{"t":"activity_reset"}""")
            for (i in 400..402) socket.emit("""{"t":"activity","seq":$i,"event":${narration(i)}}""")
            socket.emit("""{"t":"activity_synced","firstSeq":400,"lastSeq":402}""")
            waitUntil("the second commit") { connection.activity.value.feed.lastOrNull()?.seq == 402L }
            assertEquals(listOf(400L, 401L, 402L), store.recorded.takeLast(3).map { it.seq })
        } finally {
            connection.close()
        }
    }

    /**
     * #FEED-327 (steer-enet.json STORED TAIL, JOIN REPLAY): a long chat's
     * join replay that pauses mid-burst (a slow link: the acked chat stream
     * stalls past the quiet window) never swaps the painted tail for the
     * replay's OLDEST stretch. Before, the quiet timer committed the first
     * half: the chat jumped from its newest rows to old answered plan cards
     * and back once the rest appended. The tail holds until the marker.
     */
    @Test
    fun aJoinReplayThatPausesMidBurstNeverShowsItsOldestHalf() = runBlocking {
        val transport = OneSocketTransport()
        val connection = SteerConnection(
            codingSessionId = "s-1",
            transport = transport,
            sessionFlow = MutableStateFlow(runningRow()),
            json = Json { ignoreUnknownKeys = true },
            dispatcher = Dispatchers.Unconfined,
            nowMs = { System.currentTimeMillis() },
            timings = SteerTimings(replayQuietMs = 40, replayMaxMs = 200),
        )
        try {
            connection.seedStoredTail(foldStoredTail(events(301..500)))
            val seen = java.util.concurrent.CopyOnWriteArrayList<List<Long?>>()
            val watcher = scope.launch { connection.activity.collect { seen += it.feed.map { row -> row.seq } } }
            connection.connect()
            val socket = transport.awaitOpen()
            socket.emit("""{"t":"activity_reset"}""")
            for (i in 1..250) socket.emit("""{"t":"activity","seq":$i,"event":${narration(i)}}""")
            // The link stalls far past the quiet window and the cap.
            delay(400)
            assertEquals("the painted tail holds", (301L..500L).toList(), connection.activity.value.feed.map { it.seq })
            for (i in 251..500) socket.emit("""{"t":"activity","seq":$i,"event":${narration(i)}}""")
            socket.emit("""{"t":"activity_synced","firstSeq":1,"lastSeq":500}""")
            waitUntil("the replay commit") { connection.activity.value.feed.size == 500 }
            watcher.cancel()
            // Never a frame whose newest row is older than the tail's.
            assertTrue(seen.toString().take(200), seen.all { feed -> feed.isEmpty() || feed.last() == 500L })
        } finally {
            connection.close()
        }
    }

    @Test
    fun loadEarlierPagesTheStoreFirstThenTheDevice() = runBlocking {
        // The store holds 1..99 below the painted tail (100..109), cut: Load earlier pages it.
        val store = FakeFeedStore(held = events(1..99))
        val sent = Channel<String>(Channel.UNLIMITED)
        val transport = OneSocketTransport(sent)
        val connection = SteerConnection(
            codingSessionId = "s-1",
            transport = transport,
            sessionFlow = MutableStateFlow(runningRow()),
            json = Json { ignoreUnknownKeys = true },
            dispatcher = Dispatchers.Unconfined,
            nowMs = { System.currentTimeMillis() },
            store = store,
        )
        try {
            connection.seedStoredTail(foldStoredTail(events(100..109)), truncated = true)
            assertTrue("a cut store tail offers older rows without a feed", connection.canLoadEarlier())
            assertTrue(connection.loadEarlier())
            waitUntil("the store page") { connection.activity.value.feed.size == 109 }
            assertEquals(listOf(100L), store.asked)
            assertEquals((1L..109L).toList(), connection.activity.value.feed.map { it.seq })
            // The store has nothing below 1: no feed, nothing more to ask.
            connection.loadEarlier()
            waitUntil("the empty store page") { store.asked.size == 2 }
            assertFalse(connection.canLoadEarlier())

            // Live, with a TRUNCATED replay: the store is asked first, then the device.
            connection.connect()
            val socket = transport.awaitOpen()
            socket.emit("""{"t":"activity_reset"}""")
            for (i in 200..202) socket.emit("""{"t":"activity","seq":$i,"event":${narration(i)}}""")
            socket.emit("""{"t":"activity_synced","firstSeq":200,"lastSeq":202,"truncated":true}""")
            waitUntil("the replay commit") { connection.activity.value.feed.firstOrNull()?.seq == 200L }
            assertTrue(connection.canLoadEarlier())
            assertTrue(connection.loadEarlier())
            waitUntil("the store page below the replay") { connection.activity.value.feed.firstOrNull()?.seq == 1L }
            assertEquals(200L, store.asked.last())
            // Nothing older in the store: this ask goes to the device.
            assertTrue(connection.loadEarlier())
            val page = withTimeout(5_000) {
                var frame: String
                do frame = sent.receive() while (!frame.contains("history_page"))
                frame
            }
            assertTrue(page.contains("\"beforeSeq\":1"))
        } finally {
            connection.close()
        }
    }

    @Test
    fun aTailIsNeverPaintedOverAFeed() {
        val connection = SteerConnection(
            codingSessionId = "s-1",
            transport = OneSocketTransport(),
            sessionFlow = MutableStateFlow(runningRow()),
            json = Json,
            dispatcher = Dispatchers.Unconfined,
            nowMs = { 0L },
        )
        try {
            connection.seedStoredTail(foldStoredTail(events(1..3)))
            assertEquals(3, connection.activity.value.feed.size)
            connection.seedStoredTail(foldStoredTail(events(10..20)))
            assertEquals(3, connection.activity.value.feed.size)
        } finally {
            connection.close()
        }
    }

    @Test
    fun adoptedIdsBailOutWhenTheyCannotHold() {
        val tail = foldStoredTail(events(5..7)).feed // ids 0, 1, 2
        // The replay holds a row BETWEEN two adjacent ids of the tail's: no room for it.
        val gapped = foldStoredTail(
            listOf(TailEvent(narration(5), 5), TailEvent(narration(50), 50), TailEvent(narration(6), 6)),
        )
        val adopted = gapped.adoptRowIds(tail)
        assertEquals("no room between ids 0 and 1: the replay keeps its own", gapped, adopted)
        // Older rows go below, newer ones above.
        val wider = foldStoredTail(events(1..9)).adoptRowIds(tail)
        assertEquals((-4L..4L).toList(), wider.feed.map { it.id })
        assertEquals(5L, wider.nextEventId)
        assertTrue(wider.feed.filter { it.seq in 5L..7L }.map { it.id } == listOf(0L, 1L, 2L))
        assertTrue(wider.feed.all { it is AgentFeedItem.Narration })
    }

    // ── fakes ─────────────────────────────────────────────────────────────

    private class FakeCrypto(private val seal: (String) -> String) : SealedCrypto {
        override fun generateTreeKey(): TreeKey = error("unused")
        override fun wrapTreeKey(installPublic: String, treeSecret: ByteArray): String = error("unused")
        override fun unwrapTreeKey(installSecret: ByteArray, wrapped: String): ByteArray = error("unused")
        override fun sealBody(treePublicKey: String, epoch: Int, text: String): String = seal(text)
        override fun openBody(body: String, keys: Map<Int, ByteArray>): OpenedBody = error("unused")
        override fun sealCard(treePublicKey: String, epoch: Int, cardJson: String): String = error("unused")
        override fun openCard(cardJson: String, keys: Map<Int, ByteArray>): OpenedCard = error("unused")
        override fun installSecret(identity: ByteArray): ByteArray = error("unused")
    }

    private class FakeSocket(private val sent: Channel<String>?) : SteerSocket {
        private val frames = Channel<String>(Channel.UNLIMITED)
        override val incoming: ReceiveChannel<String> get() = frames
        override suspend fun send(text: String) {
            sent?.trySend(text)
        }
        override fun cancel() {
            frames.close()
        }
        override suspend fun closeReason(): String? = null
        fun emit(text: String) {
            assertTrue(frames.trySend(text).isSuccess)
        }
    }

    private class OneSocketTransport(private val sent: Channel<String>? = null) : SteerTransport {
        private val opens = Channel<FakeSocket>(Channel.UNLIMITED)
        override suspend fun open(codingSessionId: String): SteerSocket = FakeSocket(sent).also { opens.send(it) }
        suspend fun awaitOpen(): FakeSocket = withTimeout(5_000) { opens.receive() }
    }

    private fun runningRow() = SessionEntity(
        id = "s-1",
        teamId = "team-1",
        userId = "user-1",
        status = DomainContract.sessionStatusRunning,
        startedAt = Instant.now().toString(),
        createdAt = Instant.now().toString(),
        updatedAt = Instant.now().toString(),
    )

    private suspend fun waitUntil(what: String, check: () -> Boolean) {
        val settled = withTimeoutOrNull(5_000) {
            while (!check()) delay(2)
            true
        }
        if (settled != true) fail("timed out waiting for $what")
    }
}
