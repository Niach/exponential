package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/** EXP-1280: the surface an agent authored: an Exponential UI core NestedNode
 *  ([root]) + its data model ([data]). */
data class CardSurface(val root: JsonObject, val data: JsonObject?, val version: String? = null) {
    /** plan-card.json `surfaceReadableCases`: only A2UI `"1.0"` paints; any
     *  other card shows THE inline marker (`ChatExpress.Copy.BLOCK_FAILED`) in
     *  its surface's place. */
    val readable: Boolean get() = version == "1.0"
}

/**
 * EXP-1280 custom plan mode: THE plan / question card's behaviour ×4 — the
 * Android mirror of `packages/domain-contract/src/plan-card.ts` (desktop
 * `domain::plan_card`, iOS ExpCore `PlanCard.swift`). The render rules live
 * in fixtures/plan-card.json's `$comment`; `PlanCardTest` replays
 * `answerIssueCases`, `pictureForCases`, `optionRowsCases` and proves the
 * copy / tiles / test ids / stepper below equal the fixture's.
 */
object PlanCard {

    object Copy {
        const val ANSWERS = "Answers"
        const val FEEDBACK = "Feedback"
        const val CHOOSE_ONE = "Choose one"
        const val CHOOSE_ANY = "Choose any"
        const val CUSTOM = "Other…"
        const val SURFACE = "Preview"
        const val ANSWER = "Answer"
        const val ANSWERED = "Answered"
        const val ANSWERING = "Answering…"
        const val FEEDBACK_LINE = "Feedback: {feedback}"
        const val SPECIMEN_PENDING = "A plan waiting on you: pictures, a surface, two questions"
        const val SPECIMEN_ANSWERED = "A question answered with several picks"
        const val SPECIMEN_APPROVED = "An approved plan"
        /** #EXP-1561: the dismissed question and plan lines. */
        const val SPECIMEN_DISMISSED = "A question and a plan dismissed"
        const val ISSUE_DECISION = "Pick a decision"
        const val ISSUE_MISSING = "Answer every question to approve"
        const val ISSUE_MULTI = "This question takes one answer"
        const val ISSUE_UNKNOWN = "Pick one of the options"
        const val STEP_LABEL = "Question {n} of {m}"
        const val BACK = "Back"
        const val NEXT = "Next"
        const val DECIDE = "Your decision"
        const val CANCEL = "Cancel"
        /** #EXP-2324: the server's refusal of more than the caps. */
        const val ANSWER_ATTACHMENTS_LIMIT = "Attach at most four pictures and four files"
        /** #EXP-2331: the notice older clients read after a genui page. */
        const val GENUI_FALLBACK = "_Update Exponential to see this page's live draft._"
        const val GENUI_DRAFT = "Draft"
        const val GENUI_DRAFT_WITH = "Draft · {name} v{version}"

        /** The answered card's ONE feedback line. */
        fun feedbackLine(text: String): String = FEEDBACK_LINE.replace("{feedback}", text)
    }

    object TestIds {
        const val CARD = "plan-card"
        const val QUESTION = "plan-card-question"
        const val OPTION = "plan-card-option"
        const val TILE = "plan-card-tile"
        const val CUSTOM = "plan-card-custom"
        const val SURFACE = "plan-card-surface"
        const val FEEDBACK = "plan-card-feedback"
        const val ISSUE = "plan-card-issue"
        const val STEP = "plan-card-step"
        const val STEP_BACK = "plan-card-step-back"
        const val STEP_NEXT = "plan-card-step-next"
        const val DECISION = "plan-card-decision"
        /** #EXP-2331: a genui page's draft frame. */
        const val GENUI = "plan-card-genui"
    }

    /** NEW-6 (N-1): the question stepper (fixture `stepper`; dp). */
    object Stepper {
        const val MIN_QUESTIONS = 2
        const val BUTTON_GAP = 8
    }

    /** NEW-6 (N-1): whether a card shows its questions one at a time: a
     *  PENDING plan (no decision yet) with [Stepper.MIN_QUESTIONS] or more
     *  questions. A question card, a decided plan and a plan with fewer
     *  questions never do (web `stepperApplies`). */
    fun stepperApplies(isPlan: Boolean, decision: String?, questionCount: Int): Boolean {
        if (!isPlan) return false
        if (decision == "approved" || decision == "rejected") return false
        return questionCount >= Stepper.MIN_QUESTIONS
    }

