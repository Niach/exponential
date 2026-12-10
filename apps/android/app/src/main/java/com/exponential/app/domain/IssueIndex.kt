package com.exponential.app.domain

import com.exponential.app.Observability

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
     *  background thread), [CLOSED] = [close]d. */
    private val handle = java.util.concurrent.atomic.AtomicLong(0)

    /** Null once [close]d: a call still running after its owner closed the
     *  index never asks the core for index -1 (#ERR-49). */
    private fun handle(): Long? {
        val held = handle.get()
        if (held == CLOSED) return null
        if (held != 0L) return held
        val made = issueIndexNew()
        if (!handle.compareAndSet(0, made)) issueIndexDrop(made)
        return handle.get().takeIf { it > 0 }
    }

    /** Drops the core's pool: the next [sync] makes a new one, every row again. */
    private fun rebuild() {
        val held = handle.get()
        if (held > 0 && handle.compareAndSet(held, 0)) runCatching { issueIndexDrop(held) }
        synced = false
        syncedRows = null
    }

    /** Held rows by tag; tags of rows that left are reused. */
    private val byTag = ArrayList<T?>()
    private val tags = HashMap<String, Int>()
    private val free = ArrayDeque<Int>()
    private var synced = false

    /** The list the core holds exactly (by identity), once a [sync] of it finished. */
    @Volatile private var syncedRows: List<T>? = null

    /**
     * Makes the core's pool exactly [rows] (only the changed ones cross).
     * #ERR-49: a core error never escapes: it is reported, the pool rebuilt
     * and sent once more; if that fails too, [rank] answers in Kotlin.
     */
    @Synchronized
    fun sync(rows: List<T>) {
        try {
            push(rows)
            return
        } catch (e: Exception) {
            if (handle.get() == CLOSED) return
            Observability.nonFatal(TAG, "issue index sync failed; rebuilding it", e)
        }
        rebuild()
        try {
            push(rows)
        } catch (e: Exception) {
            if (handle.get() != CLOSED) android.util.Log.w(TAG, "issue index sync failed after a rebuild: ${e.message}")
            rebuild()
        }
    }

    private fun push(rows: List<T>) {
        val whole = !synced
        synced = false // a failure leaves the core unknown: the next call resends every row
        syncedRows = null
        val handle = handle() ?: return
        patch(rows, whole)?.let { apply(handle, it) }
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
     * #ERR-45: one patch in crossings of at most [CROSSING_CHARS] of text: a
     * whole pool with its descriptions was one 32 MiB frame on a large
     * account (twice, as heap and direct buffer) and ran the app out of
     * heap at start. The first crossing carries the reset and the removals,
     * the rest only add rows.
     */
    private fun apply(handle: Long, patch: DcSearchIssuesPatch) {
        var chunk = ArrayList<DcSearchIssue>()
        var chars = 0L
        var first = true
        fun cross() {
            issueIndexApply(handle, DcSearchIssuesPatch(patch.reset && first, chunk, if (first) patch.removed else emptyList()))
            first = false
            chunk = ArrayList()
            chars = 0L
        }
        for (row in patch.rows) {
            val size = rowChars(row)
            if (chunk.isNotEmpty() && chars + size > CROSSING_CHARS) cross()
            chunk += row
            chars += size
        }
        if (first || chunk.isNotEmpty()) cross()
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
            try {
                rank(query, limit, exclude, now)
            } catch (e: Exception) {
                // #ERR-49: the next sync fills a new pool; this keystroke ranks in Kotlin.
                if (handle.get() != CLOSED) {
                    Observability.nonFatal(TAG, "issue index rank failed; rebuilding it", e)
                    synchronized(this) { rebuild() }
                }
                IssueSearch.rank(rows, query, limit, exclude, now)
            }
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
            handle() ?: throw IllegalStateException("issue index closed"),
            DcIssueRankQuery(query, if (limit == Int.MAX_VALUE) 0 else limit, exclude.toList(), now),
        )
        val out = ArrayList<T>(ranked.size)
        for (tag in ranked) byTag.getOrNull(tag)?.let(out::add)
        return out
    }

    override fun close() {
        syncedRows = null
        val held = handle.getAndSet(CLOSED)
        if (held > 0) runCatching { issueIndexDrop(held) }
    }

    private companion object {
        const val CLOSED = -1L
        const val TAG = "IssueIndex"

        fun sameSearch(a: IssueSearch.Row, b: IssueSearch.Row): Boolean = a === b || (
            a.identifier == b.identifier && a.title == b.title && a.status == b.status &&
                a.createdAt == b.createdAt && a.updatedAt == b.updatedAt && a.statusName == b.statusName &&
                a.creatorName == b.creatorName && a.creatorEmail == b.creatorEmail &&
                a.creatorAgentName == b.creatorAgentName && a.description == b.description
            )

        /** The most text one [sync] crossing carries (#ERR-45). */
        const val CROSSING_CHARS = 64 * 1024L

        fun rowChars(row: DcSearchIssue): Long = 64L + row.id.length + row.identifier.length + row.title.length +
            (row.description?.length ?: 0) + (row.createdAt?.length ?: 0) + (row.updatedAt?.length ?: 0) +
            (row.status?.length ?: 0) + (row.statusName?.length ?: 0) + (row.creatorName?.length ?: 0) +
            (row.creatorEmail?.length ?: 0) + (row.creatorAgentName?.length ?: 0)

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
