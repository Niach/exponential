package com.exponential.app.domain

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/**
 * #EXP-2583 (fixtures/board-flow.json): a board's Flow page as THE genUI tree
 * (Segmented weeks, three StatTiles, one line Chart), painted by
 * `ExponentialSurface`. A line-for-line port of web
 * `apps/web/src/lib/board-flow-view.ts` (`BoardFlowViewTest` replays the
 * fixture's `viewCases`).
 */
object BoardFlowView {
    const val TITLE = "Flow"
    const val EVENT_WEEKS = "flow-weeks"
    const val DEFAULT_WEEKS = 12
    val WEEK_OPTIONS = listOf(4, 12, 26)
    private const val CHART_HEIGHT = 240
    private const val PHONE_LABEL_EVERY = 3
    private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

    /** One week of `boards.flow`. */
    data class Week(val weekStart: String, val created: Int, val closed: Int, val open: Int)

    /** A week's Monday (`yyyy-mm-dd`) as `d MMM`. */
    fun weekLabel(weekStart: String): String {
        val parts = weekStart.split("-")
        val month = parts.getOrNull(1)?.toIntOrNull() ?: 1
        val day = parts.getOrNull(2)?.toIntOrNull() ?: 1
        return "$day ${MONTHS[month - 1]}"
    }

    fun tree(flow: List<Week>, weeks: Int, phone: Boolean): JsonObject = buildJsonObject {
        put("id", "flow")
        put("component", "Stack")
        putJsonObject("props") { put("gap", "md") }
        putJsonArray("children") {
            add(buildJsonObject {
                put("id", "flow-range")
                put("component", "Segmented")
                putJsonObject("props") {
                    putJsonArray("items") {
                        for (n in WEEK_OPTIONS) add(buildJsonObject { put("label", "$n weeks"); put("value", "$n") })
                    }
                    put("value", "$weeks")
                }
                putJsonObject("on") { putJsonObject("change") { putJsonObject("event") { put("name", EVENT_WEEKS) } } }
            })
            add(buildJsonObject {
                put("id", "flow-tiles")
                put("component", "Grid")
                putJsonObject("props") { putJsonObject("columns") { put("base", 3) } }
                putJsonArray("children") {
                    add(tile("flow-created", "Created", flow.sumOf { it.created }))
                    add(tile("flow-closed", "Closed", flow.sumOf { it.closed }))
                    add(tile("flow-open", "Open now", flow.lastOrNull()?.open ?: 0))
                }
            })
            add(buildJsonObject {
                put("id", "flow-chart")
                put("component", "Chart")
                putJsonObject("props") {
                    put("kind", "line")
                    putJsonArray("categories") {
                        flow.forEachIndexed { i, week ->
                            add(JsonPrimitive(if (!phone || (flow.size - 1 - i) % PHONE_LABEL_EVERY == 0) weekLabel(week.weekStart) else ""))
                        }
                    }
                    putJsonArray("series") {
                        add(series("Created", flow.map { it.created }, "primary"))
                        add(series("Closed", flow.map { it.closed }, "success"))
                    }
                    put("showLegend", true)
                    put("height", CHART_HEIGHT)
                }
            })
        }
    }

    private fun tile(id: String, label: String, value: Int) = buildJsonObject {
        put("id", id)
        put("component", "StatTile")
        putJsonObject("props") { put("label", label); put("value", "$value") }
    }

    private fun series(name: String, values: List<Int>, tone: String) = buildJsonObject {
        put("name", name)
        put("values", buildJsonArray { values.forEach { add(JsonPrimitive(it)) } })
        put("tone", tone)
    }
}
