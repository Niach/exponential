package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

/**
 * #EXP-2172 (fixtures/ci-page.json, pinned by fixtures/ci-page-view.json):
 * THE CI page as ONE genUI tree, a node-for-node port of web
 * `apps/web/src/lib/ci-page-view.ts` (`CiPageViewTest` replays every case).
 * #EXP-2247: three tabs, Overview (Needs you, Running now, one filter bar,
 * the finished runs by day) · Merge queue (a Section per busy repository,
 * the quiet ones folded) · Runners.
 * Every rule is [CiPage]'s; this file only lays the page out. The screen
 * adds its own chrome (title, back) and the tab switcher around the tree.
 */
object CiPageView {

    /** Events the tree fires. Context keys: `run`, `job`, `pr`, `device`,
     *  `url`; the pickers, tabs and menus carry the control's own `value`. */
    object Events {
        const val TAB = "ci-tab"
        /** #EXP-2247: the Kind picker (`value` = all | pull_request | train | release | branch). */
        const val KIND = "ci-filter-kind"
        const val STATUS = "ci-filter-status"
        const val REPOSITORY = "ci-filter-repo"
        const val SOURCE = "ci-filter-source"
        const val OPEN_RUN = "ci-open-run"
        const val OPEN_JOB = "ci-open-job"
        const val OPEN_URL = "ci-open-url"
        const val OPEN_PR = "ci-open-pr"
        const val OPEN_RUNNER = "ci-open-runner"
        const val RUNNERS = "ci-open-runners"
        /** The Up next ⋯ menu: `value` = merge-now | hold, context `pr`. */
        const val QUEUE_MENU = "ci-queue-menu"
        const val RESUME = "ci-resume"
    }

    /** [kind] (#EXP-2247): the overview's Kind picker. */
    data class State(
        val tab: String = "overview",
        val filter: CiPage.RunFilter = CiPage.RunFilter(),
        val kind: String = "all",
        val phone: Boolean = true,
    )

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

    private fun event(name: String, context: (JsonObjectBuilder.() -> Unit)? = null) = buildJsonObject {
        putJsonObject("event") {
            put("name", name)
            if (context != null) putJsonObject("context", context)
        }
    }

    private fun JsonObjectBuilder.on(trigger: String, name: String, context: (JsonObjectBuilder.() -> Unit)? = null) {
        val action = event(name, context)
        putJsonObject("on") { put(trigger, action) }
    }

    private fun vstack(id: String, children: List<JsonElement>, gap: String = "md") =
        node(id, "Stack", { put("direction", "vertical"); put("gap", gap); put("align", "stretch") }, children)

    private fun hstack(id: String, children: List<JsonElement>) =
        node(id, "Stack", { put("direction", "horizontal"); put("gap", "sm"); put("align", "center") }, children)

    private fun relative(value: String) = buildJsonObject {
        put("@call", "formatRelativeTime")
        putJsonObject("args") { put("value", value) }
    }

    private fun option(label: String, value: String) = buildJsonObject { put("label", label); put("value", value) }

    private fun icon(id: String, name: String, tone: String) = node(id, "Icon", { put("name", name); put("tone", tone); put("size", "sm") })

    /** The filter bar (#EXP-2169 "one look"): ONE Toolbar of `Select{button}`
     *  pickers. #EXP-2247: Kind, status (Any status, Failed, Mine: the live
     *  runs are Running now) and, wide, repository; wide adds the runner Chip. */
    private fun filters(snap: CiPage.Snapshot, state: State): JsonObject {
        fun picker(id: String, label: String, value: String, options: List<JsonObject>, event: String) = node(id, "Select", {
            put("name", id)
            put("label", label)
            put("triggerVariant", "button")
            put("value", value)
            put("options", JsonArray(options))
        }) { on("change", event) }
        val labels = CiPage.Copy.FILTER_LABELS
        val kind = picker(
            ids.KIND_FILTER, labels.getValue("kind"), state.kind,
            CiPage.KIND_FILTERS.map { option(CiPage.Copy.KIND_FILTERS.getValue(it), it) }, Events.KIND,
        )
        val status = picker(
            ids.STATUS_FILTER, labels.getValue("status"), state.filter.status,
            listOf("all", "failed", "mine").map { option(CiPage.Copy.FILTERS.getValue(it), it) }, Events.STATUS,
        )
        val repository = picker(
            ids.REPO_FILTER, labels.getValue("repository"), state.filter.repositoryId ?: "all",
            snap.repoOptions.map { option(it.label, it.value) }, Events.REPOSITORY,
        )
        val chip = if (state.phone) null else snap.runnerChip
        val runners = chip?.let {
            node(ids.RUNNER_CHIP, "Chip", {
                put("label", it.label)
                put("dot", if (it.online) "\$color.success" else "\$color.mutedForeground")
                put("pressable", true)
            }) { on("press", Events.RUNNERS) }
        }
        return node(ids.FILTERS, "Toolbar", children = if (state.phone) listOf(kind, status) else listOf(kind, status, repository)) {
            if (runners != null) putJsonObject("slots") { put("trailing", runners) }
        }
    }

