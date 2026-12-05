package com.exponential.app.domain

import at.exponential.domain.ffi.DcChatQueueCandidate
import at.exponential.domain.ffi.DcChatQueueProbe
import at.exponential.domain.ffi.DcChildQueueState
import at.exponential.domain.ffi.DcChildStream
import at.exponential.domain.ffi.DcChildStreamPhase
import at.exponential.domain.ffi.DcDockCard
import at.exponential.domain.ffi.DcDockEntry
import at.exponential.domain.ffi.DcDockKind
import at.exponential.domain.ffi.DcDockKindCard
import at.exponential.domain.ffi.DcDockMode
import at.exponential.domain.ffi.DcDockQueue
import at.exponential.domain.ffi.DcDockQueueItem
import at.exponential.domain.ffi.DcDockSource
import at.exponential.domain.ffi.DcDockStrip
import at.exponential.domain.ffi.DcDockSuggestionsRow
import at.exponential.domain.ffi.DcDockTint
import at.exponential.domain.ffi.dockAutoOpen as dcDockAutoOpen
import at.exponential.domain.ffi.dockChatDockQueue
import at.exponential.domain.ffi.dockChatQueueChildState
import at.exponential.domain.ffi.dockChatQueueProbe
import at.exponential.domain.ffi.dockLayout
import at.exponential.domain.ffi.dockRows as dcDockRows
import at.exponential.domain.ffi.dockSpec
import at.exponential.domain.ffi.dockSuggestionSources

/**
 * N-12: THE Dock ×4 (fixtures/dock.json): the floating band over the
 * transcript's bottom edge holding the DockCards (a waiting plan or question,
 * THE Queue, the queued messages, a status banner) above THE composer. Several
 * cards pile like the toasts ([ToastStack.stackLayout] with [STACK]); a tap
 * opens a card's bottom sheet. The Compose half lives in `ui/components/Dock.kt`.
 * #EXP-2493 (P5a of #EXP-2408): a thin wrapper over the Rust domain core
 * (`domain-ffi`'s `dock_*`, which replay the fixture); this file only maps the
 * app's types to the binding's `Dc…` records and back.
 */
object Dock {

    private val spec by lazy { dockSpec() }

    object Copy {
        val CLOSE: String get() = spec.close
        /** #NEW-49: the `watches` card's label and its sheet rows' cancel. */
        val WATCHES: String get() = spec.watches
        val CANCEL_WATCH: String get() = spec.cancelWatch
    }

    /** Icon CONCEPT names (icons.json). */
    object Icons {
        val PLAN: String get() = spec.iconPlan
        val QUESTION: String get() = spec.iconQuestion
        val TASKS: String get() = spec.iconTasks
        val QUEUED: String get() = spec.iconQueued
        val OPEN: String get() = spec.iconOpen
        val CLOSE: String get() = spec.iconClose
        val SUGGESTIONS: String get() = spec.iconSuggestions
        val WATCHES: String get() = spec.iconWatches
    }

    object TestIds {
        val DOCK: String get() = spec.testIdDock
        val PILE: String get() = spec.testIdPile
        val CARD: String get() = spec.testIdCard
        val SHEET: String get() = spec.testIdSheet
        val SHEET_BODY: String get() = spec.testIdSheetBody
        val SHEET_FOOTER: String get() = spec.testIdSheetFooter
        val CLOSE: String get() = spec.testIdClose
        /** #NEW-49: the watches sheet's list (no fixture key). */
        const val WATCHES = "dock-watches"
    }

    /** The pile's numbers (`stack`): the toast's peek/scale/visible, its own gap. */
    val STACK: StackConstants by lazy {
        StackConstants(peek = spec.stackPeek, scaleStep = spec.stackScaleStep, visible = spec.stackVisible.toInt(), gap = spec.stackGap)
    }

    /** The sheet (`sheet`): this top radius (dp). */
    val SHEET_RADIUS: Int get() = spec.sheetRadius.toInt()

