package com.exponential.app.domain

import com.exponential.app.Observability

import at.exponential.domain.ffi.DcBlocked
import at.exponential.domain.ffi.DcChatDigest
import at.exponential.domain.ffi.DcChatDigestsPatch
import at.exponential.domain.ffi.DcChatLead
import at.exponential.domain.ffi.DcChatListView
import at.exponential.domain.ffi.DcChatPr
import at.exponential.domain.ffi.DcChatPreviewKind
import at.exponential.domain.ffi.DcChatPrsPatch
import at.exponential.domain.ffi.DcChatRow
import at.exponential.domain.ffi.DcChatRowWord
import at.exponential.domain.ffi.DcChatSession
import at.exponential.domain.ffi.DcChatSessionsPatch
import at.exponential.domain.ffi.DcChatsGroupKey
import at.exponential.domain.ffi.DcChatsQuery
import at.exponential.domain.ffi.DcFast.sessionIndexApply
import at.exponential.domain.ffi.DcFast.sessionIndexBadges
import at.exponential.domain.ffi.DcFast.sessionIndexChats
import at.exponential.domain.ffi.DcFast.sessionIndexDrop
import at.exponential.domain.ffi.DcFast.sessionIndexNew
import at.exponential.domain.ffi.DcLinkIssue
import at.exponential.domain.ffi.DcLinkIssuesPatch
import at.exponential.domain.ffi.DcNamed
import at.exponential.domain.ffi.DcNamedPatch
import at.exponential.domain.ffi.DcRowBadge
import at.exponential.domain.ffi.DcSessionIndexPatch
import at.exponential.domain.ffi.DcSessionLink
import at.exponential.domain.ffi.DcSessionLinksPatch
import at.exponential.domain.ffi.DcSessionRead
import at.exponential.domain.ffi.DcSessionReadsPatch
import at.exponential.domain.ffi.DcViewer
import at.exponential.domain.ffi.DcWatch

/**
 * #EXP-2547 (P6a of #EXP-2408): the Chats list, its tab badge and every
 * conversation's row badge, held by the shared core (domain-ffi
 * `session_index`). The core keeps the synced rows the list reads; [sync]
 * sends only the rows that changed since its last call (an unchanged row
 * keeps its instance: [com.exponential.app.data.db.MappedRows], the digest
 * cache), and [chats] / [badges] are ONE call each that answer with only
 * the rows that differ from the list held here.
 *
 * Same answers as the Kotlin ports it replaced: `SessionTree.partitionChats`
 * over every team, each row's wait (`sessionWaitingIn`), word
 * (`chatRowWord`) and wall, `Chats.chatList`, `SessionTree.chatsNavBadge`
 * and `Chats.rowBadges` (domain-ffi `tests_session.rs` holds the core to
 * those rules; chat-list.json and chats.json replay through it).
 * Thread-safe; [close] it with its owner.
 */
class ChatsIndex : AutoCloseable {
    /** A session's `sessions.digest` cell; [token] = an identity that stays
     *  while the cell does (its parsed messages), so an unchanged digest is
     *  never compared by text. */
    data class Digest(val sessionId: String, val text: String?, val token: Any?)

    /** Every synced row the list reads. */
    data class Rows(
        val sessions: List<SessionTree.Session>,
        val links: List<SessionTree.SessionIssue>,
        val issues: List<SessionTree.Issue>,
        val reads: List<SessionTree.SessionRead>,
        val pullRequests: List<com.exponential.app.data.db.PullRequestEntity>,
        val digests: List<Digest>,
        /** The members' non-blank names by user id. */
        val members: Map<String, String>,
        /** The devices' non-blank labels by device id. */
        val devices: Map<String, String>,
        val viewer: String?,
    )

    data class Badges(
        val chats: NavBadges.Badge = NavBadges.NONE,
        /** `rowBadge` of every root that shows one. */
        val rows: Map<String, NavBadges.Badge> = emptyMap(),
    )

    /** The core's index: made by the first [sync] / [chats] / [badges]
     *  (the background threads that feed and read it), never by the
     *  constructor: the owner is built on the main thread while the shell
     *  composes, and the first domain-ffi call there would also register
     *  the native library on it. 0 = not made yet, [CLOSED] = [close]d. */
    private val handle = java.util.concurrent.atomic.AtomicLong(0)

