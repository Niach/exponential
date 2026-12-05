package com.exponential.app.ui.components

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chat.AskAnswer
import com.exponential.app.ui.chat.PlanAnswer
import com.exponential.app.ui.session.AnswerComposer
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2382 (decision-card.json ANSWER MODE): a waiting card's answer is typed
 * in THE session composer ([AnswerComposer] = the steer composer in answer
 * mode). Send = the field's step action (question: Send answer; plan
 * question: keep + Next; notes: keep + leave); leaving keeps the text; with
 * the keyboard up the header is never overlapped and Send stays on screen.
 * The band mirrors the session view's (DecisionBandBoundsTest).
 * `EXP_ANDROID_SHOTS=<dir>` also writes `answer-mode-*.png`.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class AnswerModeTest {
    private val header = 64
    private val screen = 915

    @Before
    fun reset() = DecisionAnswerMode.reset()

    private fun question(id: String) = SessionTree.SessionChatRow.Question(
        id = id,
        sessionId = "s",
        question = "How should the WoW Bot spend the evening?\n\n" + List(8) {
            "The bot can queue for dungeons, farm herbs in Nagrand or level a profession; each choice changes the gold per hour and the risk of a report."
        }.joinToString("\n\n"),
        options = listOf(
            SessionTree.SessionChatRow.QuestionChoice("Dungeons", "Fast XP, risky"),
            SessionTree.SessionChatRow.QuestionChoice("Herb farming", "Steady gold"),
        ),
        custom = true,
        answer = null,
        answered = false,
    )

    // #EXP-2296: a stored plan card is pages only; the row reads it whole.
    private fun plan(id: String) = SessionTree.askRow(
        SessionTree.Message(
            id, "s", "agent", null, "",
            kotlinx.serialization.json.Json.parseToJsonElement(
                """{"kind":"plan","pages":[{"title":"Intro","text":"The plan.","pictures":[],"question":null},{"title":"Layout","text":"Two screens.","pictures":[],"question":null},{"title":null,"text":null,"pictures":[],"question":{"id":"q-layout","prompt":"Which layout?","multi":false,"custom":true,"options":[{"label":"Two columns"},{"label":"One column"}]}}]}""",
            ) as kotlinx.serialization.json.JsonObject,
            null, null, "2026-12-03T00:00:00.000Z",
        ),
    ) as SessionTree.SessionChatRow.Plan

    private class Rig(val activity: ComponentActivity) {
        val root: View get() = activity.window.decorView

        fun pump() {
            val metrics = activity.resources.displayMetrics
            repeat(12) {
                ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
                // The focused field's caret blinks every frame: Robolectric's
                // trace log would grow without bound.
                org.robolectric.shadows.ShadowTrace.reset()
                root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
                root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
                root.draw(Canvas(frame))
            }
        }

        private val frame: Bitmap by lazy {
            val metrics = activity.resources.displayMetrics
            Bitmap.createBitmap(metrics.widthPixels, metrics.heightPixels, Bitmap.Config.ARGB_8888)
        }

        private fun composeRoot(view: View): ViewRootForTest? {
            if (view is ViewRootForTest) return view
            if (view is ViewGroup) for (i in 0 until view.childCount) composeRoot(view.getChildAt(i))?.let { return it }
            return null
        }

        private fun nodes(): List<SemanticsNode> {
            val out = mutableListOf<SemanticsNode>()
            fun walk(node: SemanticsNode) {
                out += node
                node.children.forEach(::walk)
            }
            walk(composeRoot(root)!!.semanticsOwner.unmergedRootSemanticsNode)
            return out
        }

        /** Press the tagged node's click (null = nothing to press). */
        fun click(tag: String): Boolean {
            val node = nodes().firstOrNull { it.config.getOrNull(SemanticsProperties.TestTag) == tag && it.config.getOrNull(androidx.compose.ui.semantics.SemanticsActions.OnClick) != null }
                ?: return false
            node.config[androidx.compose.ui.semantics.SemanticsActions.OnClick].action?.invoke()
            return true
        }

        fun texts(): List<String> = nodes().flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }

        /** A tagged node's bounds in dp, null = not drawn. */
        fun bounds(tag: String): Rect? {
            val density = activity.resources.displayMetrics.density
            val all = nodes().filter { it.config.getOrNull(SemanticsProperties.TestTag) == tag }
            val r = all.maxByOrNull { it.boundsInRoot.width * it.boundsInRoot.height }?.boundsInRoot ?: return null
            return Rect(r.left / density, r.top / density, r.right / density, r.bottom / density)
        }

        fun shoot(name: String) {
            val dir = System.getenv("EXP_ANDROID_SHOTS")?.takeIf { it.isNotBlank() } ?: return
            val metrics = activity.resources.displayMetrics
            val bitmap = Bitmap.createBitmap(metrics.widthPixels, metrics.heightPixels, Bitmap.Config.ARGB_8888)
            root.draw(Canvas(bitmap))
            File(dir).mkdirs()
            File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }

    /** The session view's band: the header on top, the Dock + THE composer
     *  bottom-aligned over the keyboard's inset (AgentSessionScreen). */
    private fun rig(asks: List<DecisionAsk>, actions: DecisionActions, keyboard: Int = 0): Rig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                        Box(Modifier.fillMaxWidth().height(header.dp).background(Color(0xFF1F1F1F))) { Text("WoW Bot", Modifier.padding(16.dp)) }
                        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(top = header.dp, bottom = keyboard.dp)) {
                            Column(Modifier.fillMaxWidth()) {
                                Column(Modifier.weight(1f, fill = false).fillMaxWidth().padding(horizontal = 12.dp)) {
                                    Box(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 6.dp)) {
                                        DecisionDock(asks = asks, sources = emptyList(), actions = actions) { _, _, _ -> }
                                    }
                                }
                                Composer()
                            }
                        }
                    }
                }
            }
        }
        return Rig(activity).also { it.pump() }
    }

    /** #EXP-2404: the transcript's inline question card over the band
     *  (whose front is another ask) and THE composer. */
    private fun inlineRig(inline: SessionTree.SessionChatRow, asks: List<DecisionAsk>, actions: DecisionActions): Rig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                        Box(Modifier.weight(1f).fillMaxWidth().padding(12.dp)) {
                            com.exponential.app.ui.chat.ChatAskCard(inline, onAnswer = { _, _, _ -> }, onDecidePlan = { _, _, _ -> })
                        }
                        Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 6.dp)) {
                            DecisionDock(asks = asks, sources = emptyList(), actions = actions) { _, _, _ -> }
                        }
                        Composer()
                    }
                }
            }
        }
        return Rig(activity).also { it.pump() }
    }

    @Composable
    private fun Composer() {
        var expanded by remember { mutableStateOf(true) }
        val answer = DecisionAnswerMode.binding
        if (answer != null) {
            AnswerComposer(answer = answer, focusKey = DecisionAnswerMode.starts, expanded = expanded, onExpandedChange = { expanded = it })
        } else {
            Box(Modifier.fillMaxWidth().height(64.dp).background(Color(0xFF2A2A2A))) { Text("Reply…", Modifier.padding(16.dp)) }
        }
    }

    private fun actions(answers: MutableList<AskAnswer> = mutableListOf(), plans: MutableList<PlanAnswer> = mutableListOf()) = DecisionActions(
        onAnswer = { _, a, settled -> answers += a; settled(true) },
        onDecidePlan = { _, d, settled -> plans += d; settled(true) },
        onDismiss = { _, settled -> settled(false) },
        onOpenFull = { _, _ -> },
    )

    @Test
    fun `a question's answer is typed in the composer and Send answers the card`() {
        val q = question("answer-q")
        val answers = mutableListOf<AskAnswer>()
        val rig = rig(listOf(DecisionAsk(q)), actions(answers))
        assertTrue("the card draws the tap row", rig.bounds(DecisionCard.TestIds.ANSWER_FIELD) != null)
        assertNull("no answering chip yet", rig.bounds(DecisionCard.TestIds.ANSWERING))
        val field = DecisionCard.customField(DecisionCard.QUESTION_ID)
        DecisionAnswerMode.start(q.id, field)
        rig.pump()
        assertNotNull("the band's card published the binding", DecisionAnswerMode.binding)
        val binding = DecisionAnswerMode.binding!!
        assertEquals("How should the WoW Bot spend the evening?", binding.label)
        assertTrue(rig.texts().contains("Answering: How should the WoW Bot spend the evening?"))
        assertTrue("the composer's placeholder", rig.texts().contains(DecisionCard.Copy.ANSWER_PLACEHOLDER))
        binding.setValue(TextFieldValue("Herbs first,\nthen dungeons at night", TextRange(34)))
        rig.pump()
        DecisionAnswerMode.binding!!.send()
        rig.pump()
        assertEquals("Herbs first,\nthen dungeons at night", answers.single().answer)
        assertNull("answered = answer mode left", DecisionAnswerMode.target)
    }

    @Test
    fun `leaving keeps the typed text in the card's row`() {
        val q = question("answer-leave")
        val rig = rig(listOf(DecisionAsk(q)), actions())
        val field = DecisionCard.customField(DecisionCard.QUESTION_ID)
        DecisionAnswerMode.start(q.id, field)
        rig.pump()
        DecisionAnswerMode.binding!!.setValue(TextFieldValue("Only herbs"))
        rig.pump()
        DecisionAnswerMode.leave()
        rig.pump()
        assertNull(DecisionAnswerMode.binding)
        assertNull("the chip is gone", rig.bounds(DecisionCard.TestIds.ANSWERING))
        assertEquals("Only herbs", DecisionDrafts.of(q.id).text(field))
        assertTrue("the tap row shows the text", rig.texts().contains("Only herbs"))
        assertTrue("the chat's composer is back", rig.texts().contains("Reply…"))
    }

    @Test
    fun `a plan question's Send keeps the text and goes Next, notes Send leaves`() {
        val p = plan("answer-plan")
        val plans = mutableListOf<PlanAnswer>()
        val rig = rig(listOf(DecisionAsk(p)), actions(plans = plans))
        val field = DecisionCard.customField("q-layout")
        // The plan page's way back names the step; here the field's own.
        DecisionAnswerMode.start(p.id, field)
        rig.pump()
        assertTrue("the card is on the question's step", rig.texts().contains("3 / 4"))
        assertEquals("Answering: Which layout?", DecisionCard.answeringChip(DecisionAnswerMode.binding!!.label))
        DecisionAnswerMode.binding!!.setValue(TextFieldValue("A sidebar"))
        rig.pump()
        DecisionAnswerMode.binding!!.send()
        rig.pump()
        assertNull(DecisionAnswerMode.target)
        assertEquals("A sidebar", DecisionDrafts.of(p.id).text(field))
        assertTrue("Next: Review", rig.texts().contains("4 / 4"))
        assertTrue(plans.isEmpty())
        DecisionAnswerMode.start(p.id, DecisionCard.NOTES_FIELD)
        rig.pump()
        DecisionAnswerMode.binding!!.setValue(TextFieldValue("Keep it light"))
        rig.pump()
        DecisionAnswerMode.binding!!.send()
        rig.pump()
        assertNull(DecisionAnswerMode.target)
        assertEquals("Keep it light", DecisionDrafts.of(p.id).notes)
        assertTrue("still on Review, undecided", rig.texts().contains("4 / 4") && plans.isEmpty())
    }

    @Test
    fun `answering with the keyboard up keeps the header and Send visible`() {
        val q = question("answer-keyboard")
        val keyboard = 330
        val rig = rig(listOf(DecisionAsk(q)), actions(), keyboard = keyboard)
        DecisionAnswerMode.start(q.id, DecisionCard.customField(DecisionCard.QUESTION_ID))
        rig.pump()
        DecisionAnswerMode.binding!!.setValue(TextFieldValue(List(6) { "line ${it + 1} of a long answer" }.joinToString("\n")))
        rig.pump()
        rig.shoot("answer-mode-keyboard")
        val card = rig.bounds(DecisionCard.TestIds.CARD)
        val send = rig.bounds("steer-options-line")
        val chip = rig.bounds(DecisionCard.TestIds.ANSWERING)
        println("EXP-2382 card=$card send=$send chip=$chip")
        assertTrue("the card stays under the header ($card)", card != null && card.top >= header - 1)
        assertTrue("Send is drawn over the keyboard ($send)", send != null && send.height > 0 && send.bottom <= screen - keyboard + 1 && send.top >= header)
        assertTrue("the chip is drawn ($chip)", chip != null && chip.top >= header - 1)
    }

    @Test
    fun `a squeezed card shows its header and the picked line`() {
        val q = question("answer-compact")
        DecisionDrafts.of(q.id).picks[DecisionCard.QUESTION_ID] = setOf("Herb farming")
        // A tall keyboard leaves the band less than `answerMinBody` of body.
        val rig = rig(listOf(DecisionAsk(q)), actions(), keyboard = 560)
        DecisionAnswerMode.start(q.id, DecisionCard.customField(DecisionCard.QUESTION_ID))
        rig.pump()
        rig.shoot("answer-mode-compact")
        assertTrue("the picked line: ${rig.texts()}", rig.texts().contains("Picked: Herb farming"))
        assertNull("no footer in the compact card", rig.bounds(DecisionCard.TestIds.ANSWER))
        val send = rig.bounds("steer-options-line")
        assertTrue("Send stays ($send)", send != null && send.bottom <= screen - 560 + 1)
    }

    @Test
    fun `a tap on the inline card's answer row puts THE composer into answer mode`() {
        val q = question("inline-q").copy(question = "How should the WoW Bot spend the evening?")
        val other = question("inline-other").copy(question = "Ship tonight?", custom = false)
        DecisionDrafts.of(q.id).fields[DecisionCard.customField(DecisionCard.QUESTION_ID)] = TextFieldValue("Herbs first")
        val rig = inlineRig(q, listOf(DecisionAsk(q), DecisionAsk(other)), actions())
        rig.shoot("answer-mode-inline")
        assertTrue("the inline card reads the card's ONE draft", rig.texts().contains("Herbs first"))
        assertTrue("the inline card draws THE tap row", rig.click(DecisionCard.TestIds.ANSWER_FIELD))
        rig.pump()
        rig.shoot("answer-mode-inline-answering")
        assertEquals(AnswerTarget(q.id, DecisionCard.customField(DecisionCard.QUESTION_ID), 0), DecisionAnswerMode.target)
        assertEquals("the band brought the card open to its front and published it", q.id, DecisionAnswerMode.binding?.rowId)
        assertEquals("Herbs first", DecisionAnswerMode.binding!!.value.text)
        assertTrue(rig.texts().contains("Answering: How should the WoW Bot spend the evening?"))
    }
}
