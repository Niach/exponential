package com.exponential.app.domain

import at.exponential.domain.ffi.*
import at.exponential.domain.ffi.DcFast.ciPageBadge
import at.exponential.domain.ffi.DcFast.ciPageCopy
import at.exponential.domain.ffi.DcFast.ciPageDayTitle
import at.exponential.domain.ffi.DcFast.ciPageIsMine
import at.exponential.domain.ffi.DcFast.ciPageNeedsYou
import at.exponential.domain.ffi.DcFast.ciPageQueue
import at.exponential.domain.ffi.DcFast.ciPageRepoName
import at.exponential.domain.ffi.DcFast.ciPageRepoOptions
import at.exponential.domain.ffi.DcFast.ciPageRunContext
import at.exponential.domain.ffi.DcFast.ciPageRunGroups
import at.exponential.domain.ffi.DcFast.ciPageRunKind
import at.exponential.domain.ffi.DcFast.ciPageRunList
import at.exponential.domain.ffi.DcFast.ciPageRunRow
import at.exponential.domain.ffi.DcFast.ciPageRunnerChip
import at.exponential.domain.ffi.DcFast.ciPageRunnerLabels
import at.exponential.domain.ffi.DcFast.ciPageRunnerRows
import at.exponential.domain.ffi.DcFast.ciPageRunningNow
import at.exponential.domain.ffi.DcFast.ciPageSnapshot
import at.exponential.domain.ffi.DcFast.ciPageSource
import at.exponential.domain.ffi.DcFast.ciPageStatusTone
import at.exponential.domain.ffi.DcFast.ciPageTabCounts
import at.exponential.domain.ffi.DcFast.ciPageTrainEta
import at.exponential.domain.ffi.DcFast.ciPageTypicalTrainMs

/**
 * #EXP-2172 (fixtures/ci-page.json): THE CI page (one root destination across
 * every member team) and its badge: our runs and GitHub Actions runs in one
 * list, the merge queue, the runner slots. #EXP-2247 (supersedes #EXP-2214's
 * four tabs): THREE tabs, Overview (Needs you, Running now, the finished runs
 * under one filter bar with a Kind picker) · Merge queue (one caption per
 * repository, the quiet ones folded) · Runners; the badge = the Needs you
 * rows.
 *
 * #EXP-2452: a thin wrapper over the Rust domain core (`domain::ci_page`)
 * through the UniFFI binding (`domain-ffi`, `ci_page_*`): every function maps
 * its input to the `Dc…` records, calls the core once and maps the answer
 * back. The core replays the fixture; `CiPageTest` replays one case through
 * this wrapper.
 */
object CiPage {

    /** ci-page.json `copy`: the keys the views read, from the core. */
    object Copy {
        private fun map(prefix: String, keys: List<String>): Map<String, String> = keys.associateWith { ciPageCopy("$prefix.$it") }

        val TITLE: String by lazy { ciPageCopy("title") }
        /** copy.tabs / copy.phoneTabs, in [TAB_ORDER]. */
        val TABS: Map<String, String> by lazy { map("tabs", TAB_ORDER) }
        val PHONE_TABS: Map<String, String> by lazy { map("phoneTabs", TAB_ORDER) }
        val FILTERS: Map<String, String> by lazy { map("filters", listOf("all", "running", "failed", "mine")) }
        /** copy.filterLabels (#EXP-2169; #EXP-2247: + kind, no source). */
        val FILTER_LABELS: Map<String, String> by lazy { map("filterLabels", listOf("kind", "status", "repository")) }
        /** copy.kindFilters (#EXP-2247): the overview's Kind picker, in [KIND_FILTERS]. */
        val KIND_FILTERS: Map<String, String> by lazy { map("kindFilters", CiPage.KIND_FILTERS) }
        val UNKNOWN_REPOSITORY: String by lazy { ciPageCopy("unknownRepository") }
        val RUNNERS_OFFLINE_SINCE: String by lazy { ciPageCopy("runners.offlineSince") }
        val EMPTY_RUNS: String by lazy { ciPageCopy("empty.runs") }
        val EMPTY_FILTERED: String by lazy { ciPageCopy("empty.filtered") }
        val EMPTY_TRAIN: String by lazy { ciPageCopy("empty.train") }
        val EMPTY_RUNNERS: String by lazy { ciPageCopy("empty.runners") }
        val WAITING_FOR_RUNNER: String by lazy { ciPageCopy("waitingForRunner") }
        val NEEDS_YOU: String by lazy { ciPageCopy("needsYou") }
        val RUNNING_NOW: String by lazy { ciPageCopy("runningNow") }

        /** copy.queue: the Merge queue tab and the run page's What happened. */
        object Queue {
            val OPEN_RUN: String by lazy { ciPageCopy("queue.openRun") }
            val UP_NEXT: String by lazy { ciPageCopy("queue.upNext") }
            val NOT_READY: String by lazy { ciPageCopy("queue.notReady") }
            val SENT_BACK: String by lazy { ciPageCopy("queue.sentBack") }
            val LANDED: String by lazy { ciPageCopy("queue.landed") }
            val OPEN_LOG: String by lazy { ciPageCopy("queue.openLog") }
            val RESUME: String by lazy { ciPageCopy("queue.resume") }
            val MORE: String by lazy { ciPageCopy("queue.more") }
            val WHAT_HAPPENED: String by lazy { ciPageCopy("queue.whatHappened") }
            val QUIET_TITLE: String by lazy { ciPageCopy("queue.quietTitle") }
            val MENU: Map<String, String> by lazy { map("queue.menu", listOf("mergeNow", "hold")) }
        }

