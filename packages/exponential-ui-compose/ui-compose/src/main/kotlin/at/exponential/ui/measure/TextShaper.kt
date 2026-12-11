package at.exponential.ui.measure

import android.content.Context
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextMotion
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.sp
import at.exponential.ui.primitives.Markdown
import at.exponential.ui.primitives.MarkdownChipStyle
import at.exponential.ui.primitives.MarkdownInline
import at.exponential.ui.primitives.MARKDOWN_CODE_PAD
import at.exponential.ui.primitives.MarkdownCodeStyle
import at.exponential.ui.primitives.markdownChipPlaceholders
import at.exponential.ui.primitives.markdownChipWidth
import at.exponential.ui.primitives.MarkdownTextMeasure
import at.exponential.ui.primitives.MarkdownTextSpec
import at.exponential.ui.theme.ResolvedTextStyle
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min

/** A theme family NAME → the Compose family (null = not available here). */
fun interface FontResolver {
    /** The family for `name` (null name = the theme's default). */
    fun family(name: String?): FontFamily?
}

/**
 * Text shaping for the measurer AND the text leaves: one Compose
 * [TextMeasurer] answers taffy's questions and the views paint the result
 * with the SAME [style], so a measured height is the painted height. Line
 * height follows CSS (`n` lines = `n × lineHeight`). Sizes in and out are
 * dp; [density] converts the measurer's px (its Density pins fontScale 1).
 * A key symbol ([INTER_SYMBOLS_CODEPOINTS]) its face lacks is shaped in
 * `Inter Symbols` ([symbols]; the context constructor reads the faces' cmaps): the
 * measurer applies it here, the painters through [symbols].
 */
class TextShaper(val measurer: TextMeasurer, val density: Float, val fonts: FontResolver) {
    /** With the [context] whose resources hold the faces ([symbols] reads a resource font's cmap through it). */
    constructor(measurer: TextMeasurer, density: Float, context: Context?, fonts: FontResolver) : this(measurer, density, fonts) {
        this.context = context?.applicationContext ?: context
    }

    private var context: Context? = null
    private val symbolFallback by lazy { SymbolFallback(fonts, context) }

    /**
     * [text] in [style] with the `Inter Symbols` spans of the key symbols
     * its runs' faces lack (the CSS stack `"<family>", "Inter Symbols", …`);
     * the same instance when none applies. Paint what the measurer shaped.
     */
    fun symbols(text: AnnotatedString, style: TextStyle): AnnotatedString = symbolFallback.apply(text, style)

    /** [symbols] of a plain string: null = none applies (paint the String itself). */
    fun symbols(text: String, style: TextStyle): AnnotatedString? = symbolFallback.apply(text, style)

