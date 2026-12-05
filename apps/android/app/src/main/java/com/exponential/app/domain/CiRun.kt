package com.exponential.app.domain

import at.exponential.domain.ffi.DcCheckGlyph
import at.exponential.domain.ffi.DcCheckTone
import at.exponential.domain.ffi.DcCiJob
import at.exponential.domain.ffi.DcCiJobListRow
import at.exponential.domain.ffi.DcCiPrimary
import at.exponential.domain.ffi.DcCiPullRequest
import at.exponential.domain.ffi.DcCiRun
import at.exponential.domain.ffi.DcCiRunStatus
import at.exponential.domain.ffi.DcCiStep
import at.exponential.domain.ffi.DcCiTone
import at.exponential.domain.ffi.DcCiTraceStatus
import at.exponential.domain.ffi.DcException
import at.exponential.domain.ffi.DcRunnerDevice
import at.exponential.domain.ffi.DcRunnerJob
import at.exponential.domain.ffi.DcRunnerNotice
import at.exponential.domain.ffi.DcRunnerSettings
import at.exponential.domain.ffi.DcFast.ciRunActions
import at.exponential.domain.ffi.DcFast.ciRunChips
import at.exponential.domain.ffi.DcFast.ciRunCopy
import at.exponential.domain.ffi.DcFast.ciRunDefaultJob
import at.exponential.domain.ffi.DcFast.ciRunFailureSummary
import at.exponential.domain.ffi.DcFast.ciRunFixPrompt
import at.exponential.domain.ffi.DcFast.ciRunJobRows
import at.exponential.domain.ffi.DcFast.ciRunJobStatus
import at.exponential.domain.ffi.DcFast.ciRunJobSummary
import at.exponential.domain.ffi.DcFast.ciRunJobsCaption
import at.exponential.domain.ffi.DcFast.ciRunLimits
import at.exponential.domain.ffi.DcFast.ciRunLink
import at.exponential.domain.ffi.DcFast.ciRunLogView
import at.exponential.domain.ffi.DcFast.ciRunStatus
import at.exponential.domain.ffi.DcFast.ciRunStatusTone
import at.exponential.domain.ffi.DcFast.ciRunSteps
import at.exponential.domain.ffi.DcFast.ciRunStepsOf
import at.exponential.domain.ffi.DcFast.ciRunTestId
import at.exponential.domain.ffi.DcFast.ciRunTitle
import at.exponential.domain.ffi.DcFast.runnerCopy
import at.exponential.domain.ffi.DcFast.runnerLimits
import at.exponential.domain.ffi.DcFast.runnerMemoryOptions
import at.exponential.domain.ffi.DcFast.runnerNormalizeLabel
import at.exponential.domain.ffi.DcFast.runnerNotice
import at.exponential.domain.ffi.DcFast.runnerOnboardingLabel
import at.exponential.domain.ffi.DcFast.runnerOnboardingRows
import at.exponential.domain.ffi.DcFast.runnerOsLabel
import at.exponential.domain.ffi.DcFast.runnerRecentJobs
import at.exponential.domain.ffi.DcFast.runnerSettings
import at.exponential.domain.ffi.DcFast.runnerTestId
import at.exponential.domain.ffi.DcFast.runnerTimeoutOptions
import at.exponential.domain.ffi.DcFast.runnerUnsupported

/**
 * #EXP-1617 / #EXP-1804 (fixtures/ci-run.json, fixtures/runner-settings.json):
 * the pure half of the CI run page and of a device's CI runner section.
 * #EXP-2452 (P4b of #EXP-2408): a thin wrapper over the Rust domain core
 * (`domain-ffi`'s `ci_run_*` / `runner_*`, which replay both fixtures); this
 * file only maps the app's types to the binding's `Dc…` records and back.
 */
object CiRun {