        /** #EXP-2580 copy.flakes: the Merge queue's Flaky checks. */
        object Flakes {
            val TITLE: String by lazy { ciPageCopy("flakes.title") }
            val ONE: String by lazy { ciPageCopy("flakes.one") }
            val OTHER: String by lazy { ciPageCopy("flakes.other") }
        }
    }

    /** The tab order (#EXP-2247: the overview opens first). */
    val TAB_ORDER = listOf("overview", "train", "runners")

    /** #EXP-2247: the overview's Kind picker (`all` = every kind). */
    val KIND_FILTERS = listOf("all", "pull_request", "train", "release", "branch")

    /** ci-page.json `testIds`. */
    object TestIds {
        const val PAGE = "ci-page"
        const val TABS = "ci-tabs"
        const val FILTERS = "ci-filters"
        const val STATUS_FILTER = "ci-filter-status"
        const val REPO_FILTER = "ci-filter-repo"
        const val RUNS = "ci-runs"
        const val RUN_ROW = "ci-run-row"
        const val RUNNERS = "ci-runners"
        const val RUNNER_ROW = "ci-runner-row"
        const val RUNNER_CHIP = "ci-runner-chip"
        const val QUEUE = "ci-queue"
        const val QUEUE_REPO = "ci-queue-repo"
        const val QUEUE_NOW = "ci-queue-now"
        const val QUEUE_ROW = "ci-queue-row"
        const val OVERVIEW = "ci-overview"
        const val NEEDS = "ci-needs"
        const val NEEDS_ROW = "ci-needs-row"
        const val RUNNING = "ci-running"
        const val LIVE_ROW = "ci-live-row"
        const val KIND_FILTER = "ci-filter-kind"
        const val QUEUE_QUIET = "ci-queue-quiet"
        const val QUEUE_FLAKES = "ci-queue-flakes"
        const val FLAKE_ROW = "ci-flake-row"
    }

    /** ci-page.json `statusTones`: THE status table (running = the only
     *  blue `info` mark; queued and cancelled stay neutral), from the core. */
    val STATUS_TONES: Map<CiRun.RunStatus, Pair<PrChecks.Glyph, String>> by lazy {
        listOf(CiRun.RunStatus.Passed, CiRun.RunStatus.Failed, CiRun.RunStatus.Running, CiRun.RunStatus.Queued, CiRun.RunStatus.Cancelled)
            .associateWith { status -> ciPageStatusTone(status.toDc()).let { glyphOf(it.glyph) to it.tone } }
    }

    /** ci-page.json `limits`. */
    const val LIMIT_RUNS = 100
    const val RUNNER_ONLINE_MS = 120_000L
    const val LIMIT_HISTORY = 10
    const val HISTORY_HOURS = 48
    const val ETA_SAMPLES = 3
    const val LIMIT_FLAKES = 20

    data class Run(
        val id: String,
        val repositoryId: String,
        val number: Int,
        val name: String,
        val sha: String,
        val ref: String?,
        val trigger: String,
        val state: String,
        val pullRequestId: String?,
        val createdByUserId: String?,
        val provider: String,
        val startedAt: String?,
        val completedAt: String?,
        val createdAt: String,
        /** What the run is about (`ci_runs.title`). */
        val title: String? = null,
        /** #EXP-2214: the merge queue run it tests (`ci_runs.merge_train_id`). */
        val mergeTrainId: String? = null,
    )

    data class Job(
        /** #EXP-2214: the Sent back row's Open log names a job. */
        val id: String,
        val runId: String,
        val check: String,
        val status: String,
        val conclusion: String?,
        val runsOn: List<String>,
        val runnerDeviceId: String?,
        val provider: String,
    )

    /** [defaultBranch] (#EXP-2214): a push to it is a release run (null = `main`). */
    data class Repo(val id: String, val fullName: String, val defaultBranch: String? = null)

    data class Pr(
        val id: String,
        val number: Int,
        val title: String,
        val repositoryId: String,
        val rootSessionId: String?,
        val base: String,
        /** #EXP-2214: open | draft | merged | closed. */
        val state: String,
        val mergeState: String?,
        /** What a `checks` PR waits for (merge-train.json `mergeWait`). */
        val mergeWait: String?,
        /** person | bounces | timeout | no_checks | conflict. */
        val mergeHold: String?,
        val mergeNow: Boolean,
        val mergeAttempts: Int,
        val mergePosition: Int?,
        val mergeTrainId: String?,
    )

    /** #EXP-2214: one merge queue run (`merge_trains`, the synced columns). */
    data class Train(
        val id: String,
        val repositoryId: String,
        val base: String,
        val baseSha: String?,
        /** PR ids per unit (a stack bottom first). */
        val units: List<List<String>>,
        val state: String,
        val attempt: Int,
        val bisectOf: String?,
        /** The bisect halves still to test after it. */
        val pending: List<List<List<String>>>,
        val untested: Boolean,
        val testedSha: String?,
        val createdAt: String,
        val finishedAt: String?,
    )

