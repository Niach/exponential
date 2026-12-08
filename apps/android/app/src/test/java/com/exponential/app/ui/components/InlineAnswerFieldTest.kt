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
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chat.AskAnswer
import com.exponential.app.ui.chat.PlanAnswer
import com.exponential.app.ui.plan.PlanPageContent
import com.exponential.app.ui.plan.PlanPageState
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2550 (decision-card.json INLINE ANSWER FIELD): a waiting card's answer
 * is typed IN THE CARD. A tap on the answer row grows it in place into a
 * multi-line field with the focus; the text is the card's draft and the sent
 * answer; an empty field collapses on blur; THE composer is never touched.
 * With the keyboard up the band stays under the header with the header,
 * the focused field and Send answer in view; THE plan page types in place.
 * The band mirrors the session view's (DecisionBandBoundsTest).
 * `EXP_ANDROID_SHOTS=<dir>` also writes `inline-answer-*.png`.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class InlineAnswerFieldTest {
    private val header = 64
    private val screen = 915
    private val composer = 64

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

    private val planCard = kotlinx.serialization.json.Json.parseToJsonElement(
        """{"kind":"plan","title":"Settings dialog","pages":[{"title":"Intro","text":"The plan.","pictures":[],"question":null},{"title":"Layout","text":"Two screens.","pictures":[],"question":null},{"title":null,"text":null,"pictures":[],"question":{"id":"q-layout","prompt":"Which layout?","multi":false,"custom":true,"options":[{"label":"Two columns"},{"label":"One column"}]}}]}""",
    ) as kotlinx.serialization.json.JsonObject

    // #EXP-2296: a stored plan card is pages only; the row reads it whole.
    private fun plan(id: String) = SessionTree.askRow(
        SessionTree.Message(id, "s", "agent", null, "", planCard, null, null, "2026-12-03T00:00:00.000Z"),
    ) as SessionTree.SessionChatRow.Plan

    private class Rig(val activity: ComponentActivity) {
        val root: View get() = activity.window.decorView
        var focus: FocusManager? = null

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

        private fun tagged(tag: String) = nodes().filter { it.config.getOrNull(SemanticsProperties.TestTag) == tag }

        /** Press the tagged node's click (false = nothing to press). */
        fun click(tag: String): Boolean {
            val node = tagged(tag).firstOrNull { it.config.getOrNull(SemanticsActions.OnClick) != null } ?: return false
            node.config[SemanticsActions.OnClick].action?.invoke()
            pump()
            return true
        }

        /** Types [text] into the tagged (expanded) field (false = no field). */
        fun type(tag: String, text: String): Boolean {
            val node = tagged(tag).firstOrNull { it.config.getOrNull(SemanticsActions.SetText) != null } ?: return false
            node.config[SemanticsActions.SetText].action?.invoke(AnnotatedString(text))
            pump()
            return true
        }

        /** Presses the tagged node, then lets [sleepMs] of WALL-CLOCK time pass
         *  mid-animation (a slow runner) before pumping. */
        fun clickSleeping(tag: String, sleepMs: Long) {
            val node = tagged(tag).first { it.config.getOrNull(SemanticsActions.OnClick) != null }
            node.config[SemanticsActions.OnClick].action?.invoke()
            ShadowLooper.idleMainLooper(32, TimeUnit.MILLISECONDS)
            Thread.sleep(sleepMs)
            pump()
        }

        fun editable(tag: String) = tagged(tag).any { it.config.getOrNull(SemanticsActions.SetText) != null }

        fun focused(tag: String) = tagged(tag).any { it.config.getOrNull(SemanticsProperties.Focused) == true }

        fun enabled(tag: String) = tagged(tag).any { it.config.getOrNull(SemanticsActions.OnClick) != null }

        fun texts(): List<String> = nodes().flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }

        /** A tagged node's bounds in dp (the largest), null = not drawn. */
        fun bounds(tag: String): Rect? {
            val density = activity.resources.displayMetrics.density
            val r = tagged(tag).maxByOrNull { it.boundsInRoot.width * it.boundsInRoot.height }?.boundsInRoot ?: return null
            return Rect(r.left / density, r.top / density, r.right / density, r.bottom / density)
        }

        fun blur() {
            focus?.clearFocus(force = true)
            pump()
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

    private val controllers = mutableListOf<org.robolectric.android.controller.ActivityController<ComponentActivity>>()

    /** A test must end with Compose's main dispatcher drained: a focused
     *  field's caret keeps a dispatch pending, and Robolectric's looper reset
     *  between tests would drop it, starving every later test's recomposition. */
    @After
    fun destroy() {
        rigs.forEach { it.blur() }
        controllers.forEach { it.pause().stop().destroy() }
        repeat(10) {
            ShadowLooper.idleMainLooper(100, TimeUnit.MILLISECONDS)
            org.robolectric.shadows.ShadowTrace.reset()
        }
    }
    private val rigs = mutableListOf<Rig>()

    private fun mount(content: @Composable (Rig) -> Unit): Rig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).also { controllers += it }
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        val rig = Rig(activity).also { rigs += it }
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    val focus = LocalFocusManager.current
                    SideEffect { rig.focus = focus }
                    content(rig)
                }
            }
        }
        return rig.also { it.pump() }
    }

    /** The session view's band: the header on top, the Dock + THE composer
     *  bottom-aligned over the keyboard's inset (AgentSessionScreen). */
    private fun rig(asks: List<DecisionAsk>, actions: DecisionActions, keyboard: Int = 0): Rig = mount {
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

    /** THE composer stand-in: a card never changes it. */
    @Composable
    private fun Composer() {
        Box(Modifier.fillMaxWidth().height(composer.dp).background(Color(0xFF2A2A2A))) { Text("Reply…", Modifier.padding(16.dp)) }
    }

    // Settled as failed: an acked card spins until its row flips (an endless
    // animation Robolectric's paused clock would spin on).
    private fun actions(answers: MutableList<AskAnswer> = mutableListOf(), plans: MutableList<PlanAnswer> = mutableListOf()) = DecisionActions(
        onAnswer = { _, a, settled -> answers += a; settled(false) },
        onDecidePlan = { _, d, settled -> plans += d; settled(false) },
        onDismiss = { _, settled -> settled(false) },
        onOpenFull = { _, _ -> },
    )

    private val other = DecisionCard.TestIds.ANSWER_FIELD

    @Test
    fun `a tap expands the field in place and the typed text is the sent answer`() {
        val q = question("inline-q")
        val answers = mutableListOf<AskAnswer>()
        val rig = rig(listOf(DecisionAsk(q)), actions(answers))
        val rest = rig.bounds(other)
        assertTrue("the card draws the one-line row ($rest)", rest != null && rest.height < 48)
        assertTrue("at rest it is no text field", !rig.editable(other))
        assertTrue(rig.click(other))
        val open = rig.bounds(other)
        assertTrue("it grew to at least fieldMinLines ($open)", open != null && open.height >= 3 * 18)
        assertTrue("the field took the focus", rig.focused(other))
        assertTrue("the expanded field carries the paperclip", rig.bounds(DecisionCard.TestIds.ATTACH) != null)
        val text = "Herbs first,\nthen dungeons at night"
        assertTrue(rig.type(other, text))
        assertEquals("the text is the card's draft", text, DecisionDrafts.of(q.id).text(DecisionCard.customField(DecisionCard.QUESTION_ID)))
        assertTrue("THE composer is untouched", rig.texts().contains("Reply…"))
        assertTrue("the typed text arms Send answer", rig.enabled(DecisionCard.TestIds.ANSWER))
        assertTrue(rig.click(DecisionCard.TestIds.ANSWER))
        assertEquals(text, answers.single().answer)
    }

    @Test
    fun `an empty field collapses on blur, a field with text stays open`() {
        val q = question("inline-blur")
        val rig = rig(listOf(DecisionAsk(q)), actions())
        val rest = rig.bounds(other)!!
        rig.click(other)
        assertTrue(rig.editable(other))
        rig.blur()
        assertTrue("empty + blurred = the row again", !rig.editable(other))
        assertEquals(rest.height, rig.bounds(other)!!.height, 1f)
        rig.click(other)
        rig.type(other, "Only herbs")
        rig.blur()
        assertTrue("holding text, it stays expanded", rig.editable(other))
        assertEquals("Only herbs", DecisionDrafts.of(q.id).text(DecisionCard.customField(DecisionCard.QUESTION_ID)))
    }

    @Test
    fun `a plan question and Review's notes are typed in the card`() {
        val p = plan("inline-plan")
        val plans = mutableListOf<PlanAnswer>()
        val rig = rig(listOf(DecisionAsk(p)), actions(plans = plans))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue("on the question's step", rig.texts().contains("3 / 4"))
        assertTrue(rig.click(other))
        assertTrue(rig.type(other, "A sidebar"))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue("Review", rig.texts().contains("4 / 4"))
        assertTrue(rig.click(DecisionCard.TestIds.NOTES))
        assertTrue(rig.type(DecisionCard.TestIds.NOTES, "Keep it light"))
        assertEquals("Keep it light", DecisionDrafts.of(p.id).notes)
        assertTrue(plans.isEmpty())
        assertTrue("Approve", rig.click("plan-card-decide"))
        val decision = plans.single()
        assertEquals(mapOf("q-layout" to listOf("A sidebar")), decision.answers)
        assertEquals("Keep it light", decision.feedback)
    }

    @Test
    fun `typing with the keyboard up keeps the header, the field and Send in view`() {
        val q = question("inline-keyboard")
        val keyboard = 330
        val rig = rig(listOf(DecisionAsk(q)), actions(), keyboard = keyboard)
        assertTrue(rig.click(other))
        rig.type(other, List(6) { "line ${it + 1} of a long answer" }.joinToString("\n"))
        rig.pump()
        rig.shoot("inline-answer-keyboard")
        val card = rig.bounds(DecisionCard.TestIds.CARD)!!
        val field = rig.bounds(other)
        val send = rig.bounds(DecisionCard.TestIds.ANSWER)
        val headline = rig.bounds(DECISION_HEADLINE_TAG)
        val composerTop = screen - keyboard - composer + 1f
        println("EXP-2550 card=$card field=$field send=$send headline=$headline")
        assertTrue("the card stays under the header ($card)", card.top >= header - 1)
        assertTrue("the card ends over THE composer ($card)", card.bottom <= composerTop)
        assertTrue("the headline keeps its first line ($headline)", headline != null && headline.height >= 20 && headline.top >= header - 1)
        assertTrue("the field is in view ($field)", field != null && field.height >= 3 * 18 && field.top >= card.top && field.bottom <= card.bottom + 1)
        assertTrue("Send answer is in view ($send)", send != null && send.height > 0 && send.bottom <= composerTop && send.top >= header)
        assertTrue("the field is still focused", rig.focused(other))
    }

    @Test
    fun `the inline question card types in place, never in THE composer`() {
        val q = question("inline-card").copy(question = "How should the WoW Bot spend the evening?")
        val front = question("inline-front").copy(question = "Ship tonight?", custom = false)
        DecisionDrafts.of(q.id).fields[DecisionCard.customField(DecisionCard.QUESTION_ID)] = TextFieldValue("Herbs first")
        val rig = mount {
            Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                Box(Modifier.weight(1f).fillMaxWidth().padding(12.dp)) {
                    com.exponential.app.ui.chat.ChatAskCard(q, onAnswer = { _, _, _ -> }, onDecidePlan = { _, _, _ -> })
                }
                Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 6.dp)) {
                    DecisionDock(asks = listOf(DecisionAsk(q), DecisionAsk(front)), sources = emptyList(), actions = actions()) { _, _, _ -> }
                }
                Composer()
            }
        }
        assertTrue("the inline card reads the card's ONE draft", rig.texts().contains("Herbs first"))
        assertTrue(rig.click(other))
        assertTrue("it grew in place", rig.editable(other))
        assertTrue(rig.type(other, "Herbs first, then bed"))
        rig.shoot("inline-answer-inline-card")
        assertEquals("Herbs first, then bed", DecisionDrafts.of(q.id).text(DecisionCard.customField(DecisionCard.QUESTION_ID)))
        assertTrue("THE composer is untouched", rig.texts().contains("Reply…"))
    }

    @Test
    fun `THE plan page types in place over the keyboard`() {
        val p = plan("inline-plan-page")
        val keyboard = 330
        val rig = mount {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(bottom = keyboard.dp)) {
                PlanPageContent(PlanPageState(p, planCard), onDecidePlan = { _, _, settled -> settled(true) })
            }
        }
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(other))
        assertTrue("the page's field grew in place", rig.editable(other) && rig.focused(other))
        assertTrue(rig.type(other, "A sidebar with the tabs\nand a footer"))
        rig.shoot("inline-answer-plan-page")
        assertEquals("A sidebar with the tabs\nand a footer", DecisionDrafts.of(p.id).text(DecisionCard.customField("q-layout")))
        val field = rig.bounds(other)!!
        val next = rig.bounds(DecisionCard.TestIds.NEXT)!!
        assertTrue("the field is over the keyboard ($field)", field.bottom <= screen - keyboard + 1 && field.top >= 0)
        assertTrue("the footer stays ($next)", next.bottom <= screen - keyboard + 1 && next.height > 0)
    }

    // #EXP-2559: the field's scroll into view waits on the frame clock. On
    // the wall clock (`delay`), it landed during Next's page animation on a
    // slow runner and pulled the pager back off Review.
    @Test
    fun `wall-clock time passing during Next never pulls the card back`() {
        val p = plan("inline-plan-slow")
        val rig = rig(listOf(DecisionAsk(p)), actions())
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(other))
        assertTrue(rig.type(other, "A sidebar"))
        rig.clickSleeping(DecisionCard.TestIds.NEXT, sleepMs = 400)
        assertTrue("Review", rig.texts().contains("4 / 4"))
        assertTrue("Review's notes are drawn", rig.click(DecisionCard.TestIds.NOTES))
    }
}