    /** Lock-free: [close] on the main thread never waits behind a [sync].
     *  Null once [close]d: #ERR-49 (ANDROID-33) was a read still running on
     *  a background thread after the owner closed it, which asked the core
     *  for index -1 and crashed the app on its Stale answer. */
    private fun handle(): Long? {
        val held = handle.get()
        if (held == CLOSED) return null
        if (held != 0L) return held
        val made = sessionIndexNew()
        if (!handle.compareAndSet(0, made)) sessionIndexDrop(made)
        return handle.get().takeIf { it > 0 }
    }

    /** Drops the core's index (the next call makes a new one and sends every
     *  row again); nothing once [close]d. */
    private fun rebuild() {
        val held = handle.get()
        if (held > 0 && handle.compareAndSet(held, 0)) runCatching { sessionIndexDrop(held) }
        synced = false
        generation = 0
    }

    /**
     * #ERR-49: a core error on a read never takes the app down. It is
     * reported, the index is rebuilt from the last rows [sync]ed and asked
     * once more; if that fails too (or the index is [close]d) the caller
     * keeps its last answer ([fallback]).
     */
    private inline fun <R> recovering(what: String, fallback: R, call: () -> R?): R {
        try {
            return call() ?: fallback
        } catch (e: Exception) {
            if (handle.get() == CLOSED) return fallback
            Observability.nonFatal(TAG, "chats index $what failed; rebuilding it", e)
        }
        rebuild()
        return try {
            if (what != "sync") lastRows?.let(::push)
            call() ?: fallback
        } catch (e: Exception) {
            if (handle.get() != CLOSED) android.util.Log.w(TAG, "chats index $what failed after a rebuild: ${e.message}")
            rebuild()
            fallback
        }
    }

    /** One table: what the core holds, by key (the instances sent). */
    private class Table<T : Any, D>(val key: (T) -> String, val same: (T, T) -> Boolean, val toDc: (T) -> D) {
        var held: HashMap<String, T> = HashMap()

        /** (rows that changed, keys that left); null = nothing changed. */
        fun diff(rows: List<T>, whole: Boolean): Pair<List<D>, List<String>>? {
            val next = HashMap<String, T>(rows.size * 2)
            val changed = ArrayList<D>()
            var added = 0
            for (row in rows) {
                val k = key(row)
                next[k] = row
                val old = held[k]
                if (old == null) added++
                if (whole || old == null || !same(old, row)) changed += toDc(row)
            }
            // Every held key is still here unless fewer of them came back.
            val removed = if (whole || held.size + added == next.size) emptyList() else held.keys.filter { it !in next }
            held = next
            return if (!whole && changed.isEmpty() && removed.isEmpty()) null else changed to removed
        }
    }

    private fun <T> same(a: T, b: T) = a === b || a == b

    private val sessions = Table<SessionTree.Session, DcChatSession>({ it.id }, ::same) { it.toDc() }
    private val links = Table<SessionTree.SessionIssue, DcSessionLink>({ "${it.sessionId}\u001f${it.issueId}" }, ::same) {
        DcSessionLink(it.sessionId, it.issueId, it.sortOrder)
    }
    private val issues = Table<SessionTree.Issue, DcLinkIssue>({ it.id }, ::same) { DcLinkIssue(it.id, it.identifier, it.title) }
    private val reads = Table<SessionTree.SessionRead, DcSessionRead>({ it.sessionId }, ::same) {
        DcSessionRead(it.sessionId, it.readAt, it.archivedAt)
    }
    private val prs = Table<com.exponential.app.data.db.PullRequestEntity, DcChatPr>({ it.id }, { a, b ->
        a === b || (a.state == b.state && a.teamId == b.teamId && a.rootSessionId == b.rootSessionId && a.basePullRequestId == b.basePullRequestId)
    }) { DcChatPr(it.id, it.teamId, it.rootSessionId, it.state, it.basePullRequestId) }
    private val digests = Table<Digest, DcChatDigest>({ it.sessionId }, { a, b ->
        if (a.token != null && b.token != null) a.token === b.token else a.text == b.text
    }) { DcChatDigest(it.sessionId, it.text) }
    private val members = Table<Map.Entry<String, String>, DcNamed>({ it.key }, { a, b -> a.value == b.value }) { DcNamed(it.key, it.value) }
    private val devices = Table<Map.Entry<String, String>, DcNamed>({ it.key }, { a, b -> a.value == b.value }) { DcNamed(it.key, it.value) }
    private var viewer: String? = null
    private var synced = false