    /** ci-run.json `copy`. */
    object Copy {
        val TITLE = ciRunCopy("title")
        val JOBS = ciRunCopy("jobs")
        val STEPS = ciRunCopy("steps")
        val LOG = ciRunCopy("log")
        val RERUN_FAILED = ciRunCopy("rerunFailed")
        val CANCEL = ciRunCopy("cancel")
        val RERUN_ALL = ciRunCopy("rerunAll")
        val MORE = ciRunCopy("more")
        val JOBS_CAPTION: Map<RunStatus, String> =
            listOf(RunStatus.Failed, RunStatus.Running, RunStatus.Queued, RunStatus.Passed, RunStatus.Cancelled)
                .associateWith { ciRunCopy("jobsCaption.${it.wire}") }
        val SUMMARY_FAILED = ciRunCopy("jobSummary.failed")
        val SUMMARY_RUNNING = ciRunCopy("jobSummary.running")
        val SUMMARY_PASSED = ciRunCopy("jobSummary.passed")
        val SUMMARY_QUEUED = ciRunCopy("jobSummary.queued")
        val SUMMARY_SKIPPED = ciRunCopy("jobSummary.skipped")
        val SUMMARY_ON = ciRunCopy("jobSummary.on")
        val FAILURE_TITLE = ciRunCopy("failure.title")
        val FIX = ciRunCopy("fix")
        val OPEN_EXTERNAL = ciRunCopy("openExternal")
        val BREADCRUMB_ROOT = ciRunCopy("breadcrumbRoot")
        val PULL_REQUEST = ciRunCopy("pullRequest")
        val SOURCES: Map<String, String> = listOf("exponential", "github").associateWith { ciRunCopy("sources.$it") }
        val FIX_HEAD = ciRunCopy("fixPrompt.head")
        val FIX_JOB = ciRunCopy("fixPrompt.job")
        val FIX_READ = ciRunCopy("fixPrompt.read")
        val FIX_TAIL = ciRunCopy("fixPrompt.tail")
        /** #EXP-2439: the jobs filter field. */
        const val FILTER_JOBS = "Filter jobs"
        const val NO_JOB_MATCHES = "No job matches"
        val EMPTY_LOG = ciRunCopy("emptyLog")
        val PIPELINE_ERROR = ciRunCopy("pipelineError")
        val NONE = ciRunCopy("none")
        val STATUS: Map<RunStatus, String> = RunStatus.entries.associateWith { ciRunCopy("status.${it.wire}") }
        val REASONS: Map<String, String> =
            listOf("fork", "paths", "needs", "runner_lost", "reused").associateWith { ciRunCopy("reasons.$it") }

        fun title(number: Int): String = ciRunTitle(number.toLong())
    }

    /** ci-run.json `testIds`. */
    object TestIds {
        val PAGE = ciRunTestId("page")
        val JOB_ROW = ciRunTestId("jobRow")
        val STEPS = ciRunTestId("steps")
        val LOG = ciRunTestId("log")
        val RERUN = ciRunTestId("rerun")
        val CANCEL = ciRunTestId("cancel")
        val RERUN_ALL = ciRunTestId("rerunAll")
        val FIX = ciRunTestId("fix")
        val OPEN_EXTERNAL = ciRunTestId("openExternal")
        val BREADCRUMB = ciRunTestId("breadcrumb")
        val SOURCE = ciRunTestId("source")
        val CHIPS = ciRunTestId("chips")
        val MORE = ciRunTestId("more")
        val FAILURE = ciRunTestId("failure")
        val JOB_CARD = ciRunTestId("jobCard")
    }

    private val limits = ciRunLimits()

    /** ci-run.json `liveTailMs`: the log re-read while incomplete. */
    val LIVE_TAIL_MS: Long = limits.liveTailMs

    /** ci-run.json `logMaxLines`. */
    val LOG_MAX_LINES_WIDE: Int = limits.logMaxLinesWide.toInt()
    val LOG_MAX_LINES_PHONE: Int = limits.logMaxLinesPhone.toInt()

    /** ci-run.json `fixLogLines`: the log tail Fix with an agent quotes. */
    val FIX_LOG_LINES: Int = limits.fixLogLines.toInt()

    /** #EXP-2439 ci-run.json `jobFilterAbove`: the jobs filter shows above this many jobs. */
    val JOB_FILTER_ABOVE: Int = limits.jobFilterAbove.toInt()

