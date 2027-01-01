package com.exponential.app.domain

/**
 * #EXP-2975: a person's private viewed marks on a pull request's files. The
 * spec is `packages/domain-contract/fixtures/diff/viewed.json`; mirrors: TS
 * `diff-viewed.ts`, desktop `domain::diff_viewed`, iOS `DiffViewed.swift`.
 */
object DiffViewed {
    /** One file's row of `pullRequests.files`; a null [key] can't be marked. */
    data class File(val key: String?, val viewed: Boolean)

    /** Each file's state: the reader's mark still on its way, else the row's. */
    fun resolve(files: List<File>, overrides: Map<String, Boolean>): List<Boolean> =
        files.map { file -> file.key != null && (overrides[file.key] ?: file.viewed) }

    fun label(viewed: List<Boolean>, complete: Boolean): String =
        (if (complete) DomainContract.diffUiViewedProgress else DomainContract.diffUiViewedCount)
            .replace("{n}", viewed.count { it }.toString())
            .replace("{total}", viewed.size.toString())

    fun all(viewed: List<Boolean>, complete: Boolean): Boolean = complete && viewed.isNotEmpty() && viewed.all { it }

    /** The first unread file after [from], wrapping round, never [from] itself. */
    fun next(viewed: List<Boolean>, from: Int?): Int? {
        val start = if (from == null) 0 else from + 1
        return viewed.indices.map { (start + it) % viewed.size }.firstOrNull { it != from && !viewed[it] }
    }

    /** The button under the file [from]. */
    fun action(viewed: List<Boolean>, from: Int?): String =
        if (next(viewed, from) == null) DomainContract.diffUiViewed else DomainContract.diffUiViewedNext

    /** Where the page opens: the first unread file once some file is viewed. */
    fun resume(viewed: List<Boolean>): Int? = if (viewed.any { it }) next(viewed, null) else null

    /** `2 of 3`: a card's place in the list. */
    fun position(index: Int, total: Int): String =
        DomainContract.diffUiFilePosition.replace("{n}", (index + 1).toString()).replace("{total}", total.toString())

    /**
     * The loaded rows under the marks on their way. A mark names a PATCH, so a
     * file a new commit changed has none.
     */
    data class Marks(
        val files: List<File> = emptyList(),
        val complete: Boolean = false,
        private val marks: Map<String, Mark> = emptyMap(),
        private val seq: Int = 0,
    ) {
        data class Mark(val viewed: Boolean, val seq: Int, val settled: Boolean = false)

        val viewed: List<Boolean> by lazy { resolve(files, marks.mapValues { it.value.viewed }) }

        /** A server that names no key (an older one) has no marks to show. */
        val available: Boolean get() = files.any { it.key != null }
        val label: String get() = label(viewed, complete)
        val all: Boolean get() = all(viewed, complete)

        /** Read as a read starts: the marks its answer already knows. */
        val settledMarks: Set<Int> get() = marks.values.filter { it.settled }.map { it.seq }.toSet()

        /** A read's answer; [known] = [settledMarks] from when it started. */
        fun loaded(files: List<File>, complete: Boolean, known: Set<Int>): Marks =
            copy(files = files, complete = complete, marks = marks.filterValues { it.seq !in known })

        /** The mark set; its id ([lastId]) goes to [settled]. */
        fun set(key: String, viewed: Boolean): Marks =
            copy(marks = marks + (key to Mark(viewed, seq + 1)), seq = seq + 1)

        val lastId: Int get() = seq

        /** The server answered mark [id] ([saved] false = it goes back). */
        fun settled(key: String, id: Int, saved: Boolean): Marks {
            val mark = marks[key]?.takeIf { it.seq == id } ?: return this
            return copy(marks = if (saved) marks + (key to mark.copy(settled = true)) else marks - key)
        }
    }
}