    /** The rows last [sync]ed: what a rebuild sends again (#ERR-49). */
    private var lastRows: Rows? = null
    private var version = 0L

    /** Sends what changed since the last call: the core's data version
     *  (the last one when the core failed: #ERR-49). */
    @Synchronized
    fun sync(rows: Rows): Long {
        lastRows = rows
        return recovering("sync", version) { push(rows) }
    }

    /** Null once [close]d. */
    private fun push(rows: Rows): Long? {
        val whole = !synced
        synced = false // a failure leaves the core unknown: the next call sends every table whole
        val pushed = apply(patch(rows, whole)) ?: return null
        synced = true
        version = pushed
        return pushed
    }

    /**
     * #ERR-45: one patch in crossings of at most [CROSSING_CHARS] of text per
     * table. The whole index (every session, digest and linked issue) was
     * ONE 32 MiB DcFast frame on a large account (ANDROID-2N/2S: Chats'
     * first sync) and ran the app out of heap at start. The first crossing
     * carries the viewer, each table's reset and removals; the rest only
     * upsert rows (the core's `apply` upserts by key).
     */
    private fun apply(patch: DcSessionIndexPatch): Long? {
        val handle = handle() ?: return null
        val sessions = patch.sessions?.let { p ->
            slices(p.rows) { r -> 160 + (r.title?.length ?: 0) + r.watching.sumOf { 64 + it.label.length + (it.subjectId?.length ?: 0) } }
        }
        val links = patch.links?.let { p -> slices(p.rows) { 96 } }
        val issues = patch.issues?.let { p -> slices(p.rows) { r -> 64 + r.identifier.length + r.title.length } }
        val reads = patch.reads?.let { p -> slices(p.rows) { 96 } }
        val prs = patch.pullRequests?.let { p -> slices(p.rows) { 160 } }
        val digests = patch.digests?.let { p -> slices(p.rows) { r -> 48 + (r.digest?.length ?: 0) } }
        val members = patch.members?.let { p -> slices(p.rows) { r -> 48 + r.name.length } }
        val devices = patch.devices?.let { p -> slices(p.rows) { r -> 48 + r.name.length } }
        val crossings = listOfNotNull(sessions, links, issues, reads, prs, digests, members, devices).maxOfOrNull { it.size } ?: 1
        var version = 0L
        for (k in 0 until crossings) {
            val first = k == 0
            fun removed(list: List<String>) = if (first) list else emptyList()
            version = sessionIndexApply(
                handle,
                DcSessionIndexPatch(
                    viewer = if (first) patch.viewer else null,
                    sessions = patch.sessions?.let { p -> sessions!!.getOrNull(k)?.let { DcChatSessionsPatch(p.reset && first, it, removed(p.removed)) } },
                    links = patch.links?.let { p -> links!!.getOrNull(k)?.let { DcSessionLinksPatch(p.reset && first, it, removed(p.removed)) } },
                    issues = patch.issues?.let { p -> issues!!.getOrNull(k)?.let { DcLinkIssuesPatch(p.reset && first, it, removed(p.removed)) } },
                    reads = patch.reads?.let { p -> reads!!.getOrNull(k)?.let { DcSessionReadsPatch(p.reset && first, it, removed(p.removed)) } },
                    pullRequests = patch.pullRequests?.let { p -> prs!!.getOrNull(k)?.let { DcChatPrsPatch(p.reset && first, it, removed(p.removed)) } },
                    digests = patch.digests?.let { p -> digests!!.getOrNull(k)?.let { DcChatDigestsPatch(p.reset && first, it, removed(p.removed)) } },
                    members = patch.members?.let { p -> members!!.getOrNull(k)?.let { DcNamedPatch(p.reset && first, it, removed(p.removed)) } },
                    devices = patch.devices?.let { p -> devices!!.getOrNull(k)?.let { DcNamedPatch(p.reset && first, it, removed(p.removed)) } },
                ),
            )
        }
        return version
    }

