package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** [DecisionCard] replays EVERY `*Cases` array of
 *  `fixtures/decision-card.json`, comparing the WHOLE expected value. */
class DecisionCardTest {

    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("decision-card.json")).jsonObject
    }

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(it.isNotEmpty()) }

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun pages(value: JsonElement?): List<DecisionCard.Page> = value!!.jsonArray.map { raw ->
        val page = raw.jsonObject
        val question = page["question"]?.takeUnless { it is JsonNull }?.jsonObject
        DecisionCard.Page(
            title = page.str("title"),
            text = page.str("text"),
            question = question?.let { DecisionCard.PageQuestion(it.str("id")!!, it.str("prompt")!!) },
        )
    }

    private fun kind(case: JsonObject) = DecisionCard.Kind.entries.first { it.wire == case.str("kind") }

    private fun nullable(value: String?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull

    @Test
    fun `constants match the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("needsYou"), DecisionCard.Copy.NEEDS_YOU)
        assertEquals(copy.str("plan"), DecisionCard.Copy.PLAN)
        assertEquals(copy.str("question"), DecisionCard.Copy.QUESTION)
        assertEquals(copy.str("separator"), DecisionCard.Copy.SEPARATOR)
        assertEquals(copy.str("counter"), DecisionCard.Copy.COUNTER)
        assertEquals(copy.str("pageN"), DecisionCard.Copy.PAGE_N)
        assertEquals(copy.str("review"), DecisionCard.Copy.REVIEW)
        assertEquals(copy.str("notAnswered"), DecisionCard.Copy.NOT_ANSWERED)
        assertEquals(copy.str("notes"), DecisionCard.Copy.NOTES)
        assertEquals(copy.str("notesPlaceholder"), DecisionCard.Copy.NOTES_PLACEHOLDER)
        assertEquals(copy.str("back"), DecisionCard.Copy.BACK)
        assertEquals(copy.str("next"), DecisionCard.Copy.NEXT)
        assertEquals(copy.str("approve"), DecisionCard.Copy.APPROVE)
        assertEquals(copy.str("approveFresh"), DecisionCard.Copy.APPROVE_FRESH)
        assertEquals(copy.str("requestChanges"), DecisionCard.Copy.REQUEST_CHANGES)
        assertEquals(copy.str("answer"), DecisionCard.Copy.ANSWER)
        assertEquals(copy.str("dismiss"), DecisionCard.Copy.DISMISS)
        assertEquals(copy.str("fold"), DecisionCard.Copy.FOLD)
        assertEquals(copy.str("openFull"), DecisionCard.Copy.OPEN_FULL)
        assertEquals(copy.str("attach"), DecisionCard.Copy.ATTACH)
        assertEquals(copy.str("openChat"), DecisionCard.Copy.OPEN_CHAT)
        // #EXP-2550: answer mode's copy is gone from the contract.
        listOf("answering", "leaveAnswer", "answerPlaceholder", "picked").forEach { assertEquals(null, copy[it]) }
        val counts = copy.getValue("counts").jsonObject
        assertEquals(counts.getValue("pages").jsonArray.map { it.jsonPrimitive.content }, DecisionCard.Copy.COUNTS_PAGES)
        assertEquals(counts.getValue("questions").jsonArray.map { it.jsonPrimitive.content }, DecisionCard.Copy.COUNTS_QUESTIONS)
        assertEquals(counts.getValue("plans").jsonArray.map { it.jsonPrimitive.content }, DecisionCard.Copy.COUNTS_PLANS)
        val icons = fixture.getValue("icons").jsonObject
        assertEquals(icons.str("fold"), DecisionCard.Icons.FOLD)
        assertEquals(icons.str("openFull"), DecisionCard.Icons.OPEN_FULL)
        assertEquals(icons.str("answered"), DecisionCard.Icons.ANSWERED)
        assertEquals(icons.str("unanswered"), DecisionCard.Icons.UNANSWERED)
        assertEquals(icons.str("approveMenu"), DecisionCard.Icons.APPROVE_MENU)
        assertEquals(icons.str("attach"), DecisionCard.Icons.ATTACH)
        assertEquals(icons.str("edit"), DecisionCard.Icons.EDIT)
        assertEquals(icons.str("openChat"), DecisionCard.Icons.OPEN_CHAT)
        val layout = fixture.getValue("layout").jsonObject
        fun n(key: String) = layout.getValue(key).jsonPrimitive.content.toDouble()
        assertEquals(n("radius"), DecisionCard.Layout.RADIUS.toDouble(), 0.0)
        assertEquals(n("padding"), DecisionCard.Layout.PADDING.toDouble(), 0.0)
        assertEquals(n("gap"), DecisionCard.Layout.GAP.toDouble(), 0.0)
        assertEquals(n("statusDot"), DecisionCard.Layout.STATUS_DOT.toDouble(), 0.0)
        assertEquals(n("headerGap"), DecisionCard.Layout.HEADER_GAP.toDouble(), 0.0)
        assertEquals(n("optionRowRadius"), DecisionCard.Layout.OPTION_ROW_RADIUS.toDouble(), 0.0)
        assertEquals(layout.getValue("optionRowPadding").jsonArray.map { it.jsonPrimitive.int }, DecisionCard.Layout.OPTION_ROW_PADDING)
        assertEquals(n("optionGap"), DecisionCard.Layout.OPTION_GAP.toDouble(), 0.0)
        assertEquals(n("radio"), DecisionCard.Layout.RADIO.toDouble(), 0.0)
        assertEquals(n("radioDot"), DecisionCard.Layout.RADIO_DOT.toDouble(), 0.0)
        assertEquals(n("pageDot"), DecisionCard.Layout.PAGE_DOT.toDouble(), 0.0)
        assertEquals(n("pageDotCurrent"), DecisionCard.Layout.PAGE_DOT_CURRENT.toDouble(), 0.0)
        assertEquals(n("pageDotGap"), DecisionCard.Layout.PAGE_DOT_GAP.toDouble(), 0.0)
        assertEquals(n("maxBodyFraction"), DecisionCard.Layout.MAX_BODY_FRACTION, 0.0)
        assertEquals(n("maxTitleHeight"), DecisionCard.Layout.MAX_TITLE_HEIGHT.toDouble(), 0.0)
        assertEquals(n("fieldMinLines"), DecisionCard.Layout.FIELD_MIN_LINES.toDouble(), 0.0)
        assertEquals(n("fieldMaxLines"), DecisionCard.Layout.FIELD_MAX_LINES.toDouble(), 0.0)
        assertEquals(n("fieldExpandMs"), DecisionCard.Layout.FIELD_EXPAND_MS.toDouble(), 0.0)
        assertEquals(null, layout["answerMinBody"])
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(ids.str("card"), DecisionCard.TestIds.CARD)
        assertEquals(ids.str("step"), DecisionCard.TestIds.STEP)
        assertEquals(ids.str("counter"), DecisionCard.TestIds.COUNTER)
        assertEquals(ids.str("dots"), DecisionCard.TestIds.DOTS)
        assertEquals(ids.str("fold"), DecisionCard.TestIds.FOLD)
        assertEquals(ids.str("openFull"), DecisionCard.TestIds.OPEN_FULL)
        assertEquals(ids.str("back"), DecisionCard.TestIds.BACK)
        assertEquals(ids.str("next"), DecisionCard.TestIds.NEXT)
        assertEquals(ids.str("approve"), DecisionCard.TestIds.APPROVE)
        assertEquals(ids.str("requestChanges"), DecisionCard.TestIds.REQUEST_CHANGES)
        assertEquals(ids.str("answer"), DecisionCard.TestIds.ANSWER)
        assertEquals(ids.str("dismiss"), DecisionCard.TestIds.DISMISS)
        assertEquals(ids.str("notes"), DecisionCard.TestIds.NOTES)
        assertEquals(ids.str("reviewRow"), DecisionCard.TestIds.REVIEW_ROW)
        assertEquals(ids.str("option"), DecisionCard.TestIds.OPTION)
        assertEquals(ids.str("attach"), DecisionCard.TestIds.ATTACH)
        assertEquals(ids.str("attachments"), DecisionCard.TestIds.ATTACHMENTS)
        assertEquals(ids.str("answerField"), DecisionCard.TestIds.ANSWER_FIELD)
        assertEquals(ids.str("openChat"), DecisionCard.TestIds.OPEN_CHAT)
        assertEquals(ids.str("collected"), DecisionCard.TestIds.COLLECTED)
        assertEquals(null, ids["answering"])
    }

    // ── #EXP-2974 ARRIVALS WHILE READING ──────────────────────────────────

    @Test
    fun arrivalCases() {
        for (case in cases("arrivalCases")) {
            val input = case.getValue("input").jsonObject
            fun ids(key: String) = input.getValue(key).jsonArray.map { it.jsonPrimitive.content }
            fun flag(key: String) = input.getValue(key).jsonPrimitive.boolean
            val out = DecisionCard.decisionArrivals(
                asks = input.getValue("asks").jsonArray.map { it.jsonObject }.map {
                    DecisionCard.ArrivingAsk(it.str("id")!!, it.str("createdAt")!!.toLong())
                },
                openedAt = input.str("openedAt")!!.toLong(),
                previous = ids("previous"),
                collected = ids("collected"),
                front = input.str("front"),
                following = flag("following"),
                editing = flag("editing"),
                open = input.str("open"),
                review = flag("review"),
            )
            val actual = buildJsonObject {
                put("collected", JsonArray(out.collected.map(::JsonPrimitive)))
                put("front", nullable(out.front))
            }
            assertEquals(case.str("name"), case["expected"], actual)
        }
    }

    @Test
    fun collectedCases() {
        for (case in cases("collectedCases")) {
            val row = DecisionCard.collectedRow(case.getValue("asks").jsonArray.map { it.jsonObject }.map { kind(it) to it.str("title")!! })
            val actual: JsonElement = row?.let {
                buildJsonObject {
                    put("icon", it.icon)
                    put("label", it.label)
                    put("title", it.title)
                }
            } ?: JsonNull
            assertEquals(case.str("name"), case["expected"], actual)
        }
    }

    @Test
    fun stepsCases() {
        for (case in cases("stepsCases")) {
            val actual = JsonArray(
                DecisionCard.steps(kind(case), pages(case["pages"])).map {
                    buildJsonObject {
                        put("kind", it.kind.wire)
                        put("index", it.index)
                        put("label", it.label)
                        put("questionId", nullable(it.questionId))
                    }
                },
            )
            assertEquals(case.str("name"), case["expected"], actual)
        }
    }

    @Test
    fun countsCases() {
        for (case in cases("countsCases")) {
            assertEquals(case.str("name"), case.str("expected"), DecisionCard.countsLine(pages(case["pages"])))
        }
    }

    @Test
    fun counterCases() {
        for (case in cases("counterCases")) {
            val step = case.getValue("step").jsonPrimitive.int
            val steps = case.getValue("steps").jsonPrimitive.int
            assertEquals("$step/$steps", case.str("expected"), DecisionCard.counter(step, steps))
        }
    }

    @Test
    fun footerCases() = replayFooter("footerCases", list = false)

    // #EXP-2779: in THE Needs you list a plan's first step dismisses.
    @Test
    fun listFooterCases() = replayFooter("listFooterCases", list = true)

    @Test
    fun `a listed card's caption drops Needs you`() {
        assertEquals("Needs you · Plan · Cold start", DecisionCard.caption(DecisionCard.Kind.Plan, "Cold start"))
        assertEquals("Plan · Cold start", DecisionCard.caption(DecisionCard.Kind.Plan, "Cold start", list = true))
        assertEquals("Question · Release page", DecisionCard.caption(DecisionCard.Kind.Question, "Release page", list = true))
    }

    private fun replayFooter(key: String, list: Boolean) {
        for (case in cases(key)) {
            val footer = DecisionCard.footer(
                kind(case),
                case.getValue("step").jsonPrimitive.int,
                case.getValue("steps").jsonPrimitive.int,
                list,
            )
            val actual = buildJsonObject {
                put("back", footer.back)
                put("secondary", nullable(footer.secondary?.wire))
                put("primary", footer.primary.wire)
            }
            assertEquals(case.str("name"), case["expected"], actual)
        }
    }

    @Test
    fun reviewCases() {
        for (case in cases("reviewCases")) {
            val answers = case.getValue("answers").jsonObject.mapValues { (_, v) -> v.jsonArray.map { it.jsonPrimitive.content } }
            val actual = JsonArray(
                DecisionCard.reviewRows(pages(case["pages"]), answers).map {
                    buildJsonObject {
                        put("questionId", it.questionId)
                        put("step", it.step)
                        put("prompt", it.prompt)
                        put("answer", nullable(it.answer))
                    }
                },
            )
            assertEquals(case.str("name"), case["expected"], actual)
        }
    }

    @Test
    fun cardTitleCases() {
        for (case in cases("cardTitleCases")) {
            assertEquals(
                case.str("name"),
                case.str("expected"),
                DecisionCard.planCardTitle(case.str("title"), pages(case["pages"])),
            )
        }
    }

    @Test
    fun dotsCases() {
        for (case in cases("dotsCases")) {
            val actual = DecisionCard.footerDots(
                kind(case),
                case.getValue("step").jsonPrimitive.int,
                case.getValue("steps").jsonPrimitive.int,
                case.getValue("phone").jsonPrimitive.boolean,
            )
            assertEquals(case.str("name"), case.getValue("expected").jsonPrimitive.boolean, actual)
        }
    }

    @Test
    fun titleCases() {
        for (case in cases("titleCases")) {
            assertEquals(case.str("name"), case.str("expected"), DecisionCard.planTitle(pages(case["pages"])))
        }
    }

    @Test
    fun `an untitled first page takes its h1 as its title`() {
        // A sealed card from before pages (#EXP-2296's one fallback, PlanCard.pages).
        val sealed = Json.parseToJsonElement(
            """{"kind":"plan","plan":"# Reduce cold start\n\n## Where we are\n\n740 ms.\n\n```\n## not a heading\n```\n\n## Next\n\nMore.","questions":[{"id":"q1","prompt":"Lazy-load it?","options":[]}]}""",
        ).jsonObject
        val pages = DecisionCard.withoutTitleHeading(PlanCard.pages(sealed).map(DecisionCard::page))
        assertEquals(
            listOf(
                DecisionCard.Page(title = "Reduce cold start"),
                DecisionCard.Page(title = "Where we are", text = "740 ms.\n\n```\n## not a heading\n```"),
                DecisionCard.Page(title = "Next", text = "More."),
                DecisionCard.Page(question = DecisionCard.PageQuestion("q1", "Lazy-load it?", emptyList(), false, true)),
            ),
            pages,
        )
        assertEquals("Reduce cold start", DecisionCard.planTitle(pages))
        assertEquals(
            listOf(DecisionCard.Page(title = "T", text = "Intro.")),
            DecisionCard.withoutTitleHeading(listOf(DecisionCard.Page(text = "# T\n\nIntro."))),
        )
        // #EXP-2667: a first page holding a question promotes its heading too,
        // so its step reads the heading (web, iOS), never the prompt.
        val asked = DecisionCard.PageQuestion("q", "Which endpoint?", emptyList(), false, true)
        val promoted = DecisionCard.withoutTitleHeading(listOf(DecisionCard.Page(text = "# Plan: X\n\nIntro.", question = asked)))
        assertEquals(listOf(DecisionCard.Page(title = "Plan: X", text = "Intro.", question = asked)), promoted)
        assertEquals("Plan: X", DecisionCard.steps(DecisionCard.Kind.Plan, promoted).first().label)
        // A titled first page keeps its text as it is.
        val titled = listOf(DecisionCard.Page(title = "A", text = "# x"))
        assertEquals(titled, DecisionCard.withoutTitleHeading(titled))
    }

    @Test
    fun `the card's pages convert whole`() {
        val card = Json.parseToJsonElement(
            """{"kind":"plan","pages":[{"title":null,"text":"# T","pictures":[],"question":null},{"title":"A","text":"x","pictures":[],"question":null},{"title":null,"text":null,"pictures":[],"question":{"id":"q","prompt":"?","multi":true,"custom":false,"options":[{"label":"a"}]}}]}""",
        ).jsonObject
        val pages = PlanCard.pages(card).map(DecisionCard::page)
        val choice = SessionTree.SessionChatRow.QuestionChoice("a", null)
        assertEquals(
            listOf(
                DecisionCard.Page(text = "# T"),
                DecisionCard.Page(title = "A", text = "x"),
                DecisionCard.Page(question = DecisionCard.PageQuestion("q", "?", listOf(choice), true, false)),
            ),
            pages,
        )
    }

    // ── #EXP-2324 ATTACH ──────────────────────────────────────────────────

    @Test
    fun `a drop lands its markers in the step's answer field`() {
        val q = DecisionCard.PageQuestion("q1", "Which?", custom = true)
        val closed = DecisionCard.PageQuestion("q2", "Pick", custom = false)
        val pages = listOf(DecisionCard.Page(title = "Intro"), DecisionCard.Page(question = q), DecisionCard.Page(question = closed))
        val steps = DecisionCard.steps(DecisionCard.Kind.Plan, pages)
        assertEquals(null, DecisionCard.stepField(steps, pages, 0))
        assertEquals("custom:q1", DecisionCard.stepField(steps, pages, 1))
        assertEquals(null, DecisionCard.stepField(steps, pages, 2))
        assertEquals(DecisionCard.NOTES_FIELD, DecisionCard.stepField(steps, pages, 3))
        assertEquals(null, DecisionCard.stepField(steps, pages, 9))
    }

    @Test
    fun `the strip's X renumbers the markers in every field`() {
        val img = ComposerAttachments.Kind.Image
        val file = ComposerAttachments.Kind.File
        val strip = listOf(img, file, img)
        val fields = mapOf(
            "custom:q1" to ComposerAttachments.Placed("like [Image #1]", 15),
            DecisionCard.NOTES_FIELD to ComposerAttachments.Placed("not [Image #2] but [Image #1]", 0),
        )
        val dropped = DecisionCard.dropAttachment(strip, 0, fields)
        assertEquals(listOf(file, img), dropped.strip)
        assertEquals("like", dropped.fields.getValue("custom:q1").text)
        assertEquals("not [Image #1] but", dropped.fields.getValue(DecisionCard.NOTES_FIELD).text)
        // A file's X leaves the text alone.
        val fileX = DecisionCard.dropAttachment(strip, 1, fields)
        assertEquals(listOf(img, img), fileX.strip)
        assertEquals(fields, fileX.fields)
        // No field: the strip still shrinks; out of range = no-op.
        assertEquals(listOf(file, img), DecisionCard.dropAttachment(strip, 0, emptyMap()).strip)
        assertEquals(strip, DecisionCard.dropAttachment(strip, 5, fields).strip)
    }

    @Test
    fun `the decision's attachment ids put images first`() {
        val img = ComposerAttachments.Kind.Image
        val file = ComposerAttachments.Kind.File
        assertEquals(listOf("a", "c", "b"), DecisionCard.attachmentIds(listOf(img to "a", file to "b", img to "c")))
        assertEquals(null, DecisionCard.attachmentIds(emptyList()))
    }

    @Test
    fun `headlineCases`() {
        cases("headlineCases").forEach { case ->
            val expected = case.getValue("expected").jsonObject
            val headline = DecisionCard.decisionHeadline(kind(case), case.str("title")!!, case.getValue("folded").jsonPrimitive.content.toBoolean())
            val want = DecisionCard.Headline(
                text = expected.str("text")!!,
                lines = expected.str("lines")?.toInt(),
                markdown = expected.getValue("markdown").jsonPrimitive.content.toBoolean(),
                maxHeight = expected.str("maxHeight")?.toDouble(),
            )
            assertEquals(case.str("name"), want, headline)
        }
    }
}
