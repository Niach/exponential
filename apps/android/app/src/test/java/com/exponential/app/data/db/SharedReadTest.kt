package com.exponential.app.data.db

import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * #ERR-23 heap guard: a whole-table read is ONE upstream query and ONE list
 * however many screens and services observe it (it was one copy per reader,
 * ten on a large account's chat screen, and the 256 MB heap ran out).
 */
class SharedReadTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @After
    fun tearDown() = scope.cancel()

    /** A stand-in for a Room observe query: a fresh list per run and per invalidation. */
    private class Table {
        val runs = AtomicInteger()
        val invalidations = MutableStateFlow(0)
        val query = invalidations.map { gen -> runs.incrementAndGet(); List(1_000) { "row-$gen-$it" } }
    }

    @Test
    fun tenReadersShareOneQueryAndOneList() = runBlocking {
        val table = Table()
        val shared = table.query.sharedRead(scope)
        val lists = (1..10).map { async(Dispatchers.Default) { shared.first() } }.awaitAll()
        assertEquals("one query for ten readers", 1, table.runs.get())
        lists.forEach { assertSame("every reader holds the same list", lists[0], it) }
    }

    @Test
    fun anInvalidationReRunsTheQueryOnceForAllReaders() = runBlocking {
        val table = Table()
        val shared = table.query.sharedRead(scope)
        val readers = (1..10).map { async(Dispatchers.Default) { shared.first { it[0].startsWith("row-1-") } } }
        // Every reader is subscribed (the first list landed) before the write.
        withTimeout(5_000) { while (table.runs.get() < 1) delay(5) }
        delay(100)
        table.invalidations.value = 1
        val lists = readers.awaitAll()
        assertEquals("one re-run per invalidation", 2, table.runs.get())
        lists.forEach { assertSame(lists[0], it) }
    }

    @Test
    fun theCopyIsDroppedAfterTheLastReaderAndNeverReplayedStale() = runBlocking {
        val table = Table()
        val shared = table.query.sharedRead(scope, stopTimeoutMs = 50)
        val first = shared.first()
        delay(300) // past the stop timeout: the upstream stopped, its replay reset
        val second = shared.first()
        assertEquals("a returning reader re-queries", 2, table.runs.get())
        assertTrue(first !== second)
    }

    @Test
    fun aFailureReachesTheReaderLikeAnUnsharedQuery() = runBlocking {
        val shared = flow<List<String>> { throw IllegalStateException("closed") }
            .sharedRead(scope)
        try {
            shared.first()
            fail("expected the query's failure")
        } catch (e: IllegalStateException) {
            assertEquals("closed", e.message)
        }
    }

    @Test
    fun aWriteBurstIsReadOnceAtOnceThenOncePerIntervalWithTheNewestRows() = runBlocking {
        // The invalidation tracker: one emission per synced write.
        val writes = MutableSharedFlow<Int>(extraBufferCapacity = 64)
        val table = AtomicInteger(0)
        val reads = AtomicInteger()
        val read = writes.onSubscriptionStart(0).throttledRead(minIntervalMs = 300) { reads.incrementAndGet(); table.get() }
        val seen = async(Dispatchers.Default) { read.take(2).toList() }
        withTimeout(5_000) { while (reads.get() < 1 || writes.subscriptionCount.value < 1) delay(5) }
        // Fifty writes inside one interval: ONE more read, of the last state.
        repeat(50) { table.set(it + 1); writes.emit(it + 1) }
        val values = withTimeout(5_000) { seen.await() }
        assertEquals("the initial read + one read for the whole burst", 2, reads.get())
        assertEquals(listOf(0, 50), values)
    }

    /** #ERR-53: a synced row as Room hands it back: a NEW instance per read, a big text column. */
    private data class Row(val id: String, val digest: String)

    /** A stand-in table: every page read builds fresh rows (and fresh strings), like a cursor. */
    private class PagedTable(rows: Int, val textChars: Int = 4_000) {
        val ids = MutableStateFlow(List(rows) { "s-%05d".format(it) })
        val version = HashMap<String, Int>()
        val pages = mutableListOf<Int>()
        fun page(chunk: List<String>): List<Row> {
            pages.add(chunk.size)
            return chunk.filter { it in ids.value }.map { id ->
                Row(id, buildString { append(id); append(version[id] ?: 0); repeat(textChars / 8) { append(" digest ") } })
            }
        }
    }

    @Test
    fun aReReadHandsBackTheRowsAlreadyHeldAlsoAfterTheUpstreamRestarted() = runBlocking {
        // #ERR-53 heap budget: the Chats list kept one generation of every
        // session digest, the chat another, the read in flight a third (3 ×
        // 28 MB on a Danny-sized account). However many re-reads, and across
        // a restart of the shared upstream, every holder must point at ONE copy.
        val table = PagedTable(rows = 1_000)
        val canonical = CanonicalRows<Row> { it.id }
        val chatsList = canonical.readInPages(table.ids.value) { table.page(it) }
        repeat(5) { canonical.readInPages(table.ids.value) { table.page(it) } } // a write burst
        val chat = canonical.readInPages(table.ids.value) { table.page(it) } // a new reader, a new upstream
        val digests = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<String, Boolean>())
        (chatsList + chat).forEach { digests.add(it.digest) }
        assertEquals("one copy of every digest across both holders", 1_000, digests.size)
        chat.indices.forEach { assertSame(chatsList[it], chat[it]) }
    }

    @Test
    fun aChangedRowIsReadAgainAndTheOthersStayTheSameInstances() = runBlocking {
        val table = PagedTable(rows = 500)
        val canonical = CanonicalRows<Row> { it.id }
        val before = canonical.readInPages(table.ids.value) { table.page(it) }
        table.version["s-00042"] = 1
        val after = canonical.readInPages(table.ids.value) { table.page(it) }
        assertTrue("the changed row is the new one", after[42] !== before[42] && after[42].digest.startsWith("s-000421"))
        after.indices.filter { it != 42 }.forEach { assertSame(before[it], after[it]) }
    }

    @Test
    fun aWholeTableIsReadInBoundedPagesInTheIdsOrder() = runBlocking {
        // #ERR-53: never one cursor over every row (a second whole table in flight).
        val table = PagedTable(rows = 1_050)
        val canonical = CanonicalRows<Row> { it.id }
        val ids = table.ids.value.reversed()
        val rows = canonical.readInPages(ids + ids.take(3) + listOf("gone"), pageRows = 200) { table.page(it) }
        assertTrue("no page over 200 rows: ${table.pages}", table.pages.all { it <= 200 })
        assertEquals("the ids' order, once each, a vanished id skipped", ids, rows.map { it.id })
    }

    @Test
    fun theCacheKeepsNoRowAlive() = runBlocking {
        val table = PagedTable(rows = 200)
        val canonical = CanonicalRows<Row> { it.id }
        var held: List<Row>? = canonical.readInPages(table.ids.value) { table.page(it) }
        val probe = java.lang.ref.WeakReference(held!![0])
        held = null
        repeat(20) { if (probe.get() != null) { System.gc(); delay(20) } }
        assertTrue("a row no reader holds is collectable", probe.get() == null)
    }

    /** The tracker's initial-state emission, then [this]. */
    private fun MutableSharedFlow<Int>.onSubscriptionStart(initial: Int) =
        kotlinx.coroutines.flow.flow { emit(initial); this@onSubscriptionStart.collect { emit(it) } }
}