    private fun <R> slices(rows: List<R>, size: (R) -> Int): List<List<R>> {
        if (rows.isEmpty()) return listOf(emptyList())
        val out = ArrayList<List<R>>()
        var slice = ArrayList<R>()
        var chars = 0L
        for (row in rows) {
            val n = size(row)
            if (slice.isNotEmpty() && chars + n > CROSSING_CHARS) {
                out += slice
                slice = ArrayList()
                chars = 0L
            }
            slice += row
            chars += n
        }
        out += slice
        return out
    }

    private fun patch(rows: Rows, whole: Boolean): DcSessionIndexPatch {
        val viewerChanged = whole || rows.viewer != viewer
        viewer = rows.viewer
        return DcSessionIndexPatch(
            viewer = if (viewerChanged) DcViewer(rows.viewer) else null,
            sessions = sessions.diff(rows.sessions, whole)?.let { (r, d) -> DcChatSessionsPatch(whole, r, d) },
            links = links.diff(rows.links, whole)?.let { (r, d) -> DcSessionLinksPatch(whole, r, d) },
            issues = issues.diff(linkedIssues(rows), whole)?.let { (r, d) -> DcLinkIssuesPatch(whole, r, d) },
            reads = reads.diff(rows.reads, whole)?.let { (r, d) -> DcSessionReadsPatch(whole, r, d) },
            pullRequests = prs.diff(rows.pullRequests, whole)?.let { (r, d) -> DcChatPrsPatch(whole, r, d) },
            digests = digests.diff(rows.digests, whole)?.let { (r, d) -> DcChatDigestsPatch(whole, r, d) },
            members = members.diff(rows.members.entries.toList(), whole)?.let { (r, d) -> DcNamedPatch(whole, r, d) },
            devices = devices.diff(rows.devices.entries.toList(), whole)?.let { (r, d) -> DcNamedPatch(whole, r, d) },
        )
    }

    /** Only the issues a link names (a title reads nothing else). */
    private fun linkedIssues(rows: Rows): List<SessionTree.Issue> {
        if (rows.links.isEmpty()) return emptyList()
        val linked = rows.links.mapTo(HashSet()) { it.issueId }
        return rows.issues.filter { it.id in linked }
    }

    private var generation = 0L
    private var held: List<Chats.ChatRow> = emptyList()

    /** The Chats list ([Chats.ChatList]) at [nowMs]: only the rows that
     *  differ from the last list cross. */
    @Synchronized
    fun chats(view: Chats.ChatListView, nowMs: Long, utcOffsetMinutes: Int): Chats.ChatList =
        recovering("chats", heldList) { list(view, nowMs, utcOffsetMinutes) }

    /** The last list [chats] answered: the answer while the core fails. */
    private var heldList = Chats.ChatList(emptyList())

    private fun list(view: Chats.ChatListView, nowMs: Long, utcOffsetMinutes: Int): Chats.ChatList? {
        val handle = handle() ?: return null
        val query = DcChatsQuery(
            if (view == Chats.ChatListView.Archived) DcChatListView.ARCHIVED else DcChatListView.LIST,
            nowMs,
            utcOffsetMinutes,
            generation,
        )
        val list = sessionIndexChats(handle, query)
        val previous = held
        var fresh = 0
        val rows = ArrayList<Chats.ChatRow>(list.keep.size)
        for (i in list.keep) rows += if (i >= 0) previous[i] else list.fresh[fresh++].fromDc()
        generation = list.generation
        held = rows
        return Chats.ChatList(rows, list.archived.toInt()).also { heldList = it }
    }

    private var heldBadges = Badges()

