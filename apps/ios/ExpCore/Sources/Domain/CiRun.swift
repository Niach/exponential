import Foundation

/// #EXP-1617 / #EXP-1804 (packages/domain-contract fixtures/ci-run.json and
/// fixtures/runner-settings.json are the spec): the CI run page and a
/// device's CI runner section. #EXP-2453: the rules are the shared domain
/// core's (`domain::ci_run` through `domain-ffi`, which replays the
/// fixtures); this file maps ExpCore's value types onto the binding and back.
/// The genUI trees (`CiRunView`) stay Swift and are replayed by `CiRunTests`.
public enum CiRun {
    // MARK: - Copy (fixture `copy` / `testIds`), read once from the core

    public enum Copy {
        public static let jobs = text("jobs")
        public static let log = text("log")
        public static let rerunFailed = text("rerunFailed")
        public static let cancel = text("cancel")
        public static let rerunAll = text("rerunAll")
        public static let fix = text("fix")
        public static let openExternal = text("openExternal")
        public static let emptyLog = text("emptyLog")
        public static let pipelineError = text("pipelineError")
        /// #EXP-2439: the jobs filter field.
        public static let filterJobs = text("filterJobs")
        public static let noJobMatches = text("noJobMatches")
        /// #EXP-2172: the ⋯ menu's label.
        public static let more = text("more")

        static func text(_ path: String) -> String { dc("") { try ciRunCopy(path: path) } }
    }

    public enum TestIds {
        public static let page = id("page")
        public static let jobRow = id("jobRow")
        public static let steps = id("steps")
        public static let log = id("log")
        public static let rerun = id("rerun")
        public static let cancel = id("cancel")
        public static let rerunAll = id("rerunAll")
        public static let fix = id("fix")
        public static let openExternal = id("openExternal")
        public static let breadcrumb = id("breadcrumb")
        public static let source = id("source")
        public static let chips = id("chips")
        public static let more = id("more")
        public static let failure = id("failure")
        public static let jobCard = id("jobCard")

        private static func id(_ key: String) -> String { dc("") { try ciRunTestId(key: key) } }
    }

    private static let limits = dc(DcCiRunLimits(liveTailMs: 2000, logMaxLinesWide: 32, logMaxLinesPhone: 20, fixLogLines: 40, jobFilterAbove: 8)) {
        try ciRunLimits()
    }

    public static let liveTailMs = Int(limits.liveTailMs)
    public static let logMaxLinesWide = Int(limits.logMaxLinesWide)
    public static let logMaxLinesPhone = Int(limits.logMaxLinesPhone)
    /// #EXP-2439 ci-run.json `jobFilterAbove`: the jobs filter shows above this many jobs.
    public static let jobFilterAbove = Int(limits.jobFilterAbove)
    /// Fix with an agent quotes this many last log lines.
    public static let fixLogLines = Int(limits.fixLogLines)

    // MARK: - Rows

    public struct Run: Equatable, Sendable {
        public let id: String
        public let number: Int
        public let name: String
        public let state: String
        public let error: String?
        public let sha: String
        public let startedAt: String?
        public let completedAt: String?
        /// #EXP-2172: the run's ref, source and GitHub handle.
        public let ref: String?
        public let provider: String
        public let externalUrl: String?
        public let externalAccess: String?
        /// #EXP-2172 redesign: what the run is about (nil = the pipeline's
        /// name) and when it was created (the age when it never started).
        public let title: String?
        public let createdAt: String?

        public init(
            id: String, number: Int, name: String, state: String, error: String?, sha: String, startedAt: String?,
            completedAt: String?, ref: String? = nil, provider: String = "exponential", externalUrl: String? = nil,
            externalAccess: String? = nil, title: String? = nil, createdAt: String? = nil
        ) {
            self.title = title
            self.createdAt = createdAt
            self.ref = ref
            self.provider = provider
            self.externalUrl = externalUrl
            self.externalAccess = externalAccess
            self.id = id
            self.number = number
            self.name = name
            self.state = state
            self.error = error
            self.sha = sha
            self.startedAt = startedAt
            self.completedAt = completedAt
        }

        var dc: DcCiRun {
            DcCiRun(
                id: id, number: Int64(number), name: name, state: state, error: error, sha: sha, startedAt: startedAt,
                completedAt: completedAt, refName: ref, provider: provider, externalUrl: externalUrl,
                externalAccess: externalAccess, title: title, createdAt: createdAt
            )
        }
    }