    private val widthCache = object : LinkedHashMap<Pair<Any, TextStyle>, Float>(256, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Pair<Any, TextStyle>, Float>?): Boolean = size > 4096
    }

    /**
     * VAPP-135: the line count of a text wrapped at a px width, memoised
     * like [widthCache] (a Table's typed cells repeat their values row
     * after row; a shaped layout per cell was a third of a scroll step).
     */
    private val linesCache = object : LinkedHashMap<Triple<Any, TextStyle, Int?>, Int>(256, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Triple<Any, TextStyle, Int?>, Int>?): Boolean = size > 4096
    }

    /**
     * The surface default family NAME (the theme's `sans`, set by
     * `SurfaceModel.textShaper`): a style without a family takes it, as CSS
     * inherits the surface's font and gpui's `Fonts::family(None)`.
     */
    var defaultFamily: String? = null

    /** The Compose family of a theme family NAME (null = [defaultFamily]; registered, else monospace / serif (VAPP-162 `ui-serif`) / default). */
    fun family(name: String?): FontFamily {
        val n = name ?: defaultFamily
        return fonts.family(n) ?: when {
            n != null && looksMono(n) -> FontFamily.Monospace
            n != null && looksSerif(n) -> FontFamily.Serif
            else -> FontFamily.Default
        }
    }

    /**
     * A CODE run's family (inline code, a fenced block): the theme's mono
     * when registered, else the platform monospace WHATEVER its name, never
     * the default sans a missing family would resolve to (#VAPP-305,
     * fixtures/markdown-inline.json `documentPaint.codeFallback`).
     */
    fun codeFamily(name: String?): FontFamily = fonts.family(name ?: "ui-monospace") ?: FontFamily.Monospace

    /** VAPP-162: the generic serif names (`ui-serif`, `serif`; the theme fallback `Georgia, serif`). */
    private fun looksSerif(name: String): Boolean {
        val n = name.lowercase().trim()
        return n == "ui-serif" || n == "serif" || n == "georgia" || n.endsWith(", serif")
    }

    /** A family NAME that asks for a monospace face (the fallback when it is not registered). */
    private fun looksMono(name: String): Boolean {
        val n = name.lowercase()
        return n == "ui-monospace" || n == "monospace" || n == "ui-mono" || "mono" in n || "code" in n || "courier" in n || "consolas" in n || "menlo" in n
    }

    /**
     * #EXP-2227: code reads as typed (web `font-variant-ligatures: none`): a
     * mono family's ligatures and contextual alternates off, so JetBrains
     * Mono's `!==` stays three glyphs. [features] = the style's own
     * (`tnum`), kept ahead.
     */
    fun featuresFor(name: String?, features: String?): String? {
        val n = name ?: defaultFamily
        if (n == null || !looksMono(n)) return features
        return if (features.isNullOrEmpty()) NO_LIGATURES else "$features, $NO_LIGATURES"
    }

    /** The Compose style a resolved text style renders with (fontScale-free sp = dp). */
    fun style(ts: ResolvedTextStyle, italic: Boolean = ts.italic, family: String? = null, align: TextAlign? = null, rtl: Boolean? = null): TextStyle = TextStyle(
        fontSize = ts.fontSize.sp,
        lineHeight = ts.lineHeight.sp,
        fontWeight = FontWeight(ts.fontWeight.coerceIn(1, 1000)),
        fontStyle = if (italic) FontStyle.Italic else FontStyle.Normal,
        fontFamily = family(family ?: ts.fontFamily),
        letterSpacing = ts.letterSpacing?.takeIf { it != 0f }?.sp ?: TextUnit.Unspecified,
        fontFeatureSettings = featuresFor(family ?: ts.fontFamily, ts.fontFeatures),
        textAlign = align ?: TextAlign.Unspecified,
        // The bidi paragraph direction = the node's direction (round 2 §2).
        textDirection = when (rtl) {
            true -> TextDirection.Rtl
            false -> TextDirection.Ltr
            null -> TextDirection.Unspecified
        },
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
        platformStyle = PlatformTextStyle(includeFontPadding = false),
        // Unhinted fractional advances, as Chromium, gpui and CoreText lay
        // text out; the default (Static: hinted, whole-pixel advances) is
        // ~0.3 px wider per glyph at density 3.
        textMotion = TextMotion.Animated,
    )

    private val baselines = HashMap<ResolvedTextStyle, Float>()

    /** The first baseline (dp) of one line in `ts` from the line box top. */
    fun baseline(ts: ResolvedTextStyle): Float = baselines.getOrPut(ts) {
        val r = layout(AnnotatedString("Hg"), style(ts), null, 1)
        r.firstBaseline / density
    }

    private fun layout(
        text: AnnotatedString,
        style: TextStyle,
        wrapPx: Int?,
        maxLines: Int = Int.MAX_VALUE,
        placeholders: List<AnnotatedString.Range<Placeholder>> = emptyList(),
    ): TextLayoutResult =
        measurer.measure(
            symbols(text, style),
            style,
            placeholders = placeholders,
            overflow = TextOverflow.Clip,
            softWrap = wrapPx != null,
            maxLines = maxLines,
            constraints = if (wrapPx != null) Constraints(maxWidth = max(wrapPx, 1)) else Constraints(),
        )

    /**
     * The width (dp) of `text` on one line (the widest `\n` line): the
     * shaped FRACTIONAL extent, as the web and gpui lay it out. Compose's
     * intrinsic width is ceiled to a device pixel, which adds up along a
     * row of labels; the painters give text
     * [at.exponential.ui.compose.TEXT_SLACK_PX] instead, so a frame of this
     * width rounded to px never wraps or ellipsizes it.
     */
    fun lineWidth(text: AnnotatedString, style: TextStyle): Float {
        if (text.isEmpty()) return 0f
        val key: Pair<Any, TextStyle> = (if (text.spanStyles.isEmpty()) text.text else text) to style
        widthCache[key]?.let { return it }
        val r = layout(text, style, null)
        var px = 0f
        for (i in 0 until r.lineCount) px = max(px, r.getLineRight(i) - r.getLineLeft(i))
        val w = px / density
        widthCache[key] = w
        return w
    }

    /**
     * #VAPP-258: [wrappedHeight] / [lineWidth] with inline [placeholders]
     * (a Markdown's chips), shaped as the painter's inline content is.
     */
    fun wrappedHeight(text: AnnotatedString, style: TextStyle, lineHeight: Float, wrap: Float?, placeholders: List<AnnotatedString.Range<Placeholder>>): Float {
        if (placeholders.isEmpty()) return wrappedHeight(text, style, lineHeight, wrap)
        if (text.isEmpty()) return lineHeight
        val px = wrap?.let { ceil(max(it, 1f) * density).toInt() }
        val key = Triple<Any, TextStyle, Int?>(text to placeholders, style, px)
        val lines = linesCache[key] ?: layout(text, style, px, placeholders = placeholders).lineCount.also { linesCache[key] = it }
        return max(max(lines, 1) * lineHeight, lineHeight)
    }

    /** Round 4 (a drop cap): [text] wrapped at [wrap] dp, per line its first char (of [text]) and its width (dp). */
    fun lineStarts(text: AnnotatedString, style: TextStyle, wrap: Float, placeholders: List<AnnotatedString.Range<Placeholder>>): List<Pair<Int, Float>> {
        if (text.isEmpty()) return listOf(0 to 0f)
        val r = layout(text, style, ceil(max(wrap, 1f) * density).toInt(), placeholders = placeholders)
        return (0 until r.lineCount).map { r.getLineStart(it) to (r.getLineRight(it) - r.getLineLeft(it)) / density }
    }

    /** [lineWidth] with inline [placeholders]. */
    fun lineWidth(text: AnnotatedString, style: TextStyle, placeholders: List<AnnotatedString.Range<Placeholder>>): Float {
        if (placeholders.isEmpty()) return lineWidth(text, style)
        if (text.isEmpty()) return 0f
        val r = layout(text, style, null, placeholders = placeholders)
        var px = 0f
        for (i in 0 until r.lineCount) px = max(px, r.getLineRight(i) - r.getLineLeft(i))
        return px / density
    }

    /** The width (dp) of a plain string on one line. */
    fun lineWidth(text: String, style: TextStyle): Float = lineWidth(AnnotatedString(text), style)

    /** Max-content width of `text` (the widest line of a multi-line text). */
    fun maxContent(text: String, ts: ResolvedTextStyle): Float {
        val st = style(ts)
        return text.split("\n").maxOfOrNull { lineWidth(it, st) } ?: 0f
    }

    /** Min-content width: the widest whitespace-separated word. */
    fun minContent(text: String, ts: ResolvedTextStyle): Float {
        val st = style(ts)
        return text.split(WHITESPACE).filter { it.isNotEmpty() }.maxOfOrNull { lineWidth(it, st) } ?: 0f
    }

    /** The height (dp) of `text` wrapped at `wrap` dp (null = no wrap), at most `clamp` lines, never less than one line. */
    fun wrappedHeight(text: AnnotatedString, style: TextStyle, lineHeight: Float, wrap: Float?, clamp: Int? = null): Float {
        if (text.isEmpty()) return lineHeight
        val px = wrap?.let { ceil(max(it, 1f) * density).toInt() }
        val key = Triple<Any, TextStyle, Int?>(if (text.spanStyles.isEmpty()) text.text else text, style, px)
        val lines = linesCache[key] ?: layout(text, style, px).lineCount.also { linesCache[key] = it }
        var h = max(lines, 1) * lineHeight
        if (clamp != null && clamp > 0) h = min(h, clamp * lineHeight)
        return max(h, lineHeight)
    }

    /** [wrappedHeight] of a plain string in a resolved style. */
    fun wrappedHeight(text: String, ts: ResolvedTextStyle, wrap: Float?, clamp: Int? = null): Float =
        wrappedHeight(AnnotatedString(text), style(ts), ts.lineHeight, wrap, clamp)

    /**
     * Text content size (dp) at an inner wrap width (null = max-content,
     * 0 = min-content), the gpui rule: a one-line text is `nowrap`, so its
     * min-content is the whole line (a Badge around it never gets narrower);
     * the core makes the leaf clip on x, so it still ellipsizes in a row.
     */
    fun measure(text: String, ts: ResolvedTextStyle, wrap: Float?, lines: Int?): Size {
        val single = lines == 1
        return when {
            wrap == null -> Size(maxContent(text, ts), wrappedHeight(text, ts, null, lines))
            wrap <= 0f -> Size(if (single) maxContent(text, ts) else minContent(text, ts), ts.lineHeight)
            else -> {
                val maxW = maxContent(text, ts)
                val used = if (single) min(maxW, wrap) else min(maxW, max(wrap, minContent(text, ts)))
                val h = if (single) ts.lineHeight else wrappedHeight(text, ts, max(used, 1f), lines)
                Size(used, h)
            }
        }
    }

    /**
     * The runs of some markdown spans in a base spec (bold / italic / code /
     * link / strike) as an AnnotatedString, painted with [markdownStyle].
     */
    fun runs(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, mono: String?, ink: Color, link: Color, codeBackground: Color?, code: MarkdownCodeStyle? = null): AnnotatedString {
        val b = AnnotatedString.Builder()
        for (span in inlines) {
            if (span.text.isEmpty()) continue
            val start = b.length
            // #VAPP-258: a chip run is its label under a placeholder (the painter's alternate text).
            val chip = span.chip
            if (chip != null) {
                b.append(chip.label)
                continue
            }
            // Round 9: inline code = its type between the side padding's placeholders.
            val pill = span.code && code != null
            if (pill) b.append(MARKDOWN_CODE_PAD)
            b.append(span.text)
            if (pill) b.append(MARKDOWN_CODE_PAD)
            val decorations = listOfNotNull(
                if (span.strike) TextDecoration.LineThrough else null,
                if (span.link != null) TextDecoration.Underline else null,
            )
            b.addStyle(
                SpanStyle(
                    color = if (span.link != null) link else ink,
                    fontWeight = span.weight?.let { FontWeight(it) } ?: if (span.bold) FontWeight(max(spec.weight, 600)) else null,
                    fontStyle = if (span.italic) FontStyle.Italic else null,
                    fontSize = if (pill) code!!.size(spec).sp else TextUnit.Unspecified,
                    fontFamily = if (span.code) codeFamily(mono) else null,
                    // #EXP-2227: inline code without ligatures, like a CodeBlock.
                    fontFeatureSettings = if (span.code) featuresFor(mono ?: "ui-monospace", null) else null,
                    textDecoration = if (decorations.isEmpty()) null else TextDecoration.combine(decorations),
                    background = if (span.code && codeBackground != null) codeBackground else Color.Unspecified,
                ),
                start,
                b.length,
            )
        }
        return b.toAnnotatedString()
    }

    /** The paragraph style a markdown spec paints with (the base the [runs] spans override). */
    fun markdownStyle(spec: MarkdownTextSpec, align: TextAlign? = null): TextStyle =
        style(ResolvedTextStyle(spec.size, spec.weight, spec.lineHeight, spec.family), align = align)

    private companion object {
        val WHITESPACE = Regex("\\s+")

        /** CSS `font-variant-ligatures: none` as OpenType settings. */
        const val NO_LIGATURES = "\"liga\" 0, \"clig\" 0, \"dlig\" 0, \"calt\" 0"
    }
}