    /** #EXP-2214: one row of the queue's history (`merge_train_events`). */
    data class TrainEvent(
        val id: String,
        val repositoryId: String,
        val pullRequestId: String,
        val mergeTrainId: String?,
        /** landed | failing | conflict | held | merge_now | resumed. */
        val kind: String,
        val base: String,
        val attempt: Int,
        val reason: String?,
        val checks: List<String>,
        val ciJobId: String?,
        val jobUrl: String?,
        val files: List<String>,
        val sha: String?,
        val byUserId: String?,
        val createdAt: String,
    )

    /** A session row: its starter. */
    data class Session(val id: String, val userId: String)

    /** A person a run names (its author), from the users shape. */
    data class User(val id: String, val name: String, val image: String?)

    data class Runner(
        val id: String,
        val label: String,
        val platform: String?,
        val labels: List<String>,
        val slots: Int,
        val lastSeenAt: String?,
    )

    data class Input(
        val runs: List<Run> = emptyList(),
        val jobs: List<Job> = emptyList(),
        val repos: List<Repo> = emptyList(),
        val pullRequests: List<Pr> = emptyList(),
        val sessions: List<Session> = emptyList(),
        val runners: List<Runner> = emptyList(),
        val users: List<User> = emptyList(),
        /** #EXP-2214: the merge queue's runs and history. */
        val trains: List<Train> = emptyList(),
        val trainEvents: List<TrainEvent> = emptyList(),
        val viewerId: String = "",
        val now: String = "",
        /** The viewer's clock offset from UTC (Today / Yesterday). */
        val utcOffsetMinutes: Int = 0,
        /** #EXP-2580: the flake registry (`ci.flakes`, read on open, not synced; empty = none). */
        val flakes: List<Flake> = emptyList(),
    )

    /** #EXP-2580: one registry row: a train check that passed on its retry. */
    data class Flake(val repositoryId: String, val name: String, val flakes: Int, val lastSeenAt: String)

    /** #EXP-2580: a Flaky checks row; [repo] = the repository's last segment,
     *  null on the repo page (one repository). */
    data class FlakeRow(val id: String, val title: String, val repo: String?, val badge: String, val lastSeenAt: String)

    data class RunFilter(val status: String = "all", val repositoryId: String? = null, val source: String? = null)

    data class RunListRow(
        val id: String,
        val status: CiRun.RunStatus,
        val statusLabel: String,
        val glyph: PrChecks.Glyph,
        val tone: String,
        /** A tag run's tag, else the commit / PR line, else the merge queue
         *  batch (#EXP-2247: finished, `Merge queue: #a, #b`), else the pipeline. */
        val title: String,
        /** `name #n`. */
        val workflow: String,
        val repositoryId: String,
        val repository: String,
        val repo: String,
        val ref: String,
        val sha: String,
        val trigger: String,
        val source: String,
        val sourceLabel: String,
        val sourceIcon: String,
        val duration: String?,
        /** When it started, else when it was queued. */
        val at: String,
        val author: User?,
        /** #EXP-2247: what it is for ([runKind]). */
        val kind: String,
        /** Its pull request's `#n`, else null. */
        val identifier: String?,
        /** Wide: `#n · repo · kind · workflow`. */
        val subtitle: String,
        /** Phones: `#n · repo · duration` (else copy.waitingForRunner); no trailing text. */
        val phoneSubtitle: String,
    )

    /** [id] = the local day `yyyy-mm-dd`. */
    data class RunGroup(val id: String, val title: String, val rows: List<RunListRow>)

    data class RunnerChip(val label: String, val online: Boolean)

    data class Option(val label: String, val value: String)

    data class RunnerRow(
        val id: String,
        val title: String,
        val subtitle: String,
        val online: Boolean,
        val busy: String?,
        val queue: String?,
        val offlineSince: String?,
    )

    /** #EXP-2247: one Needs you row, a thing waiting on the viewer with its one action. */
    data class NeedsRow(
        /** `pr.<id>` | `run.<id>`. */
        val id: String,
        val pullRequestId: String?,
        /** The run a press opens; null = the press opens the PR. */
        val runId: String?,
        val title: String,
        /** Wide: `#n · repo · what happened`. */
        val subtitle: String,
        /** Phones: `#n · what happened`. */
        val phoneSubtitle: String,
        val glyph: String,
        /** neutral | info | success | danger | warning. */
        val tone: String,
        /** `open-log` | `resume` | null. */
        val action: String?,
        val jobId: String?,
        val url: String?,
        /** When it happened (the order). */
        val at: String,
    )

    /** #EXP-2247: one Running now row: a live merge queue run, or a live run of any other kind. */
    data class LiveRow(
        /** `train.<id>` | `run.<id>`. */
        val id: String,
        val title: String,
        val subtitle: String,
        val phoneSubtitle: String,
        val glyph: PrChecks.Glyph,
        val tone: String,
        /** Wide trailing: the ETA, else the elapsed time (a train), the duration, else copy.waitingForRunner. */
        val meta: String,
        /** 0–99 against the typical run (a train with history), else null. */
        val progress: Int?,
        val runId: String?,
    )