    /// One step of a job (`ci_jobs.steps`, epoch ms).
    public struct Step: Equatable, Sendable {
        public let name: String
        public let status: String
        public let conclusion: String?
        public let startedAt: Double?
        public let completedAt: Double?

        public init(name: String, status: String, conclusion: String?, startedAt: Double?, completedAt: Double?) {
            self.name = name
            self.status = status
            self.conclusion = conclusion
            self.startedAt = startedAt
            self.completedAt = completedAt
        }

        var dc: DcCiStep {
            DcCiStep(
                name: name, status: status, conclusion: conclusion,
                startedAt: startedAt.map { Int64($0) }, completedAt: completedAt.map { Int64($0) }
            )
        }
    }

    public struct Job: Equatable, Sendable {
        public let id: String
        public let check: String
        public let position: Int
        public let status: String
        public let conclusion: String?
        public let reason: String?
        public let runnerLabel: String?
        public let startedAt: String?
        public let completedAt: String?
        public let steps: [Step]

        public init(
            id: String, check: String, position: Int, status: String, conclusion: String?, reason: String? = nil,
            runnerLabel: String? = nil, startedAt: String? = nil, completedAt: String? = nil, steps: [Step] = []
        ) {
            self.id = id
            self.check = check
            self.position = position
            self.status = status
            self.conclusion = conclusion
            self.reason = reason
            self.runnerLabel = runnerLabel
            self.startedAt = startedAt
            self.completedAt = completedAt
            self.steps = steps
        }

        var dc: DcCiJob {
            DcCiJob(
                id: id, check: check, position: Int64(position), status: status, conclusion: conclusion, reason: reason,
                runnerLabel: runnerLabel, startedAt: startedAt, completedAt: completedAt
            )
        }
    }

    public enum Status: String, Sendable { case queued, running, passed, failed, cancelled }
    public enum TraceStatus: String, Sendable { case pending, running, done, skipped, error }

    public struct JobRow: Equatable, Sendable {
        public let id: String
        public let title: String
        public let subtitle: String?
        public let glyph: PrChecks.Glyph
        public let tone: PrChecks.Tone
        public let duration: String?
        /// #EXP-2172: the run page's status and its catalog tone
        /// (`CiPage.statusTone`); nil on the runner section's rows.
        public var status: Status? = nil
        public var statusTone: String? = nil
    }

    /// The run's pull request (number + base branch).
    public struct PullRequest: Equatable, Sendable {
        public let number: Int
        public let base: String

        public init(number: Int, base: String) {
            self.number = number
            self.base = base
        }
    }

    /// One chip of the strip under the title.
    public struct Chip: Equatable, Sendable {
        /// status | ref | sha | pr | author | duration | runner.
        public let id: String
        public let label: String
        public let icon: String?
        /// The status chip's dot (a colour token), else nil.
        public let dot: String?
    }

    public struct FailureSummary: Equatable, Sendable {
        public let title: String
        public let message: String
    }

    public struct TraceItem: Equatable, Sendable {
        public let title: String
        public let status: TraceStatus
        public let description: String?
    }

    public struct LogView: Equatable, Sendable {
        public let code: String
        public let highlight: [Int]
    }

    public struct Actions: Equatable, Sendable {
        public enum Primary: String, Sendable { case rerunFailed, rerunAll, cancel }
        public enum MenuItem: String, Sendable { case rerunAll, openExternal }

        /// THE one default button: Cancel while it runs or waits, Re-run
        /// failed after a failure, Re-run all after a pass; nil when the run
        /// is not ours to change (a GitHub run without Actions: write).
        public let primary: Primary?
        /// Fix with an agent (outline), after a failure.
        public let fix: Bool
        /// The ⋯ menu, in order; empty = no menu.
        public let menu: [MenuItem]
    }

    // MARK: - The core's rules

    /// `now` as the core's epoch ms (JS `Date.now()`: whole ms).
    static func nowMs(_ now: Date) -> Int64 { Int64((now.timeIntervalSince1970 * 1000).rounded(.down)) }

    static func ms(_ value: String?) -> Double? {
        guard let value, !value.isEmpty, let date = WireTimestamps.parse(value) else { return nil }
        return date.timeIntervalSince1970 * 1000
    }

    /// The status labels (`copy.status`).
    private static let statusLabels: [Status: String] = Dictionary(
        uniqueKeysWithValues: [Status.queued, .running, .passed, .failed, .cancelled].map { ($0, Copy.text("status.\($0.rawValue)")) }
    )

