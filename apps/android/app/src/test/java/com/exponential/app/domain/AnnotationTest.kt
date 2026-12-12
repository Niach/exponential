package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2740: fixtures/annotation.json ×4 — every `*Cases` but `issueCases`
 * (the server's, TS only) replays here (TS `annotation.test.ts`, desktop
 * `domain::annotation`, iOS `AnnotationTests`), comparing the WHOLE value
 * (within 0.01 where a case says `approx`); the embedded constants equal
 * the fixture's.
 */
class AnnotationTest {
    private val fixture by lazy { Json.parseToJsonElement(contractFixtureJson("annotation.json")).jsonObject }

    private fun cases(key: String): List<JsonObject> = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun point(v: JsonElement): Annotation.Point = v.jsonArray.let { Annotation.Point(it[0].jsonPrimitive.double, it[1].jsonPrimitive.double) }

    private fun points(v: JsonElement): List<Annotation.Point> = v.jsonArray.map(::point)

    private fun mark(v: JsonElement): Annotation.Mark = Annotation.readMark(v) ?: error("unreadable mark $v")

    private fun marks(v: JsonElement): List<Annotation.Mark> = v.jsonArray.map(::mark)

    /** A wire value with every number as a double (fixture `0` == `0.0`). */
    private fun normal(v: JsonElement): Any? = when (v) {
        is JsonObject -> v.mapValues { normal(it.value) }
        is JsonArray -> v.map(::normal)
        is JsonPrimitive -> if (v.isString) v.content else v.content.toDoubleOrNull() ?: v.content
    }