    enum class RunStatus(val wire: String) {
        Queued("queued"), Running("running"), Passed("passed"), Failed("failed"), Cancelled("cancelled")
    }

    enum class Tone(val wire: String) { Neutral("neutral"), Info("info"), Success("success"), Danger("danger") }

    enum class StepStatus(val wire: String) {
        Pending("pending"), Running("running"), Done("done"), Skipped("skipped"), Error("error")
    }

    /** One step of a job as the runner reports it (epoch ms). */
    data class Step(
        val name: String,
        val status: String,
        val conclusion: String?,
        val startedAt: Long?,
        val completedAt: Long?,
    )

    /** One `ci_jobs` row, projected ([runnerLabel] = its runner device's label). */
    data class Job(
        val id: String,
        val check: String,
        val position: Int,
        val status: String,
        val conclusion: String?,
        val reason: String? = null,
        val runnerLabel: String? = null,
        val startedAt: String? = null,
        val completedAt: String? = null,
        val steps: List<Step> = emptyList(),
    )

    /** One `ci_runs` row, projected. */
    data class Run(
        val id: String,
        val number: Int,
        val name: String,
        val state: String,
        val error: String?,
        val sha: String,
        val startedAt: String?,
        val completedAt: String?,
        /** #EXP-2172: the run's ref, its source and its GitHub handle. */
        val ref: String? = null,
        val provider: String = "exponential",
        val externalUrl: String? = null,
        val externalAccess: String? = null,
        /** #EXP-2172 redesign: what the run is about (else the pipeline's name). */
        val title: String? = null,
        val createdAt: String = "",
    )

    data class JobRow(
        val id: String,
        val title: String,
        val subtitle: String?,
        val glyph: PrChecks.Glyph,
        val tone: PrChecks.Tone,
        val duration: String?,
        /** #EXP-2172: the run page's status and its tone (`statusTones`). */
        val status: RunStatus = RunStatus.Queued,
        val statusTone: Tone = Tone.Neutral,
    )

    data class TraceItem(val title: String, val status: StepStatus, val description: String?)

    data class LogView(val code: String, val highlight: List<Int>)

    /** THE one default button ([primary], null = not ours to change), Fix
     *  with an agent, and the ⋯ menu (`rerunAll`, `openExternal`). */
    data class Actions(val primary: String?, val fix: Boolean, val menu: List<String>)

    /** One chip under the title (`dot` = the status chip's colour token). */
    data class Chip(val id: String, val label: String, val icon: String?, val dot: String?)

    data class Failure(val title: String, val message: String)

    data class PullRequest(val number: Int, val base: String)

    // ── the binding's records ────────────────────────────────────────────

    private fun Job.toDc() = DcCiJob(
        id = id, check = check, position = position.toLong(), status = status, conclusion = conclusion, reason = reason,
        runnerLabel = runnerLabel, startedAt = startedAt, completedAt = completedAt,
    )

    /** A (status, conclusion) pair as a job (the rules read only those two). */
    private fun pairJob(status: String, conclusion: String?) = DcCiJob(
        id = "", check = "", position = 0, status = status, conclusion = conclusion, reason = null,
        runnerLabel = null, startedAt = null, completedAt = null,
    )

    private fun Run.toDc() = DcCiRun(
        id = id, number = number.toLong(), name = name, state = state, error = error, sha = sha, startedAt = startedAt,
        completedAt = completedAt, refName = ref, provider = provider, externalUrl = externalUrl,
        externalAccess = externalAccess, title = title, createdAt = createdAt.ifEmpty { null },
    )

    private fun Step.toDc() = DcCiStep(name, status, conclusion, startedAt, completedAt)

    private fun DcCiStep.toStep() = Step(name, status, conclusion, startedAt, completedAt)

    private fun RunStatus.toDc(): DcCiRunStatus = when (this) {
        RunStatus.Queued -> DcCiRunStatus.QUEUED
        RunStatus.Running -> DcCiRunStatus.RUNNING
        RunStatus.Passed -> DcCiRunStatus.PASSED
        RunStatus.Failed -> DcCiRunStatus.FAILED
        RunStatus.Cancelled -> DcCiRunStatus.CANCELLED
    }

