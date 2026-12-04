package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import java.time.Instant
import java.time.OffsetDateTime

/**
 * #EXP-2443 (fixtures/waits.json, its `$comment` is the spec): THE "Waiting
 * on" view ×4: the Dock's `watches` strip and its sheet. A port of the TS
 * reference `packages/domain-contract/src/waits.ts` (`WaitsTest` replays
 * every `cases` and `surfaceCases` entry, comparing WHOLE values). Every row
 * is resolved LIVE from the rows the host already syncs; the watch's stored
 * `label` is only the fallback.
 */
object Waits {

    object Copy {
        val SECTIONS = mapOf("sessions" to "Sessions", "pullRequests" to "Pull requests", "issues" to "Issues", "times" to "Times")
        val COUNTS = mapOf(
            "sessions" to ("{n} session" to "{n} sessions"),
            "pullRequests" to ("{n} PR" to "{n} PRs"),
            "issues" to ("{n} issue" to "{n} issues"),
            "times" to ("{n} time" to "{n} times"),
        )
        const val STRIP_NEEDS_ONE = "{name} needs input"
        const val STRIP_NEEDS_MANY = "{n} need input · {name}"
        const val STRIP_WORKING = "{name} working"
        const val NEEDS_INPUT = "Needs input"
        const val WORKING = "Working"
        const val IDLE = "Idle"
        const val ENDED = "Ended"
        const val SESSION = "Session"
        const val PULL_REQUEST = "Pull request"
        val CHECKS = mapOf("pending" to "CI queued", "running" to "CI running", "success" to "CI passed", "failure" to "CI failed")
        val PR = mapOf("open" to "Open", "draft" to "Draft", "merged" to "Merged", "closed" to "Closed")
        const val WAKES_ON_CHECKS = "wakes when it settles"
        const val WAKES_ON_CLOSE = "wakes on merge or close"
        const val WAKES_ON_STATUS = "wakes on {status}"
        const val WAKES_ON_ANY_MOVE = "wakes on any move"
        const val WAKES_IN = "Wakes in {duration}"
        const val DUE = "Due now"
        const val MINUTES = "{n} min"
        const val HOURS = "{n} h"
        const val DAYS = "{n} d"
        const val AGE_NOW = "now"
        val OPEN = mapOf("session" to "Open session", "pr" to "Open pull request", "issue" to "Open issue")
        const val STOP = "Stop waiting"
        const val BULK = "Stop waiting on idle ({n})"
        const val BULK_FOLDED = "Stop idle ({n})"
        const val SHOW_MORE = "Show {n} more"
        const val SEARCH = "Search {n} waits"
        const val NO_MATCH = "No waits match"
        const val STOPPED = "Stopped waiting"
        const val STOP_FAILED = "Couldn't stop waiting"
        const val MORE = "More"
        const val SEARCH_LABEL = "Search"
    }

    /** Icon names (a concept or a lucide name; the genUI host resolves both). */
    object Icons {
        val SESSION = mapOf("needs_input" to "coding-needs-input", "working" to "coding-running", "idle" to "circle-pause", "ended" to "coding-ended")
        const val UNKNOWN_SESSION = "lock"
        const val PULL_REQUEST = "git-pull-request"
        val PR = mapOf("open" to "pr-open", "draft" to "pr-draft", "merged" to "pr-merged", "closed" to "pr-closed")
        val CHECKS = mapOf("pending" to "ci-queued", "running" to "ci-running", "success" to "ci-passed", "failure" to "ci-failed")
        const val ISSUE = "nav-issues"
        const val TIME = "clock"
        const val MENU = "ellipsis"
        const val OPEN = "external-link"
        const val STOP = "bell-off"
        const val NO_MATCH = "search-x"
    }

    object Events {
        const val OPEN = "waits_open"
        const val MENU = "waits_menu"
        const val SEARCH = "waits_search"
        const val MORE = "waits_more"
        const val BULK = "waits_bulk"
        const val TOGGLE = "waits_toggle"
    }