    private fun JsonObjectBuilder.openRun(run: String) = on("press", Events.OPEN_RUN) { put("run", run) }
    private fun JsonObjectBuilder.openPr(pr: String) = on("press", Events.OPEN_PR) { put("pr", pr) }

    private fun fill(template: String, params: JsonObjectBuilder.() -> Unit) = buildJsonObject {
        put("@call", "fill")
        putJsonObject("args") {
            put("template", template)
            putJsonObject("params", params)
        }
    }

    private fun trailing(id: String, nodes: List<JsonObject>): JsonObject? = when (nodes.size) {
        0 -> null
        1 -> nodes[0]
        else -> hstack("$id.trailing", nodes)
    }

    /** #EXP-2247: one finished run's row: title, `#n · repo · kind ·
     *  workflow` and, wide, `duration · age` trailing; phones fold the
     *  duration into the subtitle and draw no trailing text. */
    private fun runRow(row: CiPage.RunListRow, phone: Boolean): JsonObject {
        val id = "${ids.RUN_ROW}.${row.id}"
        val leading = icon("$id.glyph", row.glyph.wire, row.tone)
        if (phone) {
            return node(id, "Row", { put("title", row.title); put("subtitle", row.phoneSubtitle); put("pressable", true) }) {
                putJsonObject("slots") { put("leading", leading) }
                openRun(row.id)
            }
        }
        val duration = row.duration
        val meta = if (duration != null) {
            fill("{duration} · {age}") { put("duration", duration); put("age", relative(row.at)) }
        } else {
            fill("{queued} · {age}") { put("queued", CiPage.Copy.WAITING_FOR_RUNNER); put("age", relative(row.at)) }
        }
        return node(id, "Row", { put("title", row.title); put("subtitle", row.subtitle); put("pressable", true) }) {
            putJsonObject("slots") {
                put("leading", leading)
                put("trailing", node("$id.meta", "Text", { put("text", meta); put("variant", "muted") }))
            }
            openRun(row.id)
        }
    }

    /** The finished runs as day Sections, or the EmptyState. */
    private fun runSections(id: String, snap: CiPage.Snapshot, phone: Boolean, empty: String): JsonObject {
        val groups = snap.runGroups
        if (groups.isEmpty()) return node(id, "EmptyState", { put("icon", "nav-ci"); put("title", empty); put("size", "list") })
        return vstack(
            id,
            groups.map { group ->
                node("$id.${group.id}", "Section", { put("title", group.title); put("count", group.rows.size) }, group.rows.map { runRow(it, phone) })
            },
        )
    }

    private fun filtered(state: State) = state.filter.status != "all" || state.filter.repositoryId != null || state.kind != "all"

    /** A row's action button: Open log (our job, else the forge's page) or
     *  Resume; phones draw Open log as its icon alone. */
    private fun actionButton(id: String, action: String?, runId: String?, jobId: String?, url: String?, pullRequestId: String?, phone: Boolean): JsonObject? {
        val copy = CiPage.Copy.Queue
        return when (action) {
            "open-log" -> {
                val press = if (jobId != null) {
                    event(Events.OPEN_JOB) { put("run", runId); put("job", jobId) }
                } else {
                    event(Events.OPEN_URL) { put("url", url) }
                }
                node("$id.log", "Button", {
                    put("label", copy.OPEN_LOG)
                    put("icon", "file-text")
                    put("variant", "outline")
                    put("size", if (phone) "icon-xs" else "sm")
                }) { putJsonObject("on") { put("press", press) } }
            }
            "resume" -> node("$id.resume", "Button", { put("label", copy.RESUME); put("variant", "outline"); put("size", "sm") }) {
                on("press", Events.RESUME) { put("pr", pullRequestId) }
            }
            else -> null
        }
    }