    enum class Kind(val wire: String) {
        Plan("plan"), Question("question"), Tasks("tasks"), Queued("queued"), Watches("watches"), Suggestions("suggestions"), Banner("banner");

        val isAsk: Boolean get() = this == Plan || this == Question
    }

    enum class Tint(val wire: String) { Plan("plan"), Question("question"), Muted("muted"), Warning("warning") }

    /** `autoOpenGraceMs`: how long after a host's data loads its cards still
     *  count as already waiting (auto-open seeds over it). */
    val AUTO_OPEN_GRACE_MS: Long get() = spec.autoOpenGraceMs

    sealed interface Source {
        data class Ask(
            val id: String,
            val kind: AskDock.Kind,
            /** The plan, or the question (markdown). */
            val text: String,
            /** The asking session's name in a chat; null in the session view. */
            val sessionName: String?,
            /** How many questions a plan asks (a question: 0). */
            val questions: Int,
            /** The asks' order, oldest first. */
            val createdAt: Long,
        ) : Source

        /** THE Queue (task-queue.json `taskQueue`), or null when nothing is to do.
         *  [sessionName] = #EXP-1545: a chat's Live child carrying the card. */
        data class Tasks(val queue: TaskQueue?, val sessionName: String? = null) : Source

        data class Queued(val messages: List<QueuedMessage>) : Source

        /** #NEW-49: what the session waits on (`sessions.watching`).
         *  #EXP-2443: [strip] = waits.json `waitsView(...).strip`. */
        data class Watches(val watches: List<Watch>, val strip: Waits.Strip? = null) : Source

        /** EXP-1323's suggested-tasks row while any item is open. */
        data class Suggestions(
            val id: String,
            val label: String,
            val caption: String?,
            val title: String,
            val open: Int,
        ) : Source

        data class Banner(
            val id: String,
            /** Concept icon. */
            val icon: String,
            val label: String,
            val text: String,
            /** `muted` | `warning`. */
            val tone: Tint,
            /** The banner's one button word, else null. */
            val action: String?,
        ) : Source
    }

    data class QueuedMessage(val id: String, val text: String)

    /** #NEW-49: one cancellable watch ([SessionWatching.Watch] id + label). */
    data class Watch(val id: String, val label: String)

    data class Row(
        val id: String,
        val kind: Kind,
        val tint: Tint,
        /** Concept icon. */
        val icon: String,
        val label: String,
        val caption: String?,
        val meta: String?,
        val title: String,
        /** A tap opens the sheet. */
        val expandable: Boolean,
        /** A banner's button word, else null. */
        val action: String?,
    )

    enum class Mode(val wire: String) { None("none"), Single("single"), Pile("pile"), Fanned("fanned") }

    data class View(
        val mode: Mode,
        /** Top to bottom; the front card is the LAST. */
        val rows: List<Row>,
        val frontId: String?,
        /** The open sheet's card, when that card exists and is expandable. */
        val openId: String?,
        /** How many piled cards stay out of sight (beyond `stack.visible`). */
        val hidden: Int,
    )

    private fun tint(tint: Tint): DcDockTint = when (tint) {
        Tint.Plan -> DcDockTint.PLAN
        Tint.Question -> DcDockTint.QUESTION
        Tint.Muted -> DcDockTint.MUTED
        Tint.Warning -> DcDockTint.WARNING
    }

    private fun tint(tint: DcDockTint): Tint = when (tint) {
        DcDockTint.PLAN -> Tint.Plan
        DcDockTint.QUESTION -> Tint.Question
        DcDockTint.MUTED -> Tint.Muted
        DcDockTint.WARNING -> Tint.Warning
    }

    private fun kind(kind: Kind): DcDockKind = when (kind) {
        Kind.Plan -> DcDockKind.PLAN
        Kind.Question -> DcDockKind.QUESTION
        Kind.Tasks -> DcDockKind.TASKS
        Kind.Queued -> DcDockKind.QUEUED
        Kind.Watches -> DcDockKind.WATCHES
        Kind.Suggestions -> DcDockKind.SUGGESTIONS
        Kind.Banner -> DcDockKind.BANNER
    }

