package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/**
 * #EXP-1617 / #EXP-1804 (fixtures/ci-run.json, fixtures/runner-settings.json):
 * the CI run page and a device's CI runner section as genUI trees (the core
 * catalog's StatTile, Section, Row, Collapsible, JobGraph, LogView, Alert,
 * SettingsRow, Switch, ChipInput, NumberField, Select), painted by
 * `ExponentialSurface` so Android draws exactly what the catalogue draws ×4.
 * A line-for-line port of web `apps/web/src/lib/ci-run-view.ts`: the same
 * node ids, props and child order (`CiRunViewTest` replays web's trees).
 */
object CiRunView {

    /** Events the page's tree fires (action names). */
    object Events {
        const val SELECT = "ci-select-job"
        const val RERUN = "ci-rerun"
        const val RERUN_ALL = "ci-rerun-all"
        const val CANCEL = "ci-cancel"
        const val OPEN_EXTERNAL = "ci-open-external"
        const val MENU = "ci-run-menu"
        /** #EXP-2214: a What happened row opens its pull request. */
        const val OPEN_PR = "ci-open-pr"

        /** #EXP-2439: the jobs filter field's text changed (payload `value`). */
        const val FILTER = "ci-filter-jobs"

        /** #EXP-2665: a JobGraph node was picked (payload `id`). */
        const val GRAPH = "ci-graph-select"

        /** #EXP-2997: show the diagnostic's log line (context `job`, `line`). */
        const val GO_TO_LINE = "ci-go-to-line"
    }

    /** Events the runner section fires. */
    object RunnerEvents {
        const val ENABLED = "runner-enabled"
        const val LABELS = "runner-labels"
        const val SLOTS = "runner-slots"
        const val TIMEOUT = "runner-timeout"
        const val MEMORY = "runner-memory"
        const val PAUSE = "runner-pause"
    }

    /** The pointer the ChipInput's `values` is bound to (the host writes the
     *  normalized list back, so a refused entry leaves the field). */
    const val RUNNER_LABELS_PATH = "/labels"

    /** Which button's call is in flight. */
    enum class Busy { Rerun, RerunAll, Cancel }

    /** #EXP-2439: where the jobs filter field keeps its text (renderer data). */
    const val JOB_FILTER_PATH = "/jobFilter"

    /** #EXP-2439: the wide job list's own scroll height. */
    const val JOBS_MAX_HEIGHT = 560

    /** #EXP-2439: a job row shows while the filter's text (trimmed, any
     *  case) is in its title; an empty filter keeps every row. */
    fun jobMatches(title: String, filter: String): Boolean {
        val query = filter.trim().lowercase()
        return query.isEmpty() || title.lowercase().contains(query)
    }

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

    private fun JsonObjectBuilder.on(event: String, name: String, context: (JsonObjectBuilder.() -> Unit)? = null) {
        putJsonObject("on") {
            putJsonObject(event) {
                putJsonObject("event") {
                    put("name", name)
                    if (context != null) putJsonObject("context", context)
                }
            }
        }
    }

    private fun stack(id: String, direction: String, gap: String, align: String, children: List<JsonElement>) =
        node(id, "Stack", { put("direction", direction); put("gap", gap); put("align", align) }, children)

    private fun JsonObjectBuilder.call(key: String, name: String, args: JsonObjectBuilder.() -> Unit) {
        putJsonObject(key) {
            put("@call", name)
            putJsonObject("args", args)
        }
    }