    private fun DcCiRunStatus.toStatus(): RunStatus = when (this) {
        DcCiRunStatus.QUEUED -> RunStatus.Queued
        DcCiRunStatus.RUNNING -> RunStatus.Running
        DcCiRunStatus.PASSED -> RunStatus.Passed
        DcCiRunStatus.FAILED -> RunStatus.Failed
        DcCiRunStatus.CANCELLED -> RunStatus.Cancelled
    }

    private fun DcCiTone.toTone(): Tone = when (this) {
        DcCiTone.NEUTRAL -> Tone.Neutral
        DcCiTone.INFO -> Tone.Info
        DcCiTone.SUCCESS -> Tone.Success
        DcCiTone.DANGER -> Tone.Danger
    }

    private fun DcCheckGlyph.toGlyph(): PrChecks.Glyph = when (this) {
        DcCheckGlyph.FAILED -> PrChecks.Glyph.Failed
        DcCheckGlyph.RUNNING -> PrChecks.Glyph.Running
        DcCheckGlyph.QUEUED -> PrChecks.Glyph.Queued
        DcCheckGlyph.PASSED -> PrChecks.Glyph.Passed
        DcCheckGlyph.SKIPPED -> PrChecks.Glyph.Skipped
    }

    private fun DcCheckTone.toTone(): PrChecks.Tone = when (this) {
        DcCheckTone.MUTED -> PrChecks.Tone.Muted
        DcCheckTone.GREEN -> PrChecks.Tone.Green
        DcCheckTone.RED -> PrChecks.Tone.Red
    }

    private fun DcCiTraceStatus.toStepStatus(): StepStatus = when (this) {
        DcCiTraceStatus.PENDING -> StepStatus.Pending
        DcCiTraceStatus.RUNNING -> StepStatus.Running
        DcCiTraceStatus.DONE -> StepStatus.Done
        DcCiTraceStatus.SKIPPED -> StepStatus.Skipped
        DcCiTraceStatus.ERROR -> StepStatus.Error
    }

    /** A job row of the binding (run page and the runner's recent jobs). */
    internal fun jobRowOf(row: DcCiJobListRow) = JobRow(
        id = row.id,
        title = row.title,
        subtitle = row.subtitle,
        glyph = row.glyph.toGlyph(),
        tone = row.tone.toTone(),
        duration = row.duration,
        status = row.status.toStatus(),
        statusTone = row.statusTone.toTone(),
    )

    // ── the rules ────────────────────────────────────────────────────────

    /** The run's status for its first tile. */
    fun runStatus(state: String, jobs: List<Pair<String, String?>>): Pair<RunStatus, Tone> {
        val status = ciRunStatus(state, jobs.map { pairJob(it.first, it.second) }).toStatus()
        return status to toneOf(status)
    }

    /** ci-page.json `statusTones`' tone as this page's [Tone]. */
    fun toneOf(status: RunStatus): Tone = ciRunStatusTone(status.toDc()).toTone()

    /** The jobs in planner order. */
    fun jobRows(jobs: List<Job>, nowMs: Long): List<JobRow> = ciRunJobRows(jobs.map { it.toDc() }, nowMs).map(::jobRowOf)

    /** A job's status in the run page's terms. */
    fun jobStatus(status: String, conclusion: String?): RunStatus = ciRunJobStatus(status, conclusion).toStatus()

    /** A red or cancelled job (#FEED-315: a run's page still counts a cancelled one). */
    fun isFailing(job: Job): Boolean =
        jobStatus(job.status, job.conclusion) == RunStatus.Failed || (job.status == "completed" && job.conclusion == "cancelled")

    /** The Jobs section's caption: `1 failed · 3 passed · 1 skipped`. */
    fun jobsCaption(jobs: List<Pair<String, String?>>): String = ciRunJobsCaption(jobs.map { pairJob(it.first, it.second) })

    /** The selected job's card line: `Failed after 8m 25s on mint`. */
    fun jobSummary(job: Job, nowMs: Long): String = ciRunJobSummary(job.toDc(), nowMs)