    public static func statusLabel(_ status: Status) -> String { statusLabels[status] ?? status.rawValue }

    /// A red or cancelled job (#FEED-315). Swift only for `runStatus`.
    static func isFailing(status: String, conclusion: String?) -> Bool {
        PrChecks.isFailing(status: status, conclusion: conclusion) || (status == "completed" && conclusion == "cancelled")
    }

    /// The run's status and its catalog tone (ci-run.json `runStatus`).
    /// Stays Swift: the repo page's Runs tab (`RepoCi`, not in the core yet)
    /// calls it once PER RUN, and the core answers it per run only; the CI
    /// page and the run page read their statuses from the core's list calls.
    public static func runStatus(state: String, jobs: [(status: String, conclusion: String?)]) -> (status: Status, tone: String) {
        let status: Status
        if state == "pending" {
            status = jobs.contains { $0.status == "in_progress" } ? .running : .queued
        } else if state == "success" {
            status = .passed
        } else {
            let failing = jobs.filter { isFailing(status: $0.status, conclusion: $0.conclusion) }
            status = !failing.isEmpty && failing.allSatisfy { $0.conclusion == "cancelled" } ? .cancelled : .failed
        }
        return (status, CiPage.statusTone(status).tone)
    }

    /// A job's status in the run page's terms.
    public static func jobStatus(status: String, conclusion: String?) -> Status {
        Status(dc(.queued) { try ciRunJobStatus(status: status, conclusion: conclusion) })
    }

    public static func jobStatus(_ job: Job) -> Status { jobStatus(status: job.status, conclusion: job.conclusion) }

    /// The Jobs section's caption: `1 failed · 3 passed · 1 skipped`.
    public static func jobsCaption(_ jobs: [Job]) -> String {
        dc("") { try ciRunJobsCaption(jobs: jobs.map(\.dc)) }
    }

    /// The selected job's card line: `Failed after 8m 25s on mint`.
    public static func jobSummary(_ job: Job, now: Date) -> String {
        dc("") { try ciRunJobSummary(job: job.dc, nowMs: nowMs(now)) }
    }

    /// The chip strip under the title: status (with its dot) · ref → base ·
    /// sha · #PR · author · duration · runners; a chip without data is left out.
    public static func chips(run: Run, jobs: [Job], pullRequest: PullRequest?, author: String?, now: Date) -> [Chip] {
        dc([]) {
            try ciRunChips(
                run: run.dc, jobs: jobs.map(\.dc),
                pullRequest: pullRequest.map { DcCiPullRequest(number: Int64($0.number), base: $0.base) },
                author: author, nowMs: nowMs(now)
            )
        }.map { Chip(id: $0.id, label: $0.label, icon: $0.icon, dot: $0.dot) }
    }

    /// The failure summary above the jobs: `Failed in {job}` and the log's
    /// first error line; nil until such a line is read.
    public static func failureSummary(check: String?, log: String?) -> FailureSummary? {
        dc(nil) { try ciRunFailureSummary(check: check, log: log) }.map { FailureSummary(title: $0.title, message: $0.message) }
    }

    /// The jobs in planner order.
    public static func jobRows(_ jobs: [Job], now: Date) -> [JobRow] {
        dc([]) { try ciRunJobRows(jobs: jobs.map(\.dc), nowMs: nowMs(now)) }.map { JobRow($0) }
    }

    /// The selected job: the requested one, else the first failing, running, any.
    public static func defaultJob(_ jobs: [Job], requested: String?) -> String? {
        dc(nil) { try ciRunDefaultJob(jobs: jobs.map(\.dc), requested: requested) }
    }

    /// A job's steps as trace items.
    public static func steps(_ steps: [Step], now: Date) -> [TraceItem] {
        dc([]) { try ciRunSteps(steps: steps.map(\.dc), nowMs: nowMs(now)) }.map {
            TraceItem(title: $0.title, status: TraceStatus($0.status), description: $0.description)
        }
    }

    /// The log as shown: the runner's markers become plain lines; error lines
    /// are highlighted (1-based, displayed lines).
    public static func logView(_ text: String) -> LogView {
        let view = dc(DcCiLogView(code: text, highlight: [])) { try ciRunLogView(text: text) }
        return LogView(code: view.code, highlight: view.highlight.map { Int($0) })
    }