    object Rules {
        const val FOLD_ABOVE = 20
        const val FOLD_ROWS = 5
        const val IDLE_MINUTES = 60
        const val SOON_MINUTES = 60
    }

    /** One `sessions.watching` entry; [kind] = session | pr_checks | pr_closed | issue_status | at. */
    data class Watch(
        val id: String,
        val kind: String,
        val subjectId: String?,
        val label: String,
        val status: String? = null,
        val at: String? = null,
        val createdAt: String? = null,
    )

    /** [title] = THE display title; [identifier] = its first linked issue's; [state] = needs_input | working | idle | ended. */
    data class SessionSubject(val id: String, val title: String, val identifier: String?, val state: String, val since: String?)

    /** [state] = open | draft | merged | closed; [checks] = pending | running | success | failure | null. */
    data class PullRequestSubject(val id: String, val number: Int, val title: String, val state: String, val checks: String?)

    /** [status] = the status's display name; [category] = its anchor (`in_review`). */
    data class IssueSubject(val id: String, val identifier: String, val title: String, val status: String, val category: String)

    data class Input(
        /** `sessions.watching`, oldest first. */
        val watches: List<Watch>,
        val sessions: List<SessionSubject>,
        val pullRequests: List<PullRequestSubject>,
        val issues: List<IssueSubject>,
        /** The sheet's search field (folded only). */
        val query: String? = null,
        /** Sections whose `Show N more` was pressed. */
        val expanded: List<String> = emptyList(),
        /** Epoch ms. */
        val now: Long,
    )

    data class MenuItem(val value: String, val label: String)

    /** [kind] = session | pr | issue. */
    data class Target(val kind: String, val id: String)

    data class Row(
        /** The watch id (`sessions.unwatch`). */
        val id: String,
        val kind: String,
        val icon: String,
        val identifier: String?,
        /** null for a time: the host prints [at] in local time. */
        val title: String?,
        val at: String?,
        val subtitle: String,
        /** How long ago the wait was set (`12m`). */
        val meta: String?,
        val target: Target?,
        val menu: List<MenuItem>,
    )

    data class Bulk(val label: String, val ids: List<String>)

    data class Section(
        /** sessions | pullRequests | issues | times. */
        val kind: String,
        val title: String,
        val count: Int,
        val open: Boolean,
        val rows: List<Row>,
        val more: Int,
        val moreLabel: String?,
        val bulk: Bulk?,
    )

    data class Strip(val caption: String, val title: String, val meta: String?)

    data class View(
        val strip: Strip,
        val total: Int,
        val folded: Boolean,
        val sections: List<Section>,
        /** Not folded: the sheet footer's ghost button. */
        val bulk: Bulk?,
    )

    private const val MIN = 60_000L
    private const val HOUR = 60 * MIN

    /** ISO → epoch ms, else null. */
    fun ms(iso: String?): Long? {
        if (iso.isNullOrEmpty()) return null
        // The synced rows spell Postgres text (`2026-12-04 16:22:34.451+00`), the fixtures ISO.
        return WireTimestamps.parseEpochMs(iso)
            ?: runCatching { Instant.parse(iso).toEpochMilli() }.getOrNull()
            ?: runCatching { OffsetDateTime.parse(iso).toInstant().toEpochMilli() }.getOrNull()
    }

    private fun fill(template: String, values: Map<String, Any>): String =
        Regex("""\{(\w+)\}""").replace(template) { m -> values[m.groupValues[1]]?.toString() ?: "" }

    /** `4 min`, `2 h`, `3 d` (at least 1 min). */
    fun waitDuration(delta: Long): String {
        val d = maxOf(0L, delta)
        if (d < HOUR) return fill(Copy.MINUTES, mapOf("n" to maxOf(1L, d / MIN)))
        if (d < 48 * HOUR) return fill(Copy.HOURS, mapOf("n" to d / HOUR))
        return fill(Copy.DAYS, mapOf("n" to d / (24 * HOUR)))
    }