    /** The chip strip: status · ref (→ base) · sha · #PR · author · duration · runners. */
    fun chips(run: Run, jobs: List<Job>, pullRequest: PullRequest?, author: String?, nowMs: Long): List<Chip> =
        ciRunChips(
            run.toDc(),
            jobs.map { it.toDc() },
            pullRequest?.let { DcCiPullRequest(it.number.toLong(), it.base) },
            author?.takeIf { it.isNotEmpty() },
            nowMs,
        ).map { Chip(it.id, it.label, it.icon, it.dot) }

    /** `Failed in {job}` and the first error line of its log as read. */
    fun failureSummary(jobCheck: String?, log: String?): Failure? =
        ciRunFailureSummary(jobCheck, log)?.let { Failure(it.title, it.message) }

    /** The selected job: the requested one, else the first failing, running, any. */
    fun defaultJob(jobs: List<Job>, requested: String?): String? = ciRunDefaultJob(jobs.map { it.toDc() }, requested)

    /** A job's steps as trace items. */
    fun steps(steps: List<Step>, nowMs: Long): List<TraceItem> =
        ciRunSteps(steps.map { it.toDc() }, nowMs).map { TraceItem(it.title, it.status.toStepStatus(), it.description) }

    /** The log as shown: the runner's markers become plain lines; error lines
     *  are highlighted (1-based, displayed lines). */
    fun logView(text: String): LogView = ciRunLogView(text).let { LogView(it.code, it.highlight.map(Long::toInt)) }

    /** Which buttons the run shows (#EXP-2172: a GitHub run re-runs and
     *  cancels only once its installation accepted Actions: write; it always
     *  offers Open on GitHub). */
    fun actions(
        state: String,
        error: String?,
        provider: String? = null,
        externalAccess: String? = null,
        externalUrl: String? = null,
    ): Actions {
        val run = DcCiRun(
            id = "", number = 0, name = "", state = state, error = error, sha = "", startedAt = null, completedAt = null,
            refName = null, provider = provider, externalUrl = externalUrl, externalAccess = externalAccess, title = null, createdAt = null,
        )
        return actionsOf(run)
    }

    fun actions(run: Run): Actions = actionsOf(run.toDc())

    private fun actionsOf(run: DcCiRun): Actions {
        val actions = ciRunActions(run)
        val primary = when (actions.primary) {
            DcCiPrimary.RERUN_FAILED -> "rerunFailed"
            DcCiPrimary.RERUN_ALL -> "rerunAll"
            DcCiPrimary.CANCEL -> "cancel"
            null -> null
        }
        return Actions(primary, fix = actions.fix, menu = actions.menu)
    }

    /** The first message of Fix with an agent (the composer's text). */
    fun fixPrompt(run: Run, repository: String, job: String?, log: String?): String =
        ciRunFixPrompt(run.toDc(), repository, job?.takeIf { it.isNotEmpty() }, log)

    /** `/t/<team>/ci/<runId>` (query + hash ignored) → (team, runId); null = another path. */
    fun parsePath(path: String): Pair<String, String>? = ciRunLink(path)?.let { it.teamSlug to it.runId }

    /** The `job` query parameter of a run link, null when absent. */
    fun jobParam(path: String): String? = ciRunLink(path)?.jobId

    /** The synced `ci_jobs.steps` jsonb text; anything unreadable = none. */
    fun parseSteps(json: String?): List<Step> {
        if (json.isNullOrBlank()) return emptyList()
        return try {
            ciRunStepsOf(json).map { it.toStep() }
        } catch (_: DcException) {
            emptyList()
        }
    }

