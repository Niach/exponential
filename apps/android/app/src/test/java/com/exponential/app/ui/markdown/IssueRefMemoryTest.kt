package com.exponential.app.ui.markdown

import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.MappedRows
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.IssueSearch
import com.exponential.app.domain.allocatedBytes
import com.exponential.app.ui.agent.issueOption
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #ERR-45: the session composer ran the 256 MB heap out while recomposing
 * (`issueOption` ← `SessionComposer`). A JVM model of the account in that
 * report: ~4,200 issues over 3 teams, each with a long description (an em
 * dash makes it UTF-16, as agent-filed descriptions are).
 *
 * - The `+` › Issue options were rebuilt from every chat-team issue on EVERY
 *   recomposition; they are now remembered per synced read.
 * - The issues table is re-read once a second while the sync writes. Each
 *   re-read handed back fresh rows, and every ViewModel that had stopped
 *   collecting (a session or chat screen under the one on top) kept the
 *   `#` targets of the read it last saw: a whole copy of every description
 *   each. An unchanged row now keeps its instance across re-reads.
 */
class IssueRefMemoryTest {

    private val stamp = "2026-12-01T00:00:00.000Z"
    private val issueCount = 4_200

    private val teams = List(3) { TeamEntity(id = "t$it", name = "Team $it", slug = "team-$it", createdAt = stamp, updatedAt = stamp) }
    private val boards = List(6) {
        BoardEntity(
            id = "b$it", teamId = "t${it % 3}", name = "Board $it", slug = "board-$it", prefix = "B$it", color = "#6366f1",
            sortOrder = it.toDouble(), createdAt = stamp, updatedAt = stamp,
        )
    }
    private val statuses = emptyList<IssueStatusEntity>()

    private fun description(i: Int): String {
        val text = StringBuilder()
        while (text.length < 2_400) {
            text.append("Issue $i — the composer builds a chip per issue; line ").append(text.length).append(".\n")
        }
        return text.toString()
    }

    /** One read of the table: every row a fresh instance, as Room hands them back. */
    private fun read(): List<IssueEntity> = List(issueCount) { i ->
        IssueEntity(
            id = "issue-$i", boardId = "b${i % 6}", number = i, identifier = "B${i % 6}-$i", title = "Fix the flaky thing number $i",
            description = description(i), status = if (i % 5 == 0) "done" else "in_progress", priority = "none",
            sortOrder = i.toDouble(), createdAt = "2026-11-%02dT00:00:00.000Z".format(1 + i % 28), updatedAt = stamp,
        )
    }

    private fun targets(rows: List<IssueEntity>) = chatTeamIssueRefTargets(rows, boards, statuses, teams.map { it.id })

    /** What [block]'s result keeps live (full GCs before and after; a JVM model of ART). */
    private fun <T : Any> retainedBytes(block: () -> T): Pair<Long, T> {
        val rt = Runtime.getRuntime()
        fun used(): Long {
            repeat(3) { System.gc(); Thread.sleep(50) }
            return rt.totalMemory() - rt.freeMemory()
        }
        val before = used()
        val result = block()
        val after = used()
        return (after - before) to result
    }

    @Test
    fun theComposerOptionsShareTheTableAndCostLittle() {
        targets(read()).take(50).map(::issueOption) // warm up
        val (tableBytes, table) = retainedBytes { read() }
        val (targetBytes, targets) = retainedBytes { targets(table) }
        val (optionBytes, options) = retainedBytes { targets.map(::issueOption) }
        val (allocated, _) = allocatedBytes { targets.map(::issueOption) }
        val pool = issueRefMenuPool(table, boards, statuses, teams, teams.first().id)
        val (keystroke, _) = allocatedBytes { IssueSearch.rank(pool.targets, "flaky", limit = Int.MAX_VALUE) }
        println(
            "ERR-45: $issueCount issues: table ${tableBytes / 1_000_000} MB, # targets +${targetBytes / 1_000} kB, " +
                "options +${optionBytes / 1_000} kB, options build allocates ${allocated / 1_000} kB (was per recomposition), " +
                "a # menu keystroke allocates ${keystroke / 1_000_000} MB",
        )
        assertTrue(options.size == issueCount && table.size == issueCount)
        // The descriptions dominate; the targets and options only point at them.
        assertTrue("the table retained $tableBytes B", tableBytes > 15_000_000L)
        assertTrue("the targets retained $targetBytes B", targetBytes < 2_000_000L)
        assertTrue("the options retained $optionBytes B", optionBytes < 1_000_000L)
        assertTrue("building the options allocated $allocated B", allocated < 1_000_000L)
    }

    @Test
    fun staleReadersShareTheUnchangedRows() {
        val readers = 4
        targets(read().take(50)) // warm up
        // Before: each re-read's fresh rows; a stopped reader keeps its read's targets.
        val (freshBytes, _) = retainedBytes { List(readers) { targets(read()) } }
        // Now: the shared read hands unchanged rows back as the same instances.
        val rows = MappedRows<IssueEntity, IssueEntity>({ it.id }) { it }
        val (stableBytes, stale) = retainedBytes { List(readers) { targets(rows.read(read())) } }
        println(
            "ERR-45: $readers stopped readers of re-read issue tables keep ${freshBytes / 1_000_000} MB, " +
                "with unchanged rows shared ${stableBytes / 1_000_000} MB",
        )
        assertSame(stale.first().first().description, stale.last().first().description)
        assertTrue("fresh $freshBytes B vs shared $stableBytes B", freshBytes > 3 * stableBytes)
        assertTrue("shared rows retained $stableBytes B", stableBytes < 30_000_000L)
    }
}