    data class QueueMember(val pullRequestId: String, val identifier: String, val title: String, val author: User?)

    /** The run testing now. */
    data class QueueNow(
        val trainId: String,
        val title: String,
        val subtitle: String,
        val members: List<QueueMember>,
        val status: CiRun.RunStatus,
        val runId: String?,
        val elapsed: String,
        val eta: String?,
        val progress: Int?,
    )

    data class QueueRow(
        val id: String,
        val pullRequestId: String,
        val identifier: String,
        val title: String,
        /** #EXP-2247: `#n · what` (no pills). */
        val subtitle: String,
        /** An icon name (`ci-queued`, `zap`, `pr-conflict` …). */
        val glyph: String,
        /** neutral | info | success | danger | warning. */
        val tone: String,
        val at: String?,
        /** `open-log` | `resume` | null. */
        val action: String?,
        val runId: String?,
        val jobId: String?,
        val url: String?,
        /** Up next: the ⋯ menu (Merge now, Hold). */
        val menu: Boolean,
    )

    data class QueueRepo(
        val repositoryId: String,
        val title: String,
        /** #EXP-2247: `into main · 2 landed today · typical run 7m 0s`. */
        val caption: String,
        /** Phones: `main · 2 landed today`. */
        val phoneCaption: String,
        /** The PRs testing + up next (the tab's count). */
        val inQueue: Int,
        /** Nothing testing, up next, not ready or sent back: folded into Quiet. */
        val quiet: Boolean,
        val quietCaption: String,
        val testing: List<QueueNow>,
        val upNext: List<QueueRow>,
        val waiting: List<QueueRow>,
        val sentBack: List<QueueRow>,
        val landed: List<QueueRow>,
    )

    data class Eta(val eta: String, val progress: Int)

    /** #EXP-2247 tab counts: the Needs you rows, the queue's PRs, the runners. */
    data class TabCounts(val overview: Int, val train: Int, val runners: Int) {
        fun of(tab: String): Int = when (tab) {
            "overview" -> overview
            "train" -> train
            else -> runners
        }
    }

    data class RunOutcome(
        val pullRequestId: String,
        val identifier: String,
        val title: String,
        val text: String,
        val glyph: String,
        val tone: String,
        /** A failing PR's red job IN THIS RUN (Open log selects it). */
        val jobId: String?,
    )

    /** `runContextCases`: why the run exists ([kind] = train | pull_request | release | branch). */
    data class RunContext(
        val kind: String,
        val badge: String,
        val title: String?,
        val caption: String?,
        val outcome: List<RunOutcome>,
    )

    // ── the calls (one core call each) ──────────────────────────────────

    /** A run's source; anything but `github` is ours. */
    fun source(provider: String?): String = ciPageSource(provider ?: "").wire

    /** `mine`: the viewer started it, or its PR's chat is the viewer's. */
    fun isMine(run: Run, viewerId: String, pullRequests: List<Pr>, sessions: List<Session>): Boolean =
        ciPageIsMine(run.toDc(), viewerId, pullRequests.map { it.toDc() }, sessions.map { it.toDc() })

    /** #EXP-2214 (`kindCases`): what a run is for: `train` | `pull_request` | `release` | `branch`. */
    fun runKind(trigger: String, mergeTrainId: String?, ref: String?, pullRequestId: String?, repositoryId: String, repos: List<Repo>): String =
        runKind(
            Run(
                id = "", repositoryId = repositoryId, number = 0, name = "", sha = "", ref = ref, trigger = trigger, state = "",
                pullRequestId = pullRequestId, createdByUserId = null, provider = "", startedAt = null, completedAt = null,
                createdAt = "", mergeTrainId = mergeTrainId,
            ),
            repos,
        )

    fun runKind(run: Run, repos: List<Repo>): String = ciPageRunKind(run.toDc(), repos.map { it.toDc() }).wire

    fun repoName(repos: List<Repo>, id: String): String = ciPageRepoName(repos.map { it.toDc() }, id)

    /** One row of the list (both form factors' strings). */
    fun runRow(run: Run, input: Input): RunListRow = ciPageRunRow(run.toDc(), input.toDc()).fromDc()

    /** The filter's runs (of [kinds] when given), newest first, at most [LIMIT_RUNS]. */
    fun runList(input: Input, filter: RunFilter, kinds: List<String>? = null): List<RunListRow> =
        ciPageRunList(input.toDc(), filter.toDc(), kinds?.toDcKinds()).map { it.fromDc() }

    /** A day's section title: Today, Yesterday, else `27 Nov` (+ the year
     *  when it is not this year's). */
    fun dayTitle(day: String, now: String, offsetMinutes: Int): String = ciPageDayTitle(day, now, offsetMinutes.toLong())

    /** #EXP-2247: the overview's history: the FINISHED runs of the filter
     *  (the live ones are Running now), one section per local day, newest first. */
    fun runGroups(input: Input, filter: RunFilter, kinds: List<String>? = null): List<RunGroup> =
        ciPageRunGroups(input.toDc(), filter.toDc(), kinds?.toDcKinds()).map { g -> RunGroup(g.id, g.title, g.rows.map { it.fromDc() }) }

