package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * #EXP-2740 (fixtures/annotation.json): annotate a picture of an answerable
 * card ×4. ONE model (normalised marks on a source picture) and ONE
 * transport (a flattened PNG in the answer's attachments + `annotations`).
 * Mirrors TS `src/annotation.ts`; `AnnotationTest` replays every `*Cases`
 * but `issueCases` (the server's) and locks the embedded constants.
 */
object Annotation {
    object Copy {
        const val ANNOTATE = "Annotate"
        const val ADD_TO_ANSWER = "Add to answer"
        const val CANCEL = "Cancel"
        const val NOTES = "Notes"
        const val NOTE_PLACEHOLDER = "Note"
        const val DELETE_NOTE = "Delete"
        const val UNDO = "Undo"
        const val REDO = "Redo"
        const val DISCARD_TITLE = "Discard your drawing?"
        const val DISCARD = "Discard"
        const val KEEP = "Keep drawing"
        const val FLATTEN_FAILED = "Couldn't add the drawing"
        val TOOLS = mapOf(Tool.Pen to "Pen", Tool.Arrow to "Arrow", Tool.Box to "Box", Tool.Note to "Note")
    }

    object TestIds {
        const val ANNOTATE = "annotate-open"
        const val TOOLBAR = "annotate-toolbar"
        const val TOOL = "annotate-tool"
        const val SWATCH = "annotate-swatch"
        const val UNDO = "annotate-undo"
        const val REDO = "annotate-redo"
        const val DONE = "annotate-done"
        const val CANCEL = "annotate-cancel"
        const val NOTES = "annotate-notes"
        const val NOTE = "annotate-note"
        const val BADGE = "annotate-badge"
        const val CLOSED = "annotate-closed"
    }

    object Limits {
        const val MAX_ANNOTATIONS = 4
        const val MAX_MARKS = 64
        const val MAX_POINTS = 256
        const val MAX_NOTE_CHARS = 500
        const val MAX_LONG_SIDE = 2048
        const val MAX_LABEL_FRACTION = 0.4
        const val SIMPLIFY_TOLERANCE = 0.002
        const val MIN_EXTENT = 0.01
        const val DECIMALS = 4
    }

    object Geometry {
        const val STROKE_FRACTION = 0.006
        const val MIN_STROKE = 2
        const val HEAD_FRACTION = 0.03
        const val HEAD_STROKES = 4
        const val HEAD_ANGLE = 28.0
        const val PIN_FRACTION = 0.04
        const val MIN_PIN = 20
        const val PIN_RING = 2
        const val FONT_SCALE = 0.5
        const val LABEL_PAD_FRACTION = 0.25
        const val LABEL_GAP_FRACTION = 0.25
        const val LABEL_RADIUS_FRACTION = 0.2
    }

    /** `layout` (dp). */
    object Layout {
        const val TOOLBAR_BUTTON = 32
        const val TOOLBAR_GAP = 4
        const val TOOLBAR_PADDING = 6
        const val TOOLBAR_RADIUS = 12
        const val TOOLBAR_SWATCH = 18
        const val TOOLBAR_SWATCH_RING = 2
        const val TOOLBAR_BOTTOM = 24
        const val NOTES_WIDTH = 290
        const val NOTES_MIN_WIDTH = 900
        const val BADGE = 20
        const val CLOSED_THUMB = 120
    }

    object AnswerText {
        const val HEADER = "Annotations:"
        const val PICTURE_LABELED = "- Image #{n} = picture \"{label}\" ({count}):"
        const val PICTURE_UNLABELED = "- Image #{n} = picture /api/attachments/{source} ({count}):"
        const val MARK_ONE = "1 mark"
        const val MARK_MANY = "{n} marks"
        const val MARK_LINE = "  - {mark}"
        const val NOTE = "note {n} at {x}%, {y}%: {text}"
        const val PEN = "{color} pen around {x0}–{x1}% × {y0}–{y1}%"
        const val BOX = "{color} box {x0}–{x1}% × {y0}–{y1}%"
        const val ARROW = "{color} arrow from {x0}%, {y0}% to {x1}%, {y1}%"
    }

    enum class Tool(val wire: String) { Pen("pen"), Arrow("arrow"), Box("box"), Note("note") }

    /** `swatches`: [hex] the mark's colour, [on] the text on it (ARGB). */
    data class Swatch(val name: String, val hex: String, val on: String) {
        val argb: Int get() = parseHex(hex)
        val onArgb: Int get() = parseHex(on)
    }

    val SWATCHES = listOf(
        Swatch("red", "#ef4444", "#ffffff"),
        Swatch("yellow", "#facc15", "#111111"),
        Swatch("blue", "#3b82f6", "#ffffff"),
        Swatch("white", "#fafafa", "#111111"),
    )

    private fun parseHex(hex: String): Int = (0xFF000000L or hex.removePrefix("#").toLong(16)).toInt()

    fun swatch(color: String): Swatch = SWATCHES.firstOrNull { it.name == color } ?: SWATCHES[0]

    data class Point(val x: Double, val y: Double)

    sealed interface Mark {
        val color: String

        data class Pen(override val color: String, val points: List<Point>) : Mark
        data class Arrow(override val color: String, val from: Point, val to: Point) : Mark
        data class Box(override val color: String, val from: Point, val to: Point) : Mark
        data class Note(override val color: String, val n: Int, val at: Point, val text: String) : Mark
    }

    data class Source(val attachmentId: String, val label: String?)

    /** One annotated picture as sent and stored (`answerAnnotations`);
     *  [attachmentId] = the flattened PNG (one of the answer's ids). */
    data class Item(
        val attachmentId: String,
        val source: Source,
        val width: Double,
        val height: Double,
        val marks: List<Mark>,
    )

    data class Sizes(
        val stroke: Int,
        val head: Int,
        val pin: Int,
        val font: Int,
        val labelPad: Int,
        val labelGap: Int,
        val labelRadius: Int,
    )

    data class Rect(val x: Double, val y: Double, val width: Double, val height: Double)

    /** Round half up (every client agrees on non-negative values). */
    private fun roundHalfUp(value: Double): Double = floor(value + 0.5)

    fun pct(value: Double): Int = roundHalfUp(value * 100).toInt()

    /** A coordinate clamped to the picture, `limits.decimals` places. */
    fun quantize(value: Double): Double {
        val scale = 10.0.pow(Limits.DECIMALS)
        val clamped = min(1.0, max(0.0, value))
        return roundHalfUp(clamped * scale) / scale
    }

    private fun segmentDistance(p: Point, a: Point, b: Point): Double {
        val dx = b.x - a.x
        val dy = b.y - a.y
        val length = sqrt(dx * dx + dy * dy)
        if (length == 0.0) return sqrt((p.x - a.x).pow(2) + (p.y - a.y).pow(2))
        return abs(dx * (a.y - p.y) - (a.x - p.x) * dy) / length
    }

    /** Ramer–Douglas–Peucker, then at most [max] points evenly sampled. */
    fun simplifyPoints(
        points: List<Point>,
        tolerance: Double = Limits.SIMPLIFY_TOLERANCE,
        max: Int = Limits.MAX_POINTS,
    ): List<Point> {
        if (points.size < 3) return points.toList()
        val keep = BooleanArray(points.size)
        keep[0] = true
        keep[points.lastIndex] = true
        val stack = ArrayDeque<Pair<Int, Int>>()
        stack.addLast(0 to points.lastIndex)
        while (stack.isNotEmpty()) {
            val (start, end) = stack.removeLast()
            var farthest = -1
            var distance = 0.0
            for (i in start + 1 until end) {
                val d = segmentDistance(points[i], points[start], points[end])
                if (d > distance) {
                    distance = d
                    farthest = i
                }
            }
            if (farthest >= 0 && distance > tolerance) {
                keep[farthest] = true
                stack.addLast(start to farthest)
                stack.addLast(farthest to end)
            }
        }
        val kept = points.filterIndexed { i, _ -> keep[i] }
        if (kept.size <= max) return kept
        val n = kept.size
        return List(max) { i -> kept[(i.toLong() * (n - 1) / (max - 1)).toInt()] }
    }

    private fun markPoints(mark: Mark): List<Point> = when (mark) {
        is Mark.Pen -> mark.points
        is Mark.Note -> listOf(mark.at)
        is Mark.Arrow -> listOf(mark.from, mark.to)
        is Mark.Box -> listOf(mark.from, mark.to)
    }

    /** [x0, y0, x1, y1] of a mark's points. */
    fun markBounds(mark: Mark): DoubleArray {
        val points = markPoints(mark)
        return doubleArrayOf(points.minOf { it.x }, points.minOf { it.y }, points.maxOf { it.x }, points.maxOf { it.y })
    }

    fun isDegenerate(mark: Mark): Boolean {
        if (mark is Mark.Note) return false
        if (mark is Mark.Pen && mark.points.size < 2) return true
        val b = markBounds(mark)
        return max(b[2] - b[0], b[3] - b[1]) < Limits.MIN_EXTENT
    }

    /** Stroke, arrow head, pin and label sizes in pixels of the FLATTENED size. */
    fun geometry(width: Double, height: Double): Sizes {
        val g = Geometry
        val short = min(width, height)
        val stroke = max(g.MIN_STROKE.toDouble(), roundHalfUp(short * g.STROKE_FRACTION))
        val pin = max(g.MIN_PIN.toDouble(), roundHalfUp(short * g.PIN_FRACTION))
        return Sizes(
            stroke = stroke.toInt(),
            head = roundHalfUp(max(stroke * g.HEAD_STROKES, short * g.HEAD_FRACTION)).toInt(),
            pin = pin.toInt(),
            font = roundHalfUp(pin * g.FONT_SCALE).toInt(),
            labelPad = roundHalfUp(pin * g.LABEL_PAD_FRACTION).toInt(),
            labelGap = roundHalfUp(pin * g.LABEL_GAP_FRACTION).toInt(),
            labelRadius = roundHalfUp(pin * g.LABEL_RADIUS_FRACTION).toInt(),
        )
    }

    /** The PNG's size: the source scaled so its long side ≤ `maxLongSide`. */
    fun flattenSize(width: Double, height: Double): Pair<Int, Int> {
        val scale = min(1.0, Limits.MAX_LONG_SIDE / max(width, height))
        return roundHalfUp(width * scale).toInt() to roundHalfUp(height * scale).toInt()
    }

    /** The arrow head's two line ends (pixels), the `+headAngle` one first. */
    fun arrowHead(from: Point, to: Point, head: Double): Pair<Point, Point> {
        val theta = atan2(to.y - from.y, to.x - from.x)
        val a = Geometry.HEAD_ANGLE * Math.PI / 180
        fun end(angle: Double) = Point(to.x - head * cos(angle), to.y - head * sin(angle))
        return end(theta + a) to end(theta - a)
    }

    /** Where a note's burned-in label goes (pixels): right of its pin, else
     *  left, else right clamped inside; vertically centred, clamped inside. */
    fun labelRect(pin: Point, textWidth: Double, textHeight: Double, pictureWidth: Double, pictureHeight: Double, pinSize: Double, labelPad: Double, labelGap: Double): Rect {
        val width = textWidth + 2 * labelPad
        val height = max(textHeight + 2 * labelPad, pinSize)
        val right = pin.x + pinSize / 2 + labelGap
        val left = pin.x - pinSize / 2 - labelGap - width
        val x = when {
            right + width <= pictureWidth -> right
            left >= 0 -> left
            else -> min(max(right, 0.0), max(0.0, pictureWidth - width))
        }
        val y = min(max(pin.y - height / 2, 0.0), max(0.0, pictureHeight - height))
        return Rect(x, y, width, height)
    }

    fun nextNote(marks: List<Mark>): Int = marks.fold(0) { m, mark -> if (mark is Mark.Note) max(m, mark.n) else m } + 1

    /** Note [n] removed; the later notes renumber down by one. */
    fun removeNote(marks: List<Mark>, n: Int): List<Mark> = marks
        .filterNot { it is Mark.Note && it.n == n }
        .map { if (it is Mark.Note && it.n > n) it.copy(n = it.n - 1) else it }

    /** The note whose pin a press at [point] hits ([radius] in picture pixels). */
    fun noteAt(marks: List<Mark>, point: Point, pictureWidth: Double, pictureHeight: Double, radius: Double): Int? {
        var best: Pair<Int, Double>? = null
        for (mark in marks) {
            if (mark !is Mark.Note) continue
            val d = hypot((mark.at.x - point.x) * pictureWidth, (mark.at.y - point.y) * pictureHeight)
            if (d > radius) continue
            val b = best
            if (b == null || d < b.second || (d == b.second && mark.n > b.first)) best = mark.n to d
        }
        return best?.first
    }

    /** The marks as sent: degenerate marks and blank notes dropped, note texts
     *  trimmed, notes renumbered 1… in order. */
    fun finalMarks(marks: List<Mark>): List<Mark> {
        var n = 0
        val out = mutableListOf<Mark>()
        for (mark in marks) {
            if (isDegenerate(mark)) continue
            if (mark is Mark.Note) {
                val text = mark.text.trim()
                if (text.isEmpty()) continue
                n += 1
                out += mark.copy(n = n, text = text)
            } else {
                out += mark
            }
        }
        return out
    }

    private val WHITESPACE = Regex("""\s+""")

    /** One mark as the agent reads it. */
    fun markText(mark: Mark): String {
        val t = AnswerText
        return when (mark) {
            is Mark.Note -> t.NOTE
                .replace("{n}", mark.n.toString())
                .replace("{x}", pct(mark.at.x).toString())
                .replace("{y}", pct(mark.at.y).toString())
                .replace("{text}", mark.text.trim().replace(WHITESPACE, " "))
            is Mark.Arrow -> t.ARROW
                .replace("{color}", mark.color)
                .replace("{x0}", pct(mark.from.x).toString())
                .replace("{y0}", pct(mark.from.y).toString())
                .replace("{x1}", pct(mark.to.x).toString())
                .replace("{y1}", pct(mark.to.y).toString())
            else -> {
                val b = markBounds(mark)
                (if (mark is Mark.Pen) t.PEN else t.BOX)
                    .replace("{color}", mark.color)
                    .replace("{x0}", pct(b[0]).toString())
                    .replace("{x1}", pct(b[2]).toString())
                    .replace("{y0}", pct(b[1]).toString())
                    .replace("{y1}", pct(b[3]).toString())
            }
        }
    }

    data class AttachmentRef(val id: String, val image: Boolean)

    /** The answer text's `Annotations:` paragraph ("" = none). `Image #n` = the
     *  PNG's 1-based place among the answer's images. */
    fun annotationsParagraph(annotations: List<Item>?, attachments: List<AttachmentRef>?): String {
        val t = AnswerText
        val images = attachments.orEmpty().filter { it.image }.map { it.id }
        val blocks = mutableListOf<String>()
        for (annotation in annotations.orEmpty()) {
            val index = images.indexOf(annotation.attachmentId)
            if (index < 0 || annotation.marks.isEmpty()) continue
            val count = if (annotation.marks.size == 1) t.MARK_ONE else t.MARK_MANY.replace("{n}", annotation.marks.size.toString())
            val label = annotation.source.label
            val head = (if (!label.isNullOrEmpty()) t.PICTURE_LABELED else t.PICTURE_UNLABELED)
                .replace("{n}", (index + 1).toString())
                .replace("{source}", annotation.source.attachmentId)
                .replace("{count}", count)
                .replace("{label}", label.orEmpty())
            blocks += (listOf(head) + annotation.marks.map { t.MARK_LINE.replace("{mark}", markText(it)) }).joinToString("\n")
        }
        return if (blocks.isNotEmpty()) (listOf(t.HEADER) + blocks).joinToString("\n") else ""
    }

    // ── the wire ────────────────────────────────────────────────────────────

    private fun num(v: JsonElement?): Double? =
        (v as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.takeIf { it.isFinite() }

    private fun str(v: JsonElement?): String? = (v as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun point(v: JsonElement?): Point? {
        val array = v as? JsonArray ?: return null
        if (array.size != 2) return null
        val x = num(array[0]) ?: return null
        val y = num(array[1]) ?: return null
        return Point(x, y)
    }

    fun readMark(raw: JsonElement?): Mark? {
        val o = raw as? JsonObject ?: return null
        val color = str(o["color"]) ?: return null
        return when (str(o["kind"])) {
            "pen" -> {
                val points = (o["points"] as? JsonArray).orEmpty().mapNotNull(::point)
                if (points.isNotEmpty()) Mark.Pen(color, points) else null
            }
            "arrow", "box" -> {
                val from = point(o["from"]) ?: return null
                val to = point(o["to"]) ?: return null
                if (str(o["kind"]) == "arrow") Mark.Arrow(color, from, to) else Mark.Box(color, from, to)
            }
            "note" -> {
                val at = point(o["at"]) ?: return null
                val n = num(o["n"]) ?: return null
                val text = str(o["text"]) ?: return null
                Mark.Note(color, n.toInt(), at, text)
            }
            else -> null
        }
    }

    /** A stored card's `answerAnnotations`, read tolerantly. */
    fun readAnnotations(value: JsonElement?): List<Item> {
        val array = value as? JsonArray ?: return emptyList()
        return array.mapNotNull { raw ->
            val o = raw as? JsonObject ?: return@mapNotNull null
            val attachmentId = str(o["attachmentId"]) ?: return@mapNotNull null
            val source = o["source"] as? JsonObject ?: return@mapNotNull null
            val sourceId = str(source["attachmentId"]) ?: return@mapNotNull null
            val width = num(o["width"]) ?: return@mapNotNull null
            val height = num(o["height"]) ?: return@mapNotNull null
            Item(
                attachmentId = attachmentId,
                source = Source(sourceId, str(source["label"])),
                width = width,
                height = height,
                marks = (o["marks"] as? JsonArray).orEmpty().mapNotNull(::readMark),
            )
        }
    }

    private fun json(p: Point) = JsonArray(listOf(JsonPrimitive(p.x), JsonPrimitive(p.y)))

    fun markJson(mark: Mark): JsonObject = when (mark) {
        is Mark.Pen -> JsonObject(
            mapOf("kind" to JsonPrimitive("pen"), "color" to JsonPrimitive(mark.color), "points" to JsonArray(mark.points.map(::json))),
        )
        is Mark.Arrow -> JsonObject(
            mapOf("kind" to JsonPrimitive("arrow"), "color" to JsonPrimitive(mark.color), "from" to json(mark.from), "to" to json(mark.to)),
        )
        is Mark.Box -> JsonObject(
            mapOf("kind" to JsonPrimitive("box"), "color" to JsonPrimitive(mark.color), "from" to json(mark.from), "to" to json(mark.to)),
        )
        is Mark.Note -> JsonObject(
            mapOf(
                "kind" to JsonPrimitive("note"),
                "color" to JsonPrimitive(mark.color),
                "n" to JsonPrimitive(mark.n),
                "at" to json(mark.at),
                "text" to JsonPrimitive(mark.text),
            ),
        )
    }

    /** One annotation on the wire (`answer.annotations[]`). */
    fun itemJson(item: Item): JsonObject = JsonObject(
        mapOf(
            "attachmentId" to JsonPrimitive(item.attachmentId),
            "source" to JsonObject(
                mapOf(
                    "attachmentId" to JsonPrimitive(item.source.attachmentId),
                    "label" to (item.source.label?.let(::JsonPrimitive) ?: JsonNull),
                ),
            ),
            "width" to JsonPrimitive(wholeOrDouble(item.width)),
            "height" to JsonPrimitive(wholeOrDouble(item.height)),
            "marks" to JsonArray(item.marks.map(::markJson)),
        ),
    )

    private fun wholeOrDouble(v: Double): Number = if (v == floor(v) && abs(v) < 1e15) v.toLong() else v

    fun itemsJson(items: List<Item>): JsonArray = JsonArray(items.map(::itemJson))
}