    /** One job: its head (check name, summary line) over ONE `LogView`
     *  (#EXP-2665: its folding sections the job's steps, the runner writes a
     *  `##[group]` per step; GitHub's job log). #EXP-2439: no Card. */
    private fun jobCard(jobs: List<CiRun.Job>, jobId: String, log: String?, nowMs: Long, phone: Boolean, anchor: String?): JsonObject {
        val ids = CiRun.TestIds
        val job = jobs.first { it.id == jobId }
        val running = job.status != "completed"
        val text = log ?: ""
        val logNode = if (text.isEmpty() && job.status != "in_progress") {
            node("${ids.LOG}.${job.id}", "Text", { put("text", CiRun.Copy.EMPTY_LOG); put("variant", "muted") })
        } else {
            node("${ids.LOG}.${job.id}", "LogView", {
                putJsonArray("lines") { CiRun.logLines(text).forEach { add(JsonPrimitive(it)) } }
                putJsonArray("sections") {
                    for (section in CiRun.logSections(text, job.steps, running, nowMs)) {
                        add(buildJsonObject {
                            put("status", section.status)
                            section.duration?.let { put("duration", it) }
                        })
                    }
                }
                put("follow", running)
                put("maxLines", if (phone) CiRun.LOG_MAX_LINES_PHONE else CiRun.LOG_MAX_LINES_WIDE)
                anchor?.let { put("selection", it) }
            })
        }
        val card = "${ids.JOB_CARD}.${job.id}"
        val head = stack(
            "$card.head", "vertical", "xs", "stretch",
            listOf(
                node("$card.title", "Text", { put("text", job.check); put("variant", "title") }),
                node("$card.summary", "Text", { put("text", CiRun.jobSummary(job, nowMs)); put("variant", "muted") }),
            ),
        )
        return stack(card, "vertical", "md", "stretch", listOf(head, logNode))
    }

    /** The run's title: its own, else (#EXP-2214) a merge queue run's batch, else the pipeline's name. */
    fun ciRunTitle(run: CiRun.Run, context: CiPage.RunContext?): String = run.title ?: context?.title ?: run.name

    /** The phones' page header over the tree: `name #n` over the repository. */
    fun ciRunHeader(run: CiRun.Run, repository: String?): Pair<String, String?> = "${run.name} #${run.number}" to repository

    /** #EXP-2997 (web `failureNode`): the diagnostic (where, which test, what
     *  it says) over Go to line; the plain Alert when the log names none. */
    private fun failureNode(failure: CiRun.Failure, job: String): JsonObject {
        val id = CiRun.TestIds.FAILURE
        val line = failure.line
            ?: return node(id, "Alert", { put("type", "error"); put("title", failure.title); put("message", failure.message) })
        fun text(part: String, text: String, variant: String, extra: JsonObjectBuilder.() -> Unit = {}) =
            node("$id.$part", "Text", { put("text", text); put("variant", variant); extra() })
        val foot = listOfNotNull(
            node(CiRun.TestIds.GO_TO_LINE, "Button", {
                put("label", CiRun.Copy.GO_TO_LINE.replace("{line}", "$line"))
                put("icon", "arrow-down")
                put("variant", "outline")
                put("size", "sm")
            }) { on("press", Events.GO_TO_LINE) { put("job", job); put("line", line) } },
            failure.exitCode?.let { text("exit", CiRun.Copy.EXIT_CODE.replace("{code}", it), "muted") },
        )
        val body = listOfNotNull(
            stack(
                "$id.head", "horizontal", "sm", "center",
                listOf(
                    node("$id.glyph", "Icon", { put("name", "ci-failed"); put("tone", "danger"); put("size", "sm") }),
                    text("title", failure.title, "label") { put("tone", "danger") },
                ),
            ),
            failure.file?.let { text("file", it, "code") },
            failure.test?.let { text("test", it, "label") },
            text("message", failure.message, "code") { put("lines", CiRun.FAILURE_LINES) },
            node("$id.foot", "Stack", { put("direction", "horizontal"); put("gap", "sm"); put("align", "center"); put("justify", "between") }, foot),
        )
        return node(id, "Card", children = listOf(stack("$id.lines", "vertical", "sm", "stretch", body)))
    }

