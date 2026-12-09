package at.exponential.ui

import at.exponential.ui.compose.selectOptionMatches
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.model.fieldEdited
import at.exponential.ui.model.press
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * #EXP-2628 (select-picker.json): the Select's sheet `title` (the Drawer's
 * title row), the issue rows' `itemIdentifier` (the Menu's), the search over
 * label, identifier and hint (`matchCases`, the core's rule and this
 * renderer's own popup filter alike), and the `create` row firing
 * `create {query}` then closing a single Select, on the Compose model.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class SelectCreateTest {
    @Before
    fun setUp() = Fixtures.require()

    @Test
    fun matchCasesReplayThroughTheComposeFilter() {
        val cases = Fixtures.json("select-picker.json")["matchCases"]?.array.orEmpty()
        assertTrue(cases.isNotEmpty())
        for (c in cases) {
            val o = c["option"]!!
            val got = selectOptionMatches(o["label"]?.string.orEmpty(), o["identifier"]?.string.orEmpty(), o["hint"]?.string.orEmpty(), c["query"]?.string.orEmpty())
            assertEquals(c["name"]?.string, c["expected"]?.bool, got)
        }
    }

    @Test
    fun thePhoneSheetTitlesIdentifiesAndCreates() = runTest {
        val host = RecordingHost()
        val m = SurfaceModel("select-create", SurfaceOptions(settings = SurfaceSettings(hover = false)), host, backgroundScope, noShaper)
        m.fixedMeasure = true
        m.setNested(
            """{"id":"root","component":"Box","children":[{"id":"s","component":"Select","props":{"label":"Issue","name":"s","title":"Link issue","createLabel":"Create issue {query}",""" +
                """"options":[{"label":"Fix login","value":"i1","identifier":"EXP-12"},{"label":"Ship the picker","value":"i2","identifier":"EXP-13","hint":"Todo"}]},"on":{"create":{"event":{"name":"create"}}}}]}""",
        )
        m.setViewport(400f, 800f)
        m.press("s.trigger")
        fun text(id: String): String? = m.indexOf(id)?.let(m::node)?.takeIf { !it.removed }?.props?.get("text")?.string
        assertEquals("the bottom sheet", "Drawer", m.layers.firstOrNull { it.owner == "s" }?.kind)
        assertEquals("Link issue", text("s.title"))
        assertEquals("EXP-12", text("s.itemIdentifier.0"))
        assertEquals("EXP-13", text("s.itemIdentifier.1"))

        m.fieldEdited(m.indexOf("s.search") ?: error("a createLabel shows the field"), "exp-13")
        advanceTimeBy(200)
        assertNull("the identifier filters", text("s.item.0"))
        assertEquals("Create issue exp-13", text("s.item.create"))

        m.press("s.item.create")
        assertEquals("create", host.actions.last().name)
        assertEquals("exp-13", host.actions.last().payload?.get("query")?.string)
        assertTrue("a single Select closed", m.layers.none { it.owner == "s" })
    }
}
