package at.exponential.ui.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import at.exponential.ui.json.JsonValue
import at.exponential.ui.json.Props
import at.exponential.ui.json.flag
import at.exponential.ui.json.str
import at.exponential.ui.model.fire
import at.exponential.ui.primitives.Diff
import at.exponential.ui.primitives.Graph
import at.exponential.ui.theme.PaintStyle
import at.exponential.ui.theme.PartStyle
import at.exponential.ui.theme.ResolvedTextStyle
import kotlin.math.max
import kotlin.math.min

// #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md): the Diff
// and Graph leaves. The core builds each as ONE leaf (Diff: `status`,
// `phase`, `open`, `language` resolved, its height; Graph: `compact`,
// `orientation`, its height) and owns every write; the leaf paints from the
// theme's recipes with the primitives' pure rules (`Diff`, `Graph`) and
// sends `toggle {open}` (a ready Diff's header) and `select {id}` (a Graph
// node).

/** A part's text style over [base] (size, weight, line height, family, italics; tabular figures on demand). */
private fun dgText(p: PartStyle, base: ResolvedTextStyle, tabular: Boolean = false): ResolvedTextStyle = ResolvedTextStyle(
    p.style.fontSize ?: p.px("fontSize") ?: base.fontSize,
    p.style.fontWeight ?: p.props["fontWeight"]?.number?.toInt() ?: base.fontWeight,
    p.style.lineHeight ?: p.px("lineHeight") ?: base.lineHeight,
    p.fontFamily ?: base.fontFamily,
    fontStyle = p.style.fontStyle ?: base.fontStyle,
    fontFeatures = if (tabular) "tnum" else base.fontFeatures,
)

/** A part's box: fill, hairline border, radius. */
private fun Modifier.dgBox(style: PaintStyle): Modifier {
    val shape = RoundedCornerShape(style.radius.dp)
    var m = this
    style.background?.let { m = m.background(it, shape) }
    if (style.borderWidth > 0f) style.borderColor?.let { m = m.border(style.borderWidth.dp, it, shape) }
    return m
}

// ---------------------------------------------------------------------------
// Diff
// ---------------------------------------------------------------------------

/** The parsed patch and, when the language colours it, each row's tokens (text, kind). */
private class DiffPaint(val model: Diff.Model, val tokens: List<List<Pair<String, String>>>?)

private fun diffPaint(patch: String?, language: String): DiffPaint {
    val model = Diff.model(patch)
    val colours = language != "plain" && language in at.exponential.ui.ExponentialUICatalog.codeLanguageNames && model.rows.size <= Diff.TOKENIZE_MAX_ROWS
    if (!colours) return DiffPaint(model, null)
    // Every line on its own (contract §1.3): no state carries across rows.
    val tokens = model.rows.map { r ->
        if (r.kind != "add" && r.kind != "del" && r.kind != "context") return@map emptyList()
        if (r.text.isEmpty()) return@map emptyList()
        val parsed = runCatching { JsonValue.parse(at.exponential.ui.ffi.tokenizeCodeJson(r.text, language)) }.getOrNull()
        val first = parsed?.array?.firstOrNull()?.array ?: emptyList()
        first.mapNotNull { t -> t["text"]?.string?.takeIf { it.isNotEmpty() }?.let { it to (t["kind"]?.string ?: "plain") } }
    }
    return DiffPaint(model, tokens)
}

/** [text] with every tab expanded to the next 4-column stop, starting at column [col]; returns the text and the next column. */
private fun expandFrom(text: String, col: Int): Pair<String, Int> {
    if ('\t' !in text) return text to col + text.length
    val b = StringBuilder()
    var c = col
    for (ch in text) {
        if (ch == '\t') {
            val n = 4 - c % 4
            repeat(n) { b.append(' ') }
            c += n
        } else {
            b.append(ch)
            c += 1
        }
    }
    return b.toString() to c
}

