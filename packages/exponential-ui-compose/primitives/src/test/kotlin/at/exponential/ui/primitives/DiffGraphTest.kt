package at.exponential.ui.primitives

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

/** #EDE-358: fixtures/diff.json and fixtures/graph.json replay through [Diff] and [Graph]. */
class DiffGraphTest {
    private val sdk: File = File("../../exponential-ui")

    @Suppress("UNCHECKED_CAST")
    private fun Any?.obj(): Map<String, Any?> = this as Map<String, Any?>

    @Suppress("UNCHECKED_CAST")
    private fun Any?.arr(): List<Any?> = this as List<Any?>

    private fun json(path: String): Map<String, Any?> {
        val file = File(sdk, path)
        assumeTrue("$file not in this checkout", file.isFile)
        return MiniJson(file.readText()).parse().obj()
    }

    /** Every number → Double, so ours compare with the parsed fixture's. */
    private fun norm(v: Any?): Any? = when (v) {
        is Number -> v.toDouble()
        is Map<*, *> -> v.entries.associate { it.key to norm(it.value) }
        is List<*> -> v.map(::norm)
        else -> v
    }

    @Test
    fun diff() {
        val f = json("fixtures/diff.json")
        val g = f["geometry"].obj()
        val geo = Diff.GEOMETRY
        assertEquals(
            listOf("headerHeight", "lineHeight", "gutterWidth", "signWidth", "paddingX").map { (g[it] as Number).toDouble() },
            listOf(geo.headerHeight, geo.lineHeight, geo.gutterWidth, geo.signWidth, geo.paddingX),
        )
        val cases = f["cases"].arr().map { it.obj() }
        assertTrue(cases.size > 10)
        for (c in cases) {
            val name = c["name"] as String
            val model = Diff.model(c["patch"])
            val got = mapOf(
                "additions" to model.additions, "deletions" to model.deletions, "binary" to model.binary,
                "rows" to model.rows.map { mapOf("kind" to it.kind, "old" to it.old, "new" to it.new, "text" to it.text, "count" to it.count) },
            )
            assertEquals("$name model", norm(c["model"]), norm(got))
            assertEquals("$name note", c["note"], Diff.note(model, c["status"]))
            val parts = Diff.pathParts(c["pathInput"])
            assertEquals("$name path", c["path"], mapOf("dir" to parts.dir, "base" to parts.base))
            val labels = Diff.countLabels(model)
            assertEquals("$name labels", c["labels"], mapOf("additions" to labels.additions, "deletions" to labels.deletions))
        }
    }

    @Test
    fun diffStatusAndTabs() {
        assertEquals("modified", Diff.statusOf(null))
        assertEquals("modified", Diff.statusOf("moved"))
        assertEquals("renamed", Diff.statusOf("renamed"))
        assertEquals(listOf("A", "D", "M", "R", "C"), Diff.STATUSES.map { Diff.STATUS_LETTER[it] })
        assertEquals("a   b", Diff.expandTabs("a\tb"))
        assertEquals("        x", Diff.expandTabs("\t\tx"))
    }

    @Test
    fun languageForPath() {
        val code = json("catalog/code.json")
        assertEquals(code["extensions"], Diff.CODE_EXTENSIONS)
        assertEquals(code["filenames"], Diff.CODE_FILENAMES)
        val cases = json("fixtures/code-language.json")["cases"].arr().map { it.obj() }
        assertTrue(cases.size > 10)
        for (c in cases) assertEquals("${c["path"]}", c["expected"], Diff.languageForPath(c["path"]))
    }

    private fun layoutJson(l: Graph.Layout): Any? {
        fun p(pt: Graph.Point) = listOf(pt.x, pt.y)
        return norm(
            mapOf(
                "orientation" to l.orientation, "width" to l.width, "height" to l.height,
                "nodes" to l.nodes.map { n ->
                    mapOf(
                        "id" to n.id, "title" to n.title, "identifier" to n.identifier, "icon" to n.icon, "iconColor" to n.iconColor,
                        "ring" to n.ring, "wave" to n.wave, "lane" to n.lane, "x" to n.x, "y" to n.y, "width" to n.width, "height" to n.height,
                    )
                },
                "edges" to l.edges.map { mapOf("from" to it.from, "to" to it.to, "tone" to it.tone, "dashed" to it.dashed, "start" to p(it.start), "c1" to p(it.c1), "c2" to p(it.c2), "end" to p(it.end)) },
            ),
        )
    }

    @Test
    fun graph() {
        val f = json("fixtures/graph.json")
        val g = f["geometry"].obj()
        val geo = Graph.GEOMETRY
        assertEquals(
            listOf("nodeWidth", "compactNodeWidth", "nodeHeight", "waveGap", "laneGap", "inset", "edgeWidth", "ringWidth").map { (g[it] as Number).toDouble() },
            listOf(geo.nodeWidth, geo.compactNodeWidth, geo.nodeHeight, geo.waveGap, geo.laneGap, geo.inset, geo.edgeWidth, geo.ringWidth),
        )
        val cases = f["cases"].arr().map { it.obj() }
        assertTrue(cases.size > 5)
        for (c in cases) {
            val name = c["name"] as String
            assertEquals("$name vertical", norm(c["vertical"]), layoutJson(Graph.layout(c["nodes"], c["edges"], "vertical")))
            assertEquals("$name horizontal", norm(c["horizontal"]), layoutJson(Graph.layout(c["nodes"], c["edges"], "horizontal")))
            assertEquals("$name compact", norm(c["compact"]), layoutJson(Graph.layout(c["nodes"], c["edges"], compact = true)))
        }
    }

    @Test
    fun graphLabel() {
        val l = Graph.layout(listOf(mapOf("id" to "a", "identifier" to "EXP-1", "title" to "Ship"), mapOf("id" to "b")), null)
        assertEquals(listOf("EXP-1 Ship", "b"), l.nodes.map(Graph::label))
    }
}
