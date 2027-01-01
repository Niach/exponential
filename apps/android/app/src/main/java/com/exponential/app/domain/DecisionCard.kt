package com.exponential.app.domain

/** #EXP-2293: THE decision card ×4: a waiting plan or question pinned over
 *  the composer, paged (one step per plan page, then Review), folding to the
 *  one-row DockCard. Mirror of packages/domain-contract/src/decision-card.ts;
 *  `fixtures/decision-card.json` (its `$comment` is the spec). */
object DecisionCard {

    object Copy {
        const val NEEDS_YOU = "Needs you"
        const val PLAN = "Plan"
        const val QUESTION = "Question"
        const val SEPARATOR = " · "
        const val COUNTER = "{n} / {m}"
        const val PAGE_N = "Page {n}"
        const val REVIEW = "Review"
        const val NOT_ANSWERED = "Not answered"
        const val NOTES = "Notes for the agent"
        const val NOTES_PLACEHOLDER = "Optional"
        const val BACK = "Back"
        const val NEXT = "Next"
        const val APPROVE = "Approve"
        const val APPROVE_FRESH = "Approve with a fresh context"
        const val REQUEST_CHANGES = "Request changes"
        const val ANSWER = "Send answer"
        const val DISMISS = "Dismiss"
        const val FOLD = "Fold"
        const val OPEN_FULL = "Open full plan"
        /** #EXP-2779: a listed question's way to the chat that asked. */
        const val OPEN_CHAT = "Open chat"
        /** #EXP-2324 ATTACH: the answer fields' paperclip. */
        const val ATTACH = "Attach file or image"
        val COUNTS_PAGES = listOf("page", "pages")
        val COUNTS_QUESTIONS = listOf("question", "questions")
        val COUNTS_PLANS = listOf("plan", "plans")
    }

    object Icons {
        const val FOLD = "ui-chevron-down"
        const val OPEN_FULL = "ui-fullscreen"
        const val ANSWERED = "ui-check"
        const val UNANSWERED = "ui-minus"
        const val APPROVE_MENU = "ui-chevron-down"
        const val ATTACH = "ui-attach"
        /** #EXP-2550: the answer field's glyph (at rest). */
        const val EDIT = "ui-edit"
        const val OPEN_CHAT = "action-chat"
    }

    object Layout {
        const val RADIUS = 12
        const val PADDING = 14
        const val GAP = 12
        const val STATUS_DOT = 6
        const val HEADER_GAP = 6
        const val OPTION_ROW_RADIUS = 8
        val OPTION_ROW_PADDING = listOf(6, 10)
        const val OPTION_GAP = 2
        const val RADIO = 16
        const val RADIO_DOT = 8
        const val PAGE_DOT = 5
        const val PAGE_DOT_CURRENT = 14
        const val PAGE_DOT_GAP = 4
        const val MAX_BODY_FRACTION = 0.5
        const val MAX_TITLE_HEIGHT = 160
        /** #EXP-2550 INLINE ANSWER FIELD: the expanded field's lines and
         *  its expand/collapse animation (ms, ease-out). */
        const val FIELD_MIN_LINES = 3
        const val FIELD_MAX_LINES = 8
        const val FIELD_EXPAND_MS = 180
    }

    object TestIds {
        const val CARD = "decision-card"
        const val STEP = "decision-card-step"
        const val COUNTER = "decision-card-counter"
        const val DOTS = "decision-card-dots"
        const val FOLD = "decision-card-fold"
        const val OPEN_FULL = "decision-card-open-full"
        const val BACK = "decision-card-back"
        const val NEXT = "decision-card-next"
        const val APPROVE = "decision-card-approve"
        const val REQUEST_CHANGES = "decision-card-request-changes"
        const val ANSWER = "decision-card-answer"
        const val DISMISS = "decision-card-dismiss"
        const val NOTES = "decision-card-notes"
        const val REVIEW_ROW = "decision-card-review-row"
        const val OPTION = "decision-card-option"
        const val ATTACH = "decision-card-attach"
        const val ATTACHMENTS = "decision-card-attachments"
        const val ANSWER_FIELD = "decision-card-answer-field"
        const val OPEN_CHAT = "decision-card-open-chat"
        const val COLLECTED = "decision-card-collected"
    }

    enum class Kind(val wire: String) { Plan("plan"), Question("question") }

    /** A page's question as the card reads it (planPages, #EXP-2294). */
    data class PageQuestion(
        val id: String,
        val prompt: String,
        val options: List<SessionTree.SessionChatRow.QuestionChoice> = emptyList(),
        val multi: Boolean = false,
        val custom: Boolean = false,
    )