    // ── Overview ──────────────────────────────────────────────────────

    /** A Needs you row: glyph, title, `#n · repo · what`, its one action; a
     *  press opens the run, else the PR. */
    private fun needsRow(row: CiPage.NeedsRow, phone: Boolean): JsonObject {
        val id = "${ids.NEEDS_ROW}.${row.id}"
        val action = actionButton(id, row.action, row.runId, row.jobId, row.url, row.pullRequestId, phone)
        return node(id, "Row", { put("title", row.title); put("subtitle", if (phone) row.phoneSubtitle else row.subtitle); put("pressable", true) }) {
            putJsonObject("slots") {
                put("leading", icon("$id.glyph", row.glyph, row.tone))
                if (action != null) put("trailing", action)
            }
            val runId = row.runId
            if (runId != null) openRun(runId) else openPr(row.pullRequestId ?: "")
        }
    }

    private fun ring(id: String, progress: Int?) =
        progress?.let { node("$id.ring", "Ring", { put("value", it / 100.0); put("size", "sm"); put("tone", "info") }) }

    /** A Running now row: a merge queue batch (wide: its progress Ring and
     *  the ETA; phones the Ring only) or a live run (wide: its duration). */
    private fun liveRow(row: CiPage.LiveRow, phone: Boolean): JsonObject {
        val id = "${ids.LIVE_ROW}.${row.id}"
        val ring = ring(id, row.progress)
        val text = node("$id.meta", "Text", { put("text", row.meta); put("variant", "muted") })
        val trailing = if (phone) ring else if (ring != null) hstack("$id.trailing", listOf(ring, text)) else text
        return node(id, "Row", { put("title", row.title); put("subtitle", if (phone) row.phoneSubtitle else row.subtitle); put("pressable", true) }) {
            putJsonObject("slots") {
                put("leading", icon("$id.glyph", row.glyph.wire, row.tone))
                if (trailing != null) put("trailing", trailing)
            }
            row.runId?.let { openRun(it) }
        }
    }

    /** The repository a Needs you row belongs to (its PR's, else its run's). */
    private fun needsRepo(input: CiPage.Input, row: CiPage.NeedsRow): String? {
        val pr = row.pullRequestId
        if (pr != null) return input.pullRequests.firstOrNull { it.id == pr }?.repositoryId
        return input.runs.firstOrNull { it.id == row.runId }?.repositoryId
    }

    /** Needs you (danger tint) and Running now, each only when it has rows. */
    private fun nowSections(input: CiPage.Input, snap: CiPage.Snapshot, repositoryId: String?, phone: Boolean): List<JsonObject> {
        val needs = snap.needsYou.filter { repositoryId == null || needsRepo(input, it) == repositoryId }
        val live = snap.runningNow
        val out = ArrayList<JsonObject>()
        if (needs.isNotEmpty()) {
            out += node(ids.NEEDS, "Section", {
                put("title", CiPage.Copy.NEEDS_YOU)
                put("count", needs.size)
                put("tint", "danger")
            }, needs.map { needsRow(it, phone) })
        }
        if (live.isNotEmpty()) {
            out += node(ids.RUNNING, "Section", { put("title", CiPage.Copy.RUNNING_NOW); put("count", live.size) }, live.map { liveRow(it, phone) })
        }
        return out
    }

    /** THE OVERVIEW: Needs you, Running now, the filter bar, the finished
     *  runs by day (the filters apply to these only). */
    private fun overviewPanel(input: CiPage.Input, snap: CiPage.Snapshot, state: State): JsonObject = vstack(
        ids.OVERVIEW,
        nowSections(input, snap, null, state.phone) + listOf(
            filters(snap, state),
            runSections(ids.RUNS, snap, state.phone, if (filtered(state)) CiPage.Copy.EMPTY_FILTERED else CiPage.Copy.EMPTY_RUNS),
        ),
        "lg",
    )