    /** The run page (ci-run.json LAYOUT). [log] = the SELECTED job's log
     *  as read so far (null = not read yet). Phones: [jobOpen] = drilled
     *  into the selected job (the tree is its Card alone). */
    fun ciRunTree(
        run: CiRun.Run,
        jobs: List<CiRun.Job>,
        selected: String?,
        log: String?,
        nowMs: Long,
        phone: Boolean,
        busy: Busy? = null,
        repository: String? = null,
        pullRequest: CiRun.PullRequest? = null,
        author: String? = null,
        jobOpen: Boolean = false,
        /** #EXP-2214 (ci-page.json `ciRunContext`): its kind Badge, a merge
         *  queue run's batch title and What happened; null = none drawn. */
        context: CiPage.RunContext? = null,
        /** #EXP-2439: the jobs filter field's text (empty = every job). */
        filter: String = "",
        /** #EXP-2997: the selected job's log line asked for ([CiRun.lineAnchor]). */
        anchor: String? = null,
        /** #EXP-2994: its pull request goes first, and who chose it; an owner
         *  [mayFirst] change that. */
        first: PrChecks.First? = null,
        mayFirst: Boolean = false,
    ): JsonObject {
        val ids = CiRun.TestIds
        val pick = selected ?: CiRun.defaultJob(jobs, null)
        if (phone && jobOpen && pick != null) {
            return stack(ids.PAGE, "vertical", "lg", "stretch", listOf(jobCard(jobs, pick, log, nowMs, phone, anchor)))
        }
        val head = mutableListOf<JsonElement>()
        head += node("ci-run-heading", "Heading", { put("text", ciRunTitle(run, context)); put("level", if (phone) "h3" else "h2") })
        if (!phone) {
            head += node("ci-run-name", "Text", {
                call("text", "fill") {
                    put("template", "{workflow} · {repository}{age}")
                    putJsonObject("params") {
                        put("workflow", "${run.name} #${run.number}")
                        put("repository", repository ?: "")
                        call("age", "fill") {
                            put("template", " · {t}")
                            putJsonObject("params") {
                                call("t", "formatRelativeTime") { put("value", run.startedAt ?: run.createdAt) }
                            }
                        }
                    }
                }
                put("variant", "muted")
            })
        }
        val chips = node(
            ids.CHIPS, "Stack", { put("direction", "horizontal"); put("gap", "xs"); put("align", "center"); put("wrap", true) },
            listOfNotNull(
                context?.let { node("${ids.CHIPS}.kind", "Badge", { put("text", it.badge); put("variant", "outline") }) },
            ) + CiRun.chips(run, jobs, pullRequest, author, nowMs, first).map { chip ->
                node("${ids.CHIPS}.${chip.id}", "Chip", {
                    put("label", chip.label)
                    chip.icon?.let { put("icon", it) }
                    chip.dot?.let { put("dot", it) }
                })
            },
        )
        val actions = CiRun.actions(run, if (mayFirst) first != null else null)
        fun button(id: String, label: String, event: String, which: Busy?, extra: JsonObjectBuilder.() -> Unit = {}) =
            node(id, "Button", {
                put("label", label)
                put("size", "sm")
                extra()
                if (which != null) put("loading", busy == which)
                put("disabled", busy != null)
            }) { on("press", event) }
        val buttons = mutableListOf<JsonElement>()
        when (actions.primary) {
            "cancel" -> buttons += button(ids.CANCEL, CiRun.Copy.CANCEL, Events.CANCEL, Busy.Cancel) { put("icon", "circle-stop") }
            "rerunFailed" -> buttons += button(ids.RERUN, CiRun.Copy.RERUN_FAILED, Events.RERUN, Busy.Rerun) { put("icon", "refresh-cw") }
            "rerunAll" -> buttons += button(ids.RERUN_ALL, CiRun.Copy.RERUN_ALL, Events.RERUN_ALL, Busy.RerunAll) { put("icon", "refresh-cw") }
        }
        if (actions.menu.isNotEmpty()) {
            buttons += node(
                ids.MORE, "Menu",
                {
                    put("label", CiRun.Copy.MORE)
                    put("align", "end")
                    putJsonArray("items") {
                        for (item in actions.menu) {
                            add(buildJsonObject {
                                put(
                                    "label",
                                    when (item) {
                                        "runFirst" -> CiRun.Copy.RUN_FIRST
                                        "stopFirst" -> CiRun.Copy.STOP_FIRST
                                        "rerunAll" -> CiRun.Copy.RERUN_ALL
                                        else -> CiRun.Copy.OPEN_EXTERNAL
                                    },
                                )
                                put("value", item)
                            })
                        }
                    }
                },
                listOf(
                    node("${ids.MORE}.button", "Button", {
                        put("icon", "ellipsis")
                        put("variant", "ghost")
                        put("size", "icon")
                        put("label", CiRun.Copy.MORE)
                        put("disabled", busy != null)
                    }),
                ),
            ) { on("select", Events.MENU) }
        }
        val actionsNode = stack("ci-run-actions", "horizontal", "sm", "center", buttons)
        val children = mutableListOf<JsonElement>(
            stack("ci-run-title", "vertical", "xs", "stretch", head),
            if (phone) {
                stack("ci-run-bar", "vertical", "sm", "stretch", listOf(chips) + (if (buttons.isNotEmpty()) listOf(actionsNode) else emptyList()))
            } else {
                node("ci-run-bar", "Toolbar", children = listOf(chips)) {
                    if (buttons.isNotEmpty()) putJsonObject("slots") { put("trailing", actionsNode) }
                }
            },
        )
        val outcome = context?.outcome.orEmpty()
        if (outcome.isNotEmpty()) {
            children += node("ci-run-outcome", "Section", {
                put("title", CiPage.Copy.Queue.WHAT_HAPPENED)
                context?.caption?.takeIf { it.isNotEmpty() }?.let { put("caption", it) }
            }, outcome.map { row ->
                val id = "ci-run-outcome.${row.pullRequestId}"
                node(id, "Row", { put("identifier", row.identifier); put("title", row.title); put("subtitle", row.text); put("pressable", true) }) {
                    putJsonObject("slots") {
                        put("leading", node("$id.glyph", "Icon", { put("name", row.glyph); put("tone", row.tone); put("size", "sm") }))
                        row.jobId?.let { jobId ->
                            put("trailing", node("$id.log", "Button", {
                                put("label", CiPage.Copy.Queue.OPEN_LOG)
                                put("icon", "file-text")
                                put("variant", "outline")
                                put("size", "sm")
                            }) { on("press", Events.SELECT) { put("job", jobId) } })
                        }
                    }
                    on("press", Events.OPEN_PR) { put("pr", row.pullRequestId) }
                }
            })
        }
        val error = run.error
        if (error != null) {
            children += node("ci-run-error", "Alert", { put("type", "error"); put("title", CiRun.Copy.PIPELINE_ERROR); put("message", error) })
            return stack(ids.PAGE, "vertical", "lg", "stretch", children)
        }
        val failedJob = jobs.firstOrNull { it.id == pick && CiRun.jobStatus(it.status, it.conclusion) == CiRun.RunStatus.Failed }
        CiRun.failureSummary(failedJob?.check, if (failedJob != null) log else null)?.let { failure ->
            children += failureNode(failure, failedJob!!.id)
        }
        if (jobs.isEmpty()) return stack(ids.PAGE, "vertical", "lg", "stretch", children)
        val rows = CiRun.jobRows(jobs, nowMs)
        // #EXP-2439: the list's head (its counts wrap in full), a filter field
        // (the host passes its text back as `filter`) and, wide, a scroll of its own.
        val jobsHead = stack(
            "ci-run-jobs-head", "vertical", "xs", "stretch",
            listOf(
                node("ci-run-jobs-title", "Text", { put("text", CiRun.Copy.JOBS); put("variant", "label") }),
                node("ci-run-jobs-caption", "Text", { put("text", CiRun.jobsCaption(jobs.map { it.status to it.conclusion })); put("variant", "caption") }),
            ),
        )
        val filterField = node("ci-run-jobs-filter", "Input", {
            put("label", CiRun.Copy.FILTER_JOBS)
            put("name", "jobFilter")
            put("type", "search")
            put("placeholder", CiRun.Copy.FILTER_JOBS)
            put("variant", "box")
            put("size", "sm")
            putJsonObject("value") { put("@path", JOB_FILTER_PATH) }
        }) { on("change", Events.FILTER) }
        // Only a list that can overflow gets the field; hidden, it filters nothing.
        val filterable = rows.size > CiRun.JOB_FILTER_ABOVE
        val shown = if (filterable) rows.filter { jobMatches(it.title, filter) } else rows
        val section = if (shown.isEmpty()) {
            node("ci-run-jobs-none", "Text", { put("text", CiRun.Copy.NO_JOB_MATCHES); put("variant", "muted") })
        } else node(
            "ci-run-jobs-section", "Section",
            children = shown.map { row ->
                node(
                    "${ids.JOB_ROW}.${row.id}", "Row",
                    {
                        put("title", row.title)
                        if (row.subtitle != null && !phone) put("subtitle", row.subtitle)
                        if (row.duration != null) put("meta", row.duration) else if (row.subtitle != null && phone) put("meta", row.subtitle)
                        put("selected", row.id == pick)
                        put("pressable", true)
                        if (phone) put("chevron", "right")
                    },
                ) {
                    putJsonObject("slots") {
                        put("leading", node("${ids.JOB_ROW}.${row.id}.glyph", "Icon", { put("name", row.glyph.wire); put("tone", row.statusTone.wire); put("size", "sm") }))
                    }
                    on("press", Events.SELECT) { put("job", row.id) }
                }
            },
        )
        if (phone) {
            children += stack("ci-run-jobs-list", "vertical", "sm", "stretch", if (filterable) listOf(jobsHead, filterField, section) else listOf(jobsHead, section))
        } else {
            // #EXP-2665: the jobs as GitHub's graph (stages by `needs`) over
            // the list and the selected job; a node picks the job.
            if (jobs.size > 1) {
                children += node("ci-run-graph", "JobGraph", {
                    putJsonArray("jobs") {
                        for (g in CiRun.jobGraph(jobs, nowMs)) {
                            add(buildJsonObject {
                                put("id", g.id)
                                put("name", g.name)
                                put("status", g.status)
                                g.duration?.let { put("duration", it) }
                                putJsonArray("needs") { g.needs.forEach { add(JsonPrimitive(it)) } }
                            })
                        }
                    }
                    if (pick != null) put("value", pick)
                }) { on("select", Events.GRAPH) }
            }
            val scroll = node("ci-run-jobs-scroll", "ScrollArea", { put("maxHeight", JOBS_MAX_HEIGHT) }, listOf(section))
            val grid = mutableListOf<JsonElement>(
                node("ci-run-jobs-list", "Box", children = if (filterable) listOf(jobsHead, filterField, scroll) else listOf(jobsHead, scroll)) {
                    putJsonObject("style") { put("flexDirection", "column"); put("gap", "\$spacing.sm") }
                },
            )
            if (pick != null) {
                grid += node("ci-run-detail", "Box", children = listOf(jobCard(jobs, pick, log, nowMs, phone, anchor))) {
                    putJsonObject("style") { put("minWidth", 0); put("flexDirection", "column") }
                }
            }
            children += node("ci-run-jobs", "Box", children = grid) {
                putJsonObject("style") {
                    put("display", "grid")
                    put("gridTemplateColumns", "300px minmax(0, 1fr)")
                    put("gap", "\$spacing.lg")
                    put("alignItems", "start")
                }
            }
        }
        return stack(ids.PAGE, "vertical", "lg", "stretch", children)
    }