    /// #EXP-2453: everything ONE draw of the run page reads (`CiRunView`),
    /// from one core call: the jobs cross once, not once per section.
    public struct Page: Equatable, Sendable {
        /// The job shown: the requested one, else `defaultJob`.
        public let selected: String?
        public let chips: [Chip]
        public let actions: Actions
        public let jobRows: [JobRow]
        public let jobsCaption: String
        /// Per job (the model's order): `jobStatus`.
        public let jobStatuses: [Status]
        public let selectedSummary: String?
        /// The shown job's steps (`steps`).
        public let selectedSteps: [TraceItem]
        public let logView: LogView
        public let failureSummary: FailureSummary?
    }

    /// The run page's reads for `selected` (nil = the default job), whose
    /// `steps` and `log` (as read so far) the caller passes.
    public static func page(
        run: Run, jobs: [Job], pullRequest: PullRequest?, author: String?, now: Date, selected: String?, steps: [Step], log: String?
    ) -> Page {
        let key = PageKey(
            run: run, jobs: jobs, pullRequest: pullRequest, author: author, nowMs: nowMs(now), selected: selected, steps: steps,
            log: log
        )
        return lastPage(key) { makePage(key) }
    }

    /// A draw with the same data (a body re-evaluation) answers from here.
    private static let lastPage = LastCall<PageKey, Page>()

    private struct PageKey: Equatable, Sendable {
        let run: Run
        let jobs: [Job]
        let pullRequest: PullRequest?
        let author: String?
        let nowMs: Int64
        let selected: String?
        let steps: [Step]
        let log: String?
    }

    private static func makePage(_ key: PageKey) -> Page {
        let (run, jobs, pullRequest, author, selected, steps, log) = (key.run, key.jobs, key.pullRequest, key.author, key.selected, key.steps, key.log)
        let made = dc(nil) {
            try ciRunPage(
                run: run.dc, jobs: jobs.map(\.dc),
                pullRequest: pullRequest.map { DcCiPullRequest(number: Int64($0.number), base: $0.base) },
                author: author, nowMs: key.nowMs, selected: selected, selectedSteps: steps.map(\.dc), log: log
            )
        }
        guard let made else {
            return Page(
                selected: selected, chips: [], actions: Actions(primary: nil, fix: false, menu: []), jobRows: [], jobsCaption: "",
                jobStatuses: jobs.map { _ in .queued }, selectedSummary: nil, selectedSteps: [],
                logView: LogView(code: log ?? "", highlight: []), failureSummary: nil
            )
        }
        return Page(
            selected: made.selected,
            chips: made.chips.map { Chip(id: $0.id, label: $0.label, icon: $0.icon, dot: $0.dot) },
            actions: Actions(
                primary: made.actions.primary.map { Actions.Primary($0) }, fix: made.actions.fix,
                menu: made.actions.menu.compactMap(Actions.MenuItem.init(rawValue:))
            ),
            jobRows: made.jobRows.map { JobRow($0) },
            jobsCaption: made.jobsCaption,
            jobStatuses: made.jobStatuses.map { Status($0) },
            selectedSummary: made.selectedSummary,
            selectedSteps: made.selectedSteps.map { TraceItem(title: $0.title, status: TraceStatus($0.status), description: $0.description) },
            logView: LogView(code: made.logView.code, highlight: made.logView.highlight.map { Int($0) }),
            failureSummary: made.failureSummary.map { FailureSummary(title: $0.title, message: $0.message) }
        )
    }

    /// Which actions the run offers (#EXP-2172; a GitHub run re-runs and
    /// cancels only once its installation accepted Actions: write).
    public static func actions(
        state: String, error: String?, provider: String? = nil, externalAccess: String? = nil, externalUrl: String? = nil
    ) -> Actions {
        let run = DcCiRun(
            id: "", number: 0, name: "", state: state, error: error, sha: "", startedAt: nil, completedAt: nil, refName: nil,
            provider: provider, externalUrl: externalUrl, externalAccess: externalAccess, title: nil, createdAt: nil
        )
        let actions = dc(DcCiRunActions(primary: nil, fix: false, menu: [])) { try ciRunActions(run: run) }
        return Actions(
            primary: actions.primary.map { Actions.Primary($0) }, fix: actions.fix,
            menu: actions.menu.compactMap(Actions.MenuItem.init(rawValue:))
        )
    }

    public static func actions(_ run: Run) -> Actions {
        actions(state: run.state, error: run.error, provider: run.provider, externalAccess: run.externalAccess, externalUrl: run.externalUrl)
    }