    /** The step line `copy.stepLabel`: [step] 1-based of [count]. */
    fun stepLabel(step: Int, count: Int): String =
        Copy.STEP_LABEL.replace("{n}", step.toString()).replace("{m}", count.toString())

    /** The tile geometry (dp; [PICTURE_ASPECT] = width / height). */
    object Tiles {
        const val COLUMNS = 2
        const val PHONE_COLUMNS = 2
        const val GAP = 8
        const val PICTURE_ASPECT = 1.6f
        const val RADIUS = 10
        const val SELECTED_RING = 2
        const val PADDING = 8
        const val PICTURE_RADIUS = 6
        const val STROKE = 1
        const val PLACEHOLDER_GLYPH = 20
        const val LABEL_GAP = 4
        const val INERT_OPACITY = 0.5f
    }

    /** The rest of the card's ONE look (dp; fixture `card`). */
    object Look {
        const val PICTURE_RADIUS = 12
        const val PICTURE_STROKE = 1
        const val SURFACE_RADIUS = 12
        const val SURFACE_PADDING = 12
        const val SURFACE_LABEL_GAP = 6
        const val BLOCK_GAP = 12
        const val BLOCK_INNER_GAP = 2
        const val OPTIONS_GAP = 6
        const val ROW_MIN_HEIGHT = 32
        const val ROW_RADIUS = 10
        const val FIELD_MIN_HEIGHT = 36
        const val INERT_OPACITY = 0.5f
        const val LIST_INDENT = 24
        const val HEADING_SCALE = 1.2f
    }

    const val UPLOAD_SCHEME = "upload:"

    /** #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): one picture or file an
     *  answer carries, server-stamped in the card (`image` = an inline image
     *  type, [name] = the stored filename). */
    data class AnswerAttachment(val id: String, val name: String, val image: Boolean)

    /** #EXP-2324 `answerAttachmentsCaps` = composer-attachments.json's. */
    object AnswerAttachmentCaps {
        const val IMAGES = ComposerAttachments.MAX_IMAGES
        const val FILES = ComposerAttachments.MAX_FILES
    }

    /** #EXP-2324: the line templates of the answer's attachment block. */
    const val ATTACHMENT_IMAGE_LINE = "![image](/api/attachments/{id})"
    const val ATTACHMENT_FILE_LINE = "[{name}](/api/attachments/{id})"

