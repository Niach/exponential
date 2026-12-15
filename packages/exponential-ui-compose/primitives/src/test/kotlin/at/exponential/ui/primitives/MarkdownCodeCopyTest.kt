package at.exponential.ui.primitives

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2783 (fixtures/markdown-render.json): a fenced block is one row, the
 * code area then 8 px on the 24 square copy button centred on the first line:
 * max-content = text + 2P + 32 (+ borders), height = max(text, (lineHeight + 24) / 2) + 2P (+ borders).
 */
class MarkdownCodeCopyTest {
    /** 10 dp per character, one line per `\n`-separated line. */
    private object Chars : MarkdownTextMeasure {
        override fun height(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, width: Float?): Float =
            Markdown.plain(inlines).split("\n").size * spec.lineHeight
        override fun width(inlines: List<MarkdownInline>, spec: MarkdownTextSpec): Float = Markdown.plain(inlines).length * 10f
        override fun widestWord(inlines: List<MarkdownInline>, spec: MarkdownTextSpec): Float = 10f
    }

    private fun styles(lineHeight: Float, border: Float = 0f) =
        MarkdownStyles(MarkdownTextSpec(size = 13f, lineHeight = lineHeight, weight = 400, family = null)).also {
            it.code = MarkdownTextSpec(size = 13f, lineHeight = lineHeight, weight = 400, family = null)
            it.codePad = 12f
            it.codeBorder = border
        }

    private fun height(text: String, s: MarkdownStyles): Float = Markdown.layout(Markdown.parse(text), s, 300f, Chars).height

    @Test
    fun maxContentAddsTheButtonAndGap() {
        val s = styles(20f)
        // 30 chars = 300 + 2 × 12 + 8 + 24.
        assertEquals(356f, Markdown.maxContentWidth(Markdown.parse("```\n" + "a".repeat(30) + "\n```"), s, Chars), 0.01f)
        // The border counts as before.
        assertEquals(358f, Markdown.maxContentWidth(Markdown.parse("```\n" + "a".repeat(30) + "\n```"), styles(20f, 1f), Chars), 0.01f)
    }

    @Test
    fun minContentIsThePaddingAndTheButton() {
        // The code scrolls: a long line never widens its column (2P + 32, + borders).
        assertEquals(56f, Markdown.minContentWidth(Markdown.parse("```\n" + "a".repeat(30) + "\n```"), styles(20f), Chars), 0.01f)
        assertEquals(58f, Markdown.minContentWidth(Markdown.parse("```\n" + "a".repeat(30) + "\n```"), styles(20f, 1f), Chars), 0.01f)
    }

    @Test
    fun heightHoldsTheButtonCentredOnTheFirstLine() {
        // A 20 line: (20 + 24) / 2 = 22 > 20 → 22 + 24.
        assertEquals(46f, height("```\nls\n```", styles(20f)), 0.01f)
        // A 28 line: the text (28) is taller → unchanged, 28 + 24.
        assertEquals(52f, height("```\nls\n```", styles(28f)), 0.01f)
        // Two lines of 20: the text's 40.
        assertEquals(64f, height("```\nls\npwd\n```", styles(20f)), 0.01f)
        // Borders as before.
        assertEquals(48f, height("```\nls\n```", styles(20f, 1f)), 0.01f)
        // The button's top: centred on the first line, negative when shorter.
        assertEquals(-2f, Markdown.codeCopyTop(20f), 0.01f)
        assertEquals(2f, Markdown.codeCopyTop(28f), 0.01f)
    }
}