    /// The run's source: `github` for a GitHub run, else ours.
    public static func source(_ provider: String?) -> String {
        CiPage.source(provider ?? "").rawValue
    }

    /// The first message of Fix with an agent (the composer's text).
    public static func fixPrompt(run: Run, repository: String, job: String?, log: String?) -> String {
        dc("") { try ciRunFixPrompt(run: run.dc, repository: repository, job: job, log: log) }
    }

    private static func link(_ path: String) -> DcCiRunLink? { dc(nil) { try ciRunLink(path: path) } }

    /// `/t/<team>/ci/<runId>` (query + hash ignored) → (team, runId); nil =
    /// another path.
    public static func parsePath(_ path: String) -> (team: String, runId: String)? {
        link(path).map { (team: $0.teamSlug, runId: $0.runId) }
    }

    /// The `job` query parameter of a run link, nil when absent.
    public static func jobParam(_ path: String) -> String? {
        link(path)?.jobId.map { $0.removingPercentEncoding ?? $0 }
    }

    /// `href` is a run page of OUR CI on this instance (`origin`): a check's
    /// `details_url`, so it opens in the app.
    public static func isRunLink(_ href: String, origin: String) -> Bool {
        if case let .app(path) = AppLink.classify(href, origin: origin) { return parsePath(path) != nil }
        return false
    }

    /// The `ci.log` tail state (web `CiLogState`).
    public struct LogTail: Equatable, Sendable {
        public var jobId: String?
        public var text = ""
        public var offset = 0
        public var complete = false
        public var loaded = false

        public init(jobId: String? = nil) { self.jobId = jobId }

        /// One read appended; a chunk for another job or an older offset (a
        /// late reply) is dropped.
        public func appending(jobId: String, readFrom: Int, text chunk: String, nextOffset: Int, complete: Bool) -> LogTail {
            guard self.jobId == jobId, readFrom == offset else { return self }
            var next = self
            next.text += chunk
            next.offset = nextOffset
            next.complete = complete
            next.loaded = true
            return next
        }
    }
}

// MARK: - The binding's values as ExpCore's

extension CiRun.Status {
    init(_ status: DcCiRunStatus) {
        switch status {
        case .queued: self = .queued
        case .running: self = .running
        case .passed: self = .passed
        case .failed: self = .failed
        case .cancelled: self = .cancelled
        }
    }
}

extension CiRun.TraceStatus {
    init(_ status: DcCiTraceStatus) {
        switch status {
        case .pending: self = .pending
        case .running: self = .running
        case .done: self = .done
        case .skipped: self = .skipped
        case .error: self = .error
        }
    }
}

extension CiRun.Actions.Primary {
    init(_ primary: DcCiPrimary) {
        switch primary {
        case .rerunFailed: self = .rerunFailed
        case .rerunAll: self = .rerunAll
        case .cancel: self = .cancel
        }
    }
}

extension PrChecks.Glyph {
    init(_ glyph: DcCheckGlyph) {
        switch glyph {
        case .failed: self = .failed
        case .running: self = .running
        case .queued: self = .queued
        case .passed: self = .passed
        case .skipped: self = .skipped
        }
    }
}

extension PrChecks.Tone {
    init(_ tone: DcCheckTone) {
        switch tone {
        case .muted: self = .muted
        case .green: self = .green
        case .red: self = .red
        }
    }
}

extension CiRun.JobRow {
    /// The run page's row (`status` + its catalog tone); `runner` = the
    /// runner section's (no status, as before the core).
    init(_ row: DcCiJobListRow, runner: Bool = false) {
        self.init(
            id: row.id, title: row.title, subtitle: row.subtitle, glyph: PrChecks.Glyph(row.glyph),
            tone: PrChecks.Tone(row.tone), duration: row.duration,
            status: runner ? nil : CiRun.Status(row.status),
            statusTone: runner ? nil : Self.tone(row.statusTone)
        )
    }

    private static func tone(_ tone: DcCiTone) -> String {
        switch tone {
        case .neutral: "neutral"
        case .info: "info"
        case .success: "success"
        case .danger: "danger"
        }
    }
}

