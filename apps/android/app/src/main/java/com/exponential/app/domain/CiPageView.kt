package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

/**
 * #EXP-2665 (fixtures/ci-page.json `ciRuns`, pinned by
 * fixtures/ci-page-view.json `runsCases`): THE CI page as ONE genUI tree, "just
 * like in github": ONE Toolbar of pickers (Status, Repository, Branch, Event)
 * over ONE windowed `List` of run rows. No tabs, no Needs you, no merge queue
 * or runners panels. A node-for-node port of web
 * `apps/web/src/lib/ci-page-view.ts` `ciRunsTree` (`CiPageViewTest` replays
 * every case). Every rule is [CiPage]'s (the domain core); this file only lays
 * the page out. The screen adds its own chrome (title, back).
 */
object CiPageView {

    /** Events the tree fires: the pickers carry the control's own `value`
     *  (`all` = none); a row's press carries `run`. */
    object Events {
        const val STATUS = "ci-filter-status"
        const val REPOSITORY = "ci-filter-repo"
        const val BRANCH = "ci-filter-branch"
        const val EVENT = "ci-filter-event"
        const val OPEN_RUN = "ci-open-run"
        /** The run page's What happened rows (ci-run-view.json). */
        const val OPEN_PR = "ci-open-pr"
    }

    /** [repositoryId] = the repo page's one repository (no Repository picker). */
    data class State(
        val filter: CiPage.RunsFilter = CiPage.RunsFilter(),
        val phone: Boolean = true,
        val repositoryId: String? = null,
    )

    /** A picker event ([name], its `value`) applied to [filter]; null = not a
     *  picker event (or an unknown value). `all` = none. */
    fun filterAfter(filter: CiPage.RunsFilter, name: String, value: String?): CiPage.RunsFilter? {
        if (value == null) return null
        val pick = value.takeIf { it != "all" }
        return when (name) {
            Events.STATUS -> if (value in CiPage.RUNS_STATUSES) filter.copy(status = value) else null
            // A branch belongs to its repository: a new repository clears it.
            Events.REPOSITORY -> filter.copy(repositoryId = pick, branch = null)
            Events.BRANCH -> filter.copy(branch = pick)
            Events.EVENT -> if (value in CiPage.KIND_FILTERS) filter.copy(event = value) else null
            else -> null
        }
    }

    private val ids = CiPage.TestIds

    private fun node(
        id: String,
        component: String,
        props: (JsonObjectBuilder.() -> Unit)? = null,
        children: List<JsonElement>? = null,
        extra: JsonObjectBuilder.() -> Unit = {},
    ): JsonObject = buildJsonObject {
        put("id", id)
        put("component", component)
        if (props != null) putJsonObject("props", props)
        extra()
        if (children != null) put("children", JsonArray(children))
    }

    private fun JsonObjectBuilder.on(trigger: String, name: String, context: (JsonObjectBuilder.() -> Unit)? = null) {
        putJsonObject("on") {
            putJsonObject(trigger) {
                putJsonObject("event") {
                    put("name", name)
                    if (context != null) putJsonObject("context", context)
                }
            }
        }
    }

    private fun relative(value: String) = buildJsonObject {
        put("@call", "formatRelativeTime")
        putJsonObject("args") { put("value", value) }
    }

    private fun fill(template: String, params: JsonObjectBuilder.() -> Unit) = buildJsonObject {
        put("@call", "fill")
        putJsonObject("args") {
            put("template", template)
            putJsonObject("params", params)
        }
    }

    private fun option(label: String, value: String) = buildJsonObject { put("label", label); put("value", value) }