    // ── the CI runner section (runner-settings.json) ─────────────────────

    /** A ChipInput's entries as stored: each through `normalizeLabel`,
     *  duplicates dropped, at most `limits.labels`; `refused` = an entry the
     *  rule turned down (shown inline). */
    fun runnerLabelsFrom(entries: List<String>): Pair<List<String>, Boolean> {
        val labels = mutableListOf<String>()
        var refused = false
        for (entry in entries) {
            val label = RunnerSettings.normalizeLabel(entry)
            if (label == null) refused = true
            else if (label !in labels && labels.size < RunnerSettings.MAX_LABELS) labels += label
        }
        return labels to refused
    }

    /** The section (runner-settings.json LAYOUT). [client] = runnerNotice's client. */
    fun runnerSectionTree(
        client: String,
        caps: List<String>,
        kind: String?,
        platform: String?,
        settings: RunnerSettings.Settings,
        owner: Boolean,
        refused: Boolean,
    ): JsonObject {
        val copy = RunnerSettings.Copy
        val ids = RunnerSettings.TestIds
        // #EXP-2816: a device that can't run CI (its runner off) gets one
        // muted line instead of the section.
        if (RunnerSettings.unsupported(kind, platform) && !settings.enabled) {
            return node(ids.SECTION, "Text", { put("text", copy.UNAVAILABLE); put("variant", "muted") })
        }
        val disabled = !owner
        val notice = RunnerSettings.notice(client, caps, kind, platform)
        val os = RunnerSettings.osLabel(platform)
        val children = mutableListOf<JsonElement>()
        if (notice != null) {
            val n = copy.NOTICE.getValue(notice)
            children += inlineNotice("runner-notice", n.type, n.title, n.message)
        }
        // #EXP-2305 (device-sharing.json): no on/off switch: the device's
        // Teams › CI picker turns the runner on; this section holds its settings.
        if (settings.enabled) {
            // #EXP-2519: every field is a SettingsRow (the row is the label;
            // the control shows none of its own), the compact control trailing.
            fun fieldRow(id: String, label: String, stackBelow: String, control: List<JsonElement>) =
                node(id, "SettingsRow", { put("label", label); put("stackBelow", stackBelow) }, control)
            val labels = mutableListOf<JsonElement>(
                node(ids.LABELS, "ChipInput", {
                    put("name", ids.LABELS)
                    putJsonObject("values") { put("@path", RUNNER_LABELS_PATH) }
                    put("placeholder", copy.LABELS_PLACEHOLDER)
                    put("max", RunnerSettings.MAX_LABELS)
                    putJsonArray("suggestions") {
                        if (os != null) add(buildJsonObject { put("label", os); put("value", os) })
                    }
                    put("disabled", disabled)
                }) { on("change", RunnerEvents.LABELS) },
            )
            if (refused) {
                labels += node("runner-labels-invalid", "Text", {
                    put("text", copy.LABELS_INVALID)
                    put("variant", "caption")
                    put("tone", "danger")
                })
            }
            children += fieldRow("runner-labels-row", copy.LABELS_LABEL, "sm", labels)
            children += fieldRow("runner-slots-row", copy.SLOTS, "never", listOf(
                node(ids.SLOTS, "NumberField", {
                    put("label", "")
                    put("name", ids.SLOTS)
                    put("value", settings.slots)
                    put("min", RunnerSettings.MIN_SLOTS)
                    put("max", RunnerSettings.MAX_SLOTS)
                    put("step", 1)
                    put("disabled", disabled)
                }) { on("change", RunnerEvents.SLOTS) },
            ))
            children += fieldRow("runner-timeout-row", copy.TIMEOUT, "never", listOf(
                node(ids.TIMEOUT, "Select", {
                    put("name", ids.TIMEOUT)
                    put("options", buildJsonArray {
                        for ((value, label) in RunnerSettings.TIMEOUT_OPTIONS) add(buildJsonObject { put("value", value); put("label", label) })
                    })
                    put("value", settings.timeoutMin.toString())
                    put("disabled", disabled)
                }) { on("change", RunnerEvents.TIMEOUT) },
            ))
            children += fieldRow("runner-memory-row", copy.MEMORY, "never", listOf(
                node(ids.MEMORY, "Select", {
                    put("name", ids.MEMORY)
                    put("options", buildJsonArray {
                        for ((value, label) in RunnerSettings.MEMORY_OPTIONS) add(buildJsonObject { put("value", value); put("label", label) })
                    })
                    put("value", settings.memoryMaxMb.toString())
                    put("disabled", disabled)
                }) { on("change", RunnerEvents.MEMORY) },
            ))
            children += node(
                "runner-pause-row",
                "SettingsRow",
                { put("label", copy.PAUSE) },
                listOf(
                    node(ids.PAUSE, "Switch", {
                        put("label", "")
                        put("name", ids.PAUSE)
                        put("checked", settings.pauseWhenBusy)
                        put("disabled", disabled)
                    }) { on("change", RunnerEvents.PAUSE) },
                ),
            )
        }
        return node(ids.SECTION, "Section", { put("title", copy.SECTION) }, children)
    }

