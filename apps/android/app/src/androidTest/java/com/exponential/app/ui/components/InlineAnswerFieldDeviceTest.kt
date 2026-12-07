package com.exponential.app.ui.components

import android.graphics.Bitmap
import android.os.SystemClock
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.dp
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chat.ChatHeader
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #EXP-2550 (decision-card.json INLINE ANSWER FIELD) on a device: the chat's
 * band with a long question card over THE composer; a tap on the card's
 * Other row grows it in place, the real keyboard comes up and the typed
 * answer lands in the card's draft while the field stays over the keyboard.
 * Screens (keyboard included) land in the app's files as
 * `inline-answer-*.png` for the PR pictures.
 */
@RunWith(AndroidJUnit4::class)
class InlineAnswerFieldDeviceTest {
    @get:Rule val composeRule = createAndroidComposeRule<ComponentActivity>()

    private fun shoot(name: String) {
        composeRule.waitForIdle()
        SystemClock.sleep(600)
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        val out = File(composeRule.activity.filesDir, "$name.png")
        out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun imeVisible(): Boolean {
        var visible = false
        composeRule.activity.runOnUiThread {
            visible = ViewCompat.getRootWindowInsets(composeRule.activity.window.decorView)?.isVisible(WindowInsetsCompat.Type.ime()) == true
        }
        InstrumentationRegistry.getInstrumentation().waitForIdleSync()
        return visible
    }

    @Test
    fun aQuestionIsAnsweredInTheCardWithTheKeyboardUp() {
        val question = SessionTree.SessionChatRow.Question(
            id = "answer-mode-device",
            sessionId = "s",
            question = "How should the **WoW Bot** spend the evening?\n\n" +
                "It can queue for dungeons or farm herbs in Nagrand. Dungeons level it fastest but a wipe costs repairs; " +
                "herbs are slow and steady gold, and the auction house prices dropped this week. " +
                "Pick one, or tell me what to do instead.",
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Dungeons", "Fast XP, risky"),
                SessionTree.SessionChatRow.QuestionChoice("Herb farming", "Steady gold"),
            ),
            custom = true,
            answer = null,
            answered = false,
        )
        DecisionDrafts.of(question.id).picks[DecisionCard.QUESTION_ID] = setOf("Herb farming")
        val actions = DecisionActions(
            onAnswer = { _, _, settled -> settled(false) },
            onDecidePlan = { _, _, settled -> settled(false) },
            onDismiss = { _, settled -> settled(false) },
            onOpenFull = null,
        )
        composeRule.activity.runOnUiThread {
            WindowCompat.setDecorFitsSystemWindows(composeRule.activity.window, false)
            @Suppress("DEPRECATION")
            composeRule.activity.window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        }
        composeRule.setContent {
            ExponentialTheme {
                androidx.compose.runtime.CompositionLocalProvider(LocalToaster provides remember { Toaster() }) {
                AppBackground {
                    var headerHeight by remember { mutableIntStateOf(0) }
                    val density = LocalDensity.current
                    Box(Modifier.fillMaxSize()) {
                        ChatHeader(
                            title = "WoW Bot",
                            subtitle = null,
                            lead = {},
                            onBack = {},
                            modifier = Modifier.onSizeChanged { headerHeight = it.height },
                        )
                        // The chat's bottom band: THE Dock over THE composer,
                        // bounded by the header, over the keyboard.
                        Column(
                            Modifier
                                .align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .padding(top = with(density) { headerHeight.toDp() })
                                .navigationBarsPadding()
                                .imePadding(),
                        ) {
                            Column(Modifier.weight(1f, fill = false).fillMaxWidth().padding(horizontal = 12.dp)) {
                                Box(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 6.dp)) {
                                    DecisionDock(asks = listOf(DecisionAsk(question)), sources = emptyList(), actions = actions) { _, _, _ -> }
                                }
                            }
                            androidx.compose.material3.Text("Reply…", Modifier.fillMaxWidth().padding(16.dp))
                        }
                    }
                }
                }
            }
        }
        composeRule.waitForIdle()
        // A tap on the card's Other row: it grows in place and takes the keyboard.
        composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER_FIELD).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER_FIELD).performTextInput("Herbs until the AH recovers,\nthen two dungeon runs before bed")
        val deadline = SystemClock.uptimeMillis() + 8_000
        while (!imeVisible() && SystemClock.uptimeMillis() < deadline) SystemClock.sleep(200)
        assertTrue("the keyboard is up", imeVisible())
        assertEquals(
            "Herbs until the AH recovers,\nthen two dungeon runs before bed",
            DecisionDrafts.of(question.id).text(DecisionCard.customField(DecisionCard.QUESTION_ID)),
        )
        shoot("inline-answer-keyboard")
        val field = composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER_FIELD).getBoundsInRoot()
        val send = composeRule.onNodeWithTag(DecisionCard.TestIds.ANSWER).getBoundsInRoot()
        assertTrue("the field is drawn ($field)", field.bottom > field.top)
        assertTrue("Send answer is under the field ($send, $field)", send.top >= field.bottom)
    }
}

