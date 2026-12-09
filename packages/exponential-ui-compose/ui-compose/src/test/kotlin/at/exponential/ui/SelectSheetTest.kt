package at.exponential.ui

import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.model.press
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2625 select-picker.json `sheetCases` under NATIVE overlays: on a touch
 * phone a Select's popup is the core's bottom SHEET (a Drawer layer the
 * renderer presents as its sheet), never the M3 menu; elsewhere the M3 menu
 * stays, unless the Select carries what that menu cannot show (`presets`,
 * option avatars): then the core's anchored popup opens.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h800dp-xhdpi")
class SelectSheetTest {
    @Before
    fun setUp() = Fixtures.require()

    private fun surface(settings: SurfaceSettings, width: Float, props: String = ""): SurfaceModel {
        val m = SurfaceModel("select-sheet", SurfaceOptions(overlays = OverlayPresentation.Native, settings = settings), RecordingHost(), CoroutineScope(Dispatchers.Unconfined), noShaper)
        m.fixedMeasure = true
        m.setNested("""{"id":"root","component":"Box","children":[{"id":"s","component":"Select","props":{"label":"Team","name":"s","options":[{"label":"Exponential","value":"t1"},{"label":"Acme","value":"t2"}],"value":"t1"$props}}]}""")
        m.setViewport(width, 800f)
        return m
    }

    @Test
    fun sheetCasesOpenTheCoreSheetNotTheMenu() {
        val cases = Fixtures.json("select-picker.json")["sheetCases"]?.array.orEmpty()
        assertTrue(cases.isNotEmpty())
        for (c in cases) {
            val name = c["name"]?.string ?: "?"
            val settings = SurfaceSettings(
                hover = c["hover"]?.bool ?: false,
                formFactor = c["formFactor"]?.string,
                hostedPopups = c["hosted"]?.bool ?: false,
            )
            val m = surface(settings, c["width"]!!.number!!.toFloat())
            val sheet = c["expected"]?.bool == true
            assertEquals(name, sheet, m.selectPresentsAsSheet())
            m.press("s.trigger")
            if (sheet) {
                assertNull("$name: no M3 menu", m.popup)
                val layer = m.layers.firstOrNull { it.owner == "s" }
                assertEquals("$name: the core's sheet", "Drawer", layer?.kind)
            } else {
                assertEquals("$name: the M3 menu", "s.trigger", m.popup)
                assertTrue("$name: no core layer", m.layers.none { it.owner == "s" })
            }
        }
    }

    @Test
    fun presetsAndAvatarsOpenTheCorePopupOffAPhone() {
        val wide = SurfaceSettings(hover = true)
        for ((name, props) in listOf(
            "presets" to ""","multiple":true,"presets":[{"label":"All teams"}]""",
            "avatars" to ""","options":[{"label":"Exponential","value":"t1","image":""},{"label":"Acme","value":"t2"}]""",
            // #EXP-2628: the create row and the issue rows' identifier.
            "create" to ""","createLabel":"Create {query}"""",
            "identifiers" to ""","options":[{"label":"Fix login","value":"i1","identifier":"EXP-12"}]""",
        )) {
            val m = surface(wide, 900f, props)
            m.press("s.trigger")
            assertNull("$name: no M3 menu", m.popup)
            val layer = m.layers.firstOrNull { it.owner == "s" }
            assertTrue("$name: the core's anchored popup", layer != null && layer.kind != "Drawer")
        }
        // A plain Select keeps the M3 menu there.
        val plain = surface(wide, 900f)
        plain.press("s.trigger")
        assertEquals("s.trigger", plain.popup)
    }
}