    /** #EXP-2175 (runner-settings.json `onboarding`): the device-setup
     *  block's switches, one `Section` per row (web `runnerOnboardingTree`);
     *  a change fires [RunnerEvents.ENABLED] with the row's `deviceId`. */
    fun runnerOnboardingTree(rows: List<RunnerSettings.OnboardingRow>): JsonObject = runnerOnboardingSections(rows)

    /** #EXP-2511 / #EXP-2519 (one card level): a runner notice is an inline row of
     *  the card that hosts it (inset by the SettingsRow's `$spacing.md`) (the type's glyph and tone, the title
     *  over the muted message), never a framed Alert (web `runnerInlineNotice`). */
    fun inlineNotice(id: String, type: String, title: String, message: String): JsonObject {
        val warning = type == "warning"
        return node(
            id,
            "Box",
            children = listOf(
                node("$id-icon", "Icon", { put("name", if (warning) "ui-warning" else "ui-info"); put("size", "sm"); put("tone", if (warning) "warning" else "info") }),
                node(
                    "$id-body",
                    "Box",
                    children = listOf(
                        node("$id-title", "Text", { put("text", title); put("variant", "label") }),
                        node("$id-message", "Text", { put("text", message); put("variant", "muted") }),
                    ),
                ) {
                    putJsonObject("style") { put("display", "flex"); put("flexDirection", "column"); put("gap", "\$spacing.xxs"); put("flexGrow", 1); put("minWidth", 0) }
                },
            ),
        ) {
            putJsonObject("style") { put("display", "flex"); put("flexDirection", "row"); put("alignItems", "flex-start"); put("gap", "\$spacing.sm"); put("paddingHorizontal", "\$spacing.md"); put("paddingVertical", "\$spacing.md") }
        }
    }

