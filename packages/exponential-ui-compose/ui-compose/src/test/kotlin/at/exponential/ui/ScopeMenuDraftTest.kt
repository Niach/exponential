package at.exponential.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.json.JsonValue
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.model.press
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** #EXP-2625 DRAFT (never committed): the phone states of the scope Menu. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScopeMenuDraftTest {
    @get:Rule
    val compose = createComposeRule()

    private fun openMenu(text: String): String = text.replace(Regex("\"open\"\\s*:\\s*false"), "\"open\": true")

    @Test
    @Config(sdk = [34], qualifiers = "w440dp-h956dp-xhdpi")
    fun phoneStates() {
        val trees = System.getenv("EXP_DRAFT_TREES") ?: return
        val out = File(System.getenv("EXP_DRAFT_OUT") ?: return)
        val name = System.getenv("EXP_DRAFT_STATE") ?: "phone-multi"
        Fixtures.require()
        val state = JsonValue.parse(File(trees, "$name.json").readText())
        val tree = state["tree"]!!.json
        val options = SurfaceOptions(theme = ThemeHandle.builtin("exponential"), mode = Mode.Dark, overlays = OverlayPresentation.Painted, settings = SurfaceSettings(hover = false))
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        val shaper = robolectricShaper(FontResolver { null }, density)
        val m = SurfaceModel("draft", options, RecordingHost()) { shaper }
        println("issues $name: " + m.setNested(tree).issuesJson)
        m.setViewport(440f, 956f)
        state["press"]?.string?.let { m.press(it) }
        compose.setContent {
            Box(Modifier.testTag("shot").fillMaxSize().background(m.color("background") ?: Color.Black)) { ExponentialSurface(m) }
        }
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(600)
        compose.waitForIdle()
        val file = File(out, "android-$name.png")
        compose.onNodeWithTag("shot").captureRoboImage(file.path, RoborazziOptions(taskType = RoborazziTaskType.Record))
    }
}
