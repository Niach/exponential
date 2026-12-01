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
        val COUNTS_PAGES = listOf("page", "pages")
        val COUNTS_QUESTIONS = listOf("question", "questions")
    }

    object Icons {
        const val FOLD = "ui-chevron-down"
        const val OPEN_FULL = "ui-fullscreen"
        const val ANSWERED = "ui-check"
        const val UNANSWERED = "ui-minus"
        const val APPROVE_MENU = "ui-chevron-down"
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
        val pictures: List<String> = emptyList(),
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

    /** The header caption: `Needs you · Plan` (`· <session>` for a child's ask). */
    fun caption(kind: Kind, sessionName: String? = null): String = buildString {
        append(Copy.NEEDS_YOU)
        append(Copy.SEPARATOR)
        append(if (kind == Kind.Plan) Copy.PLAN else Copy.QUESTION)
        sessionName?.takeIf { it.isNotBlank() }?.let { append(Copy.SEPARATOR).append(it) }
    }

    // ── #EXP-2294 stand-in: planPages until P1's mirror lands ─────────────
    // A legacy {plan text, questions} card normalizes to: the text split at
    // `## ` headings (each section a page, its heading = the title; a
    // non-blank preamble = a page whose leading `# ` heading is its title),
    // then one page per question. ONE function, swapped for P1's planPages.

    /** THE pages of a plan card (planPages, #EXP-2294): the ONE swap point. */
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
            if (preamble) {
                // The preamble's own `# ` heading names it.
                val lines = text?.lines().orEmpty()
                val head = lines.firstOrNull()?.takeIf { it.startsWith("# ") }
                val rest = if (head != null) lines.drop(1).joinToString("\n").trim().ifEmpty { null } else text
                if (head != null || rest != null) pages += Page(title = head?.removePrefix("# ")?.trim(), text = rest)
            } else {
                pages += Page(title = title, text = text)
            }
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

    /** A question card = ONE page: its first plain line is the prompt (the
     *  card's title), the rest of its markdown the page's text. */
    const val QUESTION_ID = "question"

    fun questionPage(
        question: String,
        options: List<SessionTree.SessionChatRow.QuestionChoice>,
        multi: Boolean,
        custom: Boolean,
    ): Page {
        val prompt = AskDock.askDockTitle(question)
        val lines = question.trim().lines()
        val first = lines.indexOfFirst { it.isNotBlank() }
        val rest = if (first < 0) null else lines.drop(first + 1).joinToString("\n").trim().ifEmpty { null }
        return Page(text = rest, question = PageQuestion(QUESTION_ID, prompt.ifEmpty { question.trim() }, options, multi, custom))
    }
}
