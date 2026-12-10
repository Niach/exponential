package com.exponential.app.ui.components

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.net.Uri
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import coil3.SingletonImageLoader
import coil3.asImage
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.PlanCard
import com.exponential.app.ui.agent.ComposerPick
import com.exponential.app.ui.chat.PlanAskCard
import com.exponential.app.ui.styleguide.PlanPageSpecimenCard
import com.exponential.app.ui.styleguide.specimenPlan
import java.io.ByteArrayOutputStream
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.plan.PlanPageContent
import com.exponential.app.ui.styleguide.DecisionCardSpecimenKind
import com.exponential.app.ui.styleguide.DecisionCardSpecimenScreen
import com.exponential.app.ui.styleguide.planPageSpecimenState
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #EXP-2293 (decision-card.json ×4): THE decision card in the band: its
 * steps, the counter, the footer per step, fold / unfold, and the answer
 * path; each look is written to the app's files (`decision-*.png`) for the
 * PR pictures.
 */
@RunWith(AndroidJUnit4::class)
class DecisionCardUiTest {
    @get:Rule val composeRule = createComposeRule()

    private fun shoot(name: String) {
        composeRule.waitForIdle()
        val image = composeRule.onRoot().captureToImage().asAndroidBitmap()
        val out = File(InstrumentationRegistry.getInstrumentation().targetContext.filesDir, "$name.png")
        out.outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test
    fun thePlanPagesThroughToReview() {
        composeRule.setContent { ExponentialTheme { DecisionCardSpecimenScreen(DecisionCardSpecimenKind.Plan) } }
        composeRule.onNodeWithText("2 / 6").assertExists()
        composeRule.onNodeWithText("Needs you · Plan").assertExists()
        composeRule.onNodeWithText("Lazy-load the markdown editor").assertExists()
        shoot("decision-card")
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithText("3 / 6").assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.BACK).assertExists()
    }

