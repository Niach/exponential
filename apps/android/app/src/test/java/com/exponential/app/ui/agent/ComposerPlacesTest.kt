package com.exponential.app.ui.agent

import com.exponential.app.domain.NewComposer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2974 (new-composer.json WIDTHS): the measured half of the top row. */
class ComposerPlacesTest {

    private fun tab(value: String, kind: NewComposer.TabKind, separator: Boolean = false) = NewComposer.Tab(value, kind, value, separator)

    @Test
    fun `the tabs fit with their gaps and the divider`() {
        val tabs = listOf(
            tab("issue", NewComposer.TabKind.Issue),
            tab("agent:a", NewComposer.TabKind.Agent),
            tab("device:d", NewComposer.TabKind.Device, separator = true),
        )
        // 3 × 100 + 2 (gap) + 13 (divider).
        assertTrue(tabsFit(tabs, 315f) { 100f })
        assertFalse(tabsFit(tabs, 314f) { 100f })
        assertTrue("unmeasured = it fits", tabsFit(tabs, null) { 100f })
        assertTrue(tabsFit(tabs, 0f) { 100f })
    }

    @Test
    fun `the pickers share the room, each up to half`() {
        assertEquals(listOf(80, 90), pickerWidths(listOf(80, 90), 200))
        assertEquals("both long", listOf(100, 100), pickerWidths(listOf(300, 400), 200))
        assertEquals("a short agent gives its rest", listOf(60, 140), pickerWidths(listOf(60, 400), 200))
        assertEquals("a short device gives its rest", listOf(150, 50), pickerWidths(listOf(400, 50), 200))
        assertEquals("one picker takes all", listOf(200), pickerWidths(listOf(400), 200))
        assertEquals(emptyList<Int>(), pickerWidths(emptyList(), 200))
        assertEquals("no room", listOf(0, 0), pickerWidths(listOf(10, 10), -5))
    }

    @Test
    fun `a picker names its title and its target`() {
        fun place(kind: NewComposer.TabKind, label: String) = NewComposer.Place(null, kind, label, false, false, emptyList())
        assertEquals("Agent: Release", placeDescription(place(NewComposer.TabKind.Agent, "Release")))
        assertEquals("Device", placeDescription(place(NewComposer.TabKind.Device, "Device")))
    }
}
