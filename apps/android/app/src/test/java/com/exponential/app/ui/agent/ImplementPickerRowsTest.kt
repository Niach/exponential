package com.exponential.app.ui.agent

import com.exponential.app.domain.IssueIndex
import com.exponential.app.domain.IssueSearch
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2608: the Implement page ranks through its own core index and keeps
 * EXP-241's rule: the checked rows first (pool order), the rest ranked by
 * the engine without them — the same rows before and after the index holds
 * the pool.
 */
class ImplementPickerRowsTest {
    private val now = 1_800_000_000_000L
    private val pool = (1..60).map { n ->
        IssueOption(
            id = "i$n", identifier = "MOB-$n", title = listOf("Sync drafts", "Crash on scroll", "Badge counts")[n % 3] + " $n",
            repositoryId = null, status = listOf("backlog", "done", "in_progress")[n % 3], priority = null,
            description = null, createdAt = "2026-01-01T00:00:%02dZ".format(n % 60), updatedAt = null, resolvedStatus = null,
        )
    }

    @Test
    fun `checked rows pin first and the rest rank by the engine`() {
        val checked = setOf("i5", "i2")
        IssueIndex<IssueOption>().use { index ->
            val kotlin = implementPickerRows(index, pool, "sync", checked)
            index.sync(pool)
            val core = implementPickerRows(index, pool, "sync", checked)
            val expected = pool.filter { it.id in checked } + IssueSearch.rank(pool, "sync", exclude = checked)
            assertEquals(listOf("i2", "i5"), core.take(2).map { it.id })
            assertEquals(expected.map { it.id }, kotlin.map { it.id })
            assertEquals(expected.map { it.id }, core.map { it.id })
            assertEquals(index.rank(pool, "sync", now = now).map { it.id }, IssueSearch.rank(pool, "sync", now = now).map { it.id })
        }
    }
}
