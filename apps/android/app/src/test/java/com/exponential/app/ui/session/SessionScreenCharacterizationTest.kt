package com.exponential.app.ui.session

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
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.ComposerAddFileChoice
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.domain.Dock
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.QuestionOption
import com.exponential.app.domain.TURN_STATE_STARTED
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.components.RigActivities
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2488: pins what the session screen's pieces draw BEFORE
 * `AgentSessionScreen.kt` is split by area (a move only): THE steer composer's
 * states (Send ⇄ Stop, a down stream, Send off, folded), the question card's
 * decisions (answerable, locked, read-only, retry, resolved, plan) and the
 * Dock (a banner shows, nothing = no card; the live tail's Working row).
 * `EXP_ANDROID_SHOTS=<dir>` also writes `session-*.png`: the same frames
 * before and after the split must be byte-identical.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class SessionScreenCharacterizationTest {
    @get:Rule
    val activities = RigActivities()

    // ── The rig (AnswerModeTest's) ──────────────────────────────────────────

    private class Rig(val activity: ComponentActivity) {
        val root: View get() = activity.window.decorView

        fun pump() {
            val metrics = activity.resources.displayMetrics
            repeat(12) {
                ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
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

        private fun subtreeTexts(node: SemanticsNode): List<String> =
            node.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } + node.children.flatMap(::subtreeTexts)

        fun texts(): List<String> = nodes().flatMap { n ->
            n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } +
                listOfNotNull(n.config.getOrNull(SemanticsProperties.EditableText)?.text)
        }

        fun hasTag(tag: String): Boolean = nodes().any { it.config.getOrNull(SemanticsProperties.TestTag) == tag }

        private fun subtreeDescriptions(node: SemanticsNode): List<String> =
            node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty() + node.children.flatMap(::subtreeDescriptions)

        /** The innermost clickable node holding an icon described [description]; null = not drawn. */
        fun described(description: String): SemanticsNode? =
            nodes().filter { it.config.getOrNull(SemanticsActions.OnClick) != null && description in subtreeDescriptions(it) }
                .minByOrNull { subtreeDescriptions(it).size + subtreeTexts(it).size }

        /** Every clickable node's texts, for a failure message. */
        fun clickables(): String =
            nodes().filter { it.config.getOrNull(SemanticsActions.OnClick) != null }
                .joinToString(" | ") { (subtreeTexts(it) + subtreeDescriptions(it)).joinToString(",") }

        fun enabled(node: SemanticsNode): Boolean = node.config.getOrNull(SemanticsProperties.Disabled) == null

        /** The innermost clickable node drawing [text] (or the text's nearest
         *  clickable ancestor); null = none. */
        fun clickableWith(text: String): SemanticsNode? =
            nodes().filter { it.config.getOrNull(SemanticsActions.OnClick) != null && text in subtreeTexts(it) }
                .minByOrNull { subtreeTexts(it).size }
                ?: nodes().firstOrNull { text in it.config.getOrNull(SemanticsProperties.Text).orEmpty().map { t -> t.text } }
                    ?.let { generateSequence(it) { n -> n.parent }.firstOrNull { n -> n.config.getOrNull(SemanticsActions.OnClick) != null } }

        fun click(node: SemanticsNode) {
            node.config[SemanticsActions.OnClick].action?.invoke()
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

    private fun rig(content: @Composable androidx.compose.foundation.layout.BoxScope.() -> Unit): Rig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = activities.setup(controller)
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) { content() }
                }
            }
        }
        return Rig(activity).also { it.pump() }
    }

    // ── THE steer composer ──────────────────────────────────────────────────

    private class Calls {
        var sends = 0
        var interrupts = 0
    }

    private val menu = SessionComposerMenu(
        agent = DEFAULT_AGENT,
        effort = "",
        computerUse = false,
        canComputerUse = false,
        mcpServers = emptyList(),
        mcpServerIds = emptyList(),
        issues = emptyList(),
        readOnly = false,
        onConfigure = {},
    )

    private fun composer(
        text: String,
        calls: Calls = Calls(),
        expanded: Boolean = true,
        live: Boolean = true,
        working: Boolean = false,
        sending: Boolean = false,
        sendDisabled: Boolean = false,
    ): Rig = rig {
        val attach = androidx.compose.runtime.remember { ComposerAttachPicker(ComposerAddFileChoice.visible(hasCamera = true)) {} }
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(bottom = 16.dp)) {
            SteerComposer(
                value = TextFieldValue(text, TextRange(text.length)),
                onValueChange = {},
                onValueRewrite = {},
                pendingImages = emptyList(),
                sending = sending,
                live = live,
                working = working,
                onInterrupt = { calls.interrupts++ },
                sendDisabled = sendDisabled,
                expanded = expanded,
                onExpandedChange = {},
                attach = attach,
                menu = menu,
                onRemoveImage = {},
                onSend = { calls.sends++ },
                model = "opus",
                modelPickable = true,
                onPickModel = {},
                contextPercent = 42,
                hasUsage = true,
                onOpenUsage = {},
                trailing = null,
            )
        }
    }

    @Test
    fun aDraftWhileLiveSends() {
        val calls = Calls()
        val r = composer("Fix the login redirect", calls)
        r.shoot("session-composer-text")
        val send = r.described("Send")
        assertNotNull(send)
        send!!
        assertNull(r.described("Stop"))
        assertTrue(r.enabled(send))
        assertTrue(r.hasTag("steer-options-line"))
        assertTrue(r.hasTag("steer-context-ring"))
        r.click(send)
        assertEquals(1, calls.sends)
        assertEquals(0, calls.interrupts)
    }

    @Test
    fun nothingTypedWhileWorkingIsAStop() {
        val calls = Calls()
        val r = composer("", calls, working = true)
        r.shoot("session-composer-stop")
        assertNull(r.described("Send"))
        val stop = r.described("Stop")!!
        assertTrue(r.enabled(stop))
        r.click(stop)
        assertEquals(1, calls.interrupts)
        assertEquals(0, calls.sends)
    }

    @Test
    fun aDraftWhileWorkingStillSends() {
        val r = composer("And add a test", working = true)
        assertNull(r.described("Stop"))
        assertTrue(r.enabled(r.described("Send")!!))
    }

    @Test
    fun aDownStreamKeepsTheDraftButCannotSend() {
        val calls = Calls()
        val r = composer("Typed while offline", calls, live = false)
        r.shoot("session-composer-reconnecting")
        assertTrue(r.texts().any { it == "Typed while offline" })
        val send = r.described("Send")!!
        assertFalse(r.enabled(send))
        // A down stream never shows Stop, even mid-turn.
        val idle = composer("", live = false, working = true)
        assertNull(idle.described("Stop"))
        assertTrue(idle.texts().any { it.endsWith("(reconnecting…)") })
    }

    @Test
    fun emptyOrSendingOrDisabledCannotSend() {
        assertFalse(composer("").let { it.enabled(it.described("Send")!!) })
        assertFalse(composer("   ").let { it.enabled(it.described("Send")!!) })
        assertFalse(composer("Hi", sendDisabled = true).let { it.enabled(it.described("Send")!!) })
        // #EXP-2370: sendDisabled keeps Stop.
        assertTrue(composer("", working = true, sendDisabled = true).let { it.enabled(it.described("Stop")!!) })
    }

    @Test
    fun foldedEmptyComposerIsTheCapsule() {
        val r = composer("", expanded = false)
        r.shoot("session-composer-folded")
        assertTrue(r.hasTag("steer-composer-capsule"))
        assertFalse(r.hasTag("steer-options-line"))
        assertTrue(r.texts().any { it == com.exponential.app.domain.STEER_COMPOSER_PLACEHOLDER })
    }

    // ── The question card's decisions ───────────────────────────────────────

    private fun question(
        planMode: Boolean = false,
        resolved: Boolean = false,
        answer: String? = null,
        multi: Boolean = false,
        header: String? = "Database",
    ) = AgentFeedItem.Question(
        id = 7L,
        text = if (planMode) "## Plan\n1. Move the files\n2. Keep the pixels" else "Which database should the sync use?",
        options = listOf(
            QuestionOption("Postgres", "1", "The one we run"),
            QuestionOption("SQLite", "2"),
            QuestionOption("Type something.", "3", freeText = true),
        ),
        multiSelect = multi,
        planMode = planMode,
        resolved = resolved,
        answer = answer,
        wireId = "q-7",
        header = header,
    )

    private fun card(
        item: AgentFeedItem.Question,
        active: Boolean = true,
        answerEnabled: Boolean = true,
        state: AnswerState? = null,
        answers: MutableList<Pair<List<String>, String?>> = mutableListOf(),
    ): Rig = rig {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            QuestionCard(
                item = item,
                active = active,
                answerEnabled = answerEnabled,
                state = state,
                stepLabel = null,
                onAnswer = { keys, text -> answers += keys to text },
            )
        }
    }

    @Test
    fun anAnswerableCardSendsThePickedKey() {
        val answers = mutableListOf<Pair<List<String>, String?>>()
        val r = card(question(), answers = answers)
        r.shoot("session-question-card")
        assertTrue(r.hasTag("agent-feed-question"))
        assertTrue(r.texts().contains("Database"))
        assertTrue(r.texts().contains("Postgres"))
        r.click(r.clickableWith("SQLite")!!)
        assertEquals(listOf(listOf("2") to null), answers)
    }

    @Test
    fun theFreeTextRowOpensAFieldInsteadOfSending() {
        val answers = mutableListOf<Pair<List<String>, String?>>()
        val r = card(question(), answers = answers)
        r.click(r.clickableWith("Type something.")!!)
        assertTrue(answers.isEmpty())
    }

    @Test
    fun aLockedCardSaysAnsweringAndIgnoresTaps() {
        val answers = mutableListOf<Pair<List<String>, String?>>()
        val r = card(question(), state = AnswerState.Sending, answers = answers)
        assertTrue(r.texts().contains(PlanCard.Copy.ANSWERING))
        r.clickableWith("SQLite")?.let { r.click(it) }
        assertTrue(answers.isEmpty())
    }

    @Test
    fun aFailedAnswerAsksForARetry() {
        val r = card(question(), state = AnswerState.Failed)
        assertTrue(r.texts().contains("No confirmation from the desktop. Pick again to retry."))
        assertFalse(r.texts().contains(PlanCard.Copy.ANSWERING))
    }

    @Test
    fun aViewerWhoCannotAnswerReadsOnly() {
        assertTrue(card(question(), answerEnabled = false).texts().contains("Waiting for an answer. You're viewing read-only."))
        assertTrue(card(question(planMode = true), answerEnabled = false).texts().contains("Waiting for approval. You're viewing read-only."))
        // Not waiting on it any more: no read-only line.
        assertFalse(card(question(), active = false, answerEnabled = false).texts().any { it.contains("read-only") })
    }

    @Test
    fun aPlanCardIsHeadedPlanReady() {
        val r = card(question(planMode = true))
        r.shoot("session-plan-card")
        assertTrue(r.texts().contains("Plan ready"))
        assertFalse(r.texts().contains("Database"))
    }

    @Test
    fun aResolvedCardShowsItsAnswer() {
        val r = card(question(resolved = true, answer = "Postgres"), active = false)
        r.shoot("session-question-answered")
        assertTrue(r.texts().contains("Postgres"))
    }

    @Test
    fun aMultiSelectCardHasASubmitAndNoSingleTapSend() {
        val answers = mutableListOf<Pair<List<String>, String?>>()
        val single = card(question(), answers = answers)
        assertFalse(single.texts().contains("Submit"))
        val r = card(question(multi = true), answers = answers)
        r.shoot("session-question-multi")
        assertTrue(r.texts().contains("Submit"))
        // A row tap only picks: nothing goes out before Submit.
        r.click(r.clickableWith("Postgres")!!)
        assertTrue(answers.isEmpty())
    }

    // ── The Dock ────────────────────────────────────────────────────────────

    private fun dock(sources: List<Dock.Source>): Rig = rig {
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(12.dp)) {
            SessionDockCards(SessionDock(sources = sources, sheet = { _, _, _ -> }, action = {}), autoOpen = false)
        }
    }

    @Test
    fun aBannerSourceDrawsADockCard() {
        val r = dock(
            listOf(
                Dock.Source.Banner("closed", "ui-refresh", "Connection lost", "Connection lost. Reconnecting…", Dock.Tint.Muted, "Reconnect"),
            ),
        )
        r.shoot("session-dock-banner")
        assertTrue(r.texts().any { it.contains("Connection lost") })
    }

    @Test
    fun noSourcesDrawNoDockCard() {
        val r = dock(emptyList())
        assertFalse(r.texts().any { it.contains("Connection lost") })
        assertTrue(r.texts().isEmpty())
    }

    @Test
    fun theLiveTailShowsWorkingOnlyMidTurn() {
        val working = rig { SessionLiveTail(ActivityFeedState(turnState = TURN_STATE_STARTED), session = null) }
        working.shoot("session-live-tail-working")
        assertTrue(working.hasTag("chat-live-tail"))
        val workingTexts = working.texts()
        val idle = rig { SessionLiveTail(ActivityFeedState(), session = null) }
        assertTrue(idle.hasTag("chat-live-tail"))
        assertTrue(idle.texts().isEmpty())
        assertTrue(workingTexts.isNotEmpty())
    }
}
