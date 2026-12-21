package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/** EXP-1280: the surface an agent authored: an Exponential UI core NestedNode
 *  ([root]) + its data model ([data]). */
data class CardSurface(
    val root: JsonObject,
    val data: JsonObject?,
    val version: String? = null,
    /** #EXP-2331 (plan-card.json `designSystem`): the card's pinned design
     *  system version this surface paints with (the row builder copies the
     *  card's pin onto each of its surfaces). */
    val designSystem: PlanCard.CardDesignSystem? = null,
) {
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
 * `answerIssueCases`, `pictureForCases`, `optionRowsCases`, `planPagesCases`,
 * `planMarkdownCases`, `answerTextCases` and proves the copy / tiles / test
 * ids / stepper below equal the fixture's. #EXP-2296: a plan card is PAGES
 * only; [pages], [planQuestions] and [planMarkdown] are its readers, and
 * [pages]' sealed fallback is the one place a card's `plan` / `questions`
 * are read.
 */
object PlanCard {

    object Copy {
        const val ANSWERS = "Answers"
        const val FEEDBACK = "Feedback"
        const val CHOOSE_ONE = "Choose one"
        const val CHOOSE_ANY = "Choose any"
        const val CUSTOM = "Other…"
        const val SURFACE = "Preview"
        /** #EXP-2331: a pinned surface's caption (`{name}`, `{version}`). */
        const val SURFACE_WITH = "Preview · {name} v{version}"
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

    /** #EXP-2324 `answerAttachmentsCaps` (plan-card.json): an answer's own
     *  caps, NOT the composer's shared message cap (#EXP-2900). */
    object AnswerAttachmentCaps {
        const val IMAGES = 4
        const val FILES = 4
        val STAGE = ComposerAttachments.KindCaps(IMAGES, FILES)

        /** The toasts an answer's stage owes: the refusal, then the
         *  server's own limit copy once for either kind over its cap. */
        fun toasts(staged: ComposerAttachments.Staged): List<String> = buildList {
            if (staged.rejected > 0) add(ComposerAttachments.REJECTED_TOAST)
            if (staged.overflow + staged.fileOverflow > 0) add(Copy.ANSWER_ATTACHMENTS_LIMIT)
        }
    }

    /** #EXP-2324: the line templates of the answer's attachment block. */
    const val ATTACHMENT_IMAGE_LINE = "![image](/api/attachments/{id})"
    const val ATTACHMENT_FILE_LINE = "[{name}](/api/attachments/{id})"

    /** #EXP-2740 (annotation.json): a card's `answerAnnotations` with marks (tolerant). */
    fun answerAnnotations(card: JsonObject?): List<Annotation.Item> =
        Annotation.readAnnotations(card?.get("answerAnnotations")).filter { it.marks.isNotEmpty() }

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
                if (isTrue("fresh")) t.APPROVED_FRESH.replace("{plan}", planMarkdown(card)) else t.APPROVED
            } else {
                t.REJECTED
            }
            val answers = card["answers"] as? JsonObject
            // #EXP-2296: the pages' questions in page order ([planQuestions]).
            val lines = planQuestions(card).mapNotNull { question ->
                val picked = strings(answers?.get(question.id)).takeIf { it.isNotEmpty() } ?: return@mapNotNull null
                t.ANSWER_LINE.replace("{prompt}", question.prompt).replace("{answer}", picked.joinToString(t.JOINER))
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
        // #EXP-2740: the annotated pictures' marks, before the files they name.
        val annotations = Annotation.annotationsParagraph(
            Annotation.readAnnotations(card["answerAnnotations"]),
            answerAttachments(card).map { Annotation.AttachmentRef(it.id, it.image) },
        )
        if (annotations.isNotEmpty()) parts += annotations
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
        /** #EXP-2374: the page's own genUI view (painted under its text and
         *  pictures), null = none. The card's `surface` is not folded in. */
        val surface: CardSurface? = null,
        val question: SessionTree.SessionChatRow.PlanQuestion? = null,
        /** Set by [paintedPages] only: [pictures] resolved (alt = the label,
         *  src = `/api/attachments/<id>`, or `upload:<label>` while pending). */
        val sources: kotlin.collections.List<PlanPage.Picture> = emptyList(),
    )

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

    private fun JsonObject.string(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    /** One raw question in the page form (TS `pageQuestion`; null = no string
     *  id/prompt): `multi` default false, `custom` default true, an option
     *  without a string label drops, its `picture` label resolved through the
     *  card's [pictures] ([pictureFor]). */
    fun pageQuestion(raw: JsonElement?, pictures: JsonElement?): SessionTree.SessionChatRow.PlanQuestion? {
        val question = raw as? JsonObject ?: return null
        val id = question.string("id") ?: return null
        val prompt = question.string("prompt") ?: return null
        val resolved = cardPictures(pictures)
        val options = (question["options"] as? JsonArray).orEmpty().mapNotNull { entry ->
            val option = entry as? JsonObject ?: return@mapNotNull null
            val label = option.string("label") ?: return@mapNotNull null
            SessionTree.SessionChatRow.QuestionChoice(
                label = label,
                description = option.string("description")?.takeIf { it.isNotEmpty() },
                attachmentId = pictureFor(resolved, option.string("picture")),
            )
        }
        fun flag(key: String): String? = (question[key] as? JsonPrimitive)?.takeIf { !it.isString }?.content
        return SessionTree.SessionChatRow.PlanQuestion(id, prompt, flag("multi") == "true", flag("custom") != "false", options)
    }

    /** #EXP-2296 (TS `planQuestions`): the questions of a card in page order
     *  ([pages]; a question card's: its one question). What answers key by
     *  ([answerIssue], [answerText], [stepperApplies]). */
    fun planQuestions(card: JsonObject): kotlin.collections.List<SessionTree.SessionChatRow.PlanQuestion> =
        pages(card).mapNotNull { it.question }

    /** #EXP-2296 (TS `planMarkdown`, `planMarkdownCases`): the plan as ONE
     *  markdown: each page's blocks `## {title}`, the text and one picture
     *  embed per picture (`![{label}](/api/attachments/{id})` once uploaded,
     *  else `![{label}](upload:{label})`); blocks and pages join by a blank
     *  line (a question-only page adds nothing); nothing = the card's title
     *  trimmed, else "". A question card = "". The fresh approval's `{plan}`
     *  and every one-line preview. */
    fun planMarkdown(card: JsonObject): String {
        if (card.string("kind") != "plan") return ""
        val pictures = cardPictures(card["pictures"])
        val texts = pages(card).mapNotNull { page ->
            val blocks = listOfNotNull(page.title?.let { "## $it" }, page.text) +
                page.pictures.map { label -> "![$label](${pictureSrc(label, pictureFor(pictures, label))})" }
            blocks.takeIf { it.isNotEmpty() }?.joinToString("\n\n")
        }
        return texts.joinToString("\n\n").ifEmpty { card.string("title")?.trim().orEmpty() }
    }

    /** #EXP-2296 (TS `planPreviewText`): a plan's one-line-preview source: a
     *  DIGEST card's cut `plan` (no pages ride a digest), else [planMarkdown]. */
    fun planPreviewText(card: JsonObject): String {
        val digest = card.string("plan")
        if (digest != null && card["pages"] !is JsonArray) return digest
        return planMarkdown(JsonObject(card + ("kind" to JsonPrimitive("plan"))))
    }

    private fun pictureSrc(label: String, attachmentId: String?): String =
        if (attachmentId != null) "/api/attachments/$attachmentId" else "$UPLOAD_SCHEME$label"

    /** #EXP-2322 (web `decisionPagesOf`): the pages as the card PAINTS them:
     *  each page's picture labels resolved into [Page.sources] (THE phone
     *  picture group under its text), a label still uploading as
     *  `upload:<label>` (the pending tile), never dropped. */
    fun paintedPages(card: JsonObject): kotlin.collections.List<Page> {
        val pictures = cardPictures(card["pictures"])
        return pages(card).map { page ->
            if (page.pictures.isEmpty()) return@map page
            page.copy(sources = page.pictures.map { label -> PlanPage.Picture(label, pictureSrc(label, pictureFor(pictures, label))) })
        }
    }

    /** The card as pages (web `planPages`): stored `pages`; a question card
     *  = one page with its text, pictures and the question. #EXP-2296 SEALED
     *  FALLBACK (permanent): a plan without pages (a sealed card from before
     *  #EXP-2294, whose ciphertext the server cannot backfill) = its `plan`
     *  split at its `## ` headings, then one page per `questions` entry. The
     *  ONLY reader of a card's `plan` / `questions` on Android.
     *  #EXP-2374: a declared picture no page shows ([placedLabels]) joins the
     *  FIRST page's pictures, so it never vanishes. */
    fun pages(card: JsonObject): kotlin.collections.List<Page> {
        val pages = readPages(card)
        val placed = placedLabels(card, pages)
        val unplaced = cardPictures(card["pictures"]).map { it.label }.filter { it !in placed }.distinct()
        if (unplaced.isEmpty()) return pages
        if (pages.isEmpty()) return listOf(Page(pictures = unplaced))
        return listOf(pages.first().copy(pictures = pages.first().pictures + unplaced)) + pages.drop(1)
    }

    /** #EXP-2374: the labels some page already shows: a page picture, an
     *  option picture, or an embed in a page's text (`upload:<label>` or,
     *  once uploaded, `/api/attachments/<its id>`). Option pictures are read
     *  raw (a [Page] question keeps only the resolved attachment). */
    private fun placedLabels(card: JsonObject, pages: kotlin.collections.List<Page>): Set<String> {
        val placed = mutableSetOf<String>()
        pages.forEach { placed += it.pictures }
        val kind = (card["kind"] as? JsonPrimitive)?.takeIf { it.isString }?.content
        if (kind == "question") {
            placed += (card["optionPictures"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
        } else {
            val stored = (card["pages"] as? JsonArray)?.takeIf { it.isNotEmpty() }
            // No pages = the sealed fallback's raw `questions` (see [pages]).
            val questions = stored?.map { (it as? JsonObject)?.get("question") } ?: (card["questions"] as? JsonArray).orEmpty()
            for (question in questions) {
                for (option in ((question as? JsonObject)?.get("options") as? JsonArray).orEmpty()) {
                    ((option as? JsonObject)?.get("picture") as? JsonPrimitive)?.takeIf { it.isString }?.content?.let { placed += it }
                }
            }
        }
        val texts = pages.joinToString("\n") { it.text.orEmpty() }
        for (picture in cardPictures(card["pictures"])) {
            if (texts.contains("]($UPLOAD_SCHEME${picture.label})")) placed += picture.label
            if (picture.attachmentId != null && texts.contains("](/api/attachments/${picture.attachmentId})")) placed += picture.label
        }
        return placed
    }

    private fun readPages(card: JsonObject): kotlin.collections.List<Page> {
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
                Page(
                    title = page["title"].trimmedOrNull(),
                    text = page["text"].trimmedOrNull(),
                    pictures = page["pictures"].labels(),
                    surface = SessionTree.cardSurface(page["surface"])?.copy(designSystem = cardDesignSystem(card)),
                    question = pageQuestion(page["question"], card["pictures"]),
                ).takeIf { it.title != null || it.text != null || it.pictures.isNotEmpty() || it.surface != null || it.question != null }
            }
        }
        // #EXP-2296 SEALED FALLBACK (permanent, see [pages]): the legacy
        // `plan` markdown (absent = "") split at `## ` outside a fence.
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
        (card["questions"] as? JsonArray).orEmpty().forEach { raw ->
            pageQuestion(raw, card["pictures"])?.let { pages += Page(question = it) }
        }
        return pages
    }

    /** #EXP-2331 (plan-card.json `designSystem`): the design system version a
     *  card's surfaces paint with, stamped by the server when it was posted. */
    data class CardDesignSystem(val id: String, val name: String?, val version: Int)

    /** #EXP-2331 (`designSystem.cases`): the card's pin, null = the default theme. */
    fun cardDesignSystem(card: JsonObject): CardDesignSystem? {
        val pin = card["designSystem"] as? JsonObject ?: return null
        val id = (pin["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() } ?: return null
        val raw = (pin["version"] as? JsonPrimitive)?.takeIf { !it.isString } ?: return null
        val number = raw.doubleOrNull ?: return null
        if (number != Math.floor(number) || number < 1 || number > Int.MAX_VALUE) return null
        val name = (pin["name"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
        return CardDesignSystem(id, name, number.toInt())
    }

    /** #EXP-2331 (`designSystem.captionCases`): the caption above a card's surface. */
    fun surfaceCaption(pin: CardDesignSystem?): String {
        val name = pin?.name ?: return Copy.SURFACE
        return Copy.SURFACE_WITH.replace("{name}", name).replace("{version}", pin.version.toString())
    }

    /** A still-pending upload stays visible as a textual placeholder. */
    private val UPLOAD_IMAGE = Regex("""!\[([^\]]*)\]\(\s*upload:[^)]*\)""")

    fun withoutPendingUploads(markdown: String): String =
        if (!markdown.contains(UPLOAD_SCHEME)) markdown else UPLOAD_IMAGE.replace(markdown) { match ->
            "**${PlanPage.Copy.PICTURE_PENDING}: ${match.groupValues[1].ifBlank { "unnamed" }}**"
        }
}
