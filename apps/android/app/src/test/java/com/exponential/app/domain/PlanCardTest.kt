package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-1280: fixtures/plan-card.json ×4 — every `answerIssueCases`,
 * `pictureForCases` and `optionRowsCases` entry runs here (TS
 * `plan-card.test.ts`, desktop `domain::plan_card`, iOS `PlanCardTests`);
 * the embedded copy / test ids / tile geometry equal the fixture's.
 */
class PlanCardTest {

    private val fixture by lazy { Json.parseToJsonElement(contractFixtureJson("plan-card.json")).jsonObject }

    private fun cases(key: String): List<JsonObject> = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun JsonObject.str(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun card(json: JsonObject): PlanCard.Card = when (json.str("kind")) {
        "plan" -> PlanCard.Card.Plan(SessionTree.planQuestions(json))
        else -> PlanCard.Card.Question(
            options = SessionTree.questionOptions(json).map { it.label },
            multi = (json["multi"] as? JsonPrimitive)?.boolean == true,
            custom = (json["custom"] as? JsonPrimitive)?.boolean != false,
        )
    }

    private fun input(json: JsonObject): PlanCard.Input {
        val answers = json["answers"]
        return PlanCard.Input(
            decision = json.str("decision"),
            planAnswers = (answers as? JsonObject)?.mapValues { (_, v) -> v.jsonArray.map { it.jsonPrimitive.content } },
            answers = (answers as? JsonArray)?.map { it.jsonPrimitive.content },
            answer = json.str("answer"),
        )
    }

    @Test
    fun `every answer issue case matches the fixture`() {
        val cases = cases("answerIssueCases")
        assertTrue(cases.size >= 10)
        for (case in cases) {
            val actual = PlanCard.answerIssue(card(case.getValue("card").jsonObject), input(case.getValue("input").jsonObject))
            assertEquals(case.str("name"), case.str("expected"), actual?.wire)
        }
    }

    @Test
    fun `every picture-for case matches the fixture`() {
        for (case in cases("pictureForCases")) {
            val raw = case["pictures"]
            val pictures = if (raw == null || raw is JsonNull) null else PlanCard.cardPictures(raw)
            assertEquals(case.str("name"), case.str("expected"), PlanCard.pictureFor(pictures, case.str("label")))
        }
    }

    @Test
    fun `every option rows case matches the fixture`() {
        for (case in cases("optionRowsCases")) {
            val ids = case.getValue("options").jsonArray.map { it.jsonObject.str("attachmentId") }
            assertEquals(case.str("name"), case.str("expected"), PlanCard.optionRows(ids).wire)
        }
    }

    /** #EXP-2294: `planPagesCases`, the WHOLE page list. */
    @Test
    fun `planPages matches every fixture case`() {
        assertEquals(fixture.getValue("pages").jsonObject.str("questionId"), PlanCard.PAGE_QUESTION_ID)
        for (case in cases("planPagesCases")) {
            val card = case.getValue("card").jsonObject
            val expected = case.getValue("expected").jsonArray.map { raw ->
                val page = raw.jsonObject
                val question = (page["question"] as? JsonObject)?.let { q ->
                    val wrapped = buildMap<String, JsonElement> {
                        put("questions", JsonArray(listOf(q)))
                        card["pictures"]?.let { put("pictures", it) }
                    }
                    SessionTree.planQuestions(JsonObject(wrapped)).first()
                }
                expectedPage(page, card["pictures"])
            }
            assertEquals(case.str("name"), expected, PlanCard.pages(card))
        }
    }

    /** One expected page of the fixture (the genui fields only when present). */
    private fun expectedPage(page: JsonObject, pictures: JsonElement?): PlanCard.Page {
        val question = (page["question"] as? JsonObject)?.let { q ->
            val wrapped = buildMap<String, JsonElement> {
                put("questions", JsonArray(listOf(q)))
                pictures?.let { put("pictures", it) }
            }
            SessionTree.planQuestions(JsonObject(wrapped)).first()
        }
        val surface = (page["surface"] as? JsonObject)?.let { s ->
            CardSurface(root = s.getValue("root").jsonObject, data = s["data"] as? JsonObject, version = s.str("version"))
        }
        return PlanCard.Page(
            title = page.str("title"),
            text = page.str("text"),
            pictures = page.getValue("pictures").jsonArray.map { it.jsonPrimitive.content },
            question = question,
            type = page.str("type"),
            surface = surface,
            designSystem = pin(page["designSystem"]),
        )
    }

    private fun pin(raw: JsonElement?): PlanCard.GenuiPin? = (raw as? JsonObject)?.let {
        PlanCard.GenuiPin(it.str("id")!!, it.str("name"), it.getValue("version").jsonPrimitive.content.toInt())
    }

    /** #EXP-2331: `legacyPlanCases`, the WHOLE {plan, questions}. */
    @Test
    fun `legacyPlan matches every fixture case`() {
        val cases = cases("legacyPlanCases")
        assertTrue(cases.any { c -> c.getValue("pages").jsonArray.any { it.jsonObject.str("type") == "genui" } })
        for (case in cases) {
            val pages = case.getValue("pages").jsonArray.map { expectedPage(it.jsonObject, null) }
            val expected = case.getValue("expected").jsonObject
            val questions = expected.getValue("questions").jsonArray.map { q ->
                SessionTree.planQuestions(JsonObject(mapOf("questions" to JsonArray(listOf(q))))).first()
            }
            assertEquals(
                case.str("name"),
                PlanCard.LegacyPlan(expected.str("plan")!!, questions),
                PlanCard.legacyPlan(case.str("title"), pages),
            )
        }
    }

    /** #EXP-2331: `fallbackCases` (`withoutGenuiFallback`). */
    @Test
    fun `withoutGenuiFallback matches every fixture case`() {
        val cases = cases("fallbackCases")
        assertTrue(cases.size >= 4)
        for (case in cases) {
            assertEquals(case.str("name"), case.str("expected"), PlanCard.withoutGenuiFallback(case.str("text")!!))
        }
    }

    /** #EXP-2331: `genuiLabelCases` (the draft frame's caption). */
    @Test
    fun `genuiLabel matches every fixture case`() {
        val cases = cases("genuiLabelCases")
        assertTrue(cases.size >= 3)
        for (case in cases) {
            assertEquals(case.str("name"), case.str("expected"), PlanCard.genuiLabel(pin(case["designSystem"])))
        }
    }

    /** #EXP-2331: a plan row's closed-card markdown loses the notice; its
     *  genui page reaches the decision card's page with surface + pin. */
    @Test
    fun `a plan row drops the genui notice and keeps the draft`() {
        val notice = PlanCard.Copy.GENUI_FALLBACK
        val card = Json.parseToJsonElement(
            """{"kind":"plan","plan":"## A\n\nOne.\n\n$notice","pages":[{"type":"genui","title":"A","text":"One.\n\n$notice","surface":{"version":"1.0","root":{"id":"s","component":"Text"}},"designSystem":{"id":"ds","name":"Acme","version":2}}]}""",
        ).jsonObject
        val message = SessionTree.Message("m", "s", "agent", null, "", card, null, null, "2026-12-03T00:00:00Z")
        val row = SessionTree.askRow(message) as SessionTree.SessionChatRow.Plan
        assertEquals("## A\n\nOne.", row.plan)
        val page = DecisionCard.page(row.pages!!.single())
        assertEquals("One.", page.text)
        assertEquals(PlanCard.GenuiPin("ds", "Acme", 2), page.genui?.designSystem)
        assertEquals(true, page.genui?.surface?.readable)
    }

    @Test
    fun `surfaceReadable matches every fixture case`() {
        for (case in cases("surfaceReadableCases")) {
            val surface = SessionTree.cardSurface(case["surface"])
            assertEquals(case.str("name"), case.getValue("expected").jsonPrimitive.boolean, surface?.readable)
        }
    }

    @Test
    fun `the copy, test ids and tiles equal the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("answers"), PlanCard.Copy.ANSWERS)
        assertEquals(copy.str("feedback"), PlanCard.Copy.FEEDBACK)
        assertEquals(copy.str("chooseOne"), PlanCard.Copy.CHOOSE_ONE)
        assertEquals(copy.str("chooseAny"), PlanCard.Copy.CHOOSE_ANY)
        assertEquals(copy.str("custom"), PlanCard.Copy.CUSTOM)
        assertEquals(copy.str("surface"), PlanCard.Copy.SURFACE)
        assertEquals(copy.str("answer"), PlanCard.Copy.ANSWER)
        assertEquals(copy.str("answered"), PlanCard.Copy.ANSWERED)
        assertEquals(copy.str("answering"), PlanCard.Copy.ANSWERING)
        assertEquals(copy.str("feedbackLine"), PlanCard.Copy.FEEDBACK_LINE)
        assertEquals("Feedback: Go.", PlanCard.Copy.feedbackLine("Go."))
        assertEquals(copy.str("stepLabel"), PlanCard.Copy.STEP_LABEL)
        assertEquals(copy.str("back"), PlanCard.Copy.BACK)
        assertEquals(copy.str("next"), PlanCard.Copy.NEXT)
        assertEquals(copy.str("decide"), PlanCard.Copy.DECIDE)
        assertEquals(copy.str("cancel"), PlanCard.Copy.CANCEL)
        assertEquals(copy.str("genuiFallback"), PlanCard.Copy.GENUI_FALLBACK)
        assertEquals(copy.str("genuiDraft"), PlanCard.Copy.GENUI_DRAFT)
        assertEquals(copy.str("genuiDraftWith"), PlanCard.Copy.GENUI_DRAFT_WITH)
        val specimen = copy.getValue("specimen").jsonObject
        assertEquals(
            specimen.mapValues { it.value.jsonPrimitive.content },
            mapOf(
                "pending" to PlanCard.Copy.SPECIMEN_PENDING,
                "answered" to PlanCard.Copy.SPECIMEN_ANSWERED,
                "approved" to PlanCard.Copy.SPECIMEN_APPROVED,
                "dismissed" to PlanCard.Copy.SPECIMEN_DISMISSED,
            ),
        )
        val issues = copy.getValue("answerIssues").jsonObject
        for (issue in PlanCard.AnswerIssue.entries) assertEquals(issues.str(issue.wire), issue.text)
        assertEquals(issues.keys, PlanCard.AnswerIssue.entries.map { it.wire }.toSet())
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(
            ids.mapValues { it.value.jsonPrimitive.content },
            mapOf(
                "card" to PlanCard.TestIds.CARD,
                "question" to PlanCard.TestIds.QUESTION,
                "option" to PlanCard.TestIds.OPTION,
                "tile" to PlanCard.TestIds.TILE,
                "custom" to PlanCard.TestIds.CUSTOM,
                "surface" to PlanCard.TestIds.SURFACE,
                "feedback" to PlanCard.TestIds.FEEDBACK,
                "issue" to PlanCard.TestIds.ISSUE,
                "step" to PlanCard.TestIds.STEP,
                "stepBack" to PlanCard.TestIds.STEP_BACK,
                "stepNext" to PlanCard.TestIds.STEP_NEXT,
                "decision" to PlanCard.TestIds.DECISION,
                "genui" to PlanCard.TestIds.GENUI,
            ),
        )
        assertNumbers(
            fixture.getValue("tiles").jsonObject,
            mapOf(
                "columns" to PlanCard.Tiles.COLUMNS,
                "phoneColumns" to PlanCard.Tiles.PHONE_COLUMNS,
                "gap" to PlanCard.Tiles.GAP,
                "pictureAspect" to PlanCard.Tiles.PICTURE_ASPECT,
                "radius" to PlanCard.Tiles.RADIUS,
                "selectedRing" to PlanCard.Tiles.SELECTED_RING,
                "padding" to PlanCard.Tiles.PADDING,
                "pictureRadius" to PlanCard.Tiles.PICTURE_RADIUS,
                "stroke" to PlanCard.Tiles.STROKE,
                "placeholderGlyph" to PlanCard.Tiles.PLACEHOLDER_GLYPH,
                "labelGap" to PlanCard.Tiles.LABEL_GAP,
                "inertOpacity" to PlanCard.Tiles.INERT_OPACITY,
            ),
        )
        assertNumbers(
            fixture.getValue("card").jsonObject,
            mapOf(
                "pictureRadius" to PlanCard.Look.PICTURE_RADIUS,
                "pictureStroke" to PlanCard.Look.PICTURE_STROKE,
                "surfaceRadius" to PlanCard.Look.SURFACE_RADIUS,
                "surfacePadding" to PlanCard.Look.SURFACE_PADDING,
                "surfaceLabelGap" to PlanCard.Look.SURFACE_LABEL_GAP,
                "blockGap" to PlanCard.Look.BLOCK_GAP,
                "blockInnerGap" to PlanCard.Look.BLOCK_INNER_GAP,
                "optionsGap" to PlanCard.Look.OPTIONS_GAP,
                "rowMinHeight" to PlanCard.Look.ROW_MIN_HEIGHT,
                "rowRadius" to PlanCard.Look.ROW_RADIUS,
                "fieldMinHeight" to PlanCard.Look.FIELD_MIN_HEIGHT,
                "inertOpacity" to PlanCard.Look.INERT_OPACITY,
                "listIndent" to PlanCard.Look.LIST_INDENT,
                "headingScale" to PlanCard.Look.HEADING_SCALE,
            ),
        )
        assertEquals(fixture.str("uploadScheme"), PlanCard.UPLOAD_SCHEME)
        assertNumbers(
            JsonObject(fixture.getValue("stepper").jsonObject.filterKeys { !it.startsWith("$") }),
            mapOf(
                "minQuestions" to PlanCard.Stepper.MIN_QUESTIONS,
                "buttonGap" to PlanCard.Stepper.BUTTON_GAP,
            ),
        )
    }

    /** NEW-6 (N-1): only a PENDING plan with `stepper.minQuestions`+
     *  questions steps; the step line fills `copy.stepLabel`. */
    @Test
    fun `the stepper applies to a pending plan with enough questions`() {
        val min = PlanCard.Stepper.MIN_QUESTIONS
        assertEquals(true, PlanCard.stepperApplies(isPlan = true, decision = null, questionCount = min))
        assertEquals(false, PlanCard.stepperApplies(isPlan = true, decision = null, questionCount = min - 1))
        assertEquals(false, PlanCard.stepperApplies(isPlan = true, decision = "approved", questionCount = min))
        assertEquals(false, PlanCard.stepperApplies(isPlan = true, decision = "rejected", questionCount = min))
        assertEquals(false, PlanCard.stepperApplies(isPlan = false, decision = null, questionCount = min))
        assertEquals("Question 1 of 2", PlanCard.stepLabel(1, 2))
    }

    /** Every key of the fixture object has a mirror, and each equals it. */
    private fun assertNumbers(json: JsonObject, mirror: Map<String, Number>) {
        assertEquals(json.keys, mirror.keys)
        for ((key, value) in json) {
            assertEquals(key, value.jsonPrimitive.double, mirror.getValue(key).toDouble(), 1e-6)
        }
    }

    @Test
    fun `a pending upload embed shows the pending marker`() {
        assertEquals("A\n\n**Picture upload pending: after**\n\nB", PlanCard.withoutPendingUploads("A\n\n![after](upload:after)\n\nB"))
        assertEquals("**Picture upload pending: unnamed**", PlanCard.withoutPendingUploads("![](upload:x)"))
        assertEquals("![x](/api/attachments/a)", PlanCard.withoutPendingUploads("![x](/api/attachments/a)"))
    }

    /** #EXP-2324: every `answerTextCases` card with `answerAttachments`: the
     *  whole expected string ends with [PlanCard.answerAttachmentBlock] of
     *  the stamped list (a dismissed card never carries it; Android sends
     *  no answerText itself, so the block is what it mirrors). */
    @Test
    fun `the answer attachment block replays answerTextCases`() {
        val withFiles = cases("answerTextCases").filter { it.getValue("card").jsonObject.containsKey("answerAttachments") }
        assertTrue(withFiles.size >= 4)
        for (case in withFiles) {
            val card = case.getValue("card").jsonObject
            val expected = case.str("expected")!!
            val block = PlanCard.answerAttachmentBlock(PlanCard.answerAttachments(card))
            val dismissed = (card["dismissed"] as? JsonPrimitive)?.boolean == true || card.str("decision") == "dismissed"
            if (dismissed || block.isEmpty()) {
                assertTrue(case.str("name"), !expected.contains("/api/attachments/"))
            } else {
                assertTrue(case.str("name"), expected.endsWith("\n\n" + block))
            }
        }
        val fileOnly = PlanCard.answerAttachmentBlock(listOf(PlanCard.AnswerAttachment("f", "a\\b].txt", image = false)))
        assertEquals("[a\\\\b\\].txt](/api/attachments/f)", fileOnly)
    }

    /** #EXP-2324: the WHOLE steered text of every `answerTextCases` card. */
    @Test
    fun `answerText replays answerTextCases`() {
        for (case in cases("answerTextCases")) {
            assertEquals(case.str("name"), case.str("expected"), PlanCard.answerText(case.getValue("card").jsonObject))
        }
    }

    @Test
    fun `the answer attachment copy and caps equal the fixture`() {
        val t = fixture.getValue("answerText").jsonObject
        val a = PlanCard.AnswerText
        assertEquals(
            mapOf(
                "approved" to a.APPROVED, "approvedFresh" to a.APPROVED_FRESH, "rejected" to a.REJECTED,
                "answers" to a.ANSWERS, "answerLine" to a.ANSWER_LINE, "feedback" to a.FEEDBACK,
                "surfaceData" to a.SURFACE_DATA, "question" to a.QUESTION, "joiner" to a.JOINER,
                "dismissedQuestion" to a.DISMISSED_QUESTION, "dismissedPlan" to a.DISMISSED_PLAN,
                "attachmentImage" to PlanCard.ATTACHMENT_IMAGE_LINE, "attachmentFile" to PlanCard.ATTACHMENT_FILE_LINE,
            ),
            t.mapValues { it.value.jsonPrimitive.content },
        )
        assertEquals(t.str("attachmentImage"), PlanCard.ATTACHMENT_IMAGE_LINE)
        assertEquals(t.str("attachmentFile"), PlanCard.ATTACHMENT_FILE_LINE)
        assertEquals(fixture.getValue("copy").jsonObject.str("answerAttachmentsLimit"), PlanCard.Copy.ANSWER_ATTACHMENTS_LIMIT)
        val caps = fixture.getValue("answerAttachmentsCaps").jsonObject
        assertEquals(caps.getValue("images").jsonPrimitive.content.toInt(), PlanCard.AnswerAttachmentCaps.IMAGES)
        assertEquals(caps.getValue("files").jsonPrimitive.content.toInt(), PlanCard.AnswerAttachmentCaps.FILES)
    }
}