    /** ci-run.json `specimen` (the styleguide's `ci-run`; the test proves it
     *  equal to the fixture's). */
    const val SPECIMEN_NOW = "2026-11-13T10:14:00.000Z"
    val SPECIMEN_RUN = Run(
        id = "r12",
        number = 12,
        name = "ci",
        state = "failure",
        error = null,
        sha = "8f3c2a9d1e7b4c6a5f0e9d8c7b6a5f4e3d2c1b0a",
        startedAt = "2026-11-13T10:00:00.000Z",
        completedAt = "2026-11-13T10:12:40.000Z",
        ref = "exp/APP-33",
        provider = "exponential",
        title = "Mirror prunes deleted branches",
        createdAt = "2026-11-13T09:59:50.000Z",
    )
    const val SPECIMEN_REPOSITORY = "acme/engine"
    val SPECIMEN_PULL_REQUEST = PullRequest(213, "main")
    const val SPECIMEN_AUTHOR = "Mara Lind"
    val SPECIMEN_JOBS: List<Job> = listOf(
        Job("j1", "build", 0, "completed", "success", null, "mint", "2026-11-13T10:00:00.000Z", "2026-11-13T10:04:10.000Z"),
        Job(
            "j2", "test (linux)", 1, "completed", "failure", null, "mint", "2026-11-13T10:04:15.000Z", "2026-11-13T10:12:40.000Z",
            steps = listOf(
                Step("Checkout", "completed", "success", 1794564255000, 1794564259000),
                Step("Install", "completed", "success", 1794564259000, 1794564301000),
                Step("Unit tests", "completed", "failure", 1794564301000, 1794564760000),
                Step("Upload report", "completed", "skipped", null, null),
            ),
        ),
        Job("j3", "deploy", 2, "completed", "skipped", "needs", null, null, "2026-11-13T10:12:40.000Z"),
    )
    const val SPECIMEN_SELECTED = "j2"
    const val SPECIMEN_LOG = "##[group]Checkout 8f3c2a9d1e7b\n##[endgroup]\n##[group]Install\nbun install v1.3.14\n" +
        "1652 packages installed [611.00ms]\n##[endgroup]\n##[group]Unit tests\n" +
        "\u001b[32m✓\u001b[0m src/lib/ci/state.test.ts (6 tests) 12ms\n" +
        "\u001b[32m✓\u001b[0m src/lib/ci/logs.test.ts (3 tests) 9ms\n" +
        "\u001b[31m×\u001b[0m src/lib/ci/train.test.ts > squashes each PR in order\n" +
        "  AssertionError: expected 'conflict' to be 'composed'\n Test Files  1 failed | 2 passed (3)\n" +
        "##[error]exited with code 1\n##[endgroup]\n"
}

/**
 * #EXP-1617 / #EXP-1804 (fixtures/runner-settings.json): the CI runner
 * section of a device's settings, over the domain core's `runner_*`.
 */
object RunnerSettings {

    /** runner-settings.json `copy`. */
    object Copy {
        val SECTION = runnerCopy("section")
        val ENABLED_LABEL = runnerCopy("enabled.label")
        val ENABLED_DESCRIPTION = runnerCopy("enabled.description")
        val LABELS_LABEL = runnerCopy("labels.label")
        val LABELS_PLACEHOLDER = runnerCopy("labels.placeholder")
        val LABELS_INVALID = runnerCopy("labels.invalid")
        val SLOTS = runnerCopy("slots")
        val TIMEOUT = runnerCopy("timeout")
        val MEMORY = runnerCopy("memory")
        val PAUSE = runnerCopy("pause")
        val RECENT = runnerCopy("recent")
        val NO_JOBS = runnerCopy("noJobs")
        val RUN_SUBTITLE = runnerCopy("runSubtitle")
        val NOTICE: Map<Notice, NoticeCopy> = Notice.entries.associateWith {
            NoticeCopy(runnerCopy("notice.${it.wire}.type"), runnerCopy("notice.${it.wire}.title"), runnerCopy("notice.${it.wire}.message"))
        }
    }

    data class NoticeCopy(val type: String, val title: String, val message: String)

    /** runner-settings.json `testIds`. */
    object TestIds {
        val SECTION = runnerTestId("section")
        val SWITCH = runnerTestId("switch")
        val LABELS = runnerTestId("labels")
        val SLOTS = runnerTestId("slots")
        val TIMEOUT = runnerTestId("timeout")
        val RECENT = runnerTestId("recent")
        val MEMORY = runnerTestId("memory")
        val PAUSE = runnerTestId("pause")
    }