    /** #EXP-2324: a card's `answerAttachments` in a tolerant read, stored
     *  order (an entry without a string id is skipped). */
    fun answerAttachments(card: JsonObject?): List<AnswerAttachment> =
        (card?.get("answerAttachments") as? JsonArray).orEmpty().mapNotNull { raw ->
            val entry = raw as? JsonObject ?: return@mapNotNull null
            val id = (entry["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
                ?: return@mapNotNull null
            AnswerAttachment(
                id = id,
                name = (entry["name"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty(),
                image = (entry["image"] as? JsonPrimitive)?.takeIf { !it.isString }?.content == "true",
            )
        }

    /** #EXP-2324 (TS `answerAttachmentBlock`): the steered message's block
     *  of an answer: every image (in order), then every file (`]` and `\`
     *  escaped in its name), one per line; "" for none. */
    fun answerAttachmentBlock(attachments: List<AnswerAttachment>): String {
        val images = attachments.filter { it.image }.map { ATTACHMENT_IMAGE_LINE.replace("{id}", it.id) }
        val files = attachments.filter { !it.image }.map { a ->
            val name = a.name.replace(Regex("""[\\\]]""")) { "\\" + it.value }
            ATTACHMENT_FILE_LINE.replace("{id}", a.id).replace("{name}", name)
        }
        return (images + files).joinToString("\n")
    }

    /** #EXP-2324: plan-card.json `answerText`, the steered message an answer becomes. */
    object AnswerText {
        const val APPROVED = "Plan approved. Go ahead."
        const val APPROVED_FRESH = "Plan approved. Implement the following plan:\n\n{plan}"
        const val REJECTED = "Plan not approved. Keep planning."
        const val ANSWERS = "Answers:"
        const val ANSWER_LINE = "- {prompt}: {answer}"
        const val FEEDBACK = "Feedback: {feedback}"
        const val SURFACE_DATA = "Form data: {json}"
        const val QUESTION = "Answer to \"{question}\": {answer}"
        const val JOINER = ", "
        const val DISMISSED_QUESTION = "Dismissed: \"{question}\" no longer needs an answer. Don't wait for it; carry on."
        const val DISMISSED_PLAN = "Plan dismissed: it no longer needs a decision. Don't wait for it; carry on."
    }

    /** Compact JSON with sorted keys (TS `stableJson`). */
    private fun stableJson(value: JsonElement): String = when (value) {
        is JsonObject -> value.keys.sorted().joinToString(",", "{", "}") {
            JsonPrimitive(it).toString() + ":" + stableJson(value.getValue(it))
        }
        is JsonArray -> value.joinToString(",", "[", "]") { stableJson(it) }
        else -> value.toString()
    }

    /** #EXP-2324: the answer as the steered message (TS `answerText`, desktop
     *  `domain::plan_card::answer_text`, iOS `PlanCard.answerText`) over the
     *  answered card's JSON; replayed against `answerTextCases`. */
    fun answerText(card: JsonObject): String {
        fun str(key: String): String = (card[key] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
        fun isTrue(key: String): Boolean = (card[key] as? JsonPrimitive)?.let { !it.isString && it.content == "true" } == true
        fun strings(raw: JsonElement?): List<String> =
            (raw as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
        val t = AnswerText
        val isPlan = str("kind") == "plan"
        if (isTrue("dismissed") || (isPlan && str("decision") == "dismissed")) {
            return if (isPlan) t.DISMISSED_PLAN else t.DISMISSED_QUESTION.replace("{question}", str("question"))
        }
        val parts = mutableListOf<String>()
        if (isPlan) {
            parts += if (str("decision") == "approved") {
                if (isTrue("fresh")) t.APPROVED_FRESH.replace("{plan}", str("plan")) else t.APPROVED
            } else {
                t.REJECTED
            }
            val answers = card["answers"] as? JsonObject
            val lines = (card["questions"] as? JsonArray).orEmpty().mapNotNull { raw ->
                val question = raw as? JsonObject ?: return@mapNotNull null
                val id = (question["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return@mapNotNull null
                val picked = strings(answers?.get(id)).takeIf { it.isNotEmpty() } ?: return@mapNotNull null
                val prompt = (question["prompt"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
                t.ANSWER_LINE.replace("{prompt}", prompt).replace("{answer}", picked.joinToString(t.JOINER))
            }
            if (lines.isNotEmpty()) parts += (listOf(t.ANSWERS) + lines).joinToString("\n")
        } else {
            val labels = strings(card["answers"])
            val picked = if (labels.isEmpty()) str("answer") else labels.joinToString(t.JOINER)
            parts += t.QUESTION.replace("{question}", str("question")).replace("{answer}", picked)
        }
        (card["surfaceData"] as? JsonObject)?.let { parts += t.SURFACE_DATA.replace("{json}", stableJson(it)) }
        if (isPlan) {
            val feedback = str("feedback").trim()
            if (feedback.isNotEmpty()) parts += t.FEEDBACK.replace("{feedback}", feedback)
        }
        val block = answerAttachmentBlock(answerAttachments(card))
        if (block.isNotEmpty()) parts += block
        return parts.joinToString("\n\n")
    }

    /** Why an answer cannot be sent (fixture `copy.answerIssues`). */
    enum class AnswerIssue(val wire: String, val text: String) {
        Decision("decision", Copy.ISSUE_DECISION),
        Missing("missing", Copy.ISSUE_MISSING),
        Multi("multi", Copy.ISSUE_MULTI),
        Unknown("unknown", Copy.ISSUE_UNKNOWN),
    }

    /** [caption] = a result's line under the picture (null = none). */
    data class Picture(
        val label: String,
        val attachmentId: String?,
        val width: Int?,
        val height: Int?,
        val caption: String? = null,
    )

    /** The card an answer is checked against. */
    sealed interface Card {
        data class Plan(val questions: List<SessionTree.SessionChatRow.PlanQuestion>) : Card
        data class Question(val options: List<String>, val multi: Boolean, val custom: Boolean) : Card
    }

    /** What the person sends: a plan's [decision] + [planAnswers]; a
     *  question's [answers] (picked labels) else the free-text [answer]. */
    data class Input(
        val decision: String? = null,
        val planAnswers: Map<String, List<String>>? = null,
        val answers: List<String>? = null,
        val answer: String? = null,
    )

    /** Why an answer cannot be sent (null = fine). A plan needs a decision;
     *  approving needs every question answered; a single-choice question
     *  takes one answer; without `custom` every answer must be an option's
     *  label. A question card needs one answer. */
    fun answerIssue(card: Card, input: Input): AnswerIssue? = when (card) {
        is Card.Plan -> planIssue(card, input)
        is Card.Question -> {
            val picked = input.answers?.map { it.trim() }?.filter { it.isNotEmpty() }
                ?: listOfNotNull(input.answer?.trim()?.takeIf { it.isNotEmpty() })
            if (picked.isEmpty()) AnswerIssue.Missing else optionIssue(card.options, card.multi, card.custom, picked)
        }
    }

    private fun planIssue(card: Card.Plan, input: Input): AnswerIssue? {
        if (input.decision != "approved" && input.decision != "rejected") return AnswerIssue.Decision
        val answers = input.planAnswers.orEmpty()
        if (answers.keys.any { id -> card.questions.none { it.id == id } }) return AnswerIssue.Unknown
        for (question in card.questions) {
            val picked = answers[question.id].orEmpty().map { it.trim() }.filter { it.isNotEmpty() }
            if (picked.isEmpty()) {
                if (input.decision == "approved") return AnswerIssue.Missing
                continue
            }
            optionIssue(question.options.map { it.label }, question.multi, question.custom, picked)?.let { return it }
        }
        return null
    }

    private fun optionIssue(labels: List<String>, multi: Boolean, custom: Boolean, picked: List<String>): AnswerIssue? {
        if (!multi && picked.size > 1) return AnswerIssue.Multi
        if (!custom && picked.any { label -> labels.none { it.trim() == label } }) return AnswerIssue.Unknown
        return null
    }

    /** A card's `pictures` (the upload namespace) in a tolerant read. */
    fun cardPictures(raw: JsonElement?): List<Picture> = (raw as? JsonArray).orEmpty().mapNotNull { entry ->
        val picture = entry as? JsonObject ?: return@mapNotNull null
        val label = (picture["label"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return@mapNotNull null
        Picture(
            label = label,
            attachmentId = (picture["attachmentId"] as? JsonPrimitive)?.takeIf { it.isString }?.content,
            width = (picture["width"] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.toInt(),
            height = (picture["height"] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.toInt(),
            caption = (picture["caption"] as? JsonPrimitive)?.takeIf { it.isString }?.content,
        )
    }

    /** The attachment a picture label resolved to (null = none / not yet). */
    fun pictureFor(pictures: List<Picture>?, label: String?): String? {
        if (label.isNullOrEmpty() || pictures == null) return null
        return pictures.firstOrNull { it.label == label }?.attachmentId
    }

    enum class OptionRows(val wire: String) { List("list"), Tiles("tiles") }

    /** Text-only options = THE option list; any option with a picture = tiles. */
    fun optionRows(attachmentIds: kotlin.collections.List<String?>): OptionRows =
        if (attachmentIds.any { !it.isNullOrEmpty() }) OptionRows.Tiles else OptionRows.List

    fun optionRows(options: Iterable<SessionTree.SessionChatRow.QuestionChoice>): OptionRows =
        optionRows(options.map { it.attachmentId })

    /** The question card's compat `answer` string for a list of picks. */
    fun joinAnswers(answers: kotlin.collections.List<String>): String = answers.joinToString(", ")

    /** #EXP-2294 (plan-card.json `pages`): one page of a plan as [pages]
     *  reads it; [pictures] = labels in the card's `pictures` ([pictureFor]). */
    data class Page(
        val title: String? = null,
        val text: String? = null,
        val pictures: kotlin.collections.List<String> = emptyList(),
        val question: SessionTree.SessionChatRow.PlanQuestion? = null,
        /** #EXP-2331: `"genui"` on a genui page (null = a plain page, which
         *  carries none of [type], [surface], [designSystem]). */
        val type: String? = null,
        /** #EXP-2331: a genui page's surface {version (null = not a string:
         *  the marker paints), root, data (an object, else null)}. */
        val surface: CardSurface? = null,
        /** #EXP-2331: the design system version the page renders with. */
        val designSystem: GenuiPin? = null,
    ) {
        val genui: Boolean get() = type == GENUI_TYPE && surface != null
    }

    /** #EXP-2331: the design system version a genui page was pinned to. */
    data class GenuiPin(val id: String, val name: String?, val version: Int)

    const val GENUI_TYPE = "genui"

    /** #EXP-2331 (`fallbackCases`): the text without the older clients'
     *  [Copy.GENUI_FALLBACK] paragraphs (split at blank lines `\n\n`, every
     *  part equal to the notice after trimming dropped, the rest rejoined). */
    fun withoutGenuiFallback(text: String): String =
        text.split("\n\n").filter { it.trim() != Copy.GENUI_FALLBACK }.joinToString("\n\n")

    /** #EXP-2331 (`genuiLabelCases`): the draft frame's caption. */
    fun genuiLabel(pin: GenuiPin?): String {
        val name = pin?.name ?: return Copy.GENUI_DRAFT
        return Copy.GENUI_DRAFT_WITH.replace("{name}", name).replace("{version}", pin.version.toString())
    }

    /** #EXP-2331: a stored genui page's surface (`type` genui, an object
     *  `surface` with an object `root`), else null (a plain page). */
    private fun genuiSurface(raw: JsonObject): CardSurface? {
        if ((raw["type"] as? JsonPrimitive)?.takeIf { it.isString }?.content != GENUI_TYPE) return null
        val surface = raw["surface"] as? JsonObject ?: return null
        val root = surface["root"] as? JsonObject ?: return null
        return CardSurface(
            root = root,
            data = surface["data"] as? JsonObject,
            version = (surface["version"] as? JsonPrimitive)?.takeIf { it.isString }?.content,
        )
    }

    private fun genuiPin(value: JsonElement?): GenuiPin? {
        val pin = value as? JsonObject ?: return null
        val id = (pin["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() } ?: return null
        val raw = (pin["version"] as? JsonPrimitive)?.takeIf { !it.isString } ?: return null
        val number = raw.doubleOrNull ?: return null
        if (number % 1.0 != 0.0 || number < 1 || number > Int.MAX_VALUE) return null
        val name = (pin["name"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
        return GenuiPin(id, name, number.toInt())
    }

    /** The legacy fields a paged plan keeps writing for old clients
     *  (`legacyPlanCases`; server + desktop gateway): the joined markdown
     *  (a genui page's blocks end with [Copy.GENUI_FALLBACK]) and the
     *  questions in page order. */
    data class LegacyPlan(val plan: String, val questions: kotlin.collections.List<SessionTree.SessionChatRow.PlanQuestion>)

    fun legacyPlan(title: String?, pages: kotlin.collections.List<Page>): LegacyPlan {
        val texts = pages.mapNotNull { page ->
            val blocks = buildList {
                page.title?.takeIf { it.isNotEmpty() }?.let { add("## $it") }
                page.text?.takeIf { it.isNotEmpty() }?.let { add(it) }
                page.pictures.forEach { add("![$it]($UPLOAD_SCHEME$it)") }
                if (page.type == GENUI_TYPE) add(Copy.GENUI_FALLBACK)
            }
            blocks.takeIf { it.isNotEmpty() }?.joinToString("\n\n")
        }
        val plan = texts.joinToString("\n\n").ifEmpty { title?.trim().orEmpty() }
        return LegacyPlan(plan, pages.mapNotNull { it.question })
    }

    /** `pages.questionId`: the id of a question card's one page question. */
    const val PAGE_QUESTION_ID = "question"

    private fun JsonElement?.trimmedOrNull(): String? =
        (this as? JsonPrimitive)?.takeIf { it.isString }?.content?.trim()?.takeIf { it.isNotEmpty() }

    private fun JsonElement?.labels(): kotlin.collections.List<String> =
        (this as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }

    private fun isFence(line: String): Boolean {
        val rest = line.trimStart(' ')
        return line.length - rest.length <= 3 && (rest.startsWith("```") || rest.startsWith("~~~"))
    }

    /** One raw question in the page form (null = no string id/prompt). */
    private fun pageQuestion(raw: JsonElement?, pictures: JsonElement?): SessionTree.SessionChatRow.PlanQuestion? {
        val question = raw as? JsonObject ?: return null
        val wrapped = JsonObject(buildMap<String, JsonElement> {
            put("questions", JsonArray(listOf(question)))
            pictures?.let { put("pictures", it) }
        })
        return SessionTree.planQuestions(wrapped).firstOrNull()
    }

    private fun pictureMarkdown(label: String, attachmentId: String?): String =
        if (attachmentId != null) "![$label](/api/attachments/$attachmentId)" else "![$label](upload:$label)"

    /** #EXP-2322 (web `decisionPagesOf`): the pages as the card PAINTS them:
     *  each page's picture labels appended to its text as markdown, a label
     *  still uploading as `upload:<label>` (the pending marker), never dropped. */
    fun paintedPages(card: JsonObject): kotlin.collections.List<Page> {
        val pictures = cardPictures(card["pictures"])
        return pages(card).map { page ->
            if (page.pictures.isEmpty()) return@map page
            val images = page.pictures.map { label -> pictureMarkdown(label, pictureFor(pictures, label)) }
            page.copy(text = (listOfNotNull(page.text) + images).joinToString("\n\n"))
        }
    }

    /** The card as pages (web `planPages`): stored `pages`, else the legacy
     *  `plan` split at its `## ` headings then one page per question; a
     *  question card = one page with its text, pictures and the question. */
    fun pages(card: JsonObject): kotlin.collections.List<Page> {
        val kind = (card["kind"] as? JsonPrimitive)?.takeIf { it.isString }?.content
        if (kind == "question") {
            val question = SessionTree.SessionChatRow.PlanQuestion(
                id = PAGE_QUESTION_ID,
                prompt = (card["question"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty(),
                multi = (card["multi"] as? JsonPrimitive)?.takeIf { !it.isString }?.content == "true",
                custom = (card["custom"] as? JsonPrimitive)?.takeIf { !it.isString }?.content != "false",
                options = SessionTree.questionOptions(card),
            )
            return listOf(Page(text = card["text"].trimmedOrNull(), pictures = card["textPictures"].labels(), question = question))
        }
        val stored = card["pages"] as? JsonArray
        if (stored != null && stored.isNotEmpty()) {
            return stored.mapNotNull { raw ->
                val page = raw as? JsonObject ?: return@mapNotNull null
                val surface = genuiSurface(page)
                val text = page["text"].trimmedOrNull()
                val plain = Page(
                    title = page["title"].trimmedOrNull(),
                    text = if (surface == null) text else withoutGenuiFallback(text.orEmpty()).trim().takeIf { it.isNotEmpty() },
                    pictures = page["pictures"].labels(),
                    question = pageQuestion(page["question"], card["pictures"]),
                )
                // #EXP-2331: a genui page is never dropped (its surface is content).
                if (surface != null) return@mapNotNull plain.copy(type = GENUI_TYPE, surface = surface, designSystem = genuiPin(page["designSystem"]))
                plain.takeIf { it.title != null || it.text != null || it.pictures.isNotEmpty() || it.question != null }
            }
        }
        val pages = mutableListOf<Page>()
        var title: String? = null
        val lines = mutableListOf<String>()
        var headed = false
        var fenced = false
        fun flush() {
            val text = lines.joinToString("\n").trim().takeIf { it.isNotEmpty() }
            if (headed || text != null) pages += Page(title = title, text = text)
        }
        val plan = (card["plan"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
        for (line in plan.split("\n")) {
            if (isFence(line)) fenced = !fenced
            if (!fenced && line.startsWith("## ")) {
                flush()
                title = line.substring(3).trim().takeIf { it.isNotEmpty() }
                lines.clear()
                headed = true
                continue
            }
            lines += line
        }
        flush()
        SessionTree.planQuestions(card).forEach { pages += Page(question = it) }
        return pages
    }

    /** A still-pending upload stays visible as a textual placeholder. */
    private val UPLOAD_IMAGE = Regex("""!\[([^\]]*)\]\(\s*upload:[^)]*\)""")

    fun withoutPendingUploads(markdown: String): String =
        if (!markdown.contains(UPLOAD_SCHEME)) markdown else UPLOAD_IMAGE.replace(markdown) { match ->
            "**${PlanPage.Copy.PICTURE_PENDING}: ${match.groupValues[1].ifBlank { "unnamed" }}**"
        }
}