    /** `All repositories`, then every repository with a run, by name. */
    fun repoOptions(input: Input): List<Option> = ciPageRepoOptions(input.toDc()).map { Option(it.label, it.value) }

    /** The toolbar's runner chip (it opens the Runners tab); null without runners. */
    fun runnerChip(input: Input): RunnerChip? = ciPageRunnerChip(input.toDc())?.let { RunnerChip(it.label, it.online) }

    /** NEEDS YOU (`needsCases`): what waits on the viewer, newest first. */
    fun needsYou(input: Input): List<NeedsRow> = ciPageNeedsYou(input.toDc()).map { it.fromDc() }

    /** nav-badges.json destination `ci` (#EXP-2247): the Needs you rows,
     *  `attention`; none = no badge (live runs never badge). */
    fun badge(input: Input): NavBadges.Badge = ciPageBadge(input.toDc()).let {
        NavBadges.Badge(it.count.toInt(), if (it.tone == "muted") NavBadges.Tone.Muted else NavBadges.Tone.Attention)
    }

    /** RUNNING NOW (`runningCases`): the live merge queue runs, then the
     *  running and queued runs that are not the queue's. [repositoryId] limits both. */
    fun runningNow(input: Input, repositoryId: String? = null): List<LiveRow> = ciPageRunningNow(input.toDc(), repositoryId).map { it.fromDc() }

    /** The median of the repository's finished green merge queue runs, null
     *  with fewer than [ETA_SAMPLES]. */
    fun typicalTrainMs(input: Input, repositoryId: String): Long? = ciPageTypicalTrainMs(input.toDc(), repositoryId)

    /** `etaCases`: what is left of a run going [elapsedMs] against the typical run. */
    fun trainEta(typicalMs: Long?, elapsedMs: Long): Eta? = ciPageTrainEta(typicalMs, elapsedMs)?.let { Eta(it.eta, it.progress.toInt()) }

    /** THE MERGE QUEUE TAB (`queueCases`), per repository by name. */
    fun queue(input: Input): List<QueueRepo> = ciPageQueue(input.toDc()).map { it.fromDc() }

    /** A runner's labels: its OS, then its own lower-cased. */
    fun runnerLabels(runner: Runner): List<String> = ciPageRunnerLabels(runner.toDc())

    /** The Runners tab: online first, then by name. */
    fun runnerRows(input: Input): List<RunnerRow> = ciPageRunnerRows(input.toDc()).map { it.fromDc() }

    /**
     * #EXP-2580 `ciFlakeRows` (ci-page.json FLAKY CHECKS): most flakes first,
     * then the newest lastSeenAt, then by name, at most [LIMIT_FLAKES]; one
     * repository's on the repo page. Kotlin, not a core call: the registry
     * is not synced (it never enters the core's input) and the list stays
     * under the crossing's cost (domain-ffi README); `CiPageTest` replays
     * `flakeCases`, the desktop core the same cases.
     */
    fun flakeRows(input: Input, repositoryId: String? = null): List<FlakeRow> {
        val rows = input.flakes
            .filter { repositoryId == null || it.repositoryId == repositoryId }
            .sortedWith(compareByDescending<Flake> { it.flakes }.thenByDescending { it.lastSeenAt }.thenBy { it.name })
            .take(LIMIT_FLAKES)
        if (rows.isEmpty()) return emptyList()
        val repos = input.repos.map { it.toDc() }
        return rows.map { flake ->
            FlakeRow(
                id = "${flake.repositoryId}:${flake.name}",
                title = flake.name,
                repo = if (repositoryId == null) ciPageRepoName(repos, flake.repositoryId).substringAfterLast('/') else null,
                badge = if (flake.flakes == 1) Copy.Flakes.ONE else Copy.Flakes.OTHER.replace("{count}", flake.flakes.toString()),
                lastSeenAt = flake.lastSeenAt,
            )
        }
    }

    /** #EXP-2247 tab counts (0 = none): the Needs you rows, the merge
     *  queue's PRs (testing + up next), the runners. */
    fun tabCounts(input: Input): TabCounts = ciPageTabCounts(input.toDc()).fromDc()

    /** #EXP-2452: what ONE tab reads ([tab] overview | train | runners), from
     *  ONE core call: the rows cross once per recompute, not once per section.
     *  The other tabs' parts are empty; [repositoryId] narrows Running now. */
    data class Snapshot(
        val tabCounts: TabCounts,
        val repoOptions: List<Option>,
        val runnerChip: RunnerChip?,
        val runGroups: List<RunGroup>,
        val needsYou: List<NeedsRow>,
        val runningNow: List<LiveRow>,
        val queue: List<QueueRepo>,
        val runnerRows: List<RunnerRow>,
    )

    fun snapshot(input: Input, tab: String, filter: RunFilter = RunFilter(), kinds: List<String>? = null, repositoryId: String? = null): Snapshot =
        ciPageSnapshot(input.toDc(), tabOf(tab), filter.toDc(), kinds?.toDcKinds(), repositoryId).fromDc()

