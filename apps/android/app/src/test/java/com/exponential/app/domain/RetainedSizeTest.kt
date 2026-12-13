package com.exponential.app.domain

import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2689: [retainedSize] counts the objects themselves. The memory tests
 * measured a whole-heap delta across a GC before, which also counted what
 * the test executor's other threads allocated meanwhile and failed CI.
 */
class RetainedSizeTest {

    private class Holder(val bytes: ByteArray, val label: String)

    @Test
    fun anotherThreadsAllocationsAreNotCounted() {
        val started = CountDownLatch(1)
        val stop = CountDownLatch(1)
        // Another thread of the test JVM holding 64 MB while the test measures.
        val other = thread {
            val held = List(64) { ByteArray(1_000_000) }
            started.countDown()
            stop.await()
            check(held.size == 64)
        }
        started.await()
        val holder = Holder(ByteArray(10_000_000), "ten megabytes")
        val measured = retainedSize(holder)
        stop.countDown()
        other.join()
        // The holder (12 B header + 2 refs = 24), its array (16 B header +
        // 10 MB), its Latin-1 label (24 B + a 16 B header and 13 B, aligned).
        assertEquals(24L + 10_000_016L + 24L + 32L, measured)
    }

    @Test
    fun whatTheSharedRootsHoldIsNotCounted() {
        val table = List(1_000) { "a row of the table, number $it — wide" }
        val view = table.map { Holder(ByteArray(0), it) }
        // The view's list (24 B + 16 B header + 1,000 refs), each holder
        // (24 B) and its empty array (16 B); the strings are the table's.
        assertEquals(24L + 4_016L + 1_000L * (24L + 16L), retainedSize(view, table))
        assertEquals(0L, retainedSize(table, table))
    }

    @Test
    fun aStringCountsItsCharacters() {
        assertEquals(24L + 1_016L, retainedSize("x".repeat(1_000)))
        // One wide character makes the whole String UTF-16.
        assertEquals(24L + 2_016L, retainedSize("x".repeat(999) + "—"))
    }
}