/// #EXP-1804 (fixtures/runner-settings.json): a device's CI runner section.
public enum RunnerSettings {
    public enum Copy {
        public static let section = text("section")
        public static let enabledLabel = text("enabled.label")
        public static let enabledDescription = text("enabled.description")
        public static let labelsLabel = text("labels.label")
        public static let labelsPlaceholder = text("labels.placeholder")
        public static let labelsInvalid = text("labels.invalid")
        public static let slots = text("slots")
        public static let timeout = text("timeout")
        public static let memory = text("memory")
        public static let pause = text("pause")
        public static let recent = text("recent")
        public static let noJobs = text("noJobs")

        static func text(_ path: String) -> String { dc("") { try runnerCopy(path: path) } }
    }

    public struct Notice: Equatable, Sendable {
        public let type: String
        public let title: String
        public let message: String
    }

    /// `copy.notice`, by key.
    public static let notices: [String: Notice] = Dictionary(uniqueKeysWithValues: ["unsupported", "phone", "update"].map { key in
        (key, Notice(
            type: Copy.text("notice.\(key).type"), title: Copy.text("notice.\(key).title"), message: Copy.text("notice.\(key).message")
        ))
    })

    public enum TestIds {
        public static let section = id("section")
        public static let toggle = id("switch")
        public static let labels = id("labels")
        public static let slots = id("slots")
        public static let timeout = id("timeout")
        public static let recent = id("recent")
        public static let memory = id("memory")
        public static let pause = id("pause")

        private static func id(_ key: String) -> String { dc("") { try runnerTestId(key: key) } }
    }

    private static let limits = dc(DcRunnerLimits(labels: 16, minSlots: 1, maxSlots: 16)) { try runnerLimits() }

    public static let maxLabels = Int(limits.labels)
    public static let minSlots = Int(limits.minSlots)
    public static let maxSlots = Int(limits.maxSlots)
    public static let timeoutOptions: [(value: String, label: String)] = dc([]) { try runnerTimeoutOptions() }.map { (value: $0.value, label: $0.label) }
    public static let memoryOptions: [(value: String, label: String)] = dc([]) { try runnerMemoryOptions() }.map { (value: $0.value, label: $0.label) }

    public struct Settings: Equatable, Sendable {
        public var enabled: Bool
        public var labels: [String]
        public var slots: Int
        public var timeoutMin: Int
        /// #EXP-2193: the job's memory cap; pause jobs while a game runs.
        public var memoryMaxMb: Int
        public var pauseWhenBusy: Bool

        public init(
            enabled: Bool, labels: [String], slots: Int, timeoutMin: Int,
            memoryMaxMb: Int = 8192, pauseWhenBusy: Bool = true
        ) {
            self.enabled = enabled
            self.labels = labels
            self.slots = slots
            self.timeoutMin = timeoutMin
            self.memoryMaxMb = memoryMaxMb
            self.pauseWhenBusy = pauseWhenBusy
        }

        public static let defaults = Settings(json: nil)

        /// The row's `runner` jsonb, the fixture's `defaults` filling a null
        /// one (or a missing key); unreadable JSON = the defaults.
        public init(json: String?) {
            let fallback = DcRunnerSettings(enabled: false, labels: [], slots: 1, timeoutMin: 60, memoryMaxMb: 8192, pauseWhenBusy: true)
            let s = (try? runnerSettings(runnerJson: json)) ?? dc(fallback) { try runnerSettings(runnerJson: nil) }
            self.init(
                enabled: s.enabled, labels: s.labels, slots: Int(s.slots), timeoutMin: Int(s.timeoutMin),
                memoryMaxMb: Int(s.memoryMaxMb), pauseWhenBusy: s.pauseWhenBusy
            )
        }
    }

    /// A typed label as stored, nil = refused.
    public static func normalizeLabel(_ input: String) -> String? {
        dc(nil) { try runnerNormalizeLabel(input: input) }
    }

    /// #EXP-2193: the desktop app on macOS or Windows gets no runner yet (a
    /// job could read the app's data there); a server daemon on any OS keeps it.
    public static func unsupported(kind: String?, platform: String?) -> Bool {
        dc(false) { try runnerUnsupported(kind: kind, platform: platform) }
    }

    /// The section's notice key (`unsupported` | `phone` | `update`).
    public static func notice(client: String, caps: [String], kind: String?, platform: String?) -> String? {
        dc(nil) { try runnerNotice(client: client, caps: caps, kind: kind, platform: platform) }.map(noticeKey)
    }

    static func noticeKey(_ notice: DcRunnerNotice) -> String {
        switch notice {
        case .unsupported: "unsupported"
        case .phone: "phone"
        case .update: "update"
        }
    }