    /**
     * #EXP-2452: the page's rows held by the core across recomputes. A
     * screen keeps one ([close] it when the screen goes). [snapshot] is ONE
     * call carrying the tab, the filter, the clock and a patch of the rows
     * that changed since the last call (by identity, then equality:
     * [com.exponential.app.data.ci.CiPageSource] keeps an unchanged row's
     * instance), so a clock tick or a tab switch crosses no rows.
     */
    class Index : AutoCloseable {
        private val core = DcCiPageIndex()
        private var last: Input? = null

        /** [CiPage.snapshot] of [input], over the rows the core holds. */
        @Synchronized
        fun snapshot(input: Input, tab: String, filter: RunFilter = RunFilter(), kinds: List<String>? = null, repositoryId: String? = null): Snapshot {
            val query = DcCiPageQuery(tabOf(tab), filter.toDc(), kinds?.toDcKinds(), repositoryId, input.now, input.utcOffsetMinutes.toLong())
            val was = last
            last = null // a failure leaves the core unknown: the next call sends every table whole
            val snap = try {
                core.snapshot(query, patch(input, was))
            } catch (_: DcException.Stale) {
                core.snapshot(query, patch(input, null))
            }
            last = input
            return snap.fromDc()
        }

        private fun patch(input: Input, was: Input?) = DcCiPagePatch(
            viewerId = input.viewerId.takeIf { it != was?.viewerId },
            runs = edit(input.runs, was?.runs, Run::id) { o, r, d, a -> DcCiRunsPatch(o, r, d.map { it.toDc() }, a) },
            jobs = edit(input.jobs, was?.jobs, Job::id) { o, r, d, a -> DcCiJobsPatch(o, r, d.map { it.toDc() }, a) },
            repos = edit(input.repos, was?.repos, Repo::id) { o, r, d, a -> DcCiReposPatch(o, r, d.map { it.toDc() }, a) },
            pullRequests = edit(input.pullRequests, was?.pullRequests, Pr::id) { o, r, d, a -> DcCiPullRequestsPatch(o, r, d.map { it.toDc() }, a) },
            sessions = edit(input.sessions, was?.sessions, Session::id) { o, r, d, a -> DcCiSessionsPatch(o, r, d.map { it.toDc() }, a) },
            runners = edit(input.runners, was?.runners, Runner::id) { o, r, d, a -> DcCiRunnersPatch(o, r, d.map { it.toDc() }, a) },
            users = edit(input.users, was?.users, User::id) { o, r, d, a -> DcCiUsersPatch(o, r, d.map { it.toDc() }, a) },
            trains = edit(input.trains, was?.trains, Train::id) { o, r, d, a -> DcCiTrainsPatch(o, r, d.map { it.toDc() }, a) },
            trainEvents = edit(input.trainEvents, was?.trainEvents, TrainEvent::id) { o, r, d, a -> DcCiTrainEventsPatch(o, r, d.map { it.toDc() }, a) },
        )

        /**
         * One table's patch (null = unchanged): the rows in place when the
         * ids kept their places; edits (removed ids, new rows at their index,
         * changed rows) when the rows kept their relative order; else the
         * whole order + the new and changed rows. [make] = (order, removed, rows, at).
         */
        private fun <T : Any, P> edit(rows: List<T>, was: List<T>?, id: (T) -> String, make: (List<String>?, List<String>, List<T>, List<Long>) -> P): P? {
            if (rows === was) return null
            if (was == null) return make(rows.map(id), emptyList(), rows, emptyList())
            if (rows.size == was.size && rows.indices.all { rows[it] === was[it] || id(rows[it]) == id(was[it]) }) {
                val changed = rows.filterIndexed { i, row -> row !== was[i] && row != was[i] }
                return if (changed.isEmpty()) null else make(null, emptyList(), changed, List(changed.size) { -1L })
            }
            merge(rows, was, id)?.let { (removed, out, at) -> return make(null, removed, out, at) }
            val before = HashMap<String, T>(was.size * 2).apply { was.forEach { put(id(it), it) } }
            val now = HashSet<String>(rows.size * 2).apply { rows.forEach { add(id(it)) } }
            val removed = was.mapNotNull { id(it).takeUnless(now::contains) }
            // The rows both lists hold, in the same relative order?
            val kept = rows.asSequence().map(id).filter(before::containsKey).iterator()
            val keptOrder = was.all { old -> id(old) !in now || (kept.hasNext() && kept.next() == id(old)) } && !kept.hasNext()
            val out = ArrayList<T>()
            val at = ArrayList<Long>()
            rows.forEachIndexed { i, row ->
                val old = before[id(row)]
                if (old == null) { out += row; at += i.toLong() } else if (old !== row && old != row) { out += row; at += -1L }
            }
            if (!keptOrder) return make(rows.map(id), emptyList(), out, emptyList())
            return make(null, removed, out, at)
        }

