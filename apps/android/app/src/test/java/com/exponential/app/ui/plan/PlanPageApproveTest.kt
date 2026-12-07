package com.exponential.app.ui.plan

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chat.PlanAnswer
import com.exponential.app.ui.components.DecisionAnswerMode
import com.exponential.app.ui.theme.ExponentialTheme
import java.util.concurrent.TimeUnit
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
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
 * #EXP-2550 (Danny 2026-12-06, Android plan page "Settings dialog, draft 2"):
 * the only question answered, Review's Approve stayed disabled. Here: THE
 * plan page, the question picked, Review, Approve enabled and pressed sends
 * the pick. Cause: builds before #EXP-2296 checked `approveDisabled` against
 * the row's legacy `questions` (no longer written) while the picks key by the
 * pages' questions (AnswerIssue.Unknown); the check now reads the questions
 * the card draws, so a row whose `questions` disagrees still approves.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class PlanPageApproveTest {
    @Before
    fun reset() = DecisionAnswerMode.reset()

    private val card = Json.parseToJsonElement(
        """{"kind":"plan","title":"Settings dialog, draft 2","pages":[
        {"title":"Layout","text":"One dialog, two tabs.","pictures":[],"question":null},
        {"title":"Behaviour","text":"Saves on change.","pictures":[],"question":null},
        {"title":null,"text":null,"pictures":[],"question":{"id":"build","prompt":"Build draft 2?","multi":false,"custom":true,"options":[{"label":"Yes, build it"},{"label":"Not yet"}]}}]}""",
    ) as JsonObject

    private fun row(id: String) = SessionTree.askRow(
        SessionTree.Message(id, "s", "agent", null, "", card, null, null, "2026-12-06T00:00:00.000Z"),
    ) as SessionTree.SessionChatRow.Plan

    private class Rig(val activity: ComponentActivity) {
        private val root: View get() = activity.window.decorView
        private val frame: Bitmap by lazy {
            val m = activity.resources.displayMetrics
            Bitmap.createBitmap(m.widthPixels, m.heightPixels, Bitmap.Config.ARGB_8888)
        }

        fun pump() {
            val m = activity.resources.displayMetrics
            repeat(12) {
                ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
                org.robolectric.shadows.ShadowTrace.reset()
                root.measure(View.MeasureSpec.makeMeasureSpec(m.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(m.heightPixels, View.MeasureSpec.EXACTLY))
                root.layout(0, 0, m.widthPixels, m.heightPixels)
                root.draw(Canvas(frame))
            }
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

        private fun clickable(tag: String) = nodes().filter {
            it.config.getOrNull(SemanticsProperties.TestTag) == tag && it.config.getOrNull(SemanticsActions.OnClick) != null
        }

        /** The clickable node under [tag] whose subtree reads [text] (null = any). */
        fun click(tag: String, text: String? = null): Boolean {
            val node = clickable(tag).firstOrNull { text == null || texts(it).contains(text) } ?: return false
            node.config[SemanticsActions.OnClick].action?.invoke()
            pump()
            return true
        }

        fun has(tag: String) = nodes().any { it.config.getOrNull(SemanticsProperties.TestTag) == tag }

        private fun texts(node: SemanticsNode): List<String> {
            val own = node.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text }
            return own + node.children.flatMap(::texts)
        }
    }

    private fun rig(row: SessionTree.SessionChatRow.Plan, decisions: MutableList<PlanAnswer>): Rig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                        PlanPageContent(PlanPageState(row, card), onDecidePlan = { _, d, settled -> decisions += d; settled(true) })
                    }
                }
            }
        }
        return Rig(activity).also { it.pump() }
    }

    private fun answerAndApprove(row: SessionTree.SessionChatRow.Plan) {
        val decisions = mutableListOf<PlanAnswer>()
        val rig = rig(row, decisions)
        assertTrue("Next to the question", rig.click(DecisionCard.TestIds.NEXT))
        assertTrue(rig.click(DecisionCard.TestIds.NEXT))
        assertTrue("the question's option", rig.click(DecisionCard.TestIds.OPTION, "Yes, build it"))
        assertTrue("Next to Review", rig.click(DecisionCard.TestIds.NEXT))
        assertTrue("Review draws Approve", rig.has(DecisionCard.TestIds.APPROVE))
        assertTrue("Approve is enabled and presses", rig.click("plan-card-decide"))
        val decision = decisions.single()
        assertTrue(decision.approved)
        assertEquals(mapOf("build" to listOf("Yes, build it")), decision.answers)
    }

    @Test
    fun `answering the only question enables Approve on Review`() = answerAndApprove(row("plan-approve"))

    @Test
    fun `a row whose legacy questions disagree with its pages still approves`() {
        // The shape builds before #EXP-2296 read from a pages-only card.
        val stale = row("plan-approve-stale").let { r -> r.copy(questions = emptyList()).also { it.pages = r.pages } }
        answerAndApprove(stale)
    }
}