/** Markdown measurement through the shaper (the painter's `MdText`): what [Markdown.layout] asks. */
class MarkdownShaper(val shaper: TextShaper, val mono: String?) : MarkdownTextMeasure {
    private fun annotated(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, code: MarkdownCodeStyle? = null): AnnotatedString =
        shaper.runs(inlines, spec, mono, Color.Black, Color.Black, null, code)

    override fun height(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, width: Float?): Float {
        val a = annotated(inlines, spec)
        if (a.isEmpty()) return spec.lineHeight
        return shaper.wrappedHeight(a, shaper.markdownStyle(spec), spec.lineHeight, width)
    }

    /**
     * Max-content: the widest hard line shaped WITH its runs (a bold or code
     * run is wider than the body font says; measured without them, the
     * paragraph wraps at its own max-content width, round 2 §7 `main-md`).
     */
    override fun width(inlines: List<MarkdownInline>, spec: MarkdownTextSpec): Float =
        shaper.lineWidth(annotated(inlines, spec), shaper.markdownStyle(spec))

    /** Min-content: the widest unbreakable segment, each shaped with the runs it covers. */
    override fun widestWord(inlines: List<MarkdownInline>, spec: MarkdownTextSpec): Float {
        val a = annotated(inlines, spec)
        val style = shaper.markdownStyle(spec)
        return WORD.findAll(a.text).maxOfOrNull { shaper.lineWidth(a.subSequence(it.range.first, it.range.last + 1), style) } ?: 0f
    }