    /** `now`, `12m`, `2h`, `3d`. */
    fun waitAge(delta: Long): String {
        val d = maxOf(0L, delta)
        if (d < MIN) return Copy.AGE_NOW
        if (d < HOUR) return "${d / MIN}m"
        if (d < 48 * HOUR) return "${d / HOUR}h"
        return "${d / (24 * HOUR)}d"
    }

    private fun plural(n: Int, forms: Pair<String, String>) = fill(if (n == 1) forms.first else forms.second, mapOf("n" to n))

    private val SECTION_OF = mapOf(
        "session" to "sessions",
        "pr_checks" to "pullRequests",
        "pr_closed" to "pullRequests",
        "issue_status" to "issues",
        "at" to "times",
    )
    val SECTIONS = listOf("sessions", "pullRequests", "issues", "times")
    private val STATE_RANK = mapOf("needs_input" to 0, "working" to 1, "idle" to 2, "ended" to 3, "unknown" to 4)

    private class Built(
        val row: Row,
        val section: String,
        val rank: Int,
        val order: Long,
        val state: String?,
        val since: Long?,
        val search: String,
    )

    private fun bareTitle(title: String, identifier: String?): String {
        if (identifier == null) return title
        val prefix = "#$identifier "
        return if (title.startsWith(prefix)) title.substring(prefix.length) else title
    }

    private fun capitalize(text: String): String =
        if (text.isEmpty()) text else text[0].uppercaseChar() + text.substring(1).replace('_', ' ')

    private fun menu(target: Target?): List<MenuItem> {
        val stop = MenuItem("stop", Copy.STOP)
        return if (target != null) listOf(MenuItem("open", Copy.OPEN.getValue(target.kind)), stop) else listOf(stop)
    }

