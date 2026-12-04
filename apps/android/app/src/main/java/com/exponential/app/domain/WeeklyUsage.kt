package com.exponential.app.domain

import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlinx.serialization.Serializable

/**
 * #EXP-2370 (for #EXP-2288): THE weekly limit bar of the Exponential AI
 * account, inside the composer's usage overlay ([SessionUsageSheet]) and the
 * inline Alert over the composer once the week is used up. Pure and locked by
 * `fixtures/weekly-usage.json` (its `$comment` holds the rules); a port of TS
 * `weeklyUsageView` (packages/domain-contract/src/weekly-usage.ts), replayed
 * by `WeeklyUsageTest`.
 */
object WeeklyUsage {
    const val TITLE = "Weekly limit"
    const val ALERT_TITLE = "Weekly limit reached"
    const val UPGRADE = "Upgrade to M"
    const val OWN_ACCOUNT = "Use own account"
    const val RESETS = "Resets {day} {time}"
    const val UPGRADE_URL = "https://exponential.at/pricing"

    object TestIds {
        const val SECTION = "weekly-usage"
        const val BAR = "weekly-usage-bar"
        const val ROW = "weekly-usage-row"
        const val ALERT = "weekly-limit-alert"
    }

    val TONES = listOf("blue", "violet", "teal", "orange", "pink", "yellow", "green")
    const val WARNING_AT = 75
    const val DANGER_AT = 95

    const val ACTION_UPGRADE = "upgrade"
    const val ACTION_OWN_ACCOUNT = "ownAccount"

    private const val WEEK_MS = 7L * 24 * 60 * 60 * 1000
    private val WEEKDAYS = listOf("Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat")
    private val ISO_MILLIS = DateTimeFormatter.ofPattern("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'").withZone(ZoneOffset.UTC)

    /** `Date.parse`: null when the string is not an ISO instant. */
    fun parseMs(iso: String): Long? =
        runCatching { OffsetDateTime.parse(iso).toInstant().toEpochMilli() }.getOrNull()
            ?: runCatching { Instant.parse(iso).toEpochMilli() }.getOrNull()

    /** The window holding [nowMs]: the 7-day step from [periodStartMs] (floor,
     *  so a now before the anchor lands in the week before it). */
    fun weeklyWindow(periodStartMs: Long, nowMs: Long): LongRange {
        val k = Math.floorDiv(nowMs - periodStartMs, WEEK_MS)
        val start = periodStartMs + k * WEEK_MS
        return start..(start + WEEK_MS)
    }

    /** `Resets Mon 09:00` in the viewer's local time. */
    fun resetsLine(resetsAtMs: Long, utcOffsetMinutes: Int): String {
        val local = Instant.ofEpochMilli(resetsAtMs + utcOffsetMinutes * 60_000L).atOffset(ZoneOffset.UTC)
        // java.time: Monday = 1 … Sunday = 7; the copy's list starts on Sunday.
        val day = WEEKDAYS[local.dayOfWeek.value % 7]
        val time = "${local.hour.toString().padStart(2, '0')}:${local.minute.toString().padStart(2, '0')}"
        return RESETS.replace("{day}", day).replace("{time}", time)
    }

    fun severity(percent: Int): String = when {
        percent >= DANGER_AT -> "danger"
        percent >= WARNING_AT -> "warning"
        else -> "normal"
    }

    /** Largest remainder: integer shares summing to exactly 100 (ties to the
     *  earlier entry). */
    private fun largestRemainder(values: List<Double>): List<Int> {
        val total = values.sum()
        if (total <= 0) return values.map { 0 }
        val raw = values.map { it * 100 / total }
        val floors = raw.map { Math.floor(it).toInt() }.toMutableList()
        var left = 100 - floors.sum()
        val order = raw.indices.sortedWith(
            compareByDescending<Int> { raw[it] - Math.floor(raw[it]) }.thenBy { it },
        )
        for (index in order) {
            if (left <= 0) break
            floors[index] += 1
            left -= 1
        }
        return floors
    }

    /** JS `Math.round(x * 100) / 100` (half up). */
    private fun round2(value: Double): Double = Math.floor(value * 100 + 0.5) / 100

    /** THE view: null = nothing to draw (no feed, no figures, no limit). */
    fun view(input: Input): View? {
        val feed = input.feed ?: return null
        val usage = feed.usage ?: return null
        val limit = usage.limit
        if (!limit.isFinite() || limit <= 0) return null
        val anchor = parseMs(feed.periodStart) ?: return null
        val window = weeklyWindow(anchor, input.nowMs)
        // Figures counted in an older window belong to a week that is over.
        val current = (parseMs(usage.windowStart) ?: Long.MIN_VALUE) >= window.first
        val models = (if (current) usage.models else emptyList())
            .filter { it.used.isFinite() && it.used > 0 }
            .sortedWith(compareByDescending<ModelUse> { it.used }.thenBy { it.id })
        val used = models.sumOf { it.used }
        val blocked = used >= limit
        val percent = when {
            blocked -> 100
            used <= 0 -> 0
            else -> Math.floor(used * 100 / limit).toInt().coerceIn(1, 99)
        }
        fun toneAt(index: Int) = TONES.getOrNull(index) ?: "neutral"
        var room = 100.0
        val bar = models.mapIndexed { index, model ->
            val width = minOf(room, round2(model.used * 100 / limit))
            room = round2(room - width)
            Slice(key = model.id, tone = toneAt(index), percent = width)
        }
        val shares = largestRemainder(models.map { it.used })
        val rows = models.mapIndexed { index, model ->
            Row(key = model.id, label = model.label, tone = toneAt(index), share = "${shares[index]}%")
        }
        val resets = resetsLine(window.last, input.utcOffsetMinutes)
        val walled = blocked && feed.gateway
        val small = feed.tier == "s"
        val alert = if (walled) {
            Alert(
                title = ALERT_TITLE,
                detail = if (small) null else resets,
                actions = buildList {
                    if (small) add(Action(ACTION_UPGRADE, UPGRADE))
                    add(Action(ACTION_OWN_ACCOUNT, OWN_ACCOUNT))
                },
            )
        } else {
            null
        }
        return View(
            title = TITLE,
            percent = percent,
            headline = "$percent%",
            severity = severity(percent),
            bar = bar,
            rows = rows,
            resetsAt = ISO_MILLIS.format(Instant.ofEpochMilli(window.last)),
            resets = resets,
            blocked = blocked,
            alert = alert,
            sendDisabled = walled,
        )
    }

    // ── The feed (`billing.weeklyUsage {sessionId}`; null = nothing) ──

    @Serializable
    data class ModelUse(val id: String, val label: String = "", val used: Double = 0.0)

    @Serializable
    data class Usage(val windowStart: String, val limit: Double, val models: List<ModelUse> = emptyList())

    @Serializable
    data class Feed(
        val tier: String? = null,
        val gateway: Boolean = false,
        val periodStart: String,
        val usage: Usage? = null,
    )

    data class Input(val nowMs: Long, val utcOffsetMinutes: Int, val feed: Feed?)

    // ── The view ──

    data class Slice(val key: String, val tone: String, val percent: Double)

    data class Row(val key: String, val label: String, val tone: String, val share: String)

    data class Action(val id: String, val label: String)

    data class Alert(val title: String, val detail: String?, val actions: List<Action>)

    data class View(
        val title: String,
        val percent: Int,
        val headline: String,
        val severity: String,
        val bar: List<Slice>,
        val rows: List<Row>,
        val resetsAt: String,
        val resets: String,
        val blocked: Boolean,
        val alert: Alert?,
        val sendDisabled: Boolean,
    )
}
