package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2562 (P7 of #EXP-2408): the issue search ranks in the shared core
 * ([IssueIndex], domain-ffi `issue_index`). The rule replays in Rust
 * (`domain`: issue-search.json through `rank_at` and the held rows;
 * `domain-ffi` `tests_issue.rs`: through the index). This is the thin
 * replay THROUGH the binding: every local case of issue-search.json ranks
 * as it says, and a sync sends only what changed.
 */
class IssueIndexTest {
    private data class Row(
        override val id: String,
        override val identifier: String,
        override val title: String,
        override val description: String? = null,
        override val createdAt: String? = null,
        override val updatedAt: String? = null,
        override val status: String? = null,
        override val creatorName: String? = null,
        override val creatorEmail: String? = null,
        override val creatorAgentName: String? = null,
        override val statusName: String? = null,
    ) : IssueSearch.Row

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    @Test
    fun `issue-search json ranks through the index`() {
        val cases = Json.parseToJsonElement(contractFixtureJson("issue-search.json")).jsonArray.map { it.jsonObject }
            .filter { "serverHits" !in it }
        assertTrue(cases.size >= 10)
        for (case in cases) {
            val rows = case.getValue("rows").jsonArray.map { it.jsonObject }.map { o ->
                Row(
                    o.str("id")!!, o.str("identifier")!!, o.str("title")!!, o.str("description"), o.str("createdAt"),
                    o.str("updatedAt"), o.str("status"), o.str("creatorName"), o.str("creatorEmail"), o.str("creatorAgentName"),
                    o.str("statusName"),
                )
            }
            val now = case.str("now")?.let(IssueSearch::epochMs) ?: System.currentTimeMillis()
            val ranked = IssueIndex<Row>().use { index ->
                index.sync(rows)
                index.rank(
                    case.str("query")!!,
                    limit = case["limit"]?.jsonPrimitive?.int ?: IssueSearch.DEFAULT_LIMIT,
                    exclude = case["exclude"]?.jsonArray?.map { it.jsonPrimitive.content }?.toSet().orEmpty(),
                    now = now,
                )
            }
            assertEquals(case.str("name"), case.getValue("expected").jsonArray.map { it.jsonPrimitive.content }, ranked.map { it.id })
        }
    }

    @Test
    fun `a sync sends only what changed and keeps the latest rows`() {
        val rows = (0 until 40).map { Row("i$it", "EXP-$it", if (it % 2 == 0) "Cart page $it" else "Theme $it", createdAt = "2026-11-${it % 28 + 1}T10:00:00Z") }
        IssueIndex<Row>().use { index ->
            index.sync(rows)
            assertEquals(20, index.rank("cart", limit = Int.MAX_VALUE).size)
            // One row changes, one leaves, one arrives: the answer follows, by the new instances.
            val next = rows.toMutableList()
            next[1] = next[1].copy(title = "Cart thumbnails")
            next.removeAt(2)
            next += Row("i99", "EXP-99", "Cart again")
            index.sync(next)
            val ranked = index.rank("cart", limit = Int.MAX_VALUE)
            assertEquals(IssueSearch.rank(next, "cart", limit = Int.MAX_VALUE).map { it.id }, ranked.map { it.id })
            assertTrue(ranked.any { it === next[1] })
            // A removed row's tag is reused by the next arrival.
            index.sync(next + Row("i100", "EXP-100", "Cart once more"))
            assertEquals(IssueSearch.rank(next + Row("i100", "EXP-100", "Cart once more"), "", limit = 5).map { it.id }, index.rank("", limit = 5).map { it.id })
        }
    }

    @Test
    fun `a pool the index does not hold yet ranks in Kotlin, the same answer`() {
        val rows = (0 until 30).map { Row("i$it", "EXP-$it", "Cart page $it", description = "café $it") }
        IssueIndex<Row>().use { index ->
            // Not synced: the port answers (and nothing crosses).
            assertEquals(IssueSearch.rank(rows, "caf").map { it.id }, index.rank(rows, "caf").map { it.id })
            index.sync(rows)
            assertEquals(IssueSearch.rank(rows, "caf").map { it.id }, index.rank(rows, "caf").map { it.id })
            // A newer pool the index has not taken yet: the port again, over the newer rows.
            val newer = rows.drop(1)
            assertEquals(IssueSearch.rank(newer, "caf").map { it.id }, index.rank(newer, "caf").map { it.id })
        }
    }

    @Test
    fun `a big sync leaves no big frame on its thread`() {
        // #ERR-45 (ANDROID-2N/2S, 0.14.171): a whole pool's first sync grows
        // the calling thread's DcFast frame to the pool's size (32 MiB on a
        // large account). Each Dispatchers.IO thread kept its grown frame
        // for good, until the 256 MB heap ran out at app start.
        val description = "x".repeat(4_000)
        val rows = (0 until 1_000).map { Row("i$it", "EXP-$it", "Cart page $it", description = description) }
        IssueIndex<Row>().use { index ->
            index.sync(rows)
            assertEquals(1_000, index.rank("", limit = Int.MAX_VALUE).size)
        }
        val kept = at.exponential.domain.ffi.DcFastCall.current().out.capacity()
        assertTrue("the frame kept $kept bytes", kept <= 256 * 1024)
    }
    @Test
    fun `a closed or lost index never throws and ranks in Kotlin`() {
        // #ERR-49 (ANDROID-33): a call after close asked the core for index -1
        // and its Stale answer escaped; a lost pool is rebuilt by the next sync.
        val rows = (0 until 30).map { Row("i$it", "EXP-$it", "Cart page $it") }
        val expected = IssueSearch.rank(rows, "cart").map { it.id }
        IssueIndex<Row>().use { index ->
            index.sync(rows)
            val handle = IssueIndex::class.java.getDeclaredField("handle").apply { isAccessible = true }
                .get(index) as java.util.concurrent.atomic.AtomicLong
            assertTrue(at.exponential.domain.ffi.DcFast.issueIndexDrop(handle.get()))
            assertEquals(expected, index.rank(rows, "cart").map { it.id })
            index.sync(rows)
            assertEquals(expected, index.rank("cart").map { it.id })
        }
        val closed = IssueIndex<Row>()
        closed.sync(rows)
        closed.close()
        closed.sync(rows)
        assertEquals(expected, closed.rank(rows, "cart").map { it.id })
    }
}