    private fun kind(kind: DcDockKind): Kind = when (kind) {
        DcDockKind.PLAN -> Kind.Plan
        DcDockKind.QUESTION -> Kind.Question
        DcDockKind.TASKS -> Kind.Tasks
        DcDockKind.QUEUED -> Kind.Queued
        DcDockKind.WATCHES -> Kind.Watches
        DcDockKind.SUGGESTIONS -> Kind.Suggestions
        DcDockKind.BANNER -> Kind.Banner
    }

    private fun source(source: Source): DcDockSource = when (source) {
        is Source.Ask -> DcDockSource.Ask(
            source.id,
            source.kind == AskDock.Kind.Plan,
            source.text,
            source.sessionName,
            source.questions.toLong(),
            source.createdAt,
        )
        is Source.Tasks -> DcDockSource.Tasks(
            source.queue?.let { queue ->
                DcDockQueue(
                    queue.todo.title,
                    queue.todo.items.map { DcDockQueueItem(it.label, it.description) },
                    queue.completed?.title,
                )
            },
            source.sessionName,
        )
        is Source.Queued -> DcDockSource.Queued(source.messages.map { DcDockEntry(it.id, it.text) })
        is Source.Watches -> DcDockSource.Watches(
            source.watches.map { DcDockEntry(it.id, it.label) },
            source.strip?.let { DcDockStrip(it.caption, it.title, it.meta) },
        )
        is Source.Suggestions -> DcDockSource.Suggestions(source.id, source.label, source.caption, source.title, source.open.toLong())
        is Source.Banner -> DcDockSource.Banner(source.id, source.icon, source.label, source.text, tint(source.tone), source.action)
    }

    /** The cards in the Dock's order (queued, tasks, watches, suggestions,
     *  banners, then the asks oldest first, ties by id). */
    private val rowMemo = DomainMemo<List<Source>, List<Row>>()
    private val layouts = DomainMemo<Triple<List<DcDockCard>, Boolean, String?>, at.exponential.domain.ffi.DcDockLayout>()
    private val autoOpens = DomainMemo<Pair<List<String>, List<DcDockKindCard>>, String?>()

    fun dockRows(sources: List<Source>): List<Row> = rowMemo.get(sources) { list ->
        dcDockRows(list.map(::source)).map {
            Row(it.id, kind(it.kind), tint(it.tint), it.icon, it.label, it.caption, it.meta, it.title, it.expandable, it.action)
        }
    }

    /** The band: the pile (or the fan while [expanded]), the front card, the
     *  open sheet. Only the cards' ids cross. */
    fun dock(rows: List<Row>, expanded: Boolean, openId: String?): View {
        val layout = layouts.get(Triple(rows.map { DcDockCard(it.id, it.expandable) }, expanded, openId)) { (cards, fan, open) ->
            dockLayout(cards, fan, open)
        }
        val mode = when (layout.mode) {
            DcDockMode.NONE -> Mode.None
            DcDockMode.SINGLE -> Mode.Single
            DcDockMode.PILE -> Mode.Pile
            DcDockMode.FANNED -> Mode.Fanned
        }
        return View(mode, rows, layout.frontId, layout.openId, layout.hidden.toInt())
    }

    /** The ask (plan or question) that just arrived, front-most first, else
     *  null. [previous] = every card id seen before this frame. */
    fun dockAutoOpen(previous: Collection<String>, rows: List<Pair<String, Kind>>): String? =
        autoOpens.get(previous.toList() to rows.map { (id, kind) -> DcDockKindCard(id, kind(kind)) }) { (seen, cards) -> dcDockAutoOpen(seen, cards) }

    /** One suggestions row as [suggestionSources] reads it: [items] are (state, title). */
    data class SuggestionRow(val id: String, val header: String, val items: List<Pair<String, String>>)