    // ── Merge queue ───────────────────────────────────────────────────

    /** #EXP-2247: the batch testing now, ONE foldable Row (no Card): wide
     *  trailing the Ring, the ETA (else elapsed) and Open run; its PRs fold
     *  under it as compact rows. */
    private fun nowRow(now: CiPage.QueueNow, id: String, phone: Boolean): JsonObject {
        val copy = CiPage.Copy.Queue
        val glyph = when (now.status) {
            CiRun.RunStatus.Failed -> "ci-failed"
            CiRun.RunStatus.Queued -> "ci-queued"
            else -> "ci-running"
        }
        val tone = when (now.status) {
            CiRun.RunStatus.Failed -> "danger"
            CiRun.RunStatus.Queued -> "neutral"
            else -> "info"
        }
        val nodes = ArrayList<JsonObject>()
        ring(id, now.progress)?.let { nodes += it }
        val runId = now.runId
        if (!phone) {
            nodes += node("$id.meta", "Text", { put("text", now.eta ?: now.elapsed); put("variant", "muted") })
            if (runId != null) {
                nodes += node("$id.open", "Button", {
                    put("label", copy.OPEN_RUN)
                    put("icon", "external-link")
                    put("variant", "ghost")
                    put("size", "sm")
                }) { openRun(runId) }
            }
        }
        val trailing = trailing(id, nodes)
        return node(id, "Row", {
            put("title", now.title)
            put("subtitle", if (phone) now.eta ?: now.elapsed else now.subtitle)
            put("pressable", true)
            put("open", false)
        }, children = now.members.map { m ->
            node("$id.member.${m.pullRequestId}", "Row", {
                put("title", m.title)
                put("subtitle", m.identifier)
                put("density", "compact")
                put("pressable", true)
            }) { openPr(m.pullRequestId) }
        }) {
            putJsonObject("slots") {
                put("leading", icon("$id.glyph", glyph, tone))
                if (trailing != null) put("trailing", trailing)
            }
            if (runId != null) openRun(runId)
        }
    }

    private fun queueRow(row: CiPage.QueueRow, id: String, phone: Boolean): JsonObject {
        val copy = CiPage.Copy.Queue
        val nodes = ArrayList<JsonObject>()
        val at = row.at
        if (at != null && !phone) nodes += node("$id.at", "Text", { put("text", relative(at)); put("variant", "muted") })
        actionButton(id, row.action, row.runId, row.jobId, row.url, row.pullRequestId, phone)?.let { nodes += it }
        if (row.menu) {
            nodes += node(
                "$id.menu", "Menu",
                {
                    put("label", copy.MORE)
                    put("items", JsonArray(listOf(option(copy.MENU.getValue("mergeNow"), "merge-now"), option(copy.MENU.getValue("hold"), "hold"))))
                },
                listOf(node("$id.menu.button", "Button", { put("icon", "ellipsis"); put("variant", "ghost"); put("size", "icon-xs"); put("label", copy.MORE) })),
            ) { on("select", Events.QUEUE_MENU) { put("pr", row.pullRequestId) } }
        }
        val trailing = trailing(id, nodes)
        return node(id, "Row", { put("title", row.title); put("subtitle", row.subtitle); put("pressable", true) }) {
            putJsonObject("slots") {
                put("leading", icon("$id.glyph", row.glyph, row.tone))
                if (trailing != null) put("trailing", trailing)
            }
            openPr(row.pullRequestId)
        }
    }

    /** [fold] = no | open (folded past 5) | closed. */
    private fun queueSection(id: String, title: String, rows: List<CiPage.QueueRow>, phone: Boolean, fold: String = "no"): JsonObject? {
        if (rows.isEmpty()) return null
        return node(id, "Section", {
            put("title", title)
            put("count", rows.size)
            if (fold != "no") { put("collapsible", true); put("open", fold == "open" && rows.size <= 5) }
        }, rows.map { queueRow(it, "${ids.QUEUE_ROW}.${it.id}", phone) })
    }