        /** The usual sync (a few rows arrive or leave, the rest keep their
         *  order) without hashing a table: one walk over both lists, looking
         *  [LOOKAHEAD] rows ahead at a mismatch; null = not that shape. */
        private fun <T : Any> merge(rows: List<T>, was: List<T>, id: (T) -> String): Triple<List<String>, List<T>, List<Long>>? {
            val removed = ArrayList<String>()
            val out = ArrayList<T>()
            val at = ArrayList<Long>()
            var i = 0
            var j = 0
            fun same(a: T, b: T) = a === b || id(a) == id(b)
            while (i < rows.size || j < was.size) {
                if (i < rows.size && j < was.size && same(rows[i], was[j])) {
                    if (rows[i] !== was[j] && rows[i] != was[j]) { out += rows[i]; at += -1L }
                    i++; j++
                    continue
                }
                // rows[i] new (was[j] turns up a little later in rows)?
                val inserted = (1..LOOKAHEAD).firstOrNull { k -> j < was.size && i + k < rows.size && same(rows[i + k], was[j]) }
                    ?: if (j >= was.size) rows.size - i else null
                // or was[j] gone (rows[i] turns up a little later in was)?
                val gone = (1..LOOKAHEAD).firstOrNull { k -> i < rows.size && j + k < was.size && same(rows[i], was[j + k]) }
                    ?: if (i >= rows.size) was.size - j else null
                when {
                    inserted != null && (gone == null || inserted <= gone) -> repeat(inserted) { out += rows[i]; at += i.toLong(); i++ }
                    gone != null -> repeat(gone) { removed += id(was[j]); j++ }
                    else -> return null
                }
            }
            // An id inserted here that also left elsewhere is a move: not this shape.
            if (removed.isNotEmpty() && at.any { it >= 0 }) {
                val left = removed.toHashSet()
                if (out.indices.any { at[it] >= 0 && id(out[it]) in left }) return null
            }
            return Triple(removed, out, at)
        }

        override fun close() = core.close()
    }

    private const val LOOKAHEAD = 8

    private fun tabOf(tab: String): DcCiTab = when (tab) {
        "train" -> DcCiTab.TRAIN
        "runners" -> DcCiTab.RUNNERS
        else -> DcCiTab.OVERVIEW
    }

    private fun DcCiPageSnapshot.fromDc(): Snapshot {
        val s = this
        return Snapshot(
            tabCounts = s.tabCounts.fromDc(),
            repoOptions = s.repoOptions.map { Option(it.label, it.value) },
            runnerChip = s.runnerChip?.let { RunnerChip(it.label, it.online) },
            runGroups = s.runGroups.map { g -> RunGroup(g.id, g.title, g.rows.map { it.fromDc() }) },
            needsYou = s.needsYou.map { it.fromDc() },
            runningNow = s.runningNow.map { it.fromDc() },
            queue = s.queue.map { it.fromDc() },
            runnerRows = s.runnerRows.map { it.fromDc() },
        )
    }

    /** `runContextCases`: what the run page says about WHY the run exists. */
    fun runContext(run: Run, input: Input): RunContext = ciPageRunContext(run.toDc(), input.toDc()).let { c ->
        RunContext(
            kind = c.kind.wire, badge = c.badge, title = c.title, caption = c.caption,
            outcome = c.outcome.map { RunOutcome(it.pullRequestId, it.identifier, it.title, it.text, it.glyph, it.tone, it.jobId) },
        )
    }

    // ── to and from the binding's records ───────────────────────────────

    private fun Run.toDc() = DcCiPageRun(
        id = id, repositoryId = repositoryId, number = number.toLong(), name = name, sha = sha, refName = ref, trigger = trigger,
        state = state, pullRequestId = pullRequestId, createdByUserId = createdByUserId, provider = provider, startedAt = startedAt,
        completedAt = completedAt, createdAt = createdAt, title = title, mergeTrainId = mergeTrainId,
    )

    private fun Job.toDc() = DcCiPageJob(id, runId, check, status, conclusion, runsOn, runnerDeviceId, provider)

    private fun Repo.toDc() = DcCiPageRepo(id, fullName, defaultBranch)

    private fun Pr.toDc() = DcCiPagePr(
        id = id, number = number.toLong(), title = title, repositoryId = repositoryId, rootSessionId = rootSessionId, base = base,
        state = state, mergeState = mergeState, mergeWait = mergeWait, mergeHold = mergeHold, mergeNow = mergeNow,
        mergeAttempts = mergeAttempts.toLong(), mergePosition = mergePosition?.toLong(), mergeTrainId = mergeTrainId,
    )

    private fun Train.toDc() = DcCiPageTrain(
        id = id, repositoryId = repositoryId, base = base, baseSha = baseSha, units = units, state = state, attempt = attempt.toLong(),
        bisectOf = bisectOf, pending = pending, untested = untested, testedSha = testedSha, createdAt = createdAt, finishedAt = finishedAt,
    )

    private fun TrainEvent.toDc() = DcCiPageTrainEvent(
        id = id, repositoryId = repositoryId, pullRequestId = pullRequestId, mergeTrainId = mergeTrainId, kind = kind, base = base,
        attempt = attempt.toLong(), reason = reason, checks = checks, ciJobId = ciJobId, jobUrl = jobUrl, files = files, sha = sha,
        byUserId = byUserId, createdAt = createdAt,
    )

    private fun Session.toDc() = DcCiPageSession(id, userId)

    private fun User.toDc() = DcCiPageUser(id, name, image)

    private fun DcCiPageUser.fromDc() = User(id, name, image)

