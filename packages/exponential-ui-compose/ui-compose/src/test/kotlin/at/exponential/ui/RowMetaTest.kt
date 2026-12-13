package at.exponential.ui

import at.exponential.ui.json.JsonValue
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.theme.Mode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2202 (fixtures/row-meta.json): a Row's `meta` (and an identifier)
 * keeps its NATURAL width; a long title or subtitle takes the ellipsis
 * instead (catalog/macros.json Row `meta`: `flexShrink: 0`). Each case lays
 * out in the exponential theme, dark, at `width` and at the fixture's
 * `wide`: every `natural` id is as wide at both (±0.5) and ends inside the
 * `row` id's box at `width`. Under the core's fixed measure and the real
 * Compose shaper.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class RowMetaTest {
    private fun model(tree: String, width: Float, fixed: Boolean): SurfaceModel {
        val m = makeModel(id = "row-meta", theme = "exponential", mode = Mode.Dark, width = width, fixed = fixed, host = RecordingHost())
        m.setNested(tree)
        m.setViewport(width, 900f)
        m.pass()
        return m
    }

    private fun strings(v: JsonValue?): List<String> = v?.array.orEmpty().mapNotNull { it.string }

    private fun SurfaceModel.idx(name: String, id: String): Int {
        val i = indexOf(id)
        assertNotNull("$name: no node $id", i)
        return i!!
    }

    private fun replay(fixed: Boolean): Int {
        val fixture = Fixtures.json("row-meta.json")
        val wide = fixture["wide"]!!.number!!.toFloat()
        val cases = fixture["cases"]?.array.orEmpty()
        var ran = 0
        for (c in cases) {
            val measure = if (fixed) "fixed" else "shaped"
            val name = "${c["name"]?.string ?: ""} ($measure)"
            val width = c["width"]!!.number!!.toFloat()
            val tree = c["tree"]!!.json
            val row = c["row"]!!.string!!
            val narrow = model(tree, width, fixed)
            val roomy = model(tree, wide, fixed)
            val rowFrame = narrow.frame(narrow.idx(name, row))
            assertTrue("$name: the row has width", rowFrame.width > 0f)
            val natural = strings(c["natural"])
            assertTrue("$name: names a natural id", natural.isNotEmpty())
            for (id in natural) {
                val at = narrow.frame(narrow.idx(name, id))
                val free = roomy.frame(roomy.idx(name, id))
                assertTrue("$name: $id has width at $wide", free.width > 0f)
                assertEquals("$name: $id keeps its natural width at $width", free.width, at.width, 0.5f)
                assertTrue("$name: $id ends at ${at.right}, past the row's ${rowFrame.right}", at.right <= rowFrame.right + 0.01f)
            }
            // #EXP-2622: `sameEnd` pairs end at the same inline position.
            for (pair in c["sameEnd"]?.array.orEmpty().map { strings(it) }) {
                val a = narrow.frame(narrow.idx(name, pair[0]))
                val b = narrow.frame(narrow.idx(name, pair[1]))
                assertEquals("$name: ${pair[0]} ends where ${pair[1]} does", b.right, a.right, 0.5f)
            }
            ran++
        }
        return ran
    }

    @Test
    fun everyRowMetaCaseReplaysUnderTheFixedMeasure() {
        Fixtures.require()
        assertTrue(replay(fixed = true) >= 3)
    }

    @Test
    fun everyRowMetaCaseReplaysUnderTheComposeShaper() {
        Fixtures.require()
        assertTrue(replay(fixed = false) >= 3)
    }
}
