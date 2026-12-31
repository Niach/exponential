package at.exponential.ui

import android.view.WindowManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.compose.scrimColor
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.model.press
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog

/**
 * #EXP-2625: every Drawer bottom sheet under NATIVE overlays (a Drawer, a
 * phone's Menu and Select) wears the THEME's scrim, the `Drawer/overlay`
 * part in state `open` as web and iOS resolve it (the exponential theme
 * inherits neutral's `#00000080` there; `#00000099` is its Dialog's), and
 * nothing else: the M3 sheet's dialog window adds no dim of its own (its
 * DeviceDefault dim over the scrim read near-black).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h800dp-xhdpi")
class SheetScrimTest {
    @get:Rule
    val compose = createComposeRule()

    private val themeScrim = Color(0x80000000)

    private fun render(json: String): SurfaceModel {
        Fixtures.require()
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        val options = SurfaceOptions(
            theme = ThemeHandle.builtin("exponential"),
            mode = Mode.Dark,
            overlays = OverlayPresentation.Native,
            settings = SurfaceSettings(formFactor = "phone"),
        )
        val shaper = robolectricShaper(FontResolver { null }, density)
        val m = SurfaceModel("sheet-scrim", options, RecordingHost(), CoroutineScope(Dispatchers.Unconfined)) { shaper }
        m.setNested(json)
        compose.setContent { Box(Modifier.testTag("shot").fillMaxWidth()) { ExponentialSurface(m) } }
        compose.waitForIdle()
        return m
    }

    private fun assertThemeScrim(name: String, m: SurfaceModel, owner: String) {
        val layer = m.layers.firstOrNull { it.owner == owner }
        assertNotNull("$name: open", layer)
        assertEquals("$name: a Drawer sheet", "Drawer", layer!!.kind)
        assertEquals("$name: the Drawer recipe's", m.part("Drawer", "overlay", emptyMap(), listOf("open")).style.background, m.scrimColor(layer))
        assertEquals("$name: the theme's scrim", themeScrim, m.scrimColor(layer))
        val window = ShadowDialog.getLatestDialog()?.window
        assertNotNull("$name: the sheet's window", window)
        val attrs = window!!.attributes
        assertEquals("$name: no window dim", 0, attrs.flags and WindowManager.LayoutParams.FLAG_DIM_BEHIND)
    }

    @Test
    fun drawerSheetWearsTheThemeScrim() {
        val m = render("""{"id":"root","component":"Box","children":[{"id":"d","component":"Drawer","props":{"title":"Filters","open":true},"children":[{"id":"t","component":"Text","props":{"text":"Body"}}]}]}""")
        assertThemeScrim("Drawer", m, "d")
    }

    @Test
    fun selectSheetWearsTheThemeScrim() {
        val m = render("""{"id":"root","component":"Box","children":[{"id":"s","component":"Select","props":{"label":"Team","name":"s","options":[{"label":"Exponential","value":"t1"},{"label":"Acme","value":"t2"}],"value":"t1"}}]}""")
        m.press("s.trigger")
        compose.waitForIdle()
        assertThemeScrim("Select", m, "s")
    }

    @Test
    fun menuSheetWearsTheThemeScrim() {
        val m = render("""{"id":"root","component":"Box","children":[{"id":"m","component":"Menu","props":{"items":[{"label":"Open","value":"open"}]},"children":[{"id":"b","component":"Button","props":{"label":"More"}}]}]}""")
        m.press("b")
        compose.waitForIdle()
        assertThemeScrim("Menu", m, "m")
    }
}