    @Test
    fun reviewHasTheAnswersNotesAndTheDecision() {
        composeRule.setContent { ExponentialTheme { DecisionCardSpecimenScreen(DecisionCardSpecimenKind.Review) } }
        composeRule.onNodeWithText("6 / 6").assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.APPROVE).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.REQUEST_CHANGES).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.NOTES).assertExists()
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.REVIEW_ROW).assertCountEquals(2)
        composeRule.onNodeWithText("Pixel 6a, Galaxy A54").assertExists()
        shoot("decision-review")
        // #EXP-2333: a phone's Review footer drops the dots beside Request changes.
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.DOTS).assertCountEquals(0)
    }

    @Test
    fun theQuestionCardHasDismissAndSendAnswer() {
        composeRule.setContent { ExponentialTheme { DecisionCardSpecimenScreen(DecisionCardSpecimenKind.Question) } }
        composeRule.onNodeWithText("Needs you · Question").assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.DISMISS).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER).assertExists()
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.COUNTER).assertCountEquals(0)
        shoot("decision-question")
    }

    @Test
    fun theOpenHeadlineIsTheWholeQuestionOnce() {
        // #EXP-2326: the whole prompt wraps in the header (its own capped
        // scroll region), never repeated in the body; the options stay in view.
        composeRule.setContent { ExponentialTheme { DecisionCardSpecimenScreen(DecisionCardSpecimenKind.Question) } }
        composeRule.onNodeWithTag(DECISION_HEADLINE_TAG).assertExists()
        composeRule.onAllNodesWithText("lazy-load the editor first?", substring = true).assertCountEquals(1)
        composeRule.onAllNodesWithText("Galaxy A54 run is still going", substring = true).assertCountEquals(1)
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.OPTION).assertCountEquals(2)
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.OPTION)[0].assertIsDisplayed()
    }

    @Test
    fun foldAndUnfoldInTheBandAndAnswerThroughThePath() {
        // #EXP-2296: a stored plan card is pages only; the row reads it whole.
        val plan = SessionTree.askRow(
            SessionTree.Message(
                "ui-plan", "s", "agent", null, "",
                kotlinx.serialization.json.Json.parseToJsonElement(
                    """{"kind":"plan","pages":[{"title":null,"text":"# Ship it\n\nOne page.","pictures":[],"question":null}]}""",
                ) as JsonObject,
                null, null, "2026-12-03T00:00:00.000Z",
            ),
        ) as SessionTree.SessionChatRow.Plan
        var decided: Boolean? = null
        val actions = DecisionActions(
            onAnswer = { _, _, settled -> settled(true) },
            onDecidePlan = { _, d, settled ->
                decided = d.approved
                settled(true)
            },
            onDismiss = null,
            onOpenFull = null,
        )
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    Box(Modifier.fillMaxSize().padding(16.dp)) {
                        DecisionDock(
                            asks = listOf(DecisionAsk(plan)),
                            sources = emptyList(),
                            actions = actions,
                            modifier = Modifier.align(Alignment.BottomCenter),
                        ) { _, _, _ -> }
                    }
                }
            }
        }
        composeRule.onNodeWithTag(DecisionCard.TestIds.CARD).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.FOLD).performClick()
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.CARD).assertCountEquals(0)
        composeRule.onNodeWithTag(com.exponential.app.domain.Dock.TestIds.CARD).performClick()
        composeRule.onNodeWithTag(DecisionCard.TestIds.CARD).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithText(DecisionCard.Copy.APPROVE).performClick()
        composeRule.waitForIdle()
        assertEquals(true, decided)
    }

    @Test
    fun theFoldedRows() {
        composeRule.setContent { ExponentialTheme { DecisionCardSpecimenScreen(DecisionCardSpecimenKind.Folded) } }
        composeRule.onNodeWithText("5 pages · 2 questions").assertExists()
        shoot("decision-folded")
    }

    /** #EXP-2327: a paged plan's page is headed by the card's `title`; the
     *  first page's title stays its step heading. */
    @Test
    fun thePlanPageHeadingIsTheCardTitle() {
        val page = { title: String, text: String ->
            JsonObject(mapOf("title" to JsonPrimitive(title), "text" to JsonPrimitive(text)))
        }
        val card = JsonObject(
            mapOf(
                "kind" to JsonPrimitive("plan"),
                "title" to JsonPrimitive("Team scope picker"),
                "plan" to JsonPrimitive(""),
                "decision" to kotlinx.serialization.json.JsonNull,
                "pages" to JsonArray(
                    listOf(
                        page("Composer menu", "The composer's + menu gains a Teams row."),
                        page("Settings", "Settings → General names the default team."),
                    ),
                ),
            ),
        )
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    PlanPageContent(state = planPageSpecimenState(card), onDecidePlan = { _, _, settled -> settled(false) })
                }
            }
        }
        composeRule.waitForIdle()
        shoot("decision-plan-page-title")
        composeRule.onNodeWithText("Team scope picker").assertExists()
        composeRule.onNodeWithText("Composer menu").assertExists()
    }

    @Test
    fun thePlanPageIsPaged() {
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    PlanPageContent(state = planPageSpecimenState(), onDecidePlan = { _, _, settled -> settled(false) }, initialStep = 1)
                }
            }
        }
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).assertExists()
        shoot("decision-plan-page")
    }

    @Test
    fun theQuestionSitsInThePinnedFooter() {
        // #EXP-2667: the page's question (its prompt and options) is drawn in
        // the pinned footer with the controls, never in the scrolling step;
        // a page without one shows only the controls.
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    PlanPageContent(state = planPageSpecimenState(), onDecidePlan = { _, _, settled -> settled(false) })
                }
            }
        }
        val inFooter = hasAnyAncestor(hasTestTag(com.exponential.app.ui.plan.PLAN_FOOTER_TAG))
        composeRule.onNode(hasText("How should clients address the MCP endpoint for a team's apps?") and inFooter).assertIsDisplayed()
        composeRule.onNode(hasText("One endpoint per team") and inFooter).assertIsDisplayed()
        composeRule.onNode(hasTestTag(DecisionCard.TestIds.NEXT) and inFooter).assertIsDisplayed()
        shoot("plan-page-footer-question")
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).performClick()
        composeRule.waitForIdle()
        composeRule.onAllNodesWithText("One endpoint per team").assertCountEquals(0)
    }

    // ── #EXP-2324 ATTACH: the answer's pictures and files ─────────────────

    /** A screenshot-like picture (a toolbar over two panes). */
    private fun picture(hue: Int): Bitmap {
        val bitmap = Bitmap.createBitmap(640, 400, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        canvas.drawColor(0xFF18181B.toInt())
        paint.color = 0xFF27272A.toInt()
        canvas.drawRect(0f, 0f, 640f, 48f, paint)
        paint.color = hue
        canvas.drawRoundRect(RectF(24f, 72f, 300f, 376f), 16f, 16f, paint)
        paint.color = 0xFF3F3F46.toInt()
        for (i in 0 until 5) canvas.drawRoundRect(RectF(324f, 72f + i * 60f, 616f, 112f + i * 60f), 8f, 8f, paint)
        return bitmap
    }

    private fun png(bitmap: Bitmap): ByteArray =
        ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()

    private fun pdf(name: String) = PendingAttachment(Uri.EMPTY, ByteArray(2048), name, "application/pdf", isImage = false)

    @Test
    fun aWaitingQuestionStagesAPictureWithItsMarker() {
        val question = SessionTree.SessionChatRow.Question(
            id = "attach-question",
            sessionId = "a",
            question = "Which crop for the store picture?",
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Full screen", null),
                SessionTree.SessionChatRow.QuestionChoice("Just the card", null),
            ),
            custom = true,
            answer = null,
            answered = false,
        )
        val draft = DecisionDrafts.of(question.id)
        val field = DecisionCard.customField("question")
        draft.fields[field] = TextFieldValue("Crop it like ", TextRange(13))
        draft.stage(ComposerPick.Read(Uri.EMPTY, png(picture(0xFF6366F1.toInt())), "crop.png", "image/png"), field) {}
        assertEquals("Crop it like [Image #1]", draft.text(field))
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    Box(Modifier.fillMaxSize().padding(16.dp)) {
                        DecisionCardView(DecisionAsk(question), SPECIMEN_TEST_ACTIONS, onFold = {}, modifier = Modifier.align(Alignment.BottomCenter))
                    }
                }
            }
        }
        // #EXP-2382: the answer field is a tap row (THE composer types it).
        composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER_FIELD).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.ATTACHMENTS).assertExists()
        shoot("decision-attach-question")
        // The strip's X takes the marker out of the field.
        draft.removeAttachment(0)
        composeRule.waitForIdle()
        assertEquals("Crop it like", draft.text(field))
        composeRule.onAllNodesWithTag(DecisionCard.TestIds.ATTACHMENTS).assertCountEquals(0)
    }

    @Test
    fun reviewNotesCarryTheStrip() {
        val plan = specimenPlan("attach-review")
        val draft = DecisionDrafts.of(plan.id)
        draft.picks["q-lazy"] = setOf("Yes, in this PR")
        draft.picks["q-devices"] = setOf("Pixel 6a", "Galaxy A54")
        draft.fields[DecisionCard.NOTES_FIELD] = TextFieldValue("Match ", TextRange(6))
        draft.stage(ComposerPick.Read(Uri.EMPTY, png(picture(0xFF22C55E.toInt())), "before.png", "image/png"), DecisionCard.NOTES_FIELD) {}
        draft.fields[DecisionCard.NOTES_FIELD] = TextFieldValue("Match [Image #1], not ", TextRange(22))
        draft.stage(ComposerPick.Read(Uri.EMPTY, png(picture(0xFFF97316.toInt())), "after.png", "image/png"), DecisionCard.NOTES_FIELD) {}
        draft.attachments += pdf("cold-start-trace.pdf")
        assertEquals("Match [Image #1], not [Image #2]", draft.notes)
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    Box(Modifier.fillMaxSize().padding(16.dp)) {
                        DecisionCardView(DecisionAsk(plan), SPECIMEN_TEST_ACTIONS, onFold = {}, initialStep = 5, modifier = Modifier.align(Alignment.BottomCenter))
                    }
                }
            }
        }
        composeRule.onNodeWithTag(DecisionCard.TestIds.NOTES).assertExists()
        composeRule.onNodeWithTag(DecisionCard.TestIds.ATTACHMENTS).assertExists()
        shoot("decision-attach-review")
    }

    private val answerPictures = HashMap<String, Bitmap>()

    /** No server here: the app's image loader answers `/api/attachments/<id>`
     *  with a drawn picture (the real loader resolves it on the instance). */
    private fun seedAnswerPicture(id: String, hue: Int) {
        answerPictures[id] = picture(hue)
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        SingletonImageLoader.setUnsafe(
            coil3.ImageLoader.Builder(context)
                .components {
                    add(
                        coil3.intercept.Interceptor { chain ->
                            val data = chain.request.data.toString()
                            val hit = answerPictures.entries.firstOrNull { data.contains(it.key) }
                                ?: return@Interceptor chain.proceed()
                            coil3.request.SuccessResult(
                                image = hit.value.asImage(),
                                request = chain.request,
                                dataSource = coil3.decode.DataSource.MEMORY,
                            )
                        },
                    )
                }
                .build(),
        )
    }

    private fun stamped(vararg entries: Triple<String, String, Boolean>) = JsonArray(
        entries.map { (id, name, image) ->
            JsonObject(mapOf("id" to JsonPrimitive(id), "name" to JsonPrimitive(name), "image" to JsonPrimitive(image)))
        },
    )

    @Test
    fun anAnsweredCardShowsItsAttachments() {
        seedAnswerPicture("11111111-2222-3333-4444-555555555555", 0xFF6366F1.toInt())
        val question = SessionTree.SessionChatRow.Question(
            id = "attach-answered",
            sessionId = "a",
            question = "Which crop for the store picture?",
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Full screen", null),
                SessionTree.SessionChatRow.QuestionChoice("Just the card", null),
            ),
            custom = true,
            answer = "Crop it like [Image #1]",
            answered = true,
            answerAttachments = listOf(
                PlanCard.AnswerAttachment("11111111-2222-3333-4444-555555555555", "crop.png", image = true),
                PlanCard.AnswerAttachment("cccccccc-dddd-eeee-ffff-000000000000", "store-spec.pdf", image = false),
            ),
        )
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    WithToaster {
                        Column(Modifier.fillMaxSize().padding(16.dp)) {
                            PlanAskCard(question, onAnswer = { _, _, s -> s(false) }, onDecidePlan = { _, _, s -> s(false) })
                        }
                    }
                }
            }
        }
        composeRule.onNodeWithTag(DecisionCard.TestIds.ATTACHMENTS).assertExists()
        composeRule.onNodeWithText("store-spec.pdf", substring = true).assertExists()
        shoot("decision-attach-answered")
    }

    @Test
    fun anAnsweredPlanPageShowsItsAttachments() {
        seedAnswerPicture("66666666-7777-8888-9999-aaaaaaaaaaaa", 0xFF22C55E.toInt())
        seedAnswerPicture("bbbbbbbb-cccc-dddd-eeee-ffffffffffff", 0xFFF97316.toInt())
        val card = JsonObject(
            PlanPageSpecimenCard + mapOf(
                "decision" to JsonPrimitive("rejected"),
                "feedback" to JsonPrimitive("Match [Image #2], not [Image #1]; the spec is attached."),
                "answers" to JsonObject(mapOf("endpoint" to JsonArray(listOf(JsonPrimitive("One endpoint per team"))))),
                "answerAttachments" to stamped(
                    Triple("66666666-7777-8888-9999-aaaaaaaaaaaa", "before.png", true),
                    Triple("bbbbbbbb-cccc-dddd-eeee-ffffffffffff", "after.png", true),
                    Triple("cccccccc-dddd-eeee-ffff-000000000000", "mcp-spec.pdf", false),
                ),
            ),
        )
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    WithToaster {
                        PlanPageContent(state = planPageSpecimenState(card), onDecidePlan = { _, _, settled -> settled(false) }, initialStep = 6)
                    }
                }
            }
        }
        composeRule.onNodeWithTag(DecisionCard.TestIds.ATTACHMENTS).assertExists()
        shoot("decision-attach-plan-page")
    }

    /** The app's toaster (AppNavHost's), which the file rows read. */
    @androidx.compose.runtime.Composable
    private fun WithToaster(content: @androidx.compose.runtime.Composable () -> Unit) {
        val toaster = androidx.compose.runtime.remember { Toaster() }
        androidx.compose.runtime.CompositionLocalProvider(LocalToaster provides toaster, LocalOverlayToaster provides toaster) { content() }
    }

    private val SPECIMEN_TEST_ACTIONS = DecisionActions(
        onAnswer = { _, _, settled -> settled(false) },
        onDecidePlan = { _, _, settled -> settled(false) },
        onDismiss = { _, settled -> settled(false) },
        onOpenFull = { _, _ -> },
    )

    // ── #EXP-2374: a page's genUI view, the failed / unshown picture, multi ──

    private val pagesCard: JsonObject = kotlinx.serialization.json.Json.parseToJsonElement(
        """{"kind":"plan","plan":"## Layout\n\nThe page view sits under this text.","decision":null,
        "surface":{"version":"1.0","root":{"id":"c","component":"Text","props":{"text":"The card's own view, under the first page"}}},
        "pictures":[{"label":"broken","attachmentId":"00000000-0000-4000-8000-00000000dead","width":1440,"height":900},{"label":"wip","attachmentId":null}],
        "pages":[
          {"title":"Layout","text":"The page view sits under this text.","pictures":["broken"],
           "surface":{"version":"1.0","root":{"id":"s","component":"Stack","children":[{"id":"t","component":"Text","props":{"text":"This page's own view"}},{"id":"b","component":"Badge","props":{"text":"Live"}}]}},
           "question":null},
          {"title":"Devices","text":null,"pictures":[],
           "question":{"id":"devices","prompt":"Which devices should the run cover?","multi":true,"options":[{"label":"Pixel 6a"},{"label":"Galaxy A54"},{"label":"Pixel 9"}]}}
        ]}""",
    ).let { (it as JsonObject) }

    private fun pagesRow(id: String): SessionTree.SessionChatRow.Plan = SessionTree.askRow(
        SessionTree.Message(id, "s", "agent", null, "", pagesCard, null, null, "2026-12-03T00:00:00.000Z"),
    ) as SessionTree.SessionChatRow.Plan

    private fun waitForFailedTile() {
        composeRule.waitUntil(10_000) {
            composeRule.onAllNodesWithText("Picture failed to load: broken").fetchSemanticsNodes().isNotEmpty()
        }
    }

    @Test
    fun thePlanPageDrawsThePageViewTheFailedTileAndAMulti() {
        val row = pagesRow("ui-2374-page")
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    PlanPageContent(
                        state = com.exponential.app.ui.plan.PlanPageState(row = row, card = pagesCard),
                        onDecidePlan = { _, _, settled -> settled(false) },
                    )
                }
            }
        }
        // The card's own view (first page) AND the page's own view.
        composeRule.onAllNodesWithTag(PlanCard.TestIds.SURFACE).assertCountEquals(2)
        // The unshown `wip` joined the first page's group: two slides.
        composeRule.onNodeWithText("1 / 2").assertExists()
        waitForFailedTile()
        shoot("plan-page-2374-page")
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).performClick()
        composeRule.waitForIdle()
        val options = composeRule.onAllNodesWithTag(DecisionCard.TestIds.OPTION)
        options.assertCountEquals(3)
        options[0].performClick()
        options[1].performClick()
        composeRule.waitForIdle()
        assertEquals(setOf("Pixel 6a", "Galaxy A54"), DecisionDrafts.of(row.id).picks["devices"])
        assertEquals(listOf("Pixel 6a", "Galaxy A54"), DecisionDrafts.of(row.id).answers(DecisionModel(row))["devices"])
        shoot("plan-page-2374-multi")
    }

    @Test
    fun theBandCardDrawsThePageView() {
        val row = pagesRow("ui-2374-band")
        composeRule.setContent {
            ExponentialTheme {
                AppBackground {
                    Box(Modifier.fillMaxSize().padding(16.dp)) {
                        DecisionDock(
                            asks = listOf(DecisionAsk(row)),
                            sources = emptyList(),
                            actions = DecisionActions(
                                onAnswer = { _, _, settled -> settled(true) },
                                onDecidePlan = { _, _, settled -> settled(true) },
                                onDismiss = null,
                                onOpenFull = null,
                            ),
                            modifier = Modifier.align(Alignment.BottomCenter),
                        ) { _, _, _ -> }
                    }
                }
            }
        }
        composeRule.onAllNodesWithTag(PlanCard.TestIds.SURFACE).assertCountEquals(2)
        waitForFailedTile()
        shoot("decision-2374-page")
        composeRule.onNodeWithTag(DecisionCard.TestIds.NEXT).performClick()
        composeRule.waitForIdle()
        val options = composeRule.onAllNodesWithTag(DecisionCard.TestIds.OPTION)
        options[0].performClick()
        options[2].performClick()
        composeRule.waitForIdle()
        assertEquals(listOf("Pixel 6a", "Pixel 9"), DecisionDrafts.of(row.id).answers(DecisionModel(row))["devices"])
        shoot("decision-2374-multi")
    }
}
