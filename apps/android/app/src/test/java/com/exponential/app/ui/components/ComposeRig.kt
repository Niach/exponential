package com.exponential.app.ui.components

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Insets
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.AnnotatedString
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.After
import org.robolectric.Robolectric
import org.robolectric.shadows.ShadowLooper

/** A composition mounted in a Robolectric activity, pressed, typed into and
 *  measured through its semantics (by test tag). */
internal class ComposeRig(val activity: ComponentActivity) {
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

    /** Every read and press stays inside the node tagged `first` that holds
     *  the text `second` (one card of a list); null = the whole screen. */
    var within: Pair<String, String>? = null

    private fun walk(from: SemanticsNode): List<SemanticsNode> = listOf(from) + from.children.flatMap(::walk)

    private fun SemanticsNode.says(text: String) =
        config.getOrNull(SemanticsProperties.Text).orEmpty().any { text in it.text }

    private fun nodes(): List<SemanticsNode> {
        val all = walk(composeRoot(root)!!.semanticsOwner.unmergedRootSemanticsNode)
        val (tag, text) = within ?: return all
        val scope = all.firstOrNull { it.config.getOrNull(SemanticsProperties.TestTag) == tag && walk(it).any { node -> node.says(text) } }
        return scope?.let(::walk).orEmpty()
    }

    private fun tagged(tag: String) = nodes().filter { it.config.getOrNull(SemanticsProperties.TestTag) == tag }

    /** Press the tagged node's click (false = nothing to press). */
    fun click(tag: String): Boolean {
        val node = tagged(tag).firstOrNull { it.config.getOrNull(SemanticsActions.OnClick) != null } ?: return false
        node.config[SemanticsActions.OnClick].action?.invoke()
        pump()
        return true
    }

    /** Press the first node saying [text] (or its closest clickable parent). */
    fun clickText(text: String): Boolean {
        val said = nodes().firstOrNull { it.says(text) } ?: return false
        val node = generateSequence(said) { it.parent }.firstOrNull { it.config.getOrNull(SemanticsActions.OnClick) != null } ?: return false
        node.config[SemanticsActions.OnClick].action?.invoke()
        pump()
        return true
    }

    /** Scrolls the tagged lazy list to [index]. */
    fun scrollTo(tag: String, index: Int) {
        tagged(tag).first().config[SemanticsActions.ScrollToIndex].action?.invoke(index)
        pump()
    }

    /** The software keyboard comes up [heightDp] high (the window's real insets). */
    fun keyboard(heightDp: Int) {
        val px = (heightDp * activity.resources.displayMetrics.density).toInt()
        val insets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, px))
            .setVisible(WindowInsets.Type.ime(), px > 0)
            .build()
        (composeRoot(root) as View).dispatchApplyWindowInsets(insets)
        pump()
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

/** The host of [ComposeRig]s. */
abstract class ComposeRigTest {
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

    private val rigs = mutableListOf<ComposeRig>()

    internal fun mount(content: @Composable (ComposeRig) -> Unit): ComposeRig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).also { controllers += it }
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = controller.setup().get()
        val rig = ComposeRig(activity).also { rigs += it }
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
}