    /** The fields of a plan page (planPages, #EXP-2294) the card reads. */
    data class Page(
        val title: String? = null,
        val text: String? = null,
        val question: PageQuestion? = null,
        /** The page's picture group (alt = label, src resolved or `upload:`). */
        val pictures: List<PlanPage.Picture> = emptyList(),
        /** #EXP-2374: the page's own genUI view (plan-card.json `pages`),
         *  painted live under its text and pictures, never answered. */
        val surface: CardSurface? = null,
    )

    data class Step(val kind: StepKind, val index: Int, val label: String, val questionId: String?)

    enum class StepKind(val wire: String) { Page("page"), Review("review") }

    data class Footer(val back: Boolean, val secondary: Secondary?, val primary: Primary)

    enum class Secondary(val wire: String) { RequestChanges("requestChanges"), Dismiss("dismiss") }

    enum class Primary(val wire: String) { Next("next"), Approve("approve"), Answer("answer") }

    data class ReviewRow(val questionId: String, val step: Int, val prompt: String, val answer: String?)

    private fun fill(template: String, values: Map<String, Any>): String =
        Regex("""\{(\w+)\}""").replace(template) { values[it.groupValues[1]]?.toString() ?: "" }

    private val ownOrdinal = Regex("""^(\d+)\s*[·.):-]\s+(\S.*)$""", RegexOption.DOT_MATCHES_ALL)

    /** #EXP-2627: a title opening with its own step number (`1 · Idee` on step 1) reads without it. */
    private fun withoutOwnOrdinal(title: String, index: Int): String {
        val match = ownOrdinal.find(title) ?: return title
        return if (match.groupValues[1].toIntOrNull() == index + 1) match.groupValues[2] else title
    }

    /** A step's label: the page's title (without its own ordinal), else its question's prompt, else `Page n`. */
    fun pageLabel(page: Page, index: Int): String {
        page.title?.trim()?.takeIf { it.isNotEmpty() }?.let { return withoutOwnOrdinal(it, index) }
        page.question?.prompt?.trim()?.takeIf { it.isNotEmpty() }?.let { return it }
        return fill(Copy.PAGE_N, mapOf("n" to index + 1))
    }

    fun steps(kind: Kind, pages: List<Page>): List<Step> {
        val steps = pages.mapIndexed { index, page ->
            Step(StepKind.Page, index, pageLabel(page, index), page.question?.id)
        }.toMutableList()
        if (kind == Kind.Plan) steps += Step(StepKind.Review, steps.size, Copy.REVIEW, null)
        return steps
    }

    // ── #EXP-2324 ATTACH: the answer's pictures and files ──────────────────

    /** The Review notes field's key (THE draft's answer text fields). */
    const val NOTES_FIELD = "notes"

    /** A question's free-text (`custom`) field's key. */
    fun customField(questionId: String): String = "custom:$questionId"

    /** The field a drop on [step] lands its markers in: the page question's
     *  free-text row (when `custom`), Review's notes; null = none (the drop
     *  stages without a marker). */
    fun stepField(steps: List<Step>, pages: List<Page>, step: Int): String? {
        val at = steps.getOrNull(step) ?: return null
        if (at.kind == StepKind.Review) return NOTES_FIELD
        val question = pages.getOrNull(at.index)?.question ?: return null
        return if (question.custom) customField(question.id) else null
    }

    /** The strip's X applied to EVERY answer text field of the card
     *  (composer-attachments `drop` per field: an image's markers leave,
     *  higher ones renumber, each caret stays where it was). */
    data class Dropped(val strip: List<ComposerAttachments.Kind>, val fields: Map<String, ComposerAttachments.Placed>)

    fun dropAttachment(
        strip: List<ComposerAttachments.Kind>,
        at: Int,
        fields: Map<String, ComposerAttachments.Placed>,
    ): Dropped {
        if (at !in strip.indices) return Dropped(strip, fields)
        var next = strip
        val out = fields.mapValues { (_, field) ->
            val dropped = ComposerAttachments.drop(strip, at, field.text, field.caret)
            next = dropped.strip
            ComposerAttachments.Placed(dropped.text, dropped.caret)
        }
        return Dropped(if (fields.isEmpty()) strip.filterIndexed { i, _ -> i != at } else next, out)
    }

    /** The decision's `attachmentIds`: images first in strip order, then
     *  files (plan-card.json ANSWER ATTACHMENTS); null = none. */
    fun attachmentIds(strip: List<Pair<ComposerAttachments.Kind, String>>): List<String>? =
        (strip.filter { it.first == ComposerAttachments.Kind.Image } + strip.filter { it.first == ComposerAttachments.Kind.File })
            .map { it.second }
            .takeIf { it.isNotEmpty() }