    @Test
    fun `the embedded constants equal the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        val c = Annotation.Copy
        assertEquals(
            listOf(c.ANNOTATE, c.ADD_TO_ANSWER, c.CANCEL, c.NOTES, c.NOTE_PLACEHOLDER, c.DELETE_NOTE, c.UNDO, c.REDO, c.DISCARD_TITLE, c.DISCARD, c.KEEP, c.FLATTEN_FAILED),
            listOf("annotate", "addToAnswer", "cancel", "notes", "notePlaceholder", "deleteNote", "undo", "redo", "discardTitle", "discard", "keep", "flattenFailed")
                .map { copy.str(it) },
        )
        val tools = copy.getValue("tools").jsonObject
        assertEquals(fixture.getValue("tools").jsonArray.map { it.jsonPrimitive.content }, Annotation.Tool.entries.map { it.wire })
        Annotation.Tool.entries.forEach { assertEquals(tools.str(it.wire), c.TOOLS[it]) }
        val ids = fixture.getValue("testIds").jsonObject
        val t = Annotation.TestIds
        assertEquals(
            mapOf(
                "annotate" to t.ANNOTATE, "toolbar" to t.TOOLBAR, "tool" to t.TOOL, "swatch" to t.SWATCH, "undo" to t.UNDO,
                "redo" to t.REDO, "done" to t.DONE, "cancel" to t.CANCEL, "notes" to t.NOTES, "note" to t.NOTE,
                "badge" to t.BADGE, "closed" to t.CLOSED,
            ),
            ids.mapValues { it.value.jsonPrimitive.content },
        )
        assertEquals(
            fixture.getValue("swatches").jsonArray.map { s -> s.jsonObject.let { Annotation.Swatch(it.str("name")!!, it.str("hex")!!, it.str("on")!!) } },
            Annotation.SWATCHES,
        )
        val l = fixture.getValue("limits").jsonObject
        val L = Annotation.Limits
        assertEquals(
            listOf(L.MAX_ANNOTATIONS, L.MAX_MARKS, L.MAX_POINTS, L.MAX_NOTE_CHARS, L.MAX_LONG_SIDE, L.DECIMALS).map { it.toDouble() } +
                listOf(L.MAX_LABEL_FRACTION, L.SIMPLIFY_TOLERANCE, L.MIN_EXTENT),
            listOf("maxAnnotations", "maxMarks", "maxPoints", "maxNoteChars", "maxLongSide", "decimals", "maxLabelFraction", "simplifyTolerance", "minExtent")
                .map { l.getValue(it).jsonPrimitive.double },
        )
        val g = fixture.getValue("geometry").jsonObject
        val G = Annotation.Geometry
        assertEquals(
            listOf(
                G.STROKE_FRACTION, G.MIN_STROKE.toDouble(), G.HEAD_FRACTION, G.HEAD_STROKES.toDouble(), G.HEAD_ANGLE, G.PIN_FRACTION,
                G.MIN_PIN.toDouble(), G.PIN_RING.toDouble(), G.FONT_SCALE, G.LABEL_PAD_FRACTION, G.LABEL_GAP_FRACTION, G.LABEL_RADIUS_FRACTION,
            ),
            listOf(
                "strokeFraction", "minStroke", "headFraction", "headStrokes", "headAngle", "pinFraction", "minPin", "pinRing",
                "fontScale", "labelPadFraction", "labelGapFraction", "labelRadiusFraction",
            ).map { g.getValue(it).jsonPrimitive.double },
        )
        val layout = fixture.getValue("layout").jsonObject
        val bar = layout.getValue("toolbar").jsonObject
        val Y = Annotation.Layout
        assertEquals(
            listOf(Y.TOOLBAR_BUTTON, Y.TOOLBAR_GAP, Y.TOOLBAR_PADDING, Y.TOOLBAR_RADIUS, Y.TOOLBAR_SWATCH, Y.TOOLBAR_SWATCH_RING, Y.TOOLBAR_BOTTOM),
            listOf("button", "gap", "padding", "radius", "swatch", "swatchRing", "bottom").map { bar.getValue(it).jsonPrimitive.int },
        )
        assertEquals(
            listOf(Y.NOTES_WIDTH, Y.NOTES_MIN_WIDTH, Y.BADGE, Y.CLOSED_THUMB),
            listOf("notesWidth", "notesMinWidth", "badge", "closedThumb").map { layout.getValue(it).jsonPrimitive.int },
        )
        val a = fixture.getValue("answerText").jsonObject
        val A = Annotation.AnswerText
        assertEquals(
            listOf(A.HEADER, A.PICTURE_LABELED, A.PICTURE_UNLABELED, A.MARK_ONE, A.MARK_MANY, A.MARK_LINE, A.NOTE, A.PEN, A.BOX, A.ARROW),
            listOf("header", "pictureLabeled", "pictureUnlabeled", "markOne", "markMany", "markLine", "note", "pen", "box", "arrow").map { a.str(it) },
        )
    }

    @Test
    fun `the icons name the generated concepts`() {
        val icons = fixture.getValue("icons").jsonObject.mapValues { it.value.jsonPrimitive.content }
        assertEquals(
            mapOf(
                "annotate" to "annotate", "pen" to "annotate-pen", "arrow" to "annotate-arrow", "box" to "annotate-box",
                "note" to "annotate-note", "undo" to "ui-undo", "redo" to "ui-redo",
            ),
            icons,
        )
    }

    @Test
    fun `quantizeCases`() {
        for (c in cases("quantizeCases")) {
            assertEquals(c.toString(), c.getValue("expected").jsonPrimitive.double, Annotation.quantize(c.getValue("value").jsonPrimitive.double), 0.0)
        }
    }

    @Test
    fun `simplifyCases`() {
        for (c in cases("simplifyCases")) {
            val got = Annotation.simplifyPoints(points(c.getValue("points")), c.getValue("tolerance").jsonPrimitive.double, c.getValue("max").jsonPrimitive.int)
            assertEquals(c.str("name"), points(c.getValue("expected")), got)
        }
    }

    @Test
    fun `degenerateCases`() {
        for (c in cases("degenerateCases")) {
            assertEquals(c.toString(), c.getValue("expected").jsonPrimitive.boolean, Annotation.isDegenerate(mark(c.getValue("mark"))))
        }
    }

    @Test
    fun `geometryCases`() {
        for (c in cases("geometryCases")) {
            val e = c.getValue("expected").jsonObject
            val expected = Annotation.Sizes(
                stroke = e.getValue("stroke").jsonPrimitive.int,
                head = e.getValue("head").jsonPrimitive.int,
                pin = e.getValue("pin").jsonPrimitive.int,
                font = e.getValue("font").jsonPrimitive.int,
                labelPad = e.getValue("labelPad").jsonPrimitive.int,
                labelGap = e.getValue("labelGap").jsonPrimitive.int,
                labelRadius = e.getValue("labelRadius").jsonPrimitive.int,
            )
            assertEquals(c.toString(), expected, Annotation.geometry(c.getValue("width").jsonPrimitive.double, c.getValue("height").jsonPrimitive.double))
            assertEquals(e.keys.size, 7)
        }
    }

    @Test
    fun `flattenSizeCases`() {
        for (c in cases("flattenSizeCases")) {
            val e = c.getValue("expected").jsonArray.map { it.jsonPrimitive.int }
            val got = Annotation.flattenSize(c.getValue("width").jsonPrimitive.double, c.getValue("height").jsonPrimitive.double)
            assertEquals(c.toString(), e, listOf(got.first, got.second))
        }
    }

    @Test
    fun `arrowHeadCases`() {
        for (c in cases("arrowHeadCases")) {
            val (a, b) = Annotation.arrowHead(point(c.getValue("from")), point(c.getValue("to")), c.getValue("head").jsonPrimitive.double)
            val e = points(c.getValue("expected"))
            listOf(a to e[0], b to e[1]).forEach { (got, want) ->
                assertEquals(c.str("name"), want.x, got.x, 0.01)
                assertEquals(c.str("name"), want.y, got.y, 0.01)
            }
        }
    }

    @Test
    fun `labelRectCases`() {
        for (c in cases("labelRectCases")) {
            val text = c.getValue("text").jsonArray.map { it.jsonPrimitive.double }
            val picture = c.getValue("picture").jsonArray.map { it.jsonPrimitive.double }
            val g = c.getValue("geometry").jsonObject
            val got = Annotation.labelRect(
                point(c.getValue("pin")), text[0], text[1], picture[0], picture[1],
                g.getValue("pin").jsonPrimitive.double, g.getValue("labelPad").jsonPrimitive.double, g.getValue("labelGap").jsonPrimitive.double,
            )
            val e = c.getValue("expected").jsonObject
            assertEquals(
                c.str("name"),
                Annotation.Rect(e.getValue("x").jsonPrimitive.double, e.getValue("y").jsonPrimitive.double, e.getValue("width").jsonPrimitive.double, e.getValue("height").jsonPrimitive.double),
                got,
            )
        }
    }

    @Test
    fun `noteCases`() {
        val ops = mutableSetOf<String>()
        for (c in cases("noteCases")) {
            val m = marks(c.getValue("marks"))
            val name = c.str("name")
            when (c.str("op").also { ops += it.orEmpty() }) {
                "next" -> assertEquals(name, c.getValue("expected").jsonPrimitive.int, Annotation.nextNote(m))
                "remove" -> assertEquals(name, marks(c.getValue("expected")), Annotation.removeNote(m, c.getValue("n").jsonPrimitive.int))
                "at" -> {
                    val picture = c.getValue("picture").jsonArray.map { it.jsonPrimitive.double }
                    val expected = (c["expected"] as? JsonPrimitive)?.takeIf { it.content != "null" }?.int
                    assertEquals(name, expected, Annotation.noteAt(m, point(c.getValue("point")), picture[0], picture[1], c.getValue("radius").jsonPrimitive.double))
                }
                else -> {
                    val got = Annotation.finalMarks(m)
                    assertEquals(name, marks(c.getValue("expected")), got)
                    assertEquals(name, normal(c.getValue("expected")), normal(JsonArray(got.map(Annotation::markJson))))
                }
            }
        }
        assertTrue(ops.containsAll(listOf("next", "remove", "at")))
    }

    @Test
    fun `markTextCases`() {
        for (c in cases("markTextCases")) assertEquals(c.str("expected"), Annotation.markText(mark(c.getValue("mark"))))
    }

    @Test
    fun `paragraphCases`() {
        for (c in cases("paragraphCases")) {
            val attachments = (c["attachments"] as? JsonArray).orEmpty().map {
                val o = it.jsonObject
                Annotation.AttachmentRef(o.str("id")!!, o.getValue("image").jsonPrimitive.boolean)
            }
            val got = Annotation.annotationsParagraph(Annotation.readAnnotations(c["annotations"]), attachments)
            assertEquals(c.str("name"), c.str("expected"), got)
        }
    }

    @Test
    fun `readCases`() {
        for (c in cases("readCases")) {
            val got = Annotation.readAnnotations(c["value"])
            assertEquals(c.str("name"), normal(c.getValue("expected")), normal(Annotation.itemsJson(got)))
        }
    }

    @Test
    fun `the specimen reads whole`() {
        val specimen = fixture.getValue("specimen").jsonObject
        assertEquals(5, marks(specimen.getValue("marks")).size)
    }
}
