package com.exponential.app.ui.components

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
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
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.input.TextFieldValue
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2376: a big paged plan (11 pages of long GFM with a table, 10 large
 * pictures) in THE band must leave the header and THE composer usable: the
 * card's BODY gives way (decision-card.json: header and footer pinned, the
 * body scrolls), never the composer, also with the keyboard up. The band
 * here mirrors the session view's: the header band on top, the bottom band
 * (Dock + composer) aligned to the bottom over the keyboard's inset.
 * `EXP_ANDROID_SHOTS=<dir>` also writes `decision-band-*.png`.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class DecisionBandBoundsTest {
    private val header = 64
    private val composer = 64

    private fun bigPlan(): SessionTree.SessionChatRow.Plan {
        val table = (1..14).joinToString("\n") { "| Screen $it | Result total for the year $it | 1${it}0 € | ok |" }
        val text = List(6) {
            "The calculator keeps the inputs on the left and the live result on the right; every change recomputes at once and the summary card stays pinned while the form scrolls."
        }.joinToString("\n\n") + "\n\n| Screen | What | Value | State |\n|---|---|---|---|\n" + table
        val pages = (1..11).map { n ->
            JsonObject(buildMap {
                put("title", JsonPrimitive("Page $n: the calculator's screen $n"))
                put("text", JsonPrimitive(text))
                if (n <= 10) put("pictures", JsonArray(listOf(JsonPrimitive("sheet-$n"))))
                if (n == 3 || n == 9) {
                    put("question", JsonObject(mapOf(
                        "id" to JsonPrimitive("q$n"),
                        "prompt" to JsonPrimitive("Which layout for screen $n?"),
                        "options" to JsonArray(listOf(JsonPrimitive("Two columns"), JsonPrimitive("One column"))),
                    )))
                }
            })
        }
        val card = JsonObject(mapOf(
            "kind" to JsonPrimitive("plan"),
            "pages" to JsonArray(pages),
            "pictures" to JsonArray((1..10).map { n ->
                JsonObject(mapOf(
                    "label" to JsonPrimitive("sheet-$n"),
                    "attachmentId" to JsonPrimitive("00000000-0000-4000-8000-0000000000%02d".format(n)),
                    "width" to JsonPrimitive(3600),
                    "height" to JsonPrimitive(2400),
                ))
            }),
        ))
        return SessionTree.SessionChatRow.Plan(id = "big-plan", sessionId = "s", plan = "erechner: final UI draft", decision = null)
            .also { it.pages = PlanCard.paintedPages(card) }
    }

    /** #EXP-2382: the "WoW Bot" question (a long markdown prompt, two
     *  options, the free-text Other row). */
    private fun longQuestion(): SessionTree.SessionChatRow.Question {
        val prompt = "**Which way should the bot farm the dungeon?**\n\n" + List(5) {
            "The current route clears the first wing, resets at the entrance and repeats; the alternative pulls two packs at once and keeps the loot timer running, which is faster but risks a wipe when the healer runs dry."
        }.joinToString("\n\n")
        return SessionTree.SessionChatRow.Question(
            id = "wow-question",
            sessionId = "s",
            question = prompt,
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Keep the safe route", "One wing at a time, reset at the entrance"),
                SessionTree.SessionChatRow.QuestionChoice("Pull two packs", "Faster, risks a wipe"),
            ),
            custom = true,
            answer = null,
            answered = false,
        )
    }

    private fun render(
        name: String,
        keyboard: Int,
        row: SessionTree.SessionChatRow = bigPlan(),
        headerHeight: Int = header,
        typeOther: String? = null,
    ): Map<String, Rect> {
        val bounds = HashMap<String, Rect>()
        fun Modifier.track(key: String) = onGloballyPositioned { bounds[key] = it.boundsInRoot() }
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        val ask = DecisionAsk(row)
        // The typed answer is in the card's draft (the field reads it).
        typeOther?.let { DecisionDrafts.of(row.id).fields[DecisionCard.customField(DecisionCard.QUESTION_ID)] = TextFieldValue(it) }
        val actions = DecisionActions(onAnswer = { _, _, s -> s(false) }, onDecidePlan = { _, _, s -> s(false) }, onDismiss = { _, s -> s(false) }, onOpenFull = { _, _ -> })
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, androidx.compose.ui.platform.LocalInspectionMode provides true) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                        Box(Modifier.fillMaxWidth().height(headerHeight.dp).background(Color(0xFF333333)).track("header")) { Text("Header") }
                        // The session view's bottom band (AgentSessionScreen + SessionComposer).
                        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(top = headerHeight.dp, bottom = keyboard.dp)) {
                            Column(Modifier.fillMaxWidth()) {
                                Column(Modifier.weight(1f, fill = false).fillMaxWidth().padding(horizontal = 12.dp)) {
                                    Box(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 6.dp).track("dock")) {
                                        DecisionDock(asks = listOf(ask), sources = emptyList(), actions = actions) { _, _, _ -> }
                                    }
                                }
                                Box(Modifier.fillMaxWidth().height(composer.dp).background(Color(0xFF555555)).track("composer")) { Text("Composer") }
                            }
                        }
                    }
                }
            }
        }
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        repeat(20) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
        val frame = Bitmap.createBitmap(metrics.widthPixels, metrics.heightPixels, Bitmap.Config.ARGB_8888)
        fun settle() = repeat(20) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            // A focused field's caret blinks every frame: keep the trace log bounded.
            org.robolectric.shadows.ShadowTrace.reset()
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
            root.draw(Canvas(frame))
        }
        val owner = (findCompose(root) ?: error("no compose root")).semanticsOwner
        fun all(n: SemanticsNode): List<SemanticsNode> = listOf(n) + n.children.flatMap { all(it) }
        fun node(tag: String): SemanticsNode? = all(owner.unmergedRootSemanticsNode)
            .firstOrNull { it.config.getOrNull(SemanticsProperties.TestTag) == tag }
        settle()
        // #EXP-2550: a tap on the Other row expands it in place and focuses it.
        if (typeOther != null) {
            node(DecisionCard.TestIds.ANSWER_FIELD)?.config?.getOrNull(SemanticsActions.OnClick)?.action?.invoke()
            settle()
        }
        for (tag in listOf(DecisionCard.TestIds.ANSWER_FIELD, DecisionCard.TestIds.ANSWER, DECISION_HEADLINE_TAG, DecisionCard.TestIds.CARD)) {
            node(tag)?.let {
                if (tag == DecisionCard.TestIds.ANSWER && it.config.contains(SemanticsActions.OnClick)) bounds["answer-enabled"] = it.boundsInRoot
                bounds[tag] = it.boundsInRoot; it.config.getOrNull(SemanticsProperties.Focused)?.let { f -> if (f) bounds["focused"] = it.boundsInRoot } }
        }
        System.getenv("EXP_ANDROID_SHOTS")?.takeIf { it.isNotBlank() }?.let { dir ->
            val bitmap = Bitmap.createBitmap(metrics.widthPixels, metrics.heightPixels, Bitmap.Config.ARGB_8888)
            root.draw(Canvas(bitmap))
            File(dir).mkdirs()
            File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        // End with Compose's main dispatcher drained: a focused field's caret
        // keeps a dispatch pending that the looper reset between tests drops.
        controller.pause().stop().destroy()
        repeat(10) {
            ShadowLooper.idleMainLooper(100, TimeUnit.MILLISECONDS)
            org.robolectric.shadows.ShadowTrace.reset()
        }
        val density = metrics.density
        println("EXP-2376 $name px=${metrics.heightPixels} density=$density bounds=$bounds")
        return bounds.mapValues { (_, r) -> Rect(r.left / density, r.top / density, r.right / density, r.bottom / density) }
    }

    private fun findCompose(view: View): RootForTest? = when {
        view is RootForTest -> view
        view is android.view.ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { findCompose(view.getChildAt(it)) }
        else -> null
    }

    private fun assertUsable(name: String, keyboard: Int) {
        val b = render(name, keyboard)
        val composerRect = b["composer"]
        assertTrue("$name: the composer is drawn ($composerRect)", composerRect != null && composerRect.height >= composer - 1)
        assertTrue("$name: the composer sits over the keyboard ($composerRect)", composerRect!!.bottom <= 915 - keyboard + 1)
        val dock = b["dock"]
        assertTrue("$name: the card stays under the header ($dock)", dock != null && dock.top >= header - 1)
    }

    /** #EXP-2382 (Danny's case): a question with a long prompt, two options
     *  and a long typed Other answer with the keyboard up, under a tall header
     *  (status bar + title + the "Waiting on" card): #EXP-2550 the Other
     *  field, expanded and focused IN the card (InlineAnswerFieldTest), is
     *  scrolled into view and Send answer stays pinned. */
    private fun assertAnswerable(name: String, keyboard: Int) {
        val head = 140
        val answer = "Pull two packs but stop at the third boss and reset there; the healer gets a drink break between the pulls so the run never wipes."
        val b = render(name, keyboard, longQuestion(), headerHeight = head, typeOther = answer)
        val top = head - 1f
        val bottom = 915f - keyboard - composer + 1f
        val dock = b["dock"]
        assertTrue("$name: the card stays under the header ($dock)", dock != null && dock.top >= top)
        val card = b[DecisionCard.TestIds.CARD]!!
        // Bounds are clipped by the scrolling body: a field scrolled out shows ~1px.
        val inView = { r: Rect? -> r != null && r.height >= 24 && r.top >= maxOf(top, card.top) - 1 && r.bottom <= minOf(bottom, card.bottom) + 1 }
        val send = b[DecisionCard.TestIds.ANSWER]
        assertTrue("$name: the answer button is visible ($send, card $card)", inView(send))
        val other = b[DecisionCard.TestIds.ANSWER_FIELD]
        assertTrue("$name: the Other field is visible ($other, card $card)", inView(other))
        assertTrue("$name: the Other field took the focus (${b["focused"]})", b["focused"] != null)
        assertTrue("$name: the typed answer arms Send answer", b["answer-enabled"] != null)
        // #EXP-2550: while the field has focus the headline keeps its first line.
        val headline = b[DECISION_HEADLINE_TAG]
        assertTrue("$name: the question stays readable ($headline)", headline != null && headline.height >= 20 && headline.top >= top)
    }

    @Test
    fun `a long question answered in Other keeps the header, the field and the answer button`() =
        assertAnswerable("decision-question-other-keyboard", keyboard = 340)

    @Test
    fun `a big paged plan leaves the composer usable`() = assertUsable("decision-band-closed", keyboard = 0)

    @Test
    fun `a big paged plan leaves the composer usable over the keyboard`() = assertUsable("decision-band-keyboard", keyboard = 330)
}
