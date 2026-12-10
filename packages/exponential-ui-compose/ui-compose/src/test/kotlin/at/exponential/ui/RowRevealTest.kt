package at.exponential.ui

import at.exponential.ui.json.JsonValue
import at.exponential.ui.model.InteractionState
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.focus
import at.exponential.ui.model.hover
import at.exponential.ui.model.setInteraction
import at.exponential.ui.model.setOpen
import at.exponential.ui.theme.Mode
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2685 (fixtures/row-reveal.json): a Row's `revealTrailing`. The core
 * hides its controls as `display: none` (the painter's `visibilityHidden`:
 * no paint, no taps, no focus) until the row is hovered, keyboard-focused
 * on it or inside it, or holds an open Menu.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class RowRevealTest {
    private fun model(tree: String): SurfaceModel {
        val m = makeModel(id = "reveal", theme = "exponential", mode = Mode.Light, width = 480f, fixed = true, host = RecordingHost())
        m.setNested(tree)
        m.setViewport(480f, 900f)
        m.pass()
        return m
    }

    private fun strings(v: JsonValue?): List<String> = v?.array.orEmpty().mapNotNull { it.string }

    /** Painted: neither the node nor an ancestor is `display: none`. */
    private fun shown(m: SurfaceModel, id: String): Boolean {
        m.pass()
        var cur: Int? = m.indexOf(id) ?: return false
        while (cur != null) {
            if (m.style(cur).visibilityHidden) return false
            cur = m.node(cur)?.parent
        }
        return true
    }

    @Test
    fun everyRowRevealCaseReplays() {
        Fixtures.require()
        val cases = Fixtures.json("row-reveal.json")["cases"]?.array.orEmpty()
        assertTrue(cases.size >= 7)
        for (c in cases) {
            val name = c["name"]?.string ?: ""
            val m = model(c["tree"]!!.json)
            for (step in c["steps"]?.array.orEmpty()) {
                step["forced"]?.obj?.let { f -> m.setForcedStates(f.mapValues { (_, v) -> strings(v) }) }
                step["host"]?.let { h ->
                    val s = strings(h["states"])
                    m.setInteraction(h["id"]!!.string!!) { InteractionState(hover = "hover" in s, pressed = "pressed" in s, focus = "focus" in s, focusVisible = "focus-visible" in s) }
                }
            }
            for (id in strings(c["expect"]!!["shown"])) {
                assertNotNull("$name: no node $id", m.indexOf(id))
                assertTrue("$name: $id shown", shown(m, id))
            }
            for (id in strings(c["expect"]!!["hidden"])) {
                assertNotNull("$name: no node $id", m.indexOf(id))
                assertFalse("$name: $id hidden", shown(m, id))
            }
        }
    }

    @Test
    fun thePointerTheKeyboardAndAnOpenMenuRevealLikeTheWeb() {
        Fixtures.require()
        val m = model(Fixtures.json("row-reveal.json")["cases"]!!.array!!.first()["tree"]!!.json)
        assertFalse(shown(m, "s_gear"))
        m.hover("s", true)
        assertTrue("hovered", shown(m, "s_gear") && shown(m, "s_dot"))
        m.hover("s", false)
        assertFalse("the pointer left", shown(m, "s_gear"))
        m.hover("d", true)
        assertTrue("swapped", shown(m, "d_gear") && !shown(m, "d_mark"))
        m.hover("d", false)
        // A pointer focus is no reveal; the keyboard's is, on the row and on its gear.
        m.focus("s", true)
        assertFalse("a click's focus", shown(m, "s_gear"))
        m.focus("s", true, fromKeyboard = true)
        assertTrue("the keyboard on the row", shown(m, "s_gear"))
        m.focus("s", false)
        m.focus("s_gear", true, fromKeyboard = true)
        assertTrue("the keyboard on the gear", shown(m, "s_gear"))
        m.focus("s_gear", false)
        assertFalse("Tab left the row", shown(m, "s_gear"))
        // An open Menu keeps its trigger with the pointer gone.
        m.hover("t", true)
        m.setOpen("t_more", true)
        m.hover("t", false)
        assertTrue("the open Menu holds the reveal", shown(m, "t_more"))
        m.setOpen("t_more", false)
        assertFalse(shown(m, "t_more"))
    }
}
