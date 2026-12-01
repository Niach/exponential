package com.exponential.app.ui.markdown

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #EXP-2271: a tap on a link in an editable description that is not being
 * edited opens it; [tappedCharOffset] names the character under the finger,
 * never the nearest one beside the text.
 */
class LinkTapTest {
    // "see docs" on one 10px-wide-per-character line, 20px tall.
    private val text = "see docs"
    private val box = { at: Int -> Rect(at * 10f, 0f, at * 10f + 10f, 20f) }

    @Test
    fun aTapOnACharacterNamesIt() {
        // Inside "d" (offset 4); the nearest offset may be either side of it.
        assertEquals(4, tappedCharOffset(4, text.length, Offset(43f, 10f), box))
        assertEquals(4, tappedCharOffset(5, text.length, Offset(47f, 10f), box))
    }

    @Test
    fun aTapPastTheLineEndNamesNothing() {
        // Nearest offset = the end, but the finger is right of the last glyph.
        assertNull(tappedCharOffset(text.length, text.length, Offset(120f, 10f), box))
        assertNull(tappedCharOffset(0, 0, Offset(0f, 0f), box))
    }

    @Test
    fun theLinkUnderTheTapIsTheOneThatOpens() {
        val m = EditorModel()
        m.load("see [the issue](/t/acme/boards/eng/issues/EXP-1)")
        val id = m.rows.filterIsInstance<EditorRow.TextRun>().first().id
        // "see the issue": the link covers 4..13.
        assertEquals("/t/acme/boards/eng/issues/EXP-1", m.linkHrefAt(id, 4..4))
        assertNull(m.linkHrefAt(id, 1..1))
        assertNull(m.linkHrefAt(id, 13..13))
    }
}
