package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * #EXP-2628: an issue's Status, Priority and Estimate as THE genUI Select's
 * props, the Android mirror of `packages/domain-contract/src/issue-property-select.ts`,
 * locked by `fixtures/issue-property-select.json` (`IssuePropertySelectTest`;
 * its `$comment` is the spec). Every host mounts the node in a genUI surface
 * (`ui/components/PropertySelect`) and maps `change {value}` back: status and
 * priority as is, estimate through [estimateChange].
 */
object IssuePropertySelect {
    const val COPY_STATUS = "Status"
    const val COPY_PRIORITY = "Priority"
    const val COPY_ESTIMATE = "Estimate"
    const val COPY_DO_NOTHING = "Do nothing"
    const val NEUTRAL = "#A1A1AA"

    /** Fixture `builtinColors.status`: a builtin row's semantic tone, never its seeded hex. */
    val STATUS_COLORS: Map<String, String> = mapOf(
        "backlog" to "#A1A1AA",
        "in_progress" to "#FACC15",
        "in_review" to "#22C55E",
        "done" to "#3B82F6",
        "cancelled" to "#A1A1AA",
        "duplicate" to "#A1A1AA",
    )

    /** Fixture `priorities` (contract display order) with `builtinColors.priority`. */
    private data class PriorityRow(val value: String, val label: String, val icon: String, val color: String)
    private val PRIORITIES = listOf(
        PriorityRow("urgent", "Urgent", "triangle-alert", "#EF4444"),
        PriorityRow("high", "High", "signal-high", "#F97316"),
        PriorityRow("medium", "Medium", "signal-medium", "#FACC15"),
        PriorityRow("low", "Low", "signal-low", "#3B82F6"),
        PriorityRow("none", "No priority", "minus", "#A1A1AA"),
    )

    /** A resolved team status row as a surface offers it. */
    data class Status(
        val id: String,
        val name: String,
        /** The resolved glyph (registry name). */
        val icon: String,
        /** The row's hex (custom rows paint it). */
        val color: String? = null,
        /** Null = a custom row. */
        val builtinKey: String? = null,
    )

    private fun option(label: String, value: String, icon: String? = null, iconColor: String? = null) = buildJsonObject {
        put("label", label)
        put("value", value)
        if (icon != null) put("icon", icon)
        if (iconColor != null) put("iconColor", iconColor)
    }

    private fun node(name: String, label: String, title: String?, value: String, options: List<JsonObject>) = buildJsonObject {
        put("triggerVariant", "button")
        put("name", name)
        put("label", label)
        put("title", title?.takeIf { it.isNotEmpty() } ?: label)
        put("placeholder", label)
        put("value", value)
        put("options", JsonArray(options))
    }

    /** TS `statusSelectProps`; [none] = the PR automation rows' trailing Do nothing. */
    fun statusProps(statuses: List<Status>, value: String?, none: Boolean = false, title: String? = null): JsonObject {
        val options = statuses.map { status ->
            val tone = status.builtinKey?.let { STATUS_COLORS[it] }
                ?: status.color?.takeIf { it.isNotEmpty() }
                ?: NEUTRAL
            option(status.name, status.id, status.icon, tone)
        }.toMutableList()
        if (none) options += option(COPY_DO_NOTHING, "none", "ban", NEUTRAL)
        return node("status", COPY_STATUS, title, value ?: "", options)
    }

    /** TS `prioritySelectProps`. */
    fun priorityProps(value: String?, title: String? = null): JsonObject =
        node("priority", COPY_PRIORITY, title, value ?: "", PRIORITIES.map { option(it.label, it.value, it.icon, it.color) })

    /** TS `estimateSelectProps`: No estimate, then the scale's ladder (an off-ladder value in order). */
    fun estimateProps(scale: String, value: Int?, title: String? = null): JsonObject {
        val options = listOf(option(NO_ESTIMATE, "none")) +
            estimatePickerValues(value, scale).map { option(estimateLabel(it, scale), it.toString()) }
        return node("estimate", COPY_ESTIMATE, title, value?.toString() ?: "none", options)
    }

    /** TS `estimateSelectChange`: only a whole number >= 0; `none` / empty / anything else = null (cleared). */
    fun estimateChange(value: String): Int? =
        if (Regex("^\\d+$").matches(value)) value.toIntOrNull() else null
}