    private fun counted(n: Int, words: List<String>) = "$n ${if (n == 1) words[0] else words[1]}"

    /** THE `N pages · M questions` line. */
    fun countsLine(pages: List<Page>): String {
        val questions = pages.count { it.question != null }
        val parts = mutableListOf<String>()
        if (pages.size > 1) parts += counted(pages.size, Copy.COUNTS_PAGES)
        if (questions > 0) parts += counted(questions, Copy.COUNTS_QUESTIONS)
        return parts.joinToString(Copy.SEPARATOR)
    }

    private fun clamp(step: Int, steps: Int) = maxOf(0, minOf(step, steps - 1))

    /** The header's `n / m`, null with one step. */
    fun counter(step: Int, steps: Int): String? {
        if (steps <= 1) return null
        return fill(Copy.COUNTER, mapOf("n" to clamp(step, steps) + 1, "m" to steps))
    }

    /** #EXP-2779: in THE Needs you [list] a plan's first step dismisses. */
    fun footer(kind: Kind, step: Int, steps: Int, list: Boolean = false): Footer {
        val at = clamp(step, steps)
        val last = at >= steps - 1
        val listed = if (list && at == 0) Secondary.Dismiss else null
        return when (kind) {
            Kind.Question -> Footer(at > 0, if (last) Secondary.Dismiss else null, if (last) Primary.Answer else Primary.Next)
            Kind.Plan -> Footer(at > 0, if (last) Secondary.RequestChanges else listed, if (last) Primary.Approve else Primary.Next)
        }
    }

    /** Review's rows: every question in page order with its answer. */
    fun reviewRows(pages: List<Page>, answers: Map<String, List<String>>): List<ReviewRow> =
        pages.mapIndexedNotNull { step, page ->
            val question = page.question ?: return@mapIndexedNotNull null
            val labels = answers[question.id].orEmpty().map { it.trim() }.filter { it.isNotEmpty() }
            ReviewRow(question.id, step, question.prompt, if (labels.isEmpty()) null else labels.joinToString(", "))
        }

    /** The card's title: the first page's title, else the first plain line
     *  of the first page with text (#EXP-2296: no stored `plan` markdown). */
    fun planTitle(pages: List<Page>): String =
        pages.firstOrNull()?.title?.trim()?.takeIf { it.isNotEmpty() }
            ?: AskDock.askDockTitle(pages.firstOrNull { !it.text.isNullOrBlank() }?.text.orEmpty())

    /** #EXP-2327: a plan card's title (the card and the plan page heading,
     *  `cardTitleCases`): the card's own title, else [planTitle]. */
    fun planCardTitle(title: String?, pages: List<Page>): String =
        title?.trim()?.takeIf { it.isNotEmpty() } ?: planTitle(pages)

    /** #EXP-2333: the page dots (`dotsCases`): more than one step, and on a
     *  phone never beside a secondary (the header's counter says where). */
    fun footerDots(kind: Kind, step: Int, steps: Int, phone: Boolean): Boolean =
        steps > 1 && !(phone && footer(kind, step, steps).secondary != null)

    /** THE headline (#EXP-2326): open = the whole title wrapped ([lines]
     *  null), a question's prompt as markdown, in its own scroll region capped
     *  at [maxHeight]; folded = one line, plain. */
    data class Headline(val text: String, val lines: Int?, val markdown: Boolean, val maxHeight: Double?)

    /** [title] = [planTitle] for a plan, the question's WHOLE prompt. */
    fun decisionHeadline(kind: Kind, title: String, folded: Boolean): Headline {
        if (folded) return Headline(AskDock.askDockTitle(title).ifEmpty { title.trim() }, 1, false, null)
        return Headline(title.trim(), null, kind == Kind.Question, Layout.MAX_TITLE_HEIGHT.toDouble())
    }

    // ── #EXP-2974 ARRIVALS WHILE READING ──────────────────────────────────

    /** A waiting ask as [decisionArrivals] reads it ([createdAt] = epoch ms). */
    data class ArrivingAsk(val id: String, val createdAt: Long)

    /** [collected] = the asks in the collected row, oldest first; [front] =
     *  the front ask, null = the newest one outside [collected]. */
    data class Arrivals(val collected: List<String>, val front: String?)

