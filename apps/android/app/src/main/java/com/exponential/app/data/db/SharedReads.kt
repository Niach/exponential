package com.exponential.app.data.db

import androidx.room.RoomDatabase
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.shareIn
import java.lang.ref.WeakReference

/**
 * #ERR-23: a Room observe query over a WHOLE table runs once per collector
 * and each collector keeps its own copy of every row. On a large account
 * (thousands of sessions with their digests, thousands of issues with their
 * descriptions) the app-wide readers (the inbox dot, the system search
 * index, the home widgets, the Chats list, each open chat, every session
 * card in a transcript) held ten copies of the same tables, re-read all of
 * them on every synced write and ran the 256 MB heap out.
 *
 * [sharedRead] turns such a query into ONE upstream per DAO instance (= per
 * account database): every collector gets the same list instance, the
 * query re-runs once per invalidation, and the copy is dropped
 * [STOP_TIMEOUT_MS] after the last collector leaves (no replay after that,
 * so a returning reader never sees a stale table). A failure (a database
 * closed under an account switch) reaches the collectors as before, so
 * [scopedQuery]'s closed-database guard still applies.
 */
internal fun <T> Flow<T>.sharedRead(
    scope: CoroutineScope = SharedReads.scope,
    stopTimeoutMs: Long = SharedReads.STOP_TIMEOUT_MS,
): Flow<T> =
    map { Result.success(it) }
        .catch { emit(Result.failure(it)) }
        // #ERR-28: a newer table REPLACES the one a slow reader hasn't taken
        // yet: the upstream never waits holding a finished copy, so a write
        // burst keeps two copies at most (the one being read + the newest),
        // never a third parked in the share's buffer.
        .conflate()
        .shareIn(scope, SharingStarted.WhileSubscribed(stopTimeoutMs, 0), replay = 1)
        .map { it.getOrThrow() }

/**
 * #ERR-23: a whole-table read per synced write is a whole new copy of the
 * table per write; the sync writes several rows a second while agents run,
 * so even ONE reader kept a second and third copy in flight on the query
 * threads. [throttledRead] re-reads on the first change at once, then at most
 * once per [minIntervalMs]: changes landing meanwhile fold into one re-read
 * (the invalidations are conflated), so the newest rows always arrive.
 */
internal fun <T> Flow<*>.throttledRead(
    minIntervalMs: Long = SharedReads.MIN_INTERVAL_MS,
    read: suspend () -> T,
): Flow<T> = flow {
    this@throttledRead.conflate().collect {
        emit(read())
        delay(minIntervalMs)
    }
}

/**
 * One account database's whole [table]: shared ([sharedRead]) and throttled
 * ([throttledRead]). #ERR-45: rows with a [key]; a re-read hands back the
 * held instance of every unchanged row. A reader that stopped collecting (a
 * ViewModel under another screen) keeps the rows of the table it last saw;
 * with fresh instances per re-read each such reader pinned a whole copy of
 * every issue description, once per second of sync. Now they all point at
 * the same rows. #ERR-53: also across an upstream restart, and read in
 * pages ([pagedTableRows]).
 */
internal fun <T : Any> RoomDatabase.wholeTableRows(
    table: String,
    key: (T) -> String,
    ids: suspend () -> List<String>,
    page: suspend (List<String>) -> List<T>,
): Flow<List<T>> = pagedTableRows(table, key, ids, page).sharedRead()

/**
 * #ERR-53: one account database's whole [table], throttled ([throttledRead])
 * but NOT shared (a caller that maps the rows first, e.g. the sessions'
 * opening, shares after its map). The table is read as its ids ([ids], in
 * the order the readers get) and then [SharedReads.PAGE_ROWS] rows at a
 * time by id ([page]), each row handed back as the instance the app
 * already holds when it is unchanged ([CanonicalRows]): a re-read under a
 * steady sync allocates one page of rows, never a second whole table, and
 * every holder (whatever generation it last saw) points at the same rows.
 */
internal fun <T : Any> RoomDatabase.pagedTableRows(
    table: String,
    key: (T) -> String,
    ids: suspend () -> List<String>,
    page: suspend (List<String>) -> List<T>,
): Flow<List<T>> {
    // Outlives the shared upstream (dropped STOP_TIMEOUT_MS after its last
    // reader): a returning reader gets the rows the back stack still holds.
    val rows = CanonicalRows(key)
    return pagedTableRows(table, rows, ids, page = page)
}

/**
 * [pagedTableRows] over a caller-held [rows] cache. #ERR-53 (ANDROID-45):
 * a table whose readers see OPENED rows (sealed digests) opens each page in
 * [page] and canonicalizes the opened rows, so neither a second whole table
 * of synced (sealed) rows nor a fresh opened copy outlives a re-read; the
 * caller keeps [rows] across a key change (a new opening per row, the rest
 * reused).
 */
