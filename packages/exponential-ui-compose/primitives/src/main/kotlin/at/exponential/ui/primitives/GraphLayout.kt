package at.exponential.ui.primitives

import kotlin.math.abs
import kotlin.math.floor

/**
 * #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §2): the
 * Graph layout, the SDK's src/graph.ts (eui-core `graph.rs`, Swift
 * `GraphLayout.swift`); `DiffGraphTest` replays fixtures/graph.json through
 * it. The app's wave graph: every node arrives with its `wave` and `lane`,
 * so nothing here decides an order; nodes become boxes, edges cubics.
 */
object Graph {
    /** style.json `graph` (px). */
    data class Geometry(
        val nodeWidth: Double = 176.0,
        val compactNodeWidth: Double = 112.0,
        val nodeHeight: Double = 28.0,
        val waveGap: Double = 24.0,
        val laneGap: Double = 12.0,
        val inset: Double = 4.0,
        val edgeWidth: Double = 1.25,
        val ringWidth: Double = 1.0,
    )

    val GEOMETRY = Geometry()

    val TONES = listOf("neutral", "primary", "success", "warning", "danger", "info")

    data class Node(
        val id: String,
        val title: String,
        val identifier: String?,
        val icon: String?,
        val iconColor: String?,
        /** `primary` | `destructive` | null. */
        val ring: String?,
        val wave: Int,
        val lane: Int,
        val x: Double,
        val y: Double,
        val width: Double,
        val height: Double,
    )

    data class Point(val x: Double, val y: Double)

    data class Edge(val from: String, val to: String, val tone: String, val dashed: Boolean, val start: Point, val c1: Point, val c2: Point, val end: Point)

    data class Layout(
        /** `vertical` | `horizontal`. */
        val orientation: String,
        val width: Double,
        val height: Double,
        val nodes: List<Node>,
        val edges: List<Edge>,
    )

    private fun str(v: Any?): String? = (v as? String)?.takeIf { it.isNotEmpty() }

    /** A wave or lane: a finite number floored, below 0 = 0; anything else = 0. */
    private fun slot(v: Any?): Int {
        val d = (v as? Number)?.toDouble() ?: return 0
        if (!d.isFinite()) return 0
        return maxOf(0.0, floor(d)).let { if (it >= Int.MAX_VALUE) Int.MAX_VALUE else it.toInt() }
    }

    fun orientationOf(value: Any?): String = if (value == "horizontal") "horizontal" else "vertical"

    /**
     * Nodes and edges → boxes and cubics. Dropped: a node without a non-empty
     * string `id` or with a repeated one; an edge naming an unknown node, a
     * self edge, a repeated (from, to). Order = input order. `vertical`:
     * waves are rows, lanes columns; `horizontal` transposes. The box = the
     * furthest node + inset; no nodes = 0 × 0. Edges: bottom-middle →
     * top-middle (vertical) or right-middle → left-middle, bend = the gap / 2
     * forward, else max(waveGap / 2, |d| / 2).
     */
    fun layout(nodes: Any?, edges: Any?, orientation: Any? = null, compact: Boolean = false, g: Geometry = GEOMETRY): Layout {
        val orient = orientationOf(orientation)
        val vertical = orient == "vertical"
        val w = if (compact) g.compactNodeWidth else g.nodeWidth
        val h = g.nodeHeight
        val out = ArrayList<Node>()
        val seen = HashSet<String>()
        for (raw in nodes as? List<*> ?: emptyList<Any?>()) {
            val n = raw as? Map<*, *> ?: continue
            val id = str(n["id"]) ?: continue
            if (!seen.add(id)) continue
            val wave = slot(n["wave"])
            val lane = slot(n["lane"])
            val col = if (vertical) lane else wave
            val row = if (vertical) wave else lane
            val colGap = if (vertical) g.laneGap else g.waveGap
            val rowGap = if (vertical) g.waveGap else g.laneGap
            val ring = n["ring"].takeIf { it == "primary" || it == "destructive" } as String?
            out.add(
                Node(
                    id, str(n["title"]) ?: id, str(n["identifier"]), str(n["icon"]), str(n["iconColor"]), ring, wave, lane,
                    g.inset + col * (w + colGap), g.inset + row * (h + rowGap), w, h,
                ),
            )
        }
        var width = 0.0
        var height = 0.0
        for (n in out) {
            width = maxOf(width, n.x + n.width + g.inset)
            height = maxOf(height, n.y + n.height + g.inset)
        }
        val byId = out.associateBy { it.id }
        val pairs = HashSet<Pair<String, String>>()
        val outEdges = ArrayList<Edge>()
        for (raw in edges as? List<*> ?: emptyList<Any?>()) {
            val e = raw as? Map<*, *> ?: continue
            val from = str(e["from"]) ?: continue
            val to = str(e["to"]) ?: continue
            if (from == to) continue
            val a = byId[from] ?: continue
            val b = byId[to] ?: continue
            if (!pairs.add(from to to)) continue
            val tone = (e["tone"] as? String)?.takeIf { it in TONES } ?: "neutral"
            val start: Point
            val end: Point
            val c1: Point
            val c2: Point
            if (vertical) {
                start = Point(a.x + a.width / 2, a.y + a.height)
                end = Point(b.x + b.width / 2, b.y)
                val dy = end.y - start.y
                val bend = if (dy > 0) dy / 2 else maxOf(g.waveGap / 2, abs(dy) / 2)
                c1 = Point(start.x, start.y + bend)
                c2 = Point(end.x, end.y - bend)
            } else {
                start = Point(a.x + a.width, a.y + a.height / 2)
                end = Point(b.x, b.y + b.height / 2)
                val dx = end.x - start.x
                val bend = if (dx > 0) dx / 2 else maxOf(g.waveGap / 2, abs(dx) / 2)
                c1 = Point(start.x + bend, start.y)
                c2 = Point(end.x - bend, end.y)
            }
            outEdges.add(Edge(from, to, tone, e["dashed"] == true, start, c1, c2, end))
        }
        return Layout(orient, width, height, out, outEdges)
    }

    /** A node's accessible name: `identifier title`, the title alone without one. */
    fun label(n: Node): String = n.identifier?.let { "$it ${n.title}" } ?: n.title
}