    /** What an arriving ask does: opens in front while the feed follows its
     *  tail, joins THE collected row while the reader is off it. [asks] oldest
     *  first; [openedAt] = when this view opened (an older ask was already
     *  waiting); [previous] = every ask id the last pass saw; [editing] = the
     *  open card is being filled in; [open] = the card a link, a push or a
     *  press asks for; [review] = the collected row was pressed. */
    fun decisionArrivals(
        asks: List<ArrivingAsk>,
        openedAt: Long,
        previous: Collection<String>,
        collected: List<String>,
        front: String?,
        following: Boolean,
        editing: Boolean = false,
        open: String? = null,
        review: Boolean = false,
    ): Arrivals {
        val ids = asks.map { it.id }
        val fresh = asks.filter { it.id !in previous && it.id !in collected && it.createdAt >= openedAt }.map { it.id }
        val waiting = ids.filter { it in collected || it in fresh }
        val kept = front?.takeIf { it in ids }
        if (open != null && open in ids) return Arrivals(if (following) emptyList() else waiting - open, open)
        if (review && waiting.isNotEmpty()) return Arrivals(emptyList(), waiting.last())
        if (!following) return Arrivals(waiting, kept)
        if (waiting.isEmpty()) return Arrivals(emptyList(), kept)
        val current = kept ?: ids.lastOrNull { it !in waiting }
        return Arrivals(emptyList(), if (editing && fresh.isEmpty()) current else null)
    }

    data class CollectedRow(val icon: String, val label: String, val title: String)

    /** THE collected row's words ([asks] = kind + title, oldest first), null = no row. */
    fun collectedRow(asks: List<Pair<Kind, String>>): CollectedRow? {
        val (kind, title) = asks.lastOrNull() ?: return null
        val questions = asks.count { it.first == Kind.Question }
        val plans = asks.size - questions
        return CollectedRow(
            icon = if (kind == Kind.Plan) Dock.Icons.PLAN else Dock.Icons.QUESTION,
            label = listOfNotNull(
                if (questions > 0) counted(questions, Copy.COUNTS_QUESTIONS) else null,
                if (plans > 0) counted(plans, Copy.COUNTS_PLANS) else null,
            ).joinToString(Copy.SEPARATOR),
            title = decisionHeadline(kind, title, folded = true).text,
        )
    }

    /** The header caption: `Needs you · Plan` (`· <session>` for a child's ask);
     *  in THE Needs you [list] `Plan · <chat>` (the page says the rest). */
    fun caption(kind: Kind, sessionName: String? = null, list: Boolean = false): String = buildString {
        if (!list) append(Copy.NEEDS_YOU).append(Copy.SEPARATOR)
        append(if (kind == Kind.Plan) Copy.PLAN else Copy.QUESTION)
        sessionName?.takeIf { it.isNotBlank() }?.let { append(Copy.SEPARATOR).append(it) }
    }

    /** A [PlanCard.Page] (planPages, #EXP-2294) as the card reads it. */
    fun page(page: PlanCard.Page): Page = Page(
        title = page.title,
        text = page.text,
        question = page.question?.let { PageQuestion(it.id, it.prompt, it.options, it.multi, it.custom) },
        pictures = page.sources.ifEmpty { page.pictures.map { PlanPage.Picture(it, "${PlanCard.UPLOAD_SCHEME}$it") } },
        surface = page.surface,
    )

    private val H1 = Regex("""^#\s+(.+?)\s*#*\s*$""")

    /** decision-card.json: an untitled FIRST page whose text opens with a
     *  `# ` h1 line takes that h1 as its title and drops the line, with or
     *  without a question (web `decisionPagesOf`, iOS `DecisionCard.pages`;
     *  #EXP-2667: its step is labelled by the heading, never the prompt). */
    fun withoutTitleHeading(pages: List<Page>): List<Page> {
        val first = pages.firstOrNull() ?: return pages
        if (first.title != null) return pages
        val lines = first.text.orEmpty().lines()
        val at = lines.indexOfFirst { it.isNotBlank() }
        if (at < 0) return pages
        val heading = H1.matchEntire(lines[at]) ?: return pages
        val rest = lines.drop(at + 1).joinToString("\n").trim().ifEmpty { null }
        return listOf(first.copy(title = heading.groupValues[1].trim(), text = rest)) + pages.drop(1)
    }

    /** A question card = ONE page holding its question ([PlanCard.pages]). */
    const val QUESTION_ID = PlanCard.PAGE_QUESTION_ID

    fun questionPage(
        question: String,
        options: List<SessionTree.SessionChatRow.QuestionChoice>,
        multi: Boolean,
        custom: Boolean,
    ): Page = Page(question = PageQuestion(QUESTION_ID, question, options, multi, custom))
}