internal fun <T : Any> RoomDatabase.pagedTableRows(
    table: String,
    rows: CanonicalRows<T>,
    ids: suspend () -> List<String>,
    minIntervalMs: Long = SharedReads.MIN_INTERVAL_MS,
    page: suspend (List<String>) -> List<T>,
): Flow<List<T>> = invalidationTracker.createFlow(table).throttledRead(minIntervalMs) { rows.readInPages(ids(), page = page) }

internal object SharedReads {
    /** A screen change (old screen leaves, new one arrives) keeps the copy. */
    const val STOP_TIMEOUT_MS = 5_000L

    /** The fastest a whole table is re-read while the sync keeps writing it. */
    const val MIN_INTERVAL_MS = 1_000L

    /** #EXP-2901: the fastest one tree (a chat on screen) is re-read: its
     *  busy and status marks stay live, a write burst is still one read. */
    const val TREE_INTERVAL_MS = 250L

    /** #ERR-53: rows per page of a whole-table read (SQLite's bind limit is 999 on old Androids). */
    const val PAGE_ROWS = 200
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
}

/**
 * #ERR-53: ONE instance per unchanged row across every re-read of a table,
 * also after the shared upstream stopped and started again (a screen that
 * left keeps the rows it last saw; a re-read used to build a fresh copy of
 * every session digest and issue description beside them: 3 copies of the
 * digests, 2 of the descriptions on a large account, and the 256 MB heap ran
 * out). The cache only points WEAKLY at the rows: it keeps nothing alive a
 * reader doesn't, so a table nobody reads costs a map of ids.
 * #EXP-2901: one cache serves EVERY read of a table (the whole table, a
 * tree, rows by id): each read only adds or replaces its own rows, so a
 * chat's tree hands back the instances the Chats list already holds (and
 * the other way round); it used to replace the whole map, so two reads of
 * the same rows kept two copies.
 */
internal class CanonicalRows<T : Any>(private val key: (T) -> String) {
    private val held = HashMap<String, WeakReference<T>>()
    private var pruneAt = PRUNE_MIN

    /** Rows handed back as the instance already held (the memory tests read it). */
    @Volatile
    var reused: Int = 0
        private set

    /** [rows], each as the instance already held when equal (the rest become the held ones). */
    fun canonical(rows: List<T>): List<T> = synchronized(held) { rows.map { canonicalLocked(it) } }

    /** [row] as the instance already held when equal. */
    fun canonical(row: T): T = synchronized(held) { canonicalLocked(row) }

    private fun canonicalLocked(row: T): T {
        val id = key(row)
        val prior = held[id]?.get()
        if (prior != null && prior == row) {
            reused++
            return prior
        }
        held[id] = WeakReference(row)
        if (held.size > pruneAt) {
            // Rows nobody holds any more (deleted, or read by a screen that left).
            held.values.removeAll { it.get() == null }
            pruneAt = maxOf(PRUNE_MIN, held.size * 2)
        }
        return row
    }

    /**
     * The rows of [ids], in that order, read [pageRows] at a time by [page];
     * an id the table no longer has (deleted between the two reads) is
     * skipped, a row [page] returns twice is kept once.
     */
    suspend fun readInPages(
        ids: List<String>,
        pageRows: Int = SharedReads.PAGE_ROWS,
        page: suspend (List<String>) -> List<T>,
    ): List<T> {
        val seen = HashSet<String>(ids.size * 2)
        val out = ArrayList<T>(ids.size)
        for (chunk in ids.chunked(pageRows)) {
            val byId = HashMap<String, T>(chunk.size * 2)
            for (row in page(chunk)) byId[key(row)] = row
            synchronized(held) {
                for (id in chunk) {
                    val row = byId[id] ?: continue
                    if (!seen.add(id)) continue
                    out.add(canonicalLocked(row))
                }
            }
        }
        return out
    }

    private companion object {
        const val PRUNE_MIN = 1_024
    }
}

/**
 * #ERR-28: a whole table re-read hands back NEW row objects for every row,
 * though a synced write changed one or two; [read] maps only the rows that
 * differ from the last read ([equals]) and hands the unchanged rows' mapped
 * values back as the same instances (no re-parse, no new garbage, and
 * downstream equality checks short-circuit). Not thread-safe: one flow's
 * sequential map.
 */
internal class MappedRows<R : Any, V>(private val key: (R) -> String, private val transform: (R) -> V) {
    private var last: Map<String, Pair<R, V>> = emptyMap()

    /** Rows mapped since the cache was made (the memory-budget tests read it). */
    var mapped: Int = 0
        private set

    fun read(rows: List<R>): List<V> {
        val next = HashMap<String, Pair<R, V>>(rows.size * 2)
        val out = ArrayList<V>(rows.size)
        for (row in rows) {
            val id = key(row)
            val previous = last[id]
            val entry = if (previous != null && previous.first == row) {
                previous
            } else {
                mapped++
                row to transform(row)
            }
            next[id] = entry
            out.add(entry.second)
        }
        last = next
        return out
    }
}