    private fun runnerOnboardingSections(rows: List<RunnerSettings.OnboardingRow>): JsonObject = node(
        "runner-onboarding",
        "Stack",
        { put("gap", "md") },
        rows.mapIndexed { index, row ->
            val children = mutableListOf<JsonElement>()
            row.notice?.let { notice ->
                val n = RunnerSettings.Copy.NOTICE.getValue(notice)
                children += inlineNotice("runner-onboarding-notice-$index", n.type, n.title, n.message)
            }
            // The switch trails its label on every width (never its own line).
            children += node(
                "runner-onboarding-row-$index",
                "SettingsRow",
                { put("label", RunnerSettings.ONBOARDING_LABEL); put("stackBelow", "never") },
                listOf(
                    node("runner-onboarding-switch-$index", "Switch", {
                        put("label", "")
                        put("name", "runner-onboarding-switch-$index")
                        put("checked", row.checked)
                        put("disabled", row.disabled)
                    }) { on("change", RunnerEvents.ENABLED) { put("deviceId", row.deviceId) } },
                ),
            )
            node("runner-onboarding-$index", "Section", { put("title", row.title) }, children)
        },
    )

    /** The settings a change event writes (null = nothing changed / refused)
     *  and whether a label entry was refused. */
    fun runnerSettingsAfter(
        current: RunnerSettings.Settings,
        event: String,
        payload: JsonObject?,
    ): Pair<RunnerSettings.Settings?, Boolean> {
        val p = payload ?: JsonObject(emptyMap())
        fun prim(key: String) = p[key] as? JsonPrimitive
        when (event) {
            RunnerEvents.ENABLED -> {
                val checked = prim("checked")?.takeIf { !it.isString }?.content?.toBooleanStrictOrNull()
                if (checked != null) return (if (checked == current.enabled) null else current.copy(enabled = checked)) to false
            }
            RunnerEvents.LABELS -> {
                val values = p["values"] as? JsonArray
                if (values != null) {
                    val (labels, refused) = runnerLabelsFrom(values.map { (it as? JsonPrimitive)?.content ?: it.toString() })
                    return (if (labels == current.labels) null else current.copy(labels = labels)) to refused
                }
            }
            RunnerEvents.SLOTS -> {
                val value = prim("value")?.takeIf { !it.isString }?.content?.toDoubleOrNull()
                if (value != null && value.isFinite()) {
                    val slots = kotlin.math.floor(value + 0.5).toInt().coerceIn(RunnerSettings.MIN_SLOTS, RunnerSettings.MAX_SLOTS)
                    return (if (slots == current.slots) null else current.copy(slots = slots)) to false
                }
            }
            RunnerEvents.TIMEOUT -> {
                val value = prim("value")?.takeIf { it.isString }?.content
                if (value != null) {
                    val known = RunnerSettings.TIMEOUT_OPTIONS.any { it.first == value }
                    val minutes = value.toIntOrNull()
                    return (if (!known || minutes == null || minutes == current.timeoutMin) null else current.copy(timeoutMin = minutes)) to false
                }
            }
            RunnerEvents.MEMORY -> {
                val value = prim("value")?.takeIf { it.isString }?.content
                if (value != null) {
                    val known = RunnerSettings.MEMORY_OPTIONS.any { it.first == value }
                    val mb = value.toIntOrNull()
                    return (if (!known || mb == null || mb == current.memoryMaxMb) null else current.copy(memoryMaxMb = mb)) to false
                }
            }
            RunnerEvents.PAUSE -> {
                val checked = prim("checked")?.takeIf { !it.isString }?.content?.toBooleanStrictOrNull()
                if (checked != null) return (if (checked == current.pauseWhenBusy) null else current.copy(pauseWhenBusy = checked)) to false
            }
        }
        return null to false
    }
}