    private fun build(watch: Watch, input: Input): Built {
        val created = ms(watch.createdAt)
        val meta = created?.let { waitAge(input.now - it) }
        // An unknown kind reads as a time (as the TS reference falls through).
        val section = SECTION_OF[watch.kind] ?: "times"
        fun done(
            icon: String,
            identifier: String?,
            title: String?,
            subtitle: String,
            target: Target?,
            rank: Int,
            order: Long,
            at: String? = null,
            state: String? = null,
            since: Long? = null,
        ): Built {
            val row = Row(watch.id, watch.kind, icon, identifier, title, at, subtitle, meta, target, menu(target))
            return Built(row, section, rank, order, state, since, "${identifier ?: ""} ${title ?: ""} ${watch.label}".lowercase())
        }
        val order = created ?: 0L
        when (watch.kind) {
            "session" -> {
                val session = input.sessions.firstOrNull { it.id == watch.subjectId }
                    ?: return done(Icons.UNKNOWN_SESSION, null, watch.label, Copy.SESSION, null, STATE_RANK.getValue("unknown"), order)
                val since = ms(session.since)
                val forHow = if (since == null) "" else " · ${waitDuration(input.now - since)}"
                val subtitle = when (session.state) {
                    "needs_input" -> Copy.NEEDS_INPUT
                    "working" -> "${Copy.WORKING}$forHow"
                    "idle" -> "${Copy.IDLE}$forHow"
                    else -> Copy.ENDED
                }
                return done(
                    Icons.SESSION[session.state] ?: Icons.SESSION.getValue("ended"),
                    session.identifier,
                    bareTitle(session.title, session.identifier),
                    subtitle,
                    Target("session", session.id),
                    STATE_RANK[session.state] ?: STATE_RANK.getValue("unknown"),
                    order,
                    state = session.state,
                    since = since,
                )
            }
            "pr_checks", "pr_closed" -> {
                val pr = input.pullRequests.firstOrNull { it.id == watch.subjectId }
                    ?: return done(Icons.PULL_REQUEST, null, watch.label, Copy.PULL_REQUEST, null, 0, order)
                val target = Target("pr", pr.id)
                val identifier = "#${pr.number}"
                if (pr.state == "merged" || pr.state == "closed") {
                    return done(Icons.PR.getValue(pr.state), identifier, pr.title, Copy.PR.getValue(pr.state), target, 0, order)
                }
                if (watch.kind == "pr_checks") {
                    val checks = pr.checks ?: "pending"
                    return done(
                        Icons.CHECKS[checks] ?: Icons.CHECKS.getValue("pending"), identifier, pr.title,
                        "${Copy.CHECKS[checks] ?: Copy.CHECKS.getValue("pending")} · ${Copy.WAKES_ON_CHECKS}", target, 0, order,
                    )
                }
                val state = if (pr.state in Icons.PR) pr.state else "open"
                return done(Icons.PR.getValue(state), identifier, pr.title, "${Copy.PR.getValue(state)} · ${Copy.WAKES_ON_CLOSE}", target, 0, order)
            }
            "issue_status" -> {
                val issue = input.issues.firstOrNull { it.id == watch.subjectId }
                val wakes = if (!watch.status.isNullOrEmpty()) fill(Copy.WAKES_ON_STATUS, mapOf("status" to capitalize(watch.status))) else Copy.WAKES_ON_ANY_MOVE
                if (issue == null) return done(Icons.ISSUE, null, watch.label, wakes, null, 0, order)
                return done(
                    "status-${issue.category.replace('_', '-')}",
                    issue.identifier,
                    issue.title,
                    "${issue.status} · $wakes",
                    Target("issue", issue.id),
                    0,
                    order,
                )
            }
            else -> {
                val at = ms(watch.at)
                val subtitle = if (at == null || at <= input.now) Copy.DUE else fill(Copy.WAKES_IN, mapOf("duration" to waitDuration(at - input.now)))
                return done(Icons.TIME, null, null, subtitle, null, 0, at ?: 0L, at = watch.at)
            }
        }
    }

    private fun rowName(row: Row) = row.identifier ?: row.title ?: row.subtitle

    private fun rowLine(row: Row) = listOfNotNull(row.identifier, row.title).filter { it.isNotEmpty() }.joinToString(" ").ifEmpty { row.subtitle }

