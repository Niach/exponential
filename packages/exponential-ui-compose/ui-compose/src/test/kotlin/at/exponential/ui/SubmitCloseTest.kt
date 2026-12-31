package at.exponential.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.host.HostPlugin
import at.exponential.ui.host.SurfaceActionEvent
import at.exponential.ui.host.SurfaceFunctionCallEvent
import at.exponential.ui.json.JsonValue
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.press
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.captureRoboImage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * `round4-contract.json` `closeOnSubmit` on Compose: a valid Form submit
 * closes the nearest dismissible Dialog or Drawer; #VAPP-330: a submit that
 * calls a host function closes only once the host's FunctionOutcome came
 * back without failing, so a rollback keeps the overlay open with the typed
 * input.
 */
class SubmitCloseTest {
    @Before
    fun setUp() = Fixtures.require()

    /** Answers every function call with [outcome] once [answer] runs, running `then` only when it did not fail (`ExponentialHost`'s rule). */
    internal class Answering(val outcome: JsonValue?) : HostPlugin {
        val calls = ArrayList<String>()
        val actions = ArrayList<String>()
        private val pending = ArrayList<() -> Unit>()

        override fun onAction(event: SurfaceActionEvent) {
            actions.add(event.name)
        }

        override fun onFunctionCall(event: SurfaceFunctionCallEvent) {
            calls.add(event.name)
        }

        override fun onFunctionCallThen(event: SurfaceFunctionCallEvent, then: () -> Unit) {
            calls.add(event.name)
            val failed = outcome?.get("error") != null || outcome?.get("decision")?.string in setOf("deny", "not_found")
            if (!failed) pending.add(then)
        }

        fun answer() {
            val now = pending.toList()
            pending.clear()
            now.forEach { it() }
        }
    }

    @Test
    fun closeOnSubmitWaitsForTheHostFunctionsOutcome() {
        val cases = Fixtures.json("round4-contract.json")["closeOnSubmit"]!!.array!!
        assertTrue(cases.isNotEmpty())
        for (c in cases) {
            val name = c["name"]!!.string!!
            val form = c["form"]!!.string!!
            val outcome = c["outcome"]
            val host = Answering(outcome)
            val m = SurfaceModel("cs", SurfaceOptions(), host, CoroutineScope(Dispatchers.Unconfined), noShaper)
            m.fixedMeasure = true
            c["data"]!!.obj!!.forEach { (k, v) -> m.setData("/$k", v) }
            m.setNested(c["input"]!!.json)
            m.setViewport(390f, 800f)
            assertNotNull("$name: the form shows", m.indexOf(form))
            m.press("${form}_go")
            if (outcome != null) assertNotNull("$name: open while the call runs", m.indexOf(form))
            host.answer()
            assertEquals("$name: the host call", if (outcome == null) 0 else 1, host.calls.size)
            assertEquals("$name: actions", c["actions"]!!.array!!.map { it.string }, host.actions)
            assertEquals("$name: open", c["expected"]!!["overlay"]!!.isNull, m.indexOf(form) != null)
            val data = JsonValue.parse(m.surface.dataJson())
            for ((k, want) in c["expected"]!!["data"]!!.obj!!) assertEquals("$name: /$k", want, data[k])
        }
    }
}

/**
 * #VAPP-330's review picture: the rollback case after its submit, painted
 * (the Dialog still open, the typed input kept). `EXPONENTIAL_UI_VAPP330_PNG=<dir>`
 * writes `android-rollback.png`; unset = skipped.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SubmitClosePictureTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun theRolledBackDialogStaysOpenWithTheTypedInput() {
        val dir = System.getenv("EXPONENTIAL_UI_VAPP330_PNG")
        assumeTrue("EXPONENTIAL_UI_VAPP330_PNG unset", !dir.isNullOrEmpty())
        Fixtures.require()
        val c = Fixtures.json("round4-contract.json")["closeOnSubmit"]!!.array!!.first { it["outcome"]?.get("error") != null }
        val host = SubmitCloseTest.Answering(c["outcome"])
        val options = SurfaceOptions(theme = ThemeHandle.builtin("neutral"), mode = Mode.Dark, overlays = OverlayPresentation.Painted)
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        val shaper = robolectricShaper(FontResolver { null }, density)
        val m = SurfaceModel("rollback", options, host) { shaper }
        c["data"]!!.obj!!.forEach { (k, v) -> m.setData("/$k", v) }
        m.setNested(c["input"]!!.json)
        m.setViewport(390f, 844f)
        m.press("f_go")
        host.answer()
        assertNotNull("still open", m.indexOf("f"))
        compose.setContent {
            Box(Modifier.testTag("shot").fillMaxSize().background(m.color("background") ?: Color.Black)) { ExponentialSurface(m) }
        }
        compose.waitForIdle()
        compose.onNodeWithTag("shot").captureRoboImage("$dir/android-rollback.png", RoborazziOptions(taskType = RoborazziTaskType.Record))
    }
}