    /** The Chats tab's badge and every root's row badge at [nowMs]. */
    @Synchronized
    fun badges(nowMs: Long): Badges = recovering("badges", heldBadges) {
        val b = sessionIndexBadges(handle() ?: return@recovering null, nowMs)
        Badges(b.chats.toBadge(), b.rows.associate { it.sessionId to it.toBadge() }).also { heldBadges = it }
    }

    override fun close() {
        val made = handle.getAndSet(CLOSED)
        if (made > 0) runCatching { sessionIndexDrop(made) }
    }

    private fun DcRowBadge.toBadge() = NavBadges.badge(count.toInt(), attention)

    private fun SessionTree.Session.toDc() = DcChatSession(
        id = id,
        teamId = teamId,
        parentId = parentId,
        rootId = rootId,
        userId = userId,
        status = status,
        busy = busy,
        needsInput = needsInput,
        blocked = blocked?.let { DcBlocked(it.kind, it.resumeSince) },
        title = title,
        deviceId = deviceId,
        agentId = agentId,
        appId = appId,
        createdAt = createdAt,
        updatedAt = updatedAt,
        watching = watching.map { DcWatch(it.id, it.kind, it.subjectId, it.label) },
    )

    private fun DcChatRow.fromDc() = Chats.ChatRow(
        sessionId = sessionId,
        teamId = teamId,
        title = title,
        deviceId = deviceId,
        group = when (group) {
            DcChatsGroupKey.NEEDS_YOU -> SessionTree.ChatsGroupKey.NeedsYou
            DcChatsGroupKey.RUNNING -> SessionTree.ChatsGroupKey.Running
            DcChatsGroupKey.RECENT -> SessionTree.ChatsGroupKey.Recent
        },
        lead = when (lead) {
            DcChatLead.NEEDS_YOU -> Chats.ChatLead.NeedsYou
            DcChatLead.WORKING -> Chats.ChatLead.Working
            DcChatLead.OPEN -> Chats.ChatLead.Open
            DcChatLead.MERGED -> Chats.ChatLead.Merged
            DcChatLead.WAITING -> Chats.ChatLead.Waiting
        },
        // #EXP-2793: a row draws two lines at most; the core's whole
        // preview (a multi-KB agent report) was held once per row.
        preview = Chats.ChatPreview(previewKind.wire(), Chats.rowPreviewText(previewText)),
        activityAt = activityAt,
        time = time,
        unreadCount = unreadCount.toInt(),
        needsYou = needsYou,
        busy = busy,
        word = when (word) {
            null -> null
            DcChatRowWord.STACK -> SessionTree.ChatRowWord.Stack
            DcChatRowWord.READY_TO_MERGE -> SessionTree.ChatRowWord.ReadyToMerge
            DcChatRowWord.MERGED -> SessionTree.ChatRowWord.Merged
            DcChatRowWord.QUESTION -> SessionTree.ChatRowWord.Question
            DcChatRowWord.WALL -> SessionTree.ChatRowWord.Wall
            DcChatRowWord.WAITING -> SessionTree.ChatRowWord.Waiting
        },
        waiting = waiting,
        wallKind = wallKind,
        wallDevice = wallDevice,
        dim = dim,
    )

    private fun DcChatPreviewKind.wire(): String = when (this) {
        DcChatPreviewKind.WORKING -> "working"
        DcChatPreviewKind.QUESTION -> "question"
        DcChatPreviewKind.PLAN -> "plan"
        DcChatPreviewKind.YOU -> "you"
        DcChatPreviewKind.MEMBER -> "member"
        DcChatPreviewKind.AGENT -> "agent"
        DcChatPreviewKind.PICTURE -> "picture"
        DcChatPreviewKind.SURFACE -> "surface"
        DcChatPreviewKind.NEW -> Chats.DIVIDER_KIND_NEW
        DcChatPreviewKind.COMPACT -> Chats.DIVIDER_KIND_COMPACT
        DcChatPreviewKind.EMPTY -> "empty"
        DcChatPreviewKind.LOCKED -> Chats.PREVIEW_KIND_LOCKED
    }

    private companion object {
        /** The most text one table carries per [sync] crossing (#ERR-45). */
        const val CROSSING_CHARS = 64 * 1024L

        const val CLOSED = -1L
        const val TAG = "ChatsIndex"
    }
}