    /** THE view, or null when the session waits on nothing (no strip, the sheet closes). */
    fun waitsView(input: Input): View? {
        if (input.watches.isEmpty()) return null
        val built = input.watches.map { build(it, input) }
        val byKind = LinkedHashMap<String, MutableList<Built>>()
        for (entry in built) byKind.getOrPut(entry.section) { mutableListOf() } += entry
        val comparator = compareBy<Built>({ it.rank }, { it.order }).thenComparator { a, b -> a.row.id.compareTo(b.row.id) }
        for (list in byKind.values) list.sortWith(comparator)

        // The strip (always over every watch, whatever the search).
        fun count(kind: String) = byKind[kind]?.size ?: 0
        val caption = SECTIONS.filter { count(it) > 0 }.joinToString(" · ") { plural(count(it), Copy.COUNTS.getValue(it)) }
        val sessions = byKind["sessions"].orEmpty()
        val needs = sessions.filter { it.state == "needs_input" }
        val soon = byKind["times"].orEmpty().firstOrNull { entry ->
            val at = ms(entry.row.at)
            at != null && at > input.now && at - input.now <= Rules.SOON_MINUTES * MIN
        }
        val working = sessions.firstOrNull { it.state == "working" }
        val first = SECTIONS.flatMap { byKind[it].orEmpty() }.first()
        val title = when {
            needs.size == 1 -> fill(Copy.STRIP_NEEDS_ONE, mapOf("name" to rowName(needs[0].row)))
            needs.size > 1 -> fill(Copy.STRIP_NEEDS_MANY, mapOf("n" to needs.size, "name" to rowName(needs[0].row)))
            soon != null -> soon.row.subtitle
            working != null -> fill(Copy.STRIP_WORKING, mapOf("name" to rowName(working.row)))
            else -> rowLine(first.row)
        }
        val strip = Strip(caption, title, if (built.size > 1) built.size.toString() else null)

        // Idle ≥ rules.idleMinutes: the bulk stop.
        val idle = sessions.filter { it.state == "idle" && it.since != null && input.now - it.since >= Rules.IDLE_MINUTES * MIN }.map { it.row.id }
        val folded = built.size > Rules.FOLD_ABOVE
        val query = if (folded) (input.query ?: "").trim().lowercase() else ""
        val expanded = input.expanded.toSet()
        val sections = mutableListOf<Section>()
        for (kind in SECTIONS) {
            val all = byKind[kind].orEmpty().filter { query.isEmpty() || it.search.contains(query) }
            if (all.isEmpty()) continue
            val limit = if (folded && query.isEmpty() && kind !in expanded) Rules.FOLD_ROWS else all.size
            val more = all.size - minOf(limit, all.size)
            sections += Section(
                kind = kind,
                title = Copy.SECTIONS.getValue(kind),
                count = all.size,
                open = !folded || query.isNotEmpty() || sections.isEmpty() || kind in expanded,
                rows = all.take(limit).map { it.row },
                more = more,
                moreLabel = if (more > 0) fill(Copy.SHOW_MORE, mapOf("n" to more)) else null,
                bulk = if (folded && kind == "sessions" && idle.isNotEmpty()) Bulk(fill(Copy.BULK_FOLDED, mapOf("n" to idle.size)), idle) else null,
            )
        }
        return View(
            strip = strip,
            total = built.size,
            folded = folded,
            sections = sections,
            bulk = if (!folded && idle.isNotEmpty()) Bulk(fill(Copy.BULK, mapOf("n" to idle.size)), idle) else null,
        )
    }

    /** The sheet as ONE genUI surface: [body] + the pinned [footer] (nested nodes). */
    data class Surface(val body: JsonObject, val footer: JsonObject?)

    private fun nodeId(prefix: String, id: String) = "${prefix}_${id.replace(Regex("[^A-Za-z0-9]"), "_")}"

    private fun event(name: String, context: (JsonObjectBuilder.() -> Unit)? = null) = buildJsonObject {
        putJsonObject("event") {
            put("name", name)
            if (context != null) putJsonObject("context", context)
        }
    }