    /** `devices.runner`; [DEFAULTS] fills a null one. */
    data class Settings(
        val enabled: Boolean,
        val labels: List<String>,
        val slots: Int,
        val timeoutMin: Int,
        /** #EXP-2193: the job's memory cap (MB) and pause-while-a-game-runs. */
        val memoryMaxMb: Int = 8192,
        val pauseWhenBusy: Boolean = true,
    )

    private fun DcRunnerSettings.toSettings() = Settings(
        enabled = enabled,
        labels = labels,
        slots = slots.toInt(),
        timeoutMin = timeoutMin.toInt(),
        memoryMaxMb = memoryMaxMb.toInt(),
        pauseWhenBusy = pauseWhenBusy,
    )

    val DEFAULTS: Settings = runnerSettings(null).toSettings()

    private val limits = runnerLimits()
    val MAX_LABELS: Int = limits.labels.toInt()
    val MIN_SLOTS: Int = limits.minSlots.toInt()
    val MAX_SLOTS: Int = limits.maxSlots.toInt()

    /** runner-settings.json `limits.recent` (no export: the core applies it in `recentJobs`). */
    const val MAX_RECENT = 5

    /** runner-settings.json `timeoutOptions` (value, label). */
    val TIMEOUT_OPTIONS: List<Pair<String, String>> = runnerTimeoutOptions().map { it.value to it.label }

    /** runner-settings.json `memoryOptions` (value, label). */
    val MEMORY_OPTIONS: List<Pair<String, String>> = runnerMemoryOptions().map { it.value to it.label }

    enum class Notice(val wire: String) { Unsupported("unsupported"), Phone("phone"), Update("update") }

    private fun DcRunnerNotice.toNotice(): Notice = when (this) {
        DcRunnerNotice.UNSUPPORTED -> Notice.Unsupported
        DcRunnerNotice.PHONE -> Notice.Phone
        DcRunnerNotice.UPDATE -> Notice.Update
    }

    /** A typed label as stored, null = refused. */
    fun normalizeLabel(input: String): String? = runnerNormalizeLabel(input)

    /** #EXP-2193: the desktop app on macOS or Windows gets no runner yet (a
     *  job could read the app's data there); a server daemon keeps it. */
    fun unsupported(kind: String?, platform: String?): Boolean = runnerUnsupported(kind, platform)

    /** The section's notice: an unsupported desktop, phones never run jobs,
     *  an old app cannot. */
    fun notice(client: String, caps: List<String>, kind: String?, platform: String?): Notice? =
        runnerNotice(client, caps, kind, platform)?.toNotice()

    /** #EXP-2175 runner-settings.json `onboarding.label`: the device-setup
     *  block's switch. */
    val ONBOARDING_LABEL: String = runnerOnboardingLabel()

    /** One device the onboarding switches read (`RunnerOnboardingDevice`). */
    data class OnboardingDevice(
        val id: String,
        val label: String,
        val kind: String?,
        val platform: String?,
        val caps: List<String>?,
        /** `runner.enabled`; null = no runner yet. */
        val runnerEnabled: Boolean?,
    )

    /** One switch row: {deviceId, title, notice, checked, disabled}. */
    data class OnboardingRow(
        val deviceId: String,
        val title: String,
        val notice: Notice?,
        val checked: Boolean,
        val disabled: Boolean,
    )

    /** #EXP-2175 (`runnerOnboardingRows`): one row per desktop or server
     *  device; the notice is `unsupported` or `update` (never `phone`);
     *  disabled = a notice while off. */
    fun onboardingRows(devices: List<OnboardingDevice>): List<OnboardingRow> = runnerOnboardingRows(
        devices.map { d ->
            DcRunnerDevice(
                id = d.id, label = d.label, kind = d.kind, platform = d.platform, caps = d.caps.orEmpty(),
                runnerJson = d.runnerEnabled?.let { """{"enabled":$it}""" },
            )
        },
    ).map { OnboardingRow(it.deviceId, it.title, it.notice?.toNotice(), it.checked, it.disabled) }