    /** EXP-1323's suggested-tasks rows with any OPEN item, as Dock sources. */
    fun suggestionSources(rows: List<SuggestionRow>): List<Source.Suggestions> =
        dockSuggestionSources(rows.map { row -> DcDockSuggestionsRow(row.id, row.header, row.items.map { DcDockEntry(it.first, it.second) }) })
            .filterIsInstance<DcDockSource.Suggestions>()
            .map { Source.Suggestions(it.id, it.label, it.caption, it.title, it.open.toInt()) }

    /** #EXP-1545: a session of a chat's tree that may carry the Dock's ONE
     *  `tasks` card. */
    data class ChatQueueCandidate(
        val sessionId: String,
        val name: String,
        val root: Boolean,
        val ended: Boolean,
        val activeAt: Long?,
        val open: Boolean,
    )

    /** The session whose Queue the chat's Dock shows ([sessionName] null for the root). */
    data class ChatDockQueue(val sessionId: String, val sessionName: String?)

    /** dock.json `probeDeadlineMs` / `closedQueueTtlMs` (#EXP-1678). */
    val PROBE_DEADLINE_MS: Long get() = spec.probeDeadlineMs
    val CLOSED_QUEUE_TTL_MS: Long get() = spec.closedQueueTtlMs

    /** #EXP-1678 (ONE CHILD STREAM): what a chat knows of one Live child's Queue. */
    enum class ChildQueueState(val wire: String) { Open("open"), Closed("closed"), Unknown("unknown") }

    data class ChatQueueProbe(val sessionId: String, val activeAt: Long?, val state: ChildQueueState)

    /** A held child stream as the probe reads it. */
    data class ChildStream(val phase: Phase, val replayed: Boolean, val attachedMs: Long) {
        enum class Phase(val wire: String) { Connecting("connecting"), Live("live"), Starting("starting"), Closed("closed"), Ended("ended") }
    }

    private fun state(state: ChildQueueState): DcChildQueueState = when (state) {
        ChildQueueState.Open -> DcChildQueueState.OPEN
        ChildQueueState.Closed -> DcChildQueueState.CLOSED
        ChildQueueState.Unknown -> DcChildQueueState.UNKNOWN
    }

    /** #EXP-1678: the ONE Live child a chat holds a stream on. */
    fun chatQueueProbe(rootOpen: Boolean, children: List<ChatQueueProbe>): String? =
        dockChatQueueProbe(rootOpen, children.map { DcChatQueueProbe(it.sessionId, it.activeAt, state(it.state)) })

    /** #EXP-1678 (`childStateCases`): one Live child's state for [chatQueueProbe]. */
    fun chatQueueChildState(open: Boolean, remembered: Boolean, stream: ChildStream?): ChildQueueState {
        val phase = when (stream?.phase) {
            null -> null
            ChildStream.Phase.Connecting -> DcChildStreamPhase.CONNECTING
            ChildStream.Phase.Live -> DcChildStreamPhase.LIVE
            ChildStream.Phase.Starting -> DcChildStreamPhase.STARTING
            ChildStream.Phase.Closed -> DcChildStreamPhase.CLOSED
            ChildStream.Phase.Ended -> DcChildStreamPhase.ENDED
        }
        val dc = stream?.let { DcChildStream(phase!!, it.replayed, it.attachedMs) }
        return when (dockChatQueueChildState(open, remembered, dc)) {
            DcChildQueueState.OPEN -> ChildQueueState.Open
            DcChildQueueState.CLOSED -> ChildQueueState.Closed
            DcChildQueueState.UNKNOWN -> ChildQueueState.Unknown
        }
    }

    /** #EXP-1545: whose Queue the chat's Dock shows. */
    fun chatDockQueue(candidates: List<ChatQueueCandidate>): ChatDockQueue? =
        dockChatDockQueue(candidates.map { DcChatQueueCandidate(it.sessionId, it.name, it.root, it.ended, it.activeAt, it.open) })
            ?.let { ChatDockQueue(it.sessionId, it.sessionName) }
}