@Composable
internal fun DiffLeaf(cx: LeafContext) {
    val p = cx.props
    val patch = p["patch"]?.string
    val path = p.str("path")
    val language = p.str("language").ifEmpty { Diff.languageForPath(path) }
    val paint = rememberPainted(cx, patch, language) { diffPaint(patch, language) } ?: return
    val model = paint.model
    val status = Diff.statusOf(p.str("status"))
    val phase = p.str("phase").takeIf { it in DIFF_PHASES } ?: "ready"
    val open = p["open"]?.bool ?: true
    val ready = phase == "ready"
    val showBody = ready && open
    val props: Props = mapOf(
        "status" to JsonValue.Str(status),
        "phase" to JsonValue.Str(phase),
        "open" to JsonValue.Bool(open),
        "flush" to JsonValue.Bool(p.flag("flush")),
    )
    val inner = cx.inner
    val clip = RoundedCornerShape(max(0f, cx.style.radius - cx.style.borderWidth).dp)
    InnerBox(cx) {
        Column(Modifier.fillMaxSize().clip(clip)) {
            val headerLook = cx.part("Diff", "header", props)
            DiffHeader(cx, model, props, path, p.str("previousPath"), status, phase, open) {
                cx.model.fire(cx.index, "toggle", JsonValue.Obj(mapOf("open" to JsonValue.Bool(!open))))
            }
            if (showBody) {
                val hairline = headerLook.style.borderWidth.takeIf { it > 0f } ?: 1f
                Box(Modifier.fillMaxWidth().height(hairline.dp).background(headerLook.style.borderColor ?: cx.ink.copy(alpha = 0.1f)))
                DiffBody(cx, paint, props, status, max(0f, inner.height - Diff.GEOMETRY.headerHeight.toFloat() - hairline))
            }
        }
    }
}

private val DIFF_PHASES = setOf("ready", "pending", "done", "failed")