    /** #VAPP-258: a chip label's (or ident's) width in its painted font [spec] (the painter's `MarkdownComposeText.labelWidth`). */
    fun labelWidth(label: String, spec: MarkdownTextSpec, chips: MarkdownChipStyle): Float =
        chips.labelWidth(shaper.lineWidth(label, shaper.markdownStyle(spec)) * shaper.density, shaper.density)

    private fun placeholders(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, chips: MarkdownChipStyle, cap: Float?) =
        markdownChipPlaceholders(inlines, spec, chips, cap) { t, sp -> labelWidth(t, sp, chips) }

    override fun height(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, width: Float?, chips: MarkdownChipStyle): Float {
        if (inlines.none { it.chip != null || it.code }) return height(inlines, spec, width)
        val a = annotated(inlines, spec, chips.code)
        return shaper.wrappedHeight(a, shaper.markdownStyle(spec), spec.lineHeight, width, placeholders(inlines, spec, chips, width))
    }

    override fun width(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, chips: MarkdownChipStyle): Float {
        if (inlines.none { it.chip != null || it.code }) return width(inlines, spec)
        return shaper.lineWidth(annotated(inlines, spec, chips.code), shaper.markdownStyle(spec), placeholders(inlines, spec, chips, null))
    }

    override fun widestWord(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, chips: MarkdownChipStyle): Float {
        if (inlines.none { it.chip != null }) return widestWord(inlines, spec)
        val text = inlines.map { if (it.chip != null) it.copy(text = " ", chip = null) else it }
        val widestChip = inlines.mapNotNull { it.chip }.maxOf { markdownChipWidth(it, chips, null) { t, sp -> labelWidth(t, sp, chips) } }
        return max(widestWord(text, spec), widestChip)
    }

    override fun lineStarts(inlines: List<MarkdownInline>, spec: MarkdownTextSpec, width: Float, chips: MarkdownChipStyle): List<Pair<Int, Float>> {
        val a = annotated(inlines, spec, chips.code)
        val ph = if (inlines.any { it.chip != null || it.code }) placeholders(inlines, spec, chips, width) else emptyList()
        return shaper.lineStarts(a, shaper.markdownStyle(spec), width, ph).map { (i, w) -> at.exponential.ui.primitives.markdownInlineOffset(inlines, i, chips.code != null) to w }
    }

    private companion object {
        val WORD = Regex("\\S+")
    }
}
