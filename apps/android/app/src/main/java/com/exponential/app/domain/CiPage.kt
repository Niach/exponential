package com.exponential.app.domain

import at.exponential.domain.ffi.*
import at.exponential.domain.ffi.DcFast.ciPageCopy
import at.exponential.domain.ffi.DcFast.ciPageDayTitle
import at.exponential.domain.ffi.DcFast.ciPageIsMine
import at.exponential.domain.ffi.DcFast.ciPageRepoName
import at.exponential.domain.ffi.DcFast.ciPageRunContext
import at.exponential.domain.ffi.DcFast.ciPageRunGroups
import at.exponential.domain.ffi.DcFast.ciPageRunKind
import at.exponential.domain.ffi.DcFast.ciPageRunList
import at.exponential.domain.ffi.DcFast.ciPageRunRow
import at.exponential.domain.ffi.DcFast.ciPageRunningJobs
import at.exponential.domain.ffi.DcFast.ciPageRuns
import at.exponential.domain.ffi.DcFast.ciPageRunsSnapshot
import at.exponential.domain.ffi.DcFast.ciPageSource
import at.exponential.domain.ffi.DcFast.ciPageStatusTone

/**
 * #EXP-2172 (fixtures/ci-page.json): THE CI page (one root destination across
 * every member team) and its badge. #EXP-2665 (supersedes the tabs, Needs you,
 * the merge queue and runners panels): ONE runs list like GitHub Actions
 * ([runsSnapshot], `ciRuns`) under Status / Repository / Branch / Event
 * pickers; the badge = the running jobs ([runningJobs], muted).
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
        val UNKNOWN_REPOSITORY: String by lazy { ciPageCopy("unknownRepository") }

        /** #EXP-2665 copy.runs: THE runs list's pickers and empty states. */
        object Runs {
            val FILTER_LABELS: Map<String, String> by lazy { map("runs.filterLabels", listOf("status", "repository", "branch", "event")) }
            val STATUSES: Map<String, String> by lazy { map("runs.statuses", RUNS_STATUSES) }
            val EVENTS: Map<String, String> by lazy { map("runs.events", KIND_FILTERS) }
            val EMPTY: String by lazy { ciPageCopy("runs.empty") }
            val FILTERED: String by lazy { ciPageCopy("runs.filtered") }
        }

        /** copy.queue: the run page's What happened. */
        object Queue {
            val OPEN_LOG: String by lazy { ciPageCopy("queue.openLog") }
            val WHAT_HAPPENED: String by lazy { ciPageCopy("queue.whatHappened") }
        }
    }

    /** #EXP-2665 the Event picker (ciRunKind; `all` = every kind). */
    val KIND_FILTERS = listOf("all", "pull_request", "train", "release", "branch")

    /** #EXP-2665 the Status picker (`CI_RUNS_STATUSES`; `all` = none). */
    val RUNS_STATUSES = listOf("all", "running", "queued", "passed", "failed", "cancelled")

    /** ci-page.json `testIds`. */
    object TestIds {
        const val PAGE = "ci-page"
        const val STATUS_FILTER = "ci-filter-status"
        const val REPO_FILTER = "ci-filter-repo"
        const val BRANCH_FILTER = "ci-filter-branch"
        const val EVENT_FILTER = "ci-filter-event"
        const val RUNS_FILTERS = "ci-runs-filters"
        const val RUNS_LIST = "ci-runs-list"
        const val RUNS_ROW = "ci-runs-row"
    }

    /** ci-page.json `statusTones`: THE status table (running = the only
     *  blue `info` mark; queued and cancelled stay neutral), from the core. */
    val STATUS_TONES: Map<CiRun.RunStatus, Pair<PrChecks.Glyph, String>> by lazy {
        listOf(CiRun.RunStatus.Passed, CiRun.RunStatus.Failed, CiRun.RunStatus.Running, CiRun.RunStatus.Queued, CiRun.RunStatus.Cancelled)
            .associateWith { status -> ciPageStatusTone(status.toDc()).let { glyphOf(it.glyph) to it.tone } }
    }

    /** ci-page.json `limits.runs`. */
    const val LIMIT_RUNS = 100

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
    )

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

    data class Option(val label: String, val value: String)

    /** #EXP-2665 `CiRunsFilter` (null / `all` = none): [event] = ciRunKind. */
    data class RunsFilter(
        val status: String = "all",
        val repositoryId: String? = null,
        val branch: String? = null,
        val event: String = "all",
    )

    /** #EXP-2665 one row of THE runs list: [row] plus its runs-list strings. */
    data class RunsRow(
        val row: RunListRow,
        /** Wide subtitle: `repo · ref · trigger · workflow`. */
        val detail: String,
        /** Phones: `repo · ref` (the age follows, drawn relative). */
        val phoneDetail: String,
        /** The duration, else copy.runs.queued. */
        val meta: String,
    )

    /** #EXP-2665 the runs page's whole read: the rows and the pickers'
     *  options ([repoOptions] empty on the repo page). */
    data class RunsSnapshot(val rows: List<RunsRow>, val repoOptions: List<Option>, val branchOptions: List<Option>)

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

    /** #EXP-2665 THE runs list (`ciRuns`, `runsCases`): running, queued,
     *  then finished newest first, the window's runs of [filter]. */
    fun runs(input: Input, filter: RunsFilter): List<RunsRow> = ciPageRuns(input.toDc(), filter.toDc()).map { it.fromDc() }

    /** #EXP-2665 the rows and pickers in one call ([repositoryId] = the repo
     *  page's one repository). */
    fun runsSnapshot(input: Input, filter: RunsFilter, repositoryId: String? = null): RunsSnapshot =
        ciPageRunsSnapshot(input.toDc(), filter.toDc(), repositoryId).fromDc()

    /** nav-badges.json destination `ci` (#EXP-2665 `ciRunningJobs`): the
     *  in-progress jobs of the pending runs, muted; 0 = no badge. */
    fun runningJobs(input: Input): NavBadges.Badge = ciPageRunningJobs(input.runs.map { it.toDc() }, input.jobs.map { it.toDc() }).let {
        NavBadges.badge(it.count.toInt(), attention = false)
    }

    /**
     * #EXP-2452: the page's rows held by the core across recomputes. A
     * screen keeps one ([close] it when the screen goes). [runs] is ONE
     * call carrying the filter, the clock and a patch of the rows
     * that changed since the last call (by identity, then equality:
     * [com.exponential.app.data.ci.CiPageSource] keeps an unchanged row's
     * instance), so a clock tick or a picker change crosses no rows.
     */
    class Index : AutoCloseable {
        private val core = DcCiPageIndex()
        private var last: Input? = null

        /** [CiPage.runsSnapshot] of [input], over the rows the core holds. */
        @Synchronized
        fun runs(input: Input, filter: RunsFilter, repositoryId: String? = null): RunsSnapshot {
            val query = DcCiRunsQuery(filter.toDc(), repositoryId, input.now)
            val was = last
            last = null // a failure leaves the core unknown: the next call sends every table whole
            val snap = try {
                core.runs(query, patch(input, was))
            } catch (_: DcException.Stale) {
                core.runs(query, patch(input, null))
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

    private fun DcCiRunsSnapshot.fromDc() = RunsSnapshot(
        rows = rows.map { it.fromDc() },
        repoOptions = repoOptions.map { Option(it.label, it.value) },
        branchOptions = branchOptions.map { Option(it.label, it.value) },
    )

    private fun DcCiRunsRow.fromDc() = RunsRow(row.fromDc(), detail, phoneDetail, meta)

    /** `all` (or anything unknown) = no filter. */
    private fun RunsFilter.toDc() = DcCiRunsFilter(
        status = when (status) {
            "running" -> DcCiRunsStatus.RUNNING
            "queued" -> DcCiRunsStatus.QUEUED
            "passed" -> DcCiRunsStatus.PASSED
            "failed" -> DcCiRunsStatus.FAILED
            "cancelled" -> DcCiRunsStatus.CANCELLED
            else -> DcCiRunsStatus.ALL
        },
        repositoryId = repositoryId,
        branch = branch,
        event = DcCiRunKind.entries.firstOrNull { it.wire == event },
    )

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

}