/** The header row: letter, path (dir truncates first, at its start), previous path, counts or `failed`, chevron. */
@Composable
private fun DiffHeader(cx: LeafContext, model: Diff.Model, props: Props, path: String, previousPath: String, status: String, phase: String, open: Boolean, toggle: () -> Unit) {
    val ready = phase == "ready"
    val src = remember { MutableInteractionSource() }
    val hovered by src.collectIsHoveredAsState()
    val states = if (ready && (hovered || "hover" in cx.states)) listOf("hover") else emptyList()
    val look = cx.part("Diff", "header", props, states)
    val hts = dgText(look, cx.textStyle)
    val labels = Diff.countLabels(model)
    val name = if (ready) "$path ${labels.additions} ${labels.deletions}" else path
    var m = Modifier
        .fillMaxWidth()
        .height(Diff.GEOMETRY.headerHeight.toFloat().dp)
        .background(look.style.background ?: Color.Transparent)
    m = if (ready) {
        m.hoverable(src)
            .clickable(interactionSource = src, indication = null, role = Role.Button, onClick = toggle)
            .clearAndSetSemantics {
                contentDescription = name
                role = Role.Button
                stateDescription = if (open) "expanded" else "collapsed"
                onClick { toggle(); true }
                if (open) collapse { toggle(); true } else expand { toggle(); true }
            }
    } else {
        m.clearAndSetSemantics { contentDescription = name }
    }
    val gap = if (look.style.gap > 0f) look.style.gap else cx.spacing("sm")
    Row(
        m.padding(horizontal = (if (look.style.paddingHorizontal > 0f) look.style.paddingHorizontal else Diff.GEOMETRY.paddingX.toFloat()).dp),
        horizontalArrangement = Arrangement.spacedBy(gap.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val letter = cx.part("Diff", "letter", props)
        Box(Modifier.width((letter.width ?: 12f).dp), contentAlignment = Alignment.Center) {
            ShapedText(Diff.STATUS_LETTER[status] ?: "M", style = cx.composeTextStyle(ts = dgText(letter, hts), color = letter.color ?: cx.ink), maxLines = 1, softWrap = false)
        }
        DiffPath(cx, props, hts, path, previousPath, gap, Modifier.weight(1f))
        when (phase) {
            "ready" -> Row {
                val add = cx.part("Diff", "additions", props)
                val del = cx.part("Diff", "deletions", props)
                val ats = dgText(add, hts, tabular = true)
                ShapedText(labels.additions + " ", style = cx.composeTextStyle(ts = ats, color = add.color ?: cx.ink), maxLines = 1, softWrap = false)
                ShapedText(labels.deletions, style = cx.composeTextStyle(ts = dgText(del, hts, tabular = true), color = del.color ?: cx.ink), maxLines = 1, softWrap = false)
            }
            "failed" -> {
                val f = cx.part("Diff", "failed", props)
                ShapedText(cx.string("diffFailed"), style = cx.composeTextStyle(ts = dgText(f, hts), color = f.color ?: cx.ink), maxLines = 1, softWrap = false)
            }
        }
        if (phase == "ready" || phase == "pending") {
            val c = cx.part("Diff", "chevron", props)
            val size = c.width ?: 14f
            IconView(
                "ui-chevron-down", size, c.color ?: cx.ink, cx.model,
                Modifier.alpha(c.style.opacity ?: 1f).graphicsLayer { rotationZ = if (open) 180f else 0f },
            )
        }
    }
}

/** `dir` (muted, truncated at its START first) + `base` (end-truncated only once dir is gone) + `← previousPath` (muted, truncates). */
@Composable
private fun DiffPath(cx: LeafContext, props: Props, hts: ResolvedTextStyle, path: String, previousPath: String, gap: Float, modifier: Modifier) {
    val parts = Diff.pathParts(path)
    val dirLook = cx.part("Diff", "dir", props)
    val baseLook = cx.part("Diff", "base", props)
    val prevLook = cx.part("Diff", "previousPath", props)
    val dts = dgText(dirLook, hts)
    val bts = dgText(baseLook, hts)
    val pts = dgText(prevLook, hts)
    val shaper = cx.model.textShaper()
    val prev = if (previousPath.isNotEmpty()) "← $previousPath" else ""
    BoxWithConstraints(modifier) {
        val avail = maxWidth.value
        val baseW = shaper.maxContent(parts.base, bts)
        val baseMax = min(baseW, avail)
        val rest = max(0f, avail - baseMax)
        val dir = remember(parts.dir, rest, dts) { fitStart(parts.dir, rest) { shaper.maxContent(it, dts) } }
        val dirW = if (dir.isEmpty()) 0f else shaper.maxContent(dir, dts)
        val prevMax = rest - dirW - gap
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (dir.isNotEmpty()) ShapedText(dir, style = cx.composeTextStyle(ts = dts, color = dirLook.color ?: cx.ink), maxLines = 1, softWrap = false)
            ShapedText(parts.base, style = cx.composeTextStyle(ts = bts, color = baseLook.color ?: cx.ink), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = (baseMax + TEXT_SLACK).dp))
            if (prev.isNotEmpty() && prevMax > 0f) {
                ShapedText(prev, style = cx.composeTextStyle(ts = pts, color = prevLook.color ?: cx.ink), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = gap.dp).widthIn(max = prevMax.dp))
            }
        }
    }
}

/** Fractional widths may round up by a hair: a base that fits keeps its whole text. */
private const val TEXT_SLACK = 1f

/** [text] cut at its START to fit [avail] (`…/cache/`); "" when not even the ellipsis fits. */
private fun fitStart(text: String, avail: Float, width: (String) -> Float): String {
    if (text.isEmpty() || width(text) <= avail) return text
    if (width("…") > avail) return ""
    var lo = 1
    var hi = text.length
    while (lo < hi) {
        val mid = (lo + hi) / 2
        if (width("…" + text.substring(mid)) <= avail) hi = mid else lo = mid + 1
    }
    return "…" + text.substring(lo)
}