    /// #EXP-2175 (`onboarding`): the device-setup block's runner switches.
    public enum Onboarding {
        public static let label = dc("") { try runnerOnboardingLabel() }

        /// One synced device as the block sees it (`runnerEnabled` = the
        /// row's `runner.enabled`, a null runner = false).
        public struct Device: Equatable, Sendable {
            public let id: String
            public let label: String
            public let kind: String?
            public let platform: String?
            public let caps: [String]
            public let runnerEnabled: Bool

            public init(id: String, label: String, kind: String?, platform: String?, caps: [String], runnerEnabled: Bool) {
                self.id = id
                self.label = label
                self.kind = kind
                self.platform = platform
                self.caps = caps
                self.runnerEnabled = runnerEnabled
            }

            var dc: DcRunnerDevice {
                DcRunnerDevice(
                    id: id, label: label, kind: kind, platform: platform, caps: caps,
                    runnerJson: runnerEnabled ? #"{"enabled":true}"# : nil
                )
            }
        }

        public struct Row: Equatable, Sendable, Identifiable {
            public let deviceId: String
            /// The device's label: the Section's title.
            public let title: String
            /// `unsupported` | `update` | nil (never `phone`).
            public let notice: String?
            public let checked: Bool
            /// A notice while off.
            public let disabled: Bool
            public var id: String { deviceId }

            public init(deviceId: String, title: String, notice: String?, checked: Bool, disabled: Bool) {
                self.deviceId = deviceId
                self.title = title
                self.notice = notice
                self.checked = checked
                self.disabled = disabled
            }
        }
    }

    /// One switch per desktop or server device, in the block's order.
    public static func runnerOnboardingRows(_ devices: [Onboarding.Device]) -> [Onboarding.Row] {
        dc([]) { try ExpCore.runnerOnboardingRows(devices: devices.map(\.dc)) }.map {
            Onboarding.Row(deviceId: $0.deviceId, title: $0.title, notice: $0.notice.map(noticeKey), checked: $0.checked, disabled: $0.disabled)
        }
    }

    /// The OS label a runner always has.
    public static func osLabel(_ platform: String?) -> String? {
        dc(nil) { try runnerOsLabel(platform: platform) }
    }

    public struct Job: Equatable, Sendable {
        public let id: String
        public let runnerDeviceId: String?
        public let check: String
        public let runNumber: Int
        public let repo: String
        public let status: String
        public let conclusion: String?
        public let startedAt: String?
        public let completedAt: String?

        public init(
            id: String, runnerDeviceId: String?, check: String, runNumber: Int, repo: String,
            status: String, conclusion: String?, startedAt: String?, completedAt: String?
        ) {
            self.id = id
            self.runnerDeviceId = runnerDeviceId
            self.check = check
            self.runNumber = runNumber
            self.repo = repo
            self.status = status
            self.conclusion = conclusion
            self.startedAt = startedAt
            self.completedAt = completedAt
        }

        var dc: DcRunnerJob {
            DcRunnerJob(
                id: id, runnerDeviceId: runnerDeviceId, check: check, runNumber: Int64(runNumber), repo: repo,
                status: status, conclusion: conclusion, startedAt: startedAt, completedAt: completedAt
            )
        }
    }

    /// The runner's newest jobs.
    public static func recentJobs(deviceId: String, jobs: [Job], now: Date) -> [CiRun.JobRow] {
        dc([]) { try runnerRecentJobs(deviceId: deviceId, jobs: jobs.map(\.dc), nowMs: CiRun.nowMs(now)) }.map {
            CiRun.JobRow($0, runner: true)
        }
    }

    // MARK: - The specimen (fixture `specimen` + `recentJobs[0]`)