    /** One busy repository: its Section (title = the repository, the
     *  caption) over the batch testing now and Up next (an idle one: the
     *  header band alone); then Not ready yet (folded past 5), Sent back and
     *  Landed (folded). The repo page draws Up next instead of the title. */
    private fun queueRepo(repo: CiPage.QueueRepo, phone: Boolean, header: Boolean): JsonObject {
        val copy = CiPage.Copy.Queue
        val id = "${ids.QUEUE_REPO}.${repo.repositoryId}"
        val head = repo.testing.map { nowRow(it, "${ids.QUEUE_NOW}.${it.trainId}", phone) } +
            repo.upNext.map { queueRow(it, "${ids.QUEUE_ROW}.${it.id}", phone) }
        val children = ArrayList<JsonElement>()
        if (header || head.isNotEmpty()) {
            children += node("$id.head", "Section", {
                put("title", if (header) repo.title else copy.UP_NEXT)
                put("caption", if (phone) repo.phoneCaption else repo.caption)
            }, head)
        }
        children += listOfNotNull(
            queueSection("$id.waiting", copy.NOT_READY, repo.waiting, phone, "open"),
            queueSection("$id.sent", copy.SENT_BACK, repo.sentBack, phone),
            queueSection("$id.landed", copy.LANDED, repo.landed, phone, "closed"),
        )
        return vstack(id, children, "md")
    }

    /** The quiet repositories: ONE Section, a foldable Row each over its Landed rows. */
    private fun quietSection(repos: List<CiPage.QueueRepo>, phone: Boolean): JsonObject? {
        if (repos.isEmpty()) return null
        return node(ids.QUEUE_QUIET, "Section", { put("title", CiPage.Copy.Queue.QUIET_TITLE); put("count", repos.size) }, repos.map { repo ->
            val id = "${ids.QUEUE_QUIET}.${repo.repositoryId}"
            val landed = repo.landed.isNotEmpty()
            node(id, "Row", {
                put("title", repo.title)
                put("subtitle", repo.quietCaption)
                if (landed) put("open", false)
            }, children = if (landed) repo.landed.map { queueRow(it, "$id.${it.id}", phone) } else null)
        })
    }

    /** #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry under the
     *  queue, compact rows (check, repository, last seen, the count's Badge);
     *  none = no Section. */
    private fun flakesSection(input: CiPage.Input, repositoryId: String?): JsonObject? {
        val rows = CiPage.flakeRows(input, repositoryId)
        if (rows.isEmpty()) return null
        return node(ids.QUEUE_FLAKES, "Section", { put("title", CiPage.Copy.Flakes.TITLE); put("count", rows.size) }, rows.map { row ->
            val id = "${ids.FLAKE_ROW}.${row.id}"
            node(id, "Row", {
                put("title", row.title)
                row.repo?.let { put("subtitle", it) }
                put("meta", relative(row.lastSeenAt))
                put("density", "compact")
            }) {
                putJsonObject("slots") { put("trailing", node("$id.count", "Badge", { put("text", row.badge); put("variant", "outline") })) }
            }
        })
    }

    private fun queuePanel(input: CiPage.Input, snap: CiPage.Snapshot, phone: Boolean, repositoryId: String?): JsonObject {
        val panel = queueReposPanel(snap, phone, repositoryId)
        val flakes = flakesSection(input, repositoryId) ?: return panel
        return vstack("${ids.QUEUE}.flaky", listOf(panel, flakes), "xl")
    }

    private fun queueReposPanel(snap: CiPage.Snapshot, phone: Boolean, repositoryId: String?): JsonObject {
        val repos = snap.queue.filter { repositoryId == null || it.repositoryId == repositoryId }
        if (repos.isEmpty()) {
            return node(ids.QUEUE, "EmptyState", { put("icon", "pr-batch"); put("title", CiPage.Copy.EMPTY_TRAIN); put("size", "list") })
        }
        if (repositoryId != null) return vstack(ids.QUEUE, repos.map { queueRepo(it, phone, false) }, "xl")
        val quiet = quietSection(repos.filter { it.quiet }, phone)
        return vstack(ids.QUEUE, repos.filter { !it.quiet }.map { queueRepo(it, phone, true) } + listOfNotNull(quiet), "xl")
    }

    // ── Runners ───────────────────────────────────────────────────────