/** The body: every row `lineHeight`, 2 px above and below, as wide as the widest (scrolls sideways as one); vertically past its box. */
@Composable
private fun DiffBody(cx: LeafContext, paint: DiffPaint, props: Props, status: String, height: Float) {
    val g = Diff.GEOMETRY
    val lh = g.lineHeight.toFloat()
    val bodyLook = cx.part("Diff", "body", props)
    val bts = dgText(bodyLook, cx.textStyle).copy(lineHeight = lh)
    val model = paint.model
    val shaper = cx.model.textShaper()
    val gutter = cx.part("Diff", "gutter", props)
    val gutterTs = dgText(gutter, bts, tabular = true)
    val sx = rememberScrollState()
    val sy = rememberScrollState()
    // The widest row: gutters + sign + code + paddingX (a line), padding + text (a hunk).
    val widest = remember(model, bts) {
        var w = 0f
        for (r in model.rows) {
            w = max(
                w,
                when (r.kind) {
                    "hunk" -> 2f * g.paddingX.toFloat() + shaper.maxContent(r.text, bts)
                    "gap" -> 0f
                    "meta" -> 2f * g.paddingX.toFloat() + shaper.maxContent(r.text, bts)
                    else -> (2 * g.gutterWidth + g.signWidth + g.paddingX).toFloat() + shaper.maxContent(Diff.expandTabs(r.text), bts)
                },
            )
        }
        w
    }
    BoxWithConstraints(Modifier.fillMaxWidth().height(height.dp)) {
        val view = maxWidth.value
        val contentW = max(widest, view)
        Box(Modifier.fillMaxSize().verticalScroll(sy).horizontalScroll(sx)) {
            Column(Modifier.width(contentW.dp).padding(vertical = 2.dp)) {
                if (model.rows.isEmpty()) {
                    val note = cx.part("Diff", "note", props)
                    val nts = dgText(note, cx.textStyle)
                    Box(Modifier.width(view.dp).padding(horizontal = note.style.paddingHorizontal.dp, vertical = note.style.paddingVertical.dp)) {
                        ShapedText(cx.string(Diff.note(model, status)), style = cx.composeTextStyle(ts = nts, color = note.color ?: cx.ink), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                } else {
                    model.rows.forEachIndexed { i, r ->
                        when (r.kind) {
                            "gap", "hunk" -> {
                                val look = cx.part("Diff", r.kind, props)
                                val text = if (r.kind == "hunk") r.text else if (r.count == 1) cx.string("unchangedLine") else cx.string("unchangedLines", mapOf("count" to r.count))
                                Box(
                                    Modifier.width(contentW.dp).height(lh.dp).background(look.style.background ?: Color.Transparent)
                                        .clearAndSetSemantics { contentDescription = text },
                                    contentAlignment = Alignment.CenterStart,
                                ) {
                                    // A gap's text stays at the visible start while the body scrolls sideways.
                                    val shift = if (r.kind == "gap") Modifier.offset { IntOffset(sx.value, 0) } else Modifier
                                    ShapedText(text, style = cx.composeTextStyle(ts = bts, color = look.color ?: cx.ink), maxLines = 1, softWrap = false, modifier = shift.padding(horizontal = look.style.paddingHorizontal.dp))
                                }
                            }
                            else -> DiffLine(cx, r, paint.tokens?.getOrNull(i), props, bts, gutter, gutterTs, contentW)
                        }
                    }
                }
            }
        }
    }
}

/** One `add` / `del` / `context` / `meta` row: old and new gutters, the sign, the code. */
@Composable
private fun DiffLine(cx: LeafContext, r: Diff.Row, tokens: List<Pair<String, String>>?, owner: Props, bts: ResolvedTextStyle, gutter: PartStyle, gutterTs: ResolvedTextStyle, width: Float) {
    val g = Diff.GEOMETRY
    val props = owner + ("kind" to JsonValue.Str(r.kind))
    val line = cx.part("Diff", "line", props)
    val code = cx.part("Diff", "code", props)
    val cts = dgText(code, bts)
    val read = when (r.kind) {
        "add" -> "${cx.string("diffLineAdded")} ${r.text}"
        "del" -> "${cx.string("diffLineRemoved")} ${r.text}"
        else -> r.text
    }
    Row(
        Modifier.width(width.dp).height(g.lineHeight.toFloat().dp).background(line.style.background ?: Color.Transparent)
            .clearAndSetSemantics { contentDescription = read },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (r.kind == "meta") {
            ShapedText(r.text, style = cx.composeTextStyle(ts = cts, color = code.color ?: cx.ink, italic = true), maxLines = 1, softWrap = false, modifier = Modifier.padding(start = g.paddingX.toFloat().dp))
            return@Row
        }
        for (n in listOf(r.old, r.new)) {
            Box(Modifier.width(g.gutterWidth.toFloat().dp).padding(horizontal = gutter.style.paddingHorizontal.dp), contentAlignment = Alignment.CenterEnd) {
                if (n != null) ShapedText(n.toString(), style = cx.composeTextStyle(ts = gutterTs, color = gutter.color ?: cx.ink), maxLines = 1, softWrap = false)
            }
        }
        val sign = cx.part("Diff", "sign", props)
        Box(Modifier.width(g.signWidth.toFloat().dp), contentAlignment = Alignment.Center) {
            val s = when (r.kind) {
                "add" -> "+"
                "del" -> "−"
                else -> ""
            }
            if (s.isNotEmpty()) ShapedText(s, style = cx.composeTextStyle(ts = bts, color = sign.color ?: cx.ink), maxLines = 1, softWrap = false)
        }
        val text = if (tokens.isNullOrEmpty()) {
            AnnotatedString(Diff.expandTabs(r.text))
        } else {
            val b = AnnotatedString.Builder()
            var col = 0
            for ((t, kind) in tokens) {
                val tk = cx.part("Diff", "token", props + ("kind" to JsonValue.Str(kind)))
                val (shown, next) = expandFrom(t, col)
                col = next
                val start = b.length
                b.append(shown)
                b.addStyle(
                    SpanStyle(
                        color = tk.color ?: cx.ink,
                        fontWeight = tk.style.fontWeight?.let { FontWeight(it) },
                        fontStyle = if (tk.style.fontStyle == "italic") FontStyle.Italic else null,
                    ),
                    start, b.length,
                )
            }
            b.toAnnotatedString()
        }
        ShapedText(text, style = cx.composeTextStyle(ts = cts, color = code.color ?: cx.ink), maxLines = 1, softWrap = false, overflow = TextOverflow.Visible, modifier = Modifier.padding(end = g.paddingX.toFloat().dp))
    }
}

// ---------------------------------------------------------------------------
// Graph
// ---------------------------------------------------------------------------

@Composable
internal fun GraphLeaf(cx: LeafContext) {
    val p = cx.props
    val nodes = p["nodes"]
    val edges = p["edges"]
    val orientation = p.str("orientation")
    val compact = p.flag("compact")
    val layout = rememberPainted(cx, nodes, edges, orientation, compact) {
        Graph.layout(nodes?.let(::plainJson), edges?.let(::plainJson), orientation, compact)
    } ?: return
    val value = p.str("value")
    var hoverId by remember { mutableStateOf<String?>(null) }
    var focusId by remember { mutableStateOf<String?>(null) }
    fun select(id: String) = cx.model.fire(cx.index, "select", JsonValue.Obj(mapOf("id" to JsonValue.Str(id))))
    val g = Graph.GEOMETRY
    InnerBox(cx) {
        Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())) {
            Box(Modifier.size(layout.width.toFloat().dp, layout.height.toFloat().dp)) {
                // Edges first, behind the nodes: decorative.
                val tones = layout.edges.map { it.tone }.distinct().associateWith { t ->
                    cx.part("Graph", "edge", mapOf("tone" to JsonValue.Str(t))).color ?: cx.ink
                }
                if (layout.edges.isNotEmpty()) {
                    Canvas(Modifier.size(layout.width.toFloat().dp, layout.height.toFloat().dp)) {
                        val k = density
                        for (e in layout.edges) {
                            val path = Path().apply {
                                moveTo(e.start.x.toFloat() * k, e.start.y.toFloat() * k)
                                cubicTo(e.c1.x.toFloat() * k, e.c1.y.toFloat() * k, e.c2.x.toFloat() * k, e.c2.y.toFloat() * k, e.end.x.toFloat() * k, e.end.y.toFloat() * k)
                            }
                            val dash = if (e.dashed) PathEffect.dashPathEffect(floatArrayOf(4f * k, 3f * k)) else null
                            drawPath(path, tones[e.tone] ?: Color.Gray, style = Stroke(width = g.edgeWidth.toFloat() * k, cap = StrokeCap.Round, pathEffect = dash))
                        }
                    }
                }
                for (n in layout.nodes) key(n.id) {
                    val src = remember(n.id) { MutableInteractionSource() }
                    LaunchedEffect(src) {
                        src.interactions.collect { i ->
                            when (i) {
                                is HoverInteraction.Enter -> hoverId = n.id
                                is HoverInteraction.Exit -> if (hoverId == n.id) hoverId = null
                                is FocusInteraction.Focus -> focusId = n.id
                                is FocusInteraction.Unfocus -> if (focusId == n.id) focusId = null
                                else -> {}
                            }
                        }
                    }
                    val states = buildList {
                        if (hoverId == n.id) add("hover")
                        if (focusId == n.id) add("focus")
                        if (value.isNotEmpty() && value == n.id) add("selected")
                    }
                    GraphNode(cx, n, compact, states, value.isNotEmpty() && value == n.id, src) { select(n.id) }
                }
            }
        }
    }
}