    public static let specimenClient = "desktop"
    public static let specimenDeviceId = "d1"
    public static let specimenKind = "desktop"
    public static let specimenPlatform = "linux"
    public static let specimenCaps = ["ci-runner"]
    public static let specimenSettings = Settings(enabled: true, labels: ["gpu"], slots: 2, timeoutMin: 60)
    public static let specimenNow = "2026-11-13T10:30:00.000Z"
    public static let specimenJobs: [Job] = [
        Job(id: "a", runnerDeviceId: "d1", check: "build", runNumber: 10, repo: "niach/exponential", status: "completed", conclusion: "success", startedAt: "2026-11-13T09:00:00.000Z", completedAt: "2026-11-13T09:02:00.000Z"),
        Job(id: "b", runnerDeviceId: "d2", check: "build", runNumber: 11, repo: "niach/exponential", status: "completed", conclusion: "success", startedAt: "2026-11-13T09:10:00.000Z", completedAt: "2026-11-13T09:12:00.000Z"),
        Job(id: "c", runnerDeviceId: "d1", check: "test (linux)", runNumber: 12, repo: "niach/exponential", status: "in_progress", conclusion: nil, startedAt: "2026-11-13T10:20:00.000Z", completedAt: nil),
        Job(id: "d", runnerDeviceId: "d1", check: "lint", runNumber: 12, repo: "niach/exponential", status: "completed", conclusion: "failure", startedAt: "2026-11-13T10:19:00.000Z", completedAt: "2026-11-13T10:19:45.000Z"),
        Job(id: "e", runnerDeviceId: "d1", check: "e2e", runNumber: 9, repo: "niach/spezl", status: "completed", conclusion: "success", startedAt: "2026-11-13T08:00:00.000Z", completedAt: "2026-11-13T08:30:00.000Z"),
        Job(id: "f", runnerDeviceId: "d1", check: "docs", runNumber: 8, repo: "niach/spezl", status: "completed", conclusion: "success", startedAt: "2026-11-13T07:00:00.000Z", completedAt: "2026-11-13T07:00:20.000Z"),
        Job(id: "g", runnerDeviceId: "d1", check: "old", runNumber: 7, repo: "niach/spezl", status: "completed", conclusion: "success", startedAt: "2026-11-13T06:00:00.000Z", completedAt: "2026-11-13T06:00:20.000Z"),
    ]
}

extension CiRun {
    // MARK: - The run page specimen (fixture `specimen`)

    public static let specimenNow = "2026-11-13T10:14:00.000Z"
    public static let specimenSelected = "j2"
    public static let specimenRun = Run(
        id: "r12", number: 12, name: "ci", state: "failure", error: nil,
        sha: "8f3c2a9d1e7b4c6a5f0e9d8c7b6a5f4e3d2c1b0a",
        startedAt: "2026-11-13T10:00:00.000Z", completedAt: "2026-11-13T10:12:40.000Z",
        ref: "exp/APP-33", provider: "exponential",
        title: "Mirror prunes deleted branches", createdAt: "2026-11-13T09:59:50.000Z"
    )
    public static let specimenRepository = "acme/engine"
    public static let specimenPullRequest = PullRequest(number: 213, base: "main")
    public static let specimenAuthor = "Mara Lind"
    public static let specimenJobs: [Job] = [
        Job(id: "j1", check: "build", position: 0, status: "completed", conclusion: "success", runnerLabel: "mint", startedAt: "2026-11-13T10:00:00.000Z", completedAt: "2026-11-13T10:04:10.000Z"),
        Job(
            id: "j2", check: "test (linux)", position: 1, status: "completed", conclusion: "failure", runnerLabel: "mint",
            startedAt: "2026-11-13T10:04:15.000Z", completedAt: "2026-11-13T10:12:40.000Z",
            steps: [
                Step(name: "Checkout", status: "completed", conclusion: "success", startedAt: 1794564255000, completedAt: 1794564259000),
                Step(name: "Install", status: "completed", conclusion: "success", startedAt: 1794564259000, completedAt: 1794564301000),
                Step(name: "Unit tests", status: "completed", conclusion: "failure", startedAt: 1794564301000, completedAt: 1794564760000),
                Step(name: "Upload report", status: "completed", conclusion: "skipped", startedAt: nil, completedAt: nil),
            ]
        ),
        Job(id: "j3", check: "deploy", position: 2, status: "completed", conclusion: "skipped", reason: "needs", completedAt: "2026-11-13T10:12:40.000Z"),
    ]
    public static let specimenLog = "##[group]Checkout 8f3c2a9d1e7b\n##[endgroup]\n##[group]Install\nbun install v1.3.14\n1652 packages installed [611.00ms]\n##[endgroup]\n##[group]Unit tests\n\u{1b}[32m✓\u{1b}[0m src/lib/ci/state.test.ts (6 tests) 12ms\n\u{1b}[32m✓\u{1b}[0m src/lib/ci/logs.test.ts (3 tests) 9ms\n\u{1b}[31m×\u{1b}[0m src/lib/ci/train.test.ts > squashes each PR in order\n  AssertionError: expected 'conflict' to be 'composed'\n Test Files  1 failed | 2 passed (3)\n##[error]exited with code 1\n##[endgroup]\n"
}
