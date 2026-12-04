package com.exponential.app.ui.components

import android.graphics.Bitmap
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertCountEquals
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
        val plan = SessionTree.SessionChatRow.Plan(
            id = "ui-plan",
            sessionId = "s",
            plan = "# Ship it\n\nOne page.",
            decision = null,
        )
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
}
