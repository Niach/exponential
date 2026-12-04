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
        /** #EXP-2324 ATTACH: the answer fields' paperclip. */
        const val ATTACH = "Attach file or image"
        /** #EXP-2382 ANSWER MODE: the composer's chip, its X, its field. */
        const val ANSWERING = "Answering: {label}"
        const val LEAVE_ANSWER = "Stop answering"
        const val ANSWER_PLACEHOLDER = "Type your answer"
        /** The compact card's line (under `answerMinBody`). */
        const val PICKED = "Picked: {labels}"
        val COUNTS_PAGES = listOf("page", "pages")
        val COUNTS_QUESTIONS = listOf("question", "questions")
    }

    object Icons {
        const val FOLD = "ui-chevron-down"
        const val OPEN_FULL = "ui-fullscreen"
        const val ANSWERED = "ui-check"
        const val UNANSWERED = "ui-minus"
        const val APPROVE_MENU = "ui-chevron-down"
        const val ATTACH = "ui-attach"
        /** #EXP-2382: the answer rows' and the answering chip's glyph. */
        const val ANSWER_FIELD = "ui-edit"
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
        /** #EXP-2382: under this much body (dp) while answering, the card
         *  shows its header + the picked line only. */
        const val ANSWER_MIN_BODY = 96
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
        const val ANSWERING = "decision-card-answering"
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

    /** A step's label: the page's title, else its question's prompt, else `Page n`. */
    fun pageLabel(page: Page, index: Int): String {
        page.title?.trim()?.takeIf { it.isNotEmpty() }?.let { return it }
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

    // ── #EXP-2382 ANSWER MODE: the answer is typed in THE composer ────────

    /** What THE composer's send does while it types [field] of a [kind] card:
     *  a question = Send answer; a plan question = keep the text, leave and
     *  go Next; Review notes = keep the text and leave. */
    enum class AnswerSend { Answer, Next, Leave }

    fun answerSend(kind: Kind, field: String): AnswerSend = when {
        kind == Kind.Question -> AnswerSend.Answer
        field == NOTES_FIELD -> AnswerSend.Leave
        else -> AnswerSend.Next
    }

    /** The step whose field [field] is (a custom row's page; notes = Review). */
    fun fieldStep(steps: List<Step>, field: String): Int? =
        steps.indexOfFirst { stepFieldKey(it) == field }.takeIf { it >= 0 }

    private fun stepFieldKey(step: Step): String? = when {
        step.kind == StepKind.Review -> NOTES_FIELD
        step.questionId != null -> customField(step.questionId)
        else -> null
    }

    /** The chip's label: the field's question prompt, else the card title
     *  (its first line; the chip truncates). */
    fun answeringLabel(pages: List<Page>, title: String, field: String): String {
        val prompt = pages.mapNotNull { it.question }
            .firstOrNull { customField(it.id) == field }
            ?.prompt?.trim()?.takeIf { it.isNotEmpty() }
        val text = prompt ?: title
        return AskDock.askDockTitle(text).ifEmpty { text.lines().firstOrNull { it.isNotBlank() }?.trim().orEmpty() }
    }

    /** THE answering chip (`copy.answering`). */
    fun answeringChip(label: String): String = fill(Copy.ANSWERING, mapOf("label" to label))

    /** The compact card's line: `Picked: a, b`, else `Not answered`. */
    fun pickedLine(labels: List<String>): String {
        val shown = labels.map { it.trim() }.filter { it.isNotEmpty() }
        return if (shown.isEmpty()) Copy.NOT_ANSWERED else fill(Copy.PICKED, mapOf("labels" to shown.joinToString(", ")))
    }

    /** Answering, the body's room (dp) under `answerMinBody` = compact. */
    fun answerCompact(bodyRoom: Double): Boolean = bodyRoom < Layout.ANSWER_MIN_BODY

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

    fun footer(kind: Kind, step: Int, steps: Int): Footer {
        val at = clamp(step, steps)
        val last = at >= steps - 1
        return when (kind) {
            Kind.Question -> Footer(at > 0, if (last) Secondary.Dismiss else null, if (last) Primary.Answer else Primary.Next)
            Kind.Plan -> Footer(at > 0, if (last) Secondary.RequestChanges else null, if (last) Primary.Approve else Primary.Next)
        }
    }

    /** Review's rows: every question in page order with its answer. */
    fun reviewRows(pages: List<Page>, answers: Map<String, List<String>>): List<ReviewRow> =
        pages.mapIndexedNotNull { step, page ->
            val question = page.question ?: return@mapIndexedNotNull null
            val labels = answers[question.id].orEmpty().map { it.trim() }.filter { it.isNotEmpty() }
            ReviewRow(question.id, step, question.prompt, if (labels.isEmpty()) null else labels.joinToString(", "))
        }

    /** The card's title: the first page's title, else the plan's first plain line. */
    fun planTitle(pages: List<Page>, plan: String): String =
        pages.firstOrNull()?.title?.trim()?.takeIf { it.isNotEmpty() } ?: AskDock.askDockTitle(plan)

    /** #EXP-2327: a plan card's title (the card and the plan page heading,
     *  `cardTitleCases`): the card's own title, else the plan's first plain
     *  line, else [planTitle]. */
    fun planCardTitle(title: String?, pages: List<Page>, plan: String): String =
        title?.trim()?.takeIf { it.isNotEmpty() }
            ?: AskDock.askDockTitle(plan).takeIf { it.isNotEmpty() }
            ?: planTitle(pages, plan)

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

    /** The header caption: `Needs you · Plan` (`· <session>` for a child's ask). */
    fun caption(kind: Kind, sessionName: String? = null): String = buildString {
        append(Copy.NEEDS_YOU)
        append(Copy.SEPARATOR)
        append(if (kind == Kind.Plan) Copy.PLAN else Copy.QUESTION)
        sessionName?.takeIf { it.isNotBlank() }?.let { append(Copy.SEPARATOR).append(it) }
    }

    // ── #EXP-2294 stand-in: planPages until P1's mirror lands ─────────────
    // A row built by hand (no card) pages like [PlanCard.pages]' legacy rule:
    // the text split at `## ` headings (each section a page, its heading =
    // the title; a non-blank preamble = an untitled page), then one page per
    // question.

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
     *  `# ` h1 line takes that h1 as its title and drops the line. */
    fun withoutTitleHeading(pages: List<Page>): List<Page> {
        val first = pages.firstOrNull() ?: return pages
        if (first.title != null || first.question != null) return pages
        val lines = first.text.orEmpty().lines()
        val at = lines.indexOfFirst { it.isNotBlank() }
        if (at < 0) return pages
        val heading = H1.matchEntire(lines[at]) ?: return pages
        val rest = lines.drop(at + 1).joinToString("\n").trim().ifEmpty { null }
        return listOf(first.copy(title = heading.groupValues[1].trim(), text = rest)) + pages.drop(1)
    }

    /** needs-you.json HOST rule: a plan row's meta from a digest's
     *  `pageCount` / `questionCount` ([pageCount] null = a legacy card: the
     *  questions part alone). */
    fun countsLine(pageCount: Int?, questionCount: Int): String {
        if (pageCount == null) return if (questionCount > 0) counted(questionCount, Copy.COUNTS_QUESTIONS) else ""
        val asked = minOf(questionCount, pageCount)
        return countsLine(List(pageCount) { index -> Page(question = if (index < asked) PageQuestion("q$index", "") else null) })
    }

    /** A row built by hand (no card): the legacy rule (#EXP-2294's fallback). */
    fun planPages(plan: String, questions: List<SessionTree.SessionChatRow.PlanQuestion>): List<Page> =
        legacyPlanPages(plan, questions)

    fun legacyPlanPages(plan: String, questions: List<SessionTree.SessionChatRow.PlanQuestion>): List<Page> {
        val pages = mutableListOf<Page>()
        var title: String? = null
        val body = StringBuilder()
        var fenced = false
        var preamble = true
        fun flush() {
            val text = body.toString().trim().ifEmpty { null }
            if (!preamble || text != null) pages += Page(title = title, text = text)
            body.clear()
        }
        for (line in plan.lines()) {
            if (line.trimStart().startsWith("```")) fenced = !fenced
            if (!fenced && line.startsWith("## ")) {
                flush()
                preamble = false
                title = line.removePrefix("## ").trim()
                continue
            }
            body.append(line).append('\n')
        }
        flush()
        questions.forEach { q ->
            pages += Page(question = PageQuestion(q.id, q.prompt, q.options, q.multi, q.custom))
        }
        return pages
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