    /** The OS label a runner always has. */
    fun osLabel(platform: String?): String? = runnerOsLabel(platform)

    /** A job this runner ran (`ci_jobs` + its run's number + repo). */
    data class RunnerJob(
        val id: String,
        val runnerDeviceId: String?,
        val check: String,
        val runNumber: Int,
        val repo: String,
        val status: String,
        val conclusion: String?,
        val startedAt: String?,
        val completedAt: String?,
        /** The run it belongs to (opens the run page); not part of the rule. */
        val runId: String = "",
    )

    /** The runner's newest jobs. */
    fun recentJobs(deviceId: String, jobs: List<RunnerJob>, nowMs: Long): List<CiRun.JobRow> = runnerRecentJobs(
        deviceId,
        jobs.map {
            DcRunnerJob(
                id = it.id, runnerDeviceId = it.runnerDeviceId, check = it.check, runNumber = it.runNumber.toLong(), repo = it.repo,
                status = it.status, conclusion = it.conclusion, startedAt = it.startedAt, completedAt = it.completedAt,
            )
        },
        nowMs,
    ).map { CiRun.jobRowOf(it) }

    /** The synced `devices.runner` jsonb text; null = never set up (or not
     *  an object). */
    fun parse(json: String?): Settings? {
        if (json.isNullOrBlank() || !json.trimStart().startsWith("{")) return null
        return try {
            runnerSettings(json).toSettings()
        } catch (_: DcException) {
            null
        }
    }

    /** runner-settings.json `specimen`: mint's enabled runner, owner viewing,
     *  with recentJobs[0]'s jobs (and its now). */
    const val SPECIMEN_DEVICE_ID = "d1"
    const val SPECIMEN_LABEL = "mint"
    const val SPECIMEN_PLATFORM = "linux"
    const val SPECIMEN_KIND = "desktop"
    val SPECIMEN_CAPS = listOf("ci-runner")
    val SPECIMEN_SETTINGS = Settings(enabled = true, labels = listOf("gpu"), slots = 2, timeoutMin = 60)
    const val SPECIMEN_NOW = "2026-11-13T10:30:00.000Z"
    val SPECIMEN_JOBS: List<RunnerJob> = listOf(
        RunnerJob("a", "d1", "build", 10, "niach/exponential", "completed", "success", "2026-11-13T09:00:00.000Z", "2026-11-13T09:02:00.000Z"),
        RunnerJob("b", "d2", "build", 11, "niach/exponential", "completed", "success", "2026-11-13T09:10:00.000Z", "2026-11-13T09:12:00.000Z"),
        RunnerJob("c", "d1", "test (linux)", 12, "niach/exponential", "in_progress", null, "2026-11-13T10:20:00.000Z", null),
        RunnerJob("d", "d1", "lint", 12, "niach/exponential", "completed", "failure", "2026-11-13T10:19:00.000Z", "2026-11-13T10:19:45.000Z"),
        RunnerJob("e", "d1", "e2e", 9, "niach/spezl", "completed", "success", "2026-11-13T08:00:00.000Z", "2026-11-13T08:30:00.000Z"),
        RunnerJob("f", "d1", "docs", 8, "niach/spezl", "completed", "success", "2026-11-13T07:00:00.000Z", "2026-11-13T07:00:20.000Z"),
        RunnerJob("g", "d1", "old", 7, "niach/spezl", "completed", "success", "2026-11-13T06:00:00.000Z", "2026-11-13T06:00:20.000Z"),
    )
}

/** #EXP-2172: `/ci` (query + hash ignored), THE CI page. */
fun isCiPagePath(path: String): Boolean =
    path.substringBefore('#').substringBefore('?').trimEnd('/') == "/ci"

/** #EXP-1804: [href] is a run page of OUR CI on this instance ([origin]):
 *  `/t/<team>/ci/<runId>` (a check's `details_url`), so it opens in the app. */
fun isCiRunLink(href: String, origin: String): Boolean {
    val link = classifyAppLink(href, origin)
    return link is AppLink.App && CiRun.parsePath(link.path) != null
}