    /** One run: the status glyph, the title, `repo · ref · trigger ·
     *  workflow` and `duration · age` trailing; phones `repo · ref · age`
     *  with the duration as the Row's meta. */
    private fun runsRow(row: CiPage.RunsRow, phone: Boolean): JsonObject {
        val id = "${ids.RUNS_ROW}.${row.row.id}"
        val leading = node("$id.glyph", "Icon", { put("name", row.row.glyph.wire); put("tone", row.row.tone); put("size", "sm") })
        val age = relative(row.row.at)
        return if (phone) {
            node(id, "Row", {
                put("title", row.row.title)
                put("subtitle", fill("{detail} · {age}") { put("detail", row.phoneDetail); put("age", age) })
                put("meta", row.meta)
                put("pressable", true)
            }) {
                putJsonObject("slots") { put("leading", leading) }
                on("press", Events.OPEN_RUN) { put("run", row.row.id) }
            }
        } else {
            node(id, "Row", {
                put("title", row.row.title)
                put("subtitle", row.detail)
                put("pressable", true)
            }) {
                putJsonObject("slots") {
                    put("leading", leading)
                    put(
                        "trailing",
                        node("$id.meta", "Text", {
                            put("text", fill("{meta} · {age}") { put("meta", row.meta); put("age", age) })
                            put("variant", "muted")
                        }),
                    )
                }
                on("press", Events.OPEN_RUN) { put("run", row.row.id) }
            }
        }
    }

    /** The pickers: Status, Repository (not on the repo page), Branch, Event. */
    private fun runsFilters(snap: CiPage.RunsSnapshot, state: State): JsonObject {
        fun picker(id: String, label: String, value: String, options: List<JsonObject>, event: String) = node(id, "Select", {
            put("name", id)
            put("label", label)
            put("triggerVariant", "button")
            put("value", value)
            put("options", JsonArray(options))
        }) { on("change", event) }
        val copy = CiPage.Copy.Runs
        val children = mutableListOf<JsonElement>(
            picker(
                ids.STATUS_FILTER, copy.FILTER_LABELS.getValue("status"), state.filter.status,
                CiPage.RUNS_STATUSES.map { option(copy.STATUSES.getValue(it), it) }, Events.STATUS,
            ),
        )
        if (state.repositoryId == null) {
            children += picker(
                ids.REPO_FILTER, copy.FILTER_LABELS.getValue("repository"), state.filter.repositoryId ?: "all",
                snap.repoOptions.map { option(it.label, it.value) }, Events.REPOSITORY,
            )
        }
        children += picker(
            ids.BRANCH_FILTER, copy.FILTER_LABELS.getValue("branch"), state.filter.branch ?: "all",
            snap.branchOptions.map { option(it.label, it.value) }, Events.BRANCH,
        )
        children += picker(
            ids.EVENT_FILTER, copy.FILTER_LABELS.getValue("event"), state.filter.event,
            CiPage.KIND_FILTERS.map { option(copy.EVENTS.getValue(it), it) }, Events.EVENT,
        )
        return node(ids.RUNS_FILTERS, "Toolbar", children = children)
    }

    /** What the tree reads: ONE core call ([index] keeps the rows between recomputes). */
    fun snapshot(input: CiPage.Input, state: State, index: CiPage.Index? = null): CiPage.RunsSnapshot =
        index?.runs(input, state.filter, state.repositoryId) ?: CiPage.runsSnapshot(input, state.filter, state.repositoryId)

    /** THE CI page (and the repo page's CI tab): the pickers over the runs. */
    fun ciRunsTree(input: CiPage.Input, state: State): JsonObject = ciRunsTree(state, snapshot(input, state))

    fun ciRunsTree(state: State, snap: CiPage.RunsSnapshot): JsonObject {
        val f = state.filter
        val narrowed = f.status != "all" || f.branch != null || f.event != "all" || (state.repositoryId == null && f.repositoryId != null)
        val list = if (snap.rows.isEmpty()) {
            node(ids.RUNS_LIST, "EmptyState", {
                put("icon", "nav-ci")
                put("title", if (narrowed) CiPage.Copy.Runs.FILTERED else CiPage.Copy.Runs.EMPTY)
                put("size", "list")
            })
        } else {
            node(ids.RUNS_LIST, "List", { put("divided", true) }, snap.rows.map { runsRow(it, state.phone) })
        }
        return node(
            ids.PAGE, "Stack", { put("direction", "vertical"); put("gap", "md"); put("align", "stretch") },
            listOf(runsFilters(snap, state), list),
        )
    }
}
