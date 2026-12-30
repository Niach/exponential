package com.exponential.app.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** #EXP-2974 (decision-card.json ARRIVALS WHILE READING): the drawn band. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class CollectedAsksTest : ComposeRigTest() {
    private fun ask(id: String, text: String, createdAt: Long? = null) = DecisionAsk(
        SessionTree.SessionChatRow.Question(
            id = id,
            sessionId = "s",
            question = text,
            options = listOf(SessionTree.SessionChatRow.QuestionChoice("Yes", null)),
            custom = true,
            answer = null,
            answered = false,
        ),
        createdAt = createdAt,
    )

    private var asks by mutableStateOf(emptyList<DecisionAsk>())
    private var following by mutableStateOf(true)

    private fun band(): ComposeRig = mount {
        CompositionLocalProvider(LocalTranscriptFollowing provides following) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
                DecisionDock(
                    asks = asks,
                    sources = emptyList(),
                    actions = DecisionActions({ _, _, s -> s(false) }, { _, _, s -> s(false) }, null, null),
                ) { _, _, _ -> }
            }
        }
    }

    private fun ComposeRig.open() = bounds(DecisionCard.TestIds.CARD) != null
    private fun ComposeRig.says(text: String) = texts().any { text in it }

    @Test
    fun `asks arriving while reading collect, Review opens the newest`() {
        following = false
        asks = emptyList()
        val rig = band()
        asks = listOf(ask("c1", "First one?"))
        rig.pump()
        assertFalse("nothing opens", rig.open())
        assertTrue(rig.says("1 question"))
        asks = asks + ask("c2", "Second one?")
        rig.pump()
        assertFalse(rig.open())
        assertTrue(rig.says("2 questions"))
        rig.shoot("collected-reading")
        assertTrue(rig.click(DecisionCard.TestIds.COLLECTED))
        assertTrue(rig.open())
        assertTrue(rig.says("Second one?"))
        assertEquals(null, rig.bounds(DecisionCard.TestIds.COLLECTED))
    }

    @Test
    fun `following live and an ask from before the view opened both open`() {
        following = true
        asks = emptyList()
        val live = band()
        asks = listOf(ask("c3", "Live?"))
        live.pump()
        assertTrue(live.open())
        assertFalse(live.says("1 question"))

        following = false
        asks = listOf(ask("c4", "Waiting before?", createdAt = 1L))
        val late = band()
        assertTrue(late.open())
        assertTrue(late.says("Waiting before?"))
    }

    @Test
    fun `back at the tail a typed answer keeps its card in front`() {
        following = true
        asks = listOf(ask("c5", "Being answered?", createdAt = 1L))
        val rig = band()
        rig.click(DecisionCard.TestIds.ANSWER_FIELD)
        assertTrue(rig.type(DecisionCard.TestIds.ANSWER_FIELD, "half an answer"))
        following = false
        rig.pump()
        asks = asks + ask("c6", "Newer?")
        rig.pump()
        assertTrue(rig.says("1 question"))
        following = true
        rig.pump()
        assertEquals(null, rig.bounds(DecisionCard.TestIds.COLLECTED))
        assertTrue("the typed answer is still open", rig.says("half an answer") || rig.editable(DecisionCard.TestIds.ANSWER_FIELD))
        assertEquals("half an answer", DecisionDrafts.of("c5").text(DecisionCard.customField(DecisionCard.QUESTION_ID)))
    }
}