    private fun runnersPanel(snap: CiPage.Snapshot): JsonObject {
        val rows = snap.runnerRows
        if (rows.isEmpty()) {
            return node(ids.RUNNERS, "EmptyState", { put("icon", "server"); put("title", CiPage.Copy.EMPTY_RUNNERS); put("size", "list") })
        }
        return node(ids.RUNNERS, "Section", {}, rows.map { row ->
            val rowId = "${ids.RUNNER_ROW}.${row.id}"
            node(rowId, "Row", {
                put("icon", "server")
                put("title", row.title)
                put("subtitle", row.subtitle)
                val busy = row.busy
                val since = row.offlineSince
                if (busy != null) {
                    put("meta", busy)
                } else if (since != null) {
                    put("meta", fill(CiPage.Copy.RUNNERS_OFFLINE_SINCE) { put("time", relative(since)) })
                }
                put("pressable", true)
            }) {
                row.queue?.let { queue ->
                    putJsonObject("slots") { put("trailing", node("$rowId.queue", "Badge", { put("text", queue); put("variant", "outline") })) }
                }
                on("press", Events.OPEN_RUNNER) { put("device", row.id) }
            }
        })
    }

    // ── The page ──────────────────────────────────────────────────────

    /** The CI page's body (ci-page.json LAYOUT): the CURRENT tab's panel.
     *  The tab switcher is the platform's own segmented control (labels
     *  copy.tabs, phones copy.phoneTabs; counts [CiPage.tabCounts]), drawn
     *  by the host above this tree. */
    fun ciPageTree(input: CiPage.Input, state: State): JsonObject = ciPageTree(input, state, snapshot(input, state))

    /** #EXP-2452: the ONE core call a recompute makes: [state]'s tab, filter
     *  and kind; through the screen's [index] (only changed rows cross) when given. */
    fun snapshot(input: CiPage.Input, state: State, index: CiPage.Index? = null): CiPage.Snapshot {
        val kinds = if (state.kind == "all") null else listOf(state.kind)
        return index?.snapshot(input, state.tab, state.filter, kinds) ?: CiPage.snapshot(input, state.tab, state.filter, kinds)
    }

    /** The page body over [snap] (= [snapshot] of the same input and state). */
    fun ciPageTree(input: CiPage.Input, state: State, snap: CiPage.Snapshot): JsonObject = when (state.tab) {
        "overview" -> overviewPanel(input, snap, state)
        "train" -> queuePanel(input, snap, state.phone, null)
        else -> runnersPanel(snap)
    }

    /** The repo page's Runs tab's own switch (#EXP-2247): Overview · Merge queue. */
    val REPO_TABS = listOf("overview", "train")

    /** THE REPO PAGE'S RUNS TAB (#EXP-2247): a `Segmented` of Overview ·
     *  Merge queue (copy.tabs, phones copy.phoneTabs; `ci-tab` carries the
     *  value), then that panel for ONE repository: its Needs you, Running
     *  now and finished runs (no filter bar), or its merge queue. */
    fun ciRepoRunsTree(input: CiPage.Input, repositoryId: String, tab: String, phone: Boolean, index: CiPage.Index? = null): JsonObject {
        val labels = if (phone) CiPage.Copy.PHONE_TABS else CiPage.Copy.TABS
        val filter = CiPage.RunFilter("all", repositoryId, null)
        val coreTab = if (tab == "train") "train" else "overview"
        val snap = index?.snapshot(input, coreTab, filter, null, repositoryId) ?: CiPage.snapshot(input, coreTab, filter, null, repositoryId)
        val panel = if (tab == "train") {
            queuePanel(input, snap, phone, repositoryId)
        } else {
            vstack(
                ids.OVERVIEW,
                nowSections(input, snap, repositoryId, phone) + runSections("${ids.RUNS}.history", snap, phone, CiPage.Copy.EMPTY_RUNS),
                "lg",
            )
        }
        return vstack(ids.RUNS, listOf(
            node(ids.TABS, "Segmented", {
                put("value", tab)
                put("size", "sm")
                put("items", JsonArray(REPO_TABS.map { option(labels.getValue(it), it) }))
            }) { on("change", Events.TAB) },
            panel,
        ))
    }
}