/** One node at (x, y): the `node` recipe (ring recolours the border), icon, identifier (never shrinks), title (truncates; `compact` drops it when an identifier shows). */
@Composable
private fun GraphNode(cx: LeafContext, n: Graph.Node, compact: Boolean, states: List<String>, isSelected: Boolean, src: MutableInteractionSource, press: () -> Unit) {
    val props: Props = buildMap {
        put("compact", JsonValue.Bool(compact))
        n.ring?.let { put("ring", JsonValue.Str(it)) }
    }
    val look = cx.part("Graph", "node", props, states)
    val name = Graph.label(n)
    Box(
        Modifier
            .absoluteOffset(n.x.toFloat().dp, n.y.toFloat().dp)
            .size(n.width.toFloat().dp, n.height.toFloat().dp)
            .dgBox(look.style)
            .hoverable(src)
            .onPreviewKeyEvent { e ->
                if (e.type == KeyEventType.KeyUp && e.key == Key.Spacebar) {
                    press()
                    true
                } else {
                    false
                }
            }
            .clickable(interactionSource = src, indication = null, role = Role.Button, onClick = press)
            .clearAndSetSemantics {
                contentDescription = name
                role = Role.Button
                selected = isSelected
                onClick { press(); true }
            },
    ) {
        val icon = cx.part("Graph", "icon", props)
        val idLook = cx.part("Graph", "identifier", props)
        val titleLook = cx.part("Graph", "title", props)
        val gap = if (look.style.gap > 0f) look.style.gap else 6f
        Row(
            Modifier.fillMaxSize().padding(horizontal = (if (look.style.paddingHorizontal > 0f) look.style.paddingHorizontal else cx.spacing("sm")).dp),
            horizontalArrangement = Arrangement.spacedBy(gap.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            n.icon?.let { name ->
                val ink = n.iconColor?.let(cx::propColor) ?: icon.color ?: cx.ink
                IconView(name, icon.width ?: 14f, ink, cx.model)
            }
            n.identifier?.let { id ->
                ShapedText(id, style = cx.composeTextStyle(ts = dgText(idLook, cx.textStyle), color = idLook.color ?: cx.ink), maxLines = 1, softWrap = false)
            }
            if (!compact || n.identifier == null) {
                ShapedText(n.title, style = cx.composeTextStyle(ts = dgText(titleLook, cx.textStyle), color = titleLook.color ?: cx.ink), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            }
        }
    }
}
