package com.exponential.app.ui.components

import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-3011: tab labels never outgrow the tabs' fixed height. */
class GenUiTabsTextTest {
    @Test
    fun labelsGrowOnlyAsFarAsTheTabHoldsThem() {
        assertEquals(0.85f, tabFontScale(0.85f), 0f)
        assertEquals(1.15f, tabFontScale(1.15f), 0f)
        assertEquals(1.3f, tabFontScale(2f), 0f)
    }

    @Test
    fun threeTabsSharingTheWidthKeepTheirSize() {
        assertEquals(0.85f, tabFontScale(0.85f, narrow = true), 0f)
        assertEquals(1f, tabFontScale(2f, narrow = true), 0f)
    }
}