    private fun Runner.toDc() = DcCiPageRunner(id, label, platform, labels, slots.toLong(), lastSeenAt)

    private fun Input.toDc() = DcCiPageInput(
        runs = runs.map { it.toDc() },
        jobs = jobs.map { it.toDc() },
        repos = repos.map { it.toDc() },
        pullRequests = pullRequests.map { it.toDc() },
        sessions = sessions.map { it.toDc() },
        runners = runners.map { it.toDc() },
        users = users.map { it.toDc() },
        trains = trains.map { it.toDc() },
        trainEvents = trainEvents.map { it.toDc() },
        viewerId = viewerId,
        now = now,
        utcOffsetMinutes = utcOffsetMinutes.toLong(),
    )

    /** `all` (or anything unknown) = no status filter. */
    private fun RunFilter.toDc() = DcCiRunFilter(
        status = when (status) {
            "running" -> DcCiFilter.RUNNING
            "failed" -> DcCiFilter.FAILED
            "mine" -> DcCiFilter.MINE
            else -> null
        },
        repositoryId = repositoryId,
        source = source?.let { if (it == "github") DcCiSource.GITHUB else DcCiSource.EXPONENTIAL },
    )

    private val DcCiRunKind.wire: String
        get() = when (this) {
            DcCiRunKind.TRAIN -> "train"
            DcCiRunKind.PULL_REQUEST -> "pull_request"
            DcCiRunKind.RELEASE -> "release"
            DcCiRunKind.BRANCH -> "branch"
        }

    /** Unknown kinds match no run, so they drop out. */
    private fun List<String>.toDcKinds(): List<DcCiRunKind> = mapNotNull { kind -> DcCiRunKind.entries.firstOrNull { it.wire == kind } }

    private val DcCiSource.wire: String
        get() = if (this == DcCiSource.GITHUB) "github" else "exponential"

    private fun CiRun.RunStatus.toDc(): DcCiRunStatus = when (this) {
        CiRun.RunStatus.Queued -> DcCiRunStatus.QUEUED
        CiRun.RunStatus.Running -> DcCiRunStatus.RUNNING
        CiRun.RunStatus.Passed -> DcCiRunStatus.PASSED
        CiRun.RunStatus.Failed -> DcCiRunStatus.FAILED
        CiRun.RunStatus.Cancelled -> DcCiRunStatus.CANCELLED
    }

    private fun statusOf(wire: String): CiRun.RunStatus = CiRun.RunStatus.entries.first { it.wire == wire }

    private fun glyphOf(wire: String): PrChecks.Glyph = PrChecks.Glyph.entries.first { it.wire == wire }

    private fun DcCiRunListRow.fromDc() = RunListRow(
        id = id, status = statusOf(status), statusLabel = statusLabel, glyph = glyphOf(glyph), tone = tone, title = title,
        workflow = workflow, repositoryId = repositoryId, repository = repository, repo = repo, ref = refName, sha = sha,
        trigger = trigger, source = source, sourceLabel = sourceLabel, sourceIcon = sourceIcon, duration = duration, at = at,
        author = author?.fromDc(), kind = kind.wire, identifier = identifier, subtitle = subtitle, phoneSubtitle = phoneSubtitle,
    )

    private fun DcCiNeedsRow.fromDc() = NeedsRow(
        id = id, pullRequestId = pullRequestId, runId = runId, title = title, subtitle = subtitle,
        phoneSubtitle = phoneSubtitle, glyph = glyph, tone = tone, action = action, jobId = jobId, url = url, at = at,
    )

    private fun DcCiLiveRow.fromDc() = LiveRow(
        id = id, title = title, subtitle = subtitle, phoneSubtitle = phoneSubtitle, glyph = glyphOf(glyph),
        tone = tone, meta = meta, progress = progress?.toInt(), runId = runId,
    )

    private fun DcCiRunnerRow.fromDc() = RunnerRow(id, title, subtitle, online, busy, queue, offlineSince)

    private fun DcCiTabCounts.fromDc() = TabCounts(overview = overview.toInt(), train = train.toInt(), runners = runners.toInt())

    private fun DcCiQueueRepo.fromDc() = QueueRepo(
        repositoryId = repositoryId, title = title, caption = caption, phoneCaption = phoneCaption,
        inQueue = inQueue.toInt(), quiet = quiet, quietCaption = quietCaption,
        testing = testing.map { n ->
            QueueNow(
                trainId = n.trainId, title = n.title, subtitle = n.subtitle,
                members = n.members.map { QueueMember(it.pullRequestId, it.identifier, it.title, it.author?.fromDc()) },
                status = statusOf(n.status), runId = n.runId, elapsed = n.elapsed, eta = n.eta, progress = n.progress?.toInt(),
            )
        },
        upNext = upNext.map { it.fromDc() },
        waiting = waiting.map { it.fromDc() },
        sentBack = sentBack.map { it.fromDc() },
        landed = landed.map { it.fromDc() },
    )

    private fun DcCiQueueRow.fromDc() = QueueRow(
        id = id, pullRequestId = pullRequestId, identifier = identifier, title = title, subtitle = subtitle, glyph = glyph,
        tone = tone, at = at, action = action, runId = runId, jobId = jobId, url = url, menu = menu,
    )
}
