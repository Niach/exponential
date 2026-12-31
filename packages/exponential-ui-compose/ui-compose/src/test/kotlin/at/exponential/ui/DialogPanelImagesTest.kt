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
import at.exponential.ui.json.JsonValue
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.ThresholdValidator
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * #EXP-2549: the `panel` Dialog of the Dialog specimen (`size · panel`, the
 * settings frame: a Sidebar with search + nav beside a Page of
 * SettingsRows) painted by Compose at the core's frames: on a phone the
 * whole screen (fixtures/overlay-geometry.json `panel`), on a wide window
 * the centred frame growing with it (#EXP-2624: 80 % × 85 % of a 1280 × 800
 * window = 1024 × 680). The PNGs lock the pixels like
 * [ComponentSnapshotImagesTest] (recorded when missing or under
 * `EXPONENTIAL_UI_RECORD=1`, verified otherwise).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DialogPanelImagesTest {
    @get:Rule
    val compose = createComposeRule()

    private val dir = File("src/test/snapshots/images")

    private fun find(v: JsonValue, id: String): JsonValue? {
        if (v["id"]?.string == id) return v
        for (c in v["children"]?.array ?: emptyList()) find(c, id)?.let { return it }
        return null
    }

    private fun panel(): String {
        val node = Fixtures.json("specimens.json")["specimens"]!!.array!!.first { it["id"]?.string == "exponential-ui-dialog" }["node"]!!
        val dialog = find(node, "c1_settings") ?: error("no panel case in the Dialog specimen")
        return """{"id":"root","component":"Box","children":[${dialog.json}]}"""
    }

    private fun shoot(width: Float, height: Float, name: String): SurfaceModel {
        Fixtures.require()
        val options = SurfaceOptions(theme = ThemeHandle.builtin("exponential"), mode = Mode.Dark, overlays = OverlayPresentation.Painted)
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        val shaper = robolectricShaper(FontResolver { null }, density)
        val m = SurfaceModel("panel", options, RecordingHost()) { shaper }
        assertEquals("[]", m.setNested(panel()).issuesJson)
        m.setViewport(width, height)
        compose.setContent {
            Box(Modifier.testTag("shot").fillMaxSize().background(m.color("background") ?: Color.Black)) { ExponentialSurface(m) }
        }
        compose.waitForIdle()
        val file = File(dir, name)
        file.parentFile.mkdirs()
        val opts = RoborazziOptions(
            taskType = if (recording || !file.exists()) RoborazziTaskType.Record else RoborazziTaskType.Verify,
            compareOptions = RoborazziOptions.CompareOptions(resultValidator = ThresholdValidator(0.005f)),
        )
        compose.onNodeWithTag("shot").captureRoboImage(file.path, opts)
        assertTrue("$file", file.exists())
        return m
    }

    @Test
    @Config(sdk = [34], qualifiers = "w440dp-h956dp-xhdpi")
    fun onAPhoneThePanelIsTheWholeScreen() {
        val m = shoot(440f, 956f, "dialog-panel-phone.png")
        val layer = m.layers.single()
        assertEquals("Dialog", layer.kind)
        assertEquals(0f, layer.frame.left, 0.5f)
        assertEquals(0f, layer.frame.top, 0.5f)
        assertEquals(440f, layer.frame.width, 0.5f)
        assertEquals(956f, layer.frame.height, 0.5f)
        assertNull("no head", m.indexOf("c1_settings.title"))
        assertEquals("square on a phone", 0f, m.boxStyle(layer.root).radius, 0.01f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-mdpi")
    fun onAWideWindowThePanelIsTheCentredFrame() {
        val m = shoot(1280f, 800f, "dialog-panel-wide.png")
        val layer = m.layers.single()
        assertEquals(128f, layer.frame.left, 0.5f)
        assertEquals(60f, layer.frame.top, 0.5f)
        assertEquals(1024f, layer.frame.width, 0.5f)
        assertEquals(680f, layer.frame.height, 0.5f)
        assertTrue("rounded", m.boxStyle(layer.root).radius > 0f)
        // The Sidebar fills the panel inside its hairline border.
        val shell = m.frame(m.indexOf("c1_settings_shell")!!)
        assertEquals(1022f, shell.width, 0.5f)
        assertEquals(678f, shell.height, 0.5f)
    }
}
