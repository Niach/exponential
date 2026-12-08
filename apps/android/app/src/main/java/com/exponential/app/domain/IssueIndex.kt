package com.exponential.app.domain

import at.exponential.domain.ffi.DcException
import at.exponential.domain.ffi.DcFast.issueIndexApply
import at.exponential.domain.ffi.DcFast.issueIndexDrop
import at.exponential.domain.ffi.DcFast.issueIndexNew
import at.exponential.domain.ffi.DcFast.issueIndexRank
import at.exponential.domain.ffi.DcIssueRankQuery
import at.exponential.domain.ffi.DcSearchIssue
import at.exponential.domain.ffi.DcSearchIssuesPatch

/**
 * #EXP-2562 (P7 of #EXP-2408): the issue search's pool, held by the shared
 * core (domain-ffi `issue_index`). The core keeps every row prepared once
 * (lowercased, word-split, timestamps parsed); [sync] sends only the rows
 * that changed since its last call, and [rank] is ONE call per keystroke:
 * the query goes in, the ranked rows' tags come back.
 *
 * Same answer as [IssueSearch.rank] over the synced rows (issue-search.json
 * replays through the index: domain-ffi `tests_issue.rs`, `IssueIndexTest`).
 * Thread-safe; call it off the main thread and [close] it with its owner.
 *
 * Filling it costs more than one Kotlin rank (5,000 issues: ~36 ms vs
 * ~27 ms on the emulator), so the owner syncs in the background and
 * [rank] answers in Kotlin until the index holds exactly the rows asked
 * about: a keystroke is never slower than the port (domain-ffi README).
 */
class IssueIndex<T : IssueSearch.Row> : AutoCloseable {
    /** 0 = not made yet (the first call makes it, on its caller's
     *  background thread), -1 = [close]d (the core answers Stale). */
    private val handle = java.util.concurrent.atomic.AtomicLong(0)

    private fun handle(): Long {
        val held = handle.get()
        if (held != 0L) return held
        val made = issueIndexNew()
        if (!handle.compareAndSet(0, made)) issueIndexDrop(made)
        return handle.get()
    }

    /** Held rows by tag; tags of rows that left are reused. */
    private val byTag = ArrayList<T?>()
    private val tags = HashMap<String, Int>()
    private val free = ArrayDeque<Int>()
    private var synced = false

    /** The list the core holds exactly (by identity), once a [sync] of it finished. */
    @Volatile private var syncedRows: List<T>? = null

    /** Makes the core's pool exactly [rows] (only the changed ones cross). */
    @Synchronized
    fun sync(rows: List<T>) {
        val whole = !synced
        synced = false // a failure leaves the core unknown: the next call resends every row
        try {
            patch(rows, whole)?.let { issueIndexApply(handle(), it) }
        } catch (_: DcException.Stale) {
            patch(rows, true)?.let { issueIndexApply(handle(), it) }
        }
        synced = true
        syncedRows = rows
    }

    private fun patch(rows: List<T>, whole: Boolean): DcSearchIssuesPatch? {
        if (whole) {
            byTag.clear(); tags.clear(); free.clear()
        }
        val changed = ArrayList<DcSearchIssue>()
        val seen = HashSet<String>(rows.size * 2)
        for (row in rows) {
            if (!seen.add(row.id)) continue
            val tag = tags[row.id]
            if (tag == null) {
                val t = free.removeFirstOrNull() ?: byTag.size.also { byTag.add(null) }
                tags[row.id] = t
                byTag[t] = row
                changed += row.toDc(t)
            } else {
                val old = byTag[tag]
                byTag[tag] = row
                if (old == null || !sameSearch(old, row)) changed += row.toDc(tag)
            }
        }
        val removed = if (tags.size == seen.size) emptyList() else tags.keys.filter { it !in seen }
        for (id in removed) {
            val t = tags.remove(id) ?: continue
            byTag[t] = null
            free.addLast(t)
        }
        if (!whole && changed.isEmpty() && removed.isEmpty()) return null
        return DcSearchIssuesPatch(whole, changed, removed)
    }

    /**
     * [IssueSearch.rank] over [rows]: the core's answer when it holds exactly
     * [rows] (the list last [sync]ed), else the Kotlin port's.
     */
    fun rank(
        rows: List<T>,
        query: String,
        limit: Int = IssueSearch.DEFAULT_LIMIT,
        exclude: Set<String> = emptySet(),
        now: Long = System.currentTimeMillis(),
    ): List<T> =
        if (rows.isNotEmpty() && syncedRows === rows) {
            runCatching { rank(query, limit, exclude, now) }.getOrElse { IssueSearch.rank(rows, query, limit, exclude, now) }
        } else {
            IssueSearch.rank(rows, query, limit, exclude, now)
        }

    /** [IssueSearch.rank] over the synced rows (call [sync] first). */
    @Synchronized
    fun rank(
        query: String,
        limit: Int = IssueSearch.DEFAULT_LIMIT,
        exclude: Set<String> = emptySet(),
        now: Long = System.currentTimeMillis(),
    ): List<T> {
        val ranked = issueIndexRank(
            handle(),
            DcIssueRankQuery(query, if (limit == Int.MAX_VALUE) 0 else limit, exclude.toList(), now),
        )
        val out = ArrayList<T>(ranked.size)
        for (tag in ranked) byTag.getOrNull(tag)?.let(out::add)
        return out
    }

    override fun close() {
        syncedRows = null
        val held = handle.getAndSet(-1)
        if (held > 0) runCatching { issueIndexDrop(held) }
    }

    private companion object {
        fun sameSearch(a: IssueSearch.Row, b: IssueSearch.Row): Boolean = a === b || (
            a.identifier == b.identifier && a.title == b.title && a.status == b.status &&
                a.createdAt == b.createdAt && a.updatedAt == b.updatedAt && a.statusName == b.statusName &&
                a.creatorName == b.creatorName && a.creatorEmail == b.creatorEmail &&
                a.creatorAgentName == b.creatorAgentName && a.description == b.description
            )

        fun IssueSearch.Row.toDc(tag: Int) = DcSearchIssue(
            tag = tag,
            id = id,
            identifier = identifier,
            title = title,
            description = description,
            createdAt = createdAt,
            updatedAt = updatedAt,
            status = status,
            statusName = statusName,
            creatorName = creatorName,
            creatorEmail = creatorEmail,
            creatorAgentName = creatorAgentName,
        )
    }
}
