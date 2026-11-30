package at.exponential.ui

import at.exponential.ui.theme.ResolvedTextStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2227: code reads as typed (web `font-variant-ligatures: none`, iOS
 * TextFonts): a mono family shapes with `liga`, `clig`, `dlig` and `calt`
 * off, so JetBrains Mono's `!==` stays three glyphs; other text keeps the
 * font's defaults, and a style's own features (`tnum`) stay ahead.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CodeLigaturesTest {

    private val off = "\"liga\" 0, \"clig\" 0, \"dlig\" 0, \"calt\" 0"

    @Test
    fun monoFamiliesShapeWithoutLigatures() {
        val shaper = robolectricShaper()
        for (family in listOf("ui-monospace", "JetBrains Mono", "Fira Code", "monospace")) {
            assertEquals(family, off, shaper.style(ResolvedTextStyle(13f, 400, 20f, family)).fontFeatureSettings)
        }
        assertEquals("tnum, $off", shaper.style(ResolvedTextStyle(13f, 400, 20f, "JetBrains Mono", fontFeatures = "tnum")).fontFeatureSettings)
        assertEquals(off, shaper.style(ResolvedTextStyle.BODY, family = "ui-monospace").fontFeatureSettings)
    }

    @Test
    fun otherTextKeepsTheFontsDefaults() {
        val shaper = robolectricShaper()
        assertNull(shaper.style(ResolvedTextStyle(14f, 400, 20f, "Inter")).fontFeatureSettings)
        assertNull(shaper.style(ResolvedTextStyle.BODY).fontFeatureSettings)
        assertEquals("tnum", shaper.style(ResolvedTextStyle(14f, 400, 20f, "Inter", fontFeatures = "tnum")).fontFeatureSettings)
    }

    @Test
    fun theSurfaceMonoDefaultCountsToo() {
        val shaper = robolectricShaper().apply { defaultFamily = "JetBrains Mono" }
        assertTrue(shaper.style(ResolvedTextStyle.BODY).fontFeatureSettings.orEmpty().contains("\"calt\" 0"))
    }
}