    /**
     * THE sheet as ONE genUI surface every platform paints with its own
     * renderer (body + the pinned footer). [compact] = the floating chat
     * (compact rows, no meta); [times] = a time row's title by watch id (`at`
     * in the viewer's local time); [query] = the search field's text.
     */
    fun waitsSurface(view: View, compact: Boolean, times: Map<String, String>, query: String): Surface {
        fun row(r: Row): JsonObject = buildJsonObject {
            put("id", nodeId("wait", r.id))
            put("component", "Row")
            putJsonObject("props") {
                put("title", r.title ?: times[r.id] ?: r.subtitle)
                put("subtitle", r.subtitle)
                put("icon", r.icon)
                put("chevron", "none")
                put("pressable", r.target != null)
                if (!r.identifier.isNullOrEmpty()) put("identifier", r.identifier)
                if (compact) put("density", "compact") else if (!r.meta.isNullOrEmpty()) put("meta", r.meta)
            }
            if (r.target != null) putJsonObject("on") { put("press", event(Events.OPEN) { put("id", r.id) }) }
            putJsonObject("slots") {
                putJsonObject("trailing") {
                    put("id", nodeId("wait_menu", r.id))
                    put("component", "Menu")
                    putJsonObject("props") {
                        put("label", Copy.MORE)
                        put(
                            "items",
                            JsonArray(
                                r.menu.map { item ->
                                    buildJsonObject {
                                        put("label", item.label)
                                        put("value", item.value)
                                        put("icon", if (item.value == "open") Icons.OPEN else Icons.STOP)
                                    }
                                },
                            ),
                        )
                    }
                    putJsonObject("on") { put("select", event(Events.MENU) { put("id", r.id) }) }
                    put(
                        "children",
                        JsonArray(
                            listOf(
                                buildJsonObject {
                                    put("id", nodeId("wait_more", r.id))
                                    put("component", "Button")
                                    putJsonObject("props") {
                                        put("icon", Icons.MENU)
                                        put("variant", "ghost")
                                        put("size", "icon-xs")
                                        put("label", Copy.MORE)
                                    }
                                },
                            ),
                        ),
                    )
                }
            }
        }
        val children = mutableListOf<JsonElement>()
        if (view.folded) {
            children += buildJsonObject {
                put("id", "waits_search")
                put("component", "Input")
                putJsonObject("props") {
                    put("label", Copy.SEARCH_LABEL)
                    put("name", "waits_search")
                    put("type", "search")
                    put("variant", "box")
                    put("size", "sm")
                    put("placeholder", fill(Copy.SEARCH, mapOf("n" to view.total)))
                    put("value", query)
                }
                putJsonObject("on") { put("change", event(Events.SEARCH)) }
            }
        }
        for (section in view.sections) {
            val rows = section.rows.map(::row).toMutableList<JsonElement>()
            if (section.moreLabel != null) {
                rows += buildJsonObject {
                    put("id", nodeId("waits_show_more", section.kind))
                    put("component", "Row")
                    putJsonObject("props") {
                        put("title", section.moreLabel)
                        put("chevron", "none")
                        put("pressable", true)
                        put("density", "compact")
                    }
                    putJsonObject("on") { put("press", event(Events.MORE) { put("kind", section.kind) }) }
                }
            }
            children += buildJsonObject {
                put("id", nodeId("waits_section", section.kind))
                put("component", "Section")
                putJsonObject("props") {
                    put("title", section.title)
                    put("count", section.count)
                    if (view.folded) {
                        put("collapsible", true)
                        put("open", section.open)
                    }
                    if (section.bulk != null) put("actionLabel", section.bulk.label)
                }
                if (section.bulk != null || view.folded) {
                    putJsonObject("on") {
                        if (section.bulk != null) put("action", event(Events.BULK))
                        if (view.folded) put("change", event(Events.TOGGLE) { put("kind", section.kind) })
                    }
                }
                put("children", JsonArray(rows))
            }
        }
        if (view.sections.isEmpty()) {
            children += buildJsonObject {
                put("id", "waits_empty")
                put("component", "EmptyState")
                putJsonObject("props") {
                    put("icon", Icons.NO_MATCH)
                    put("title", Copy.NO_MATCH)
                    put("size", "list")
                }
            }
        }
        val body = buildJsonObject {
            put("id", "waits")
            put("component", "Stack")
            putJsonObject("props") {
                put("direction", "vertical")
                put("gap", if (compact) "xs" else "sm")
            }
            put("children", JsonArray(children))
        }
        val bulk = view.bulk
        val footer = if (bulk == null) {
            null
        } else {
            buildJsonObject {
                put("id", "waits_footer")
                put("component", "Stack")
                putJsonObject("props") {
                    put("direction", "horizontal")
                    put("justify", "end")
                }
                put(
                    "children",
                    JsonArray(
                        listOf(
                            buildJsonObject {
                                put("id", "waits_bulk")
                                put("component", "Button")
                                putJsonObject("props") {
                                    put("label", bulk.label)
                                    put("icon", Icons.STOP)
                                    put("variant", "ghost")
                                    put("size", "sm")
                                }
                                putJsonObject("on") { put("press", event(Events.BULK)) }
                            },
                        ),
                    ),
                )
            }
        }
        return Surface(body, footer)
    }
}
