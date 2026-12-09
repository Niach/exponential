import Foundation

/// #EXP-2172 (packages/domain-contract fixtures/ci-page.json is the spec):
/// THE CI page (one root destination across every member team) and its
/// badge. #EXP-2665 (Danny 2026-12-09, "just like in github"): the page is
/// ONE RUNS LIST (`ciRuns`): running, then queued, then finished newest
/// first, under Status / Repository / Branch / Event pickers; nothing on it
/// asks the viewer to act. The CI badge = the jobs running now (`muted`).
/// #EXP-2453: the rules are the shared domain core's (`domain::ci_page`
/// through `domain-ffi`, which replays the fixture): each list is ONE core
/// call over the whole input; this file maps ExpCore's value types onto the
/// binding and back. The genUI tree (`CiPageView`) stays Swift and is
/// replayed by `CiPageTests`.
public enum CiPage {
    // MARK: - Copy and test ids (fixture `copy` / `testIds`), read once from the core

    public enum Copy {
        public static let title = text("title")
        public enum Queue {
            /// The run page's What happened Section and its Open log.
            public static let openLog = text("queue.openLog")
            public static let whatHappened = text("queue.whatHappened")
        }
        /// #EXP-2665: the runs list (`copy.runs`).
        public enum Runs {
            public static let filterLabels = map("runs.filterLabels", ["status", "repository", "branch", "event"])
            public static let statuses = map("runs.statuses", RunsStatus.allCases.map(\.rawValue))
            public static let events = map("runs.events", KindFilter.allCases.map(\.rawValue))
            public static let queued = text("runs.queued")
            public static let empty = text("runs.empty")
            public static let filtered = text("runs.filtered")
        }

        static func text(_ path: String) -> String { dc("") { try ciPageCopy(path: path) } }

        private static func map(_ path: String, _ keys: [String]) -> [String: String] {
            Dictionary(uniqueKeysWithValues: keys.map { ($0, text("\(path).\($0)")) })
        }
    }

    public enum TestIds {
        public static let page = id("page")
        public static let statusFilter = id("statusFilter")
        public static let repoFilter = id("repoFilter")
        /// #EXP-2665: the runs list.
        public static let runsFilters = id("runsFilters")
        public static let runsList = id("runsList")
        public static let runsRow = id("runsRow")
        public static let branchFilter = id("branchFilter")
        public static let eventFilter = id("eventFilter")

        private static func id(_ key: String) -> String { dc("") { try ciPageTestId(key: key) } }
    }

    // MARK: - Inputs

    public enum Source: String, Sendable, Equatable { case exponential, github }
    /// #EXP-2214: what a run is for (`runKind`).
    public enum RunKind: String, Sendable, Equatable { case train, pullRequest = "pull_request", release, branch }
    /// #EXP-2665: the Event picker (`all` = every kind), in order.
    public enum KindFilter: String, Sendable, Equatable, CaseIterable {
        case all, pullRequest = "pull_request", train, release, branch

        /// The kind it lets through; nil = every kind.
        public var kind: RunKind? { RunKind(rawValue: rawValue) }
    }

    public struct Run: Equatable, Sendable {
        public let id: String
        public let repositoryId: String
        public let number: Int
        public let name: String
        public let sha: String
        public let ref: String?
        public let trigger: String
        public let state: String
        public let pullRequestId: String?
        public let createdByUserId: String?
        public let provider: String
        public let startedAt: String?
        public let completedAt: String?
        public let createdAt: String
        /// What the run is about (`ci_runs.title`).
        public let title: String?
        /// #EXP-2214: the merge queue run it tests (`ci_runs.merge_train_id`).
        public let mergeTrainId: String?

        public init(
            id: String, repositoryId: String, number: Int, name: String, sha: String = "", ref: String?,
            trigger: String, state: String, pullRequestId: String?, createdByUserId: String?, provider: String,
            startedAt: String?, completedAt: String?, createdAt: String, title: String? = nil, mergeTrainId: String? = nil
        ) {
            self.title = title
            self.id = id
            self.repositoryId = repositoryId
            self.number = number
            self.name = name
            self.sha = sha
            self.ref = ref
            self.trigger = trigger
            self.state = state
            self.pullRequestId = pullRequestId
            self.createdByUserId = createdByUserId
            self.provider = provider
            self.startedAt = startedAt
            self.completedAt = completedAt
            self.createdAt = createdAt
            self.mergeTrainId = mergeTrainId
        }
    }

    public struct Job: Equatable, Sendable {
        /// #EXP-2214: the Sent back row's Open log names a job.
        public let id: String
        public let runId: String
        public let check: String
        public let status: String
        public let conclusion: String?
        public let runsOn: [String]
        public let runnerDeviceId: String?
        public let provider: String

        public init(
            id: String = "", runId: String, check: String = "", status: String, conclusion: String?, runsOn: [String],
            runnerDeviceId: String?, provider: String
        ) {
            self.id = id
            self.runId = runId
            self.check = check
            self.status = status
            self.conclusion = conclusion
            self.runsOn = runsOn
            self.runnerDeviceId = runnerDeviceId
            self.provider = provider
        }
    }

    public struct Repo: Equatable, Sendable {
        public let id: String
        public let fullName: String
        /// #EXP-2214: a push to it is a release run (nil = `main`).
        public let defaultBranch: String?

        public init(id: String, fullName: String, defaultBranch: String? = nil) {
            self.id = id
            self.fullName = fullName
            self.defaultBranch = defaultBranch
        }
    }

    public struct Pr: Equatable, Sendable {
        public let id: String
        public let number: Int
        public let title: String
        public let repositoryId: String
        public let rootSessionId: String?
        public let base: String
        /// #EXP-2214: open | draft | merged | closed.
        public let state: String
        public let mergeState: String?
        /// What a `checks` PR waits for (merge-train.json `mergeWait`).
        public let mergeWait: String?
        /// person | bounces | timeout | no_checks | conflict.
        public let mergeHold: String?
        public let mergeNow: Bool
        public let mergeAttempts: Int
        public let mergePosition: Int?
        public let mergeTrainId: String?

        public init(
            id: String, number: Int, title: String, repositoryId: String, rootSessionId: String?, base: String,
            state: String = "open", mergeState: String?, mergeWait: String? = nil, mergeHold: String? = nil,
            mergeNow: Bool = false, mergeAttempts: Int = 0, mergePosition: Int?, mergeTrainId: String?
        ) {
            self.id = id
            self.number = number
            self.title = title
            self.repositoryId = repositoryId
            self.rootSessionId = rootSessionId
            self.base = base
            self.state = state
            self.mergeState = mergeState
            self.mergeWait = mergeWait
            self.mergeHold = mergeHold
            self.mergeNow = mergeNow
            self.mergeAttempts = mergeAttempts
            self.mergePosition = mergePosition
            self.mergeTrainId = mergeTrainId
        }
    }

    /// #EXP-2214: one merge queue run (`merge_trains`, the synced columns).
    public struct Train: Equatable, Sendable {
        public let id: String
        public let repositoryId: String
        public let base: String
        public let baseSha: String?
        /// PR ids per unit (a stack bottom first).
        public let units: [[String]]
        public let state: String
        public let attempt: Int
        public let bisectOf: String?
        /// The bisect halves still to test after it.
        public let pending: [[[String]]]
        public let untested: Bool
        public let testedSha: String?
        public let createdAt: String
        public let finishedAt: String?

        public init(
            id: String, repositoryId: String, base: String, baseSha: String?, units: [[String]], state: String,
            attempt: Int = 0, bisectOf: String? = nil, pending: [[[String]]] = [], untested: Bool = false,
            testedSha: String? = nil, createdAt: String, finishedAt: String? = nil
        ) {
            self.id = id
            self.repositoryId = repositoryId
            self.base = base
            self.baseSha = baseSha
            self.units = units
            self.state = state
            self.attempt = attempt
            self.bisectOf = bisectOf
            self.pending = pending
            self.untested = untested
            self.testedSha = testedSha
            self.createdAt = createdAt
            self.finishedAt = finishedAt
        }
    }

    /// #EXP-2214: one row of the queue's history (`merge_train_events`).
    public struct TrainEvent: Equatable, Sendable {
        public let id: String
        public let repositoryId: String
        public let pullRequestId: String
        public let mergeTrainId: String?
        /// landed | failing | conflict | held | merge_now | resumed.
        public let kind: String
        public let base: String
        public let attempt: Int
        public let reason: String?
        public let checks: [String]
        public let ciJobId: String?
        public let jobUrl: String?
        public let files: [String]
        public let sha: String?
        public let byUserId: String?
        public let createdAt: String

        public init(
            id: String, repositoryId: String, pullRequestId: String, mergeTrainId: String?, kind: String, base: String,
            attempt: Int = 0, reason: String? = nil, checks: [String] = [], ciJobId: String? = nil, jobUrl: String? = nil,
            files: [String] = [], sha: String? = nil, byUserId: String? = nil, createdAt: String
        ) {
            self.id = id
            self.repositoryId = repositoryId
            self.pullRequestId = pullRequestId
            self.mergeTrainId = mergeTrainId
            self.kind = kind
            self.base = base
            self.attempt = attempt
            self.reason = reason
            self.checks = checks
            self.ciJobId = ciJobId
            self.jobUrl = jobUrl
            self.files = files
            self.sha = sha
            self.byUserId = byUserId
            self.createdAt = createdAt
        }
    }

    /// A session row: its starter (`userId`).
    public struct Session: Equatable, Sendable {
        public let id: String
        public let userId: String

        public init(id: String, userId: String) {
            self.id = id
            self.userId = userId
        }
    }

    public struct Runner: Equatable, Sendable {
        public let id: String
        public let label: String
        public let platform: String?
        public let labels: [String]
        public let slots: Int
        public let lastSeenAt: String?

        public init(id: String, label: String, platform: String?, labels: [String], slots: Int, lastSeenAt: String?) {
            self.id = id
            self.label = label
            self.platform = platform
            self.labels = labels
            self.slots = slots
            self.lastSeenAt = lastSeenAt
        }
    }

    /// A person a run names (its author), from the users shape.
    public struct User: Equatable, Sendable {
        public let id: String
        public let name: String
        public let image: String?

        public init(id: String, name: String, image: String?) {
            self.id = id
            self.name = name
            self.image = image
        }
    }

    public struct Input: Equatable, Sendable {
        public var runs: [Run]
        public var jobs: [Job]
        public var repos: [Repo]
        public var pullRequests: [Pr]
        public var sessions: [Session]
        public var runners: [Runner]
        public var users: [User]
        /// #EXP-2214: the merge queue's runs and history (a run's batch title).
        public var trains: [Train]
        public var trainEvents: [TrainEvent]
        public var viewerId: String
        public var now: String
        /// The viewer's clock offset from UTC in minutes.
        public var utcOffsetMinutes: Int

        public init(
            runs: [Run], jobs: [Job], repos: [Repo], pullRequests: [Pr], sessions: [Session], runners: [Runner],
            users: [User] = [], trains: [Train] = [], trainEvents: [TrainEvent] = [], viewerId: String, now: String,
            utcOffsetMinutes: Int = 0
        ) {
            self.runs = runs
            self.jobs = jobs
            self.repos = repos
            self.pullRequests = pullRequests
            self.sessions = sessions
            self.runners = runners
            self.users = users
            self.trains = trains
            self.trainEvents = trainEvents
            self.viewerId = viewerId
            self.now = now
            self.utcOffsetMinutes = utcOffsetMinutes
        }
    }

    /// #EXP-2665: the runs list's Status picker (`CI_RUNS_STATUSES`, in order).
    public enum RunsStatus: String, Sendable, Equatable, CaseIterable { case all, running, queued, passed, failed, cancelled }

    /// #EXP-2665 `CiRunsFilter`: nil / `all` = none.
    public struct RunsFilter: Equatable, Sendable {
        public var status: RunsStatus
        public var repositoryId: String?
        /// A run's ref.
        public var branch: String?
        public var event: KindFilter

        public init(status: RunsStatus = .all, repositoryId: String? = nil, branch: String? = nil, event: KindFilter = .all) {
            self.status = status
            self.repositoryId = repositoryId
            self.branch = branch
            self.event = event
        }

        public static let all = RunsFilter()

        /// A picker narrows the list (the empty state says so).
        public var narrowed: Bool { status != .all || repositoryId != nil || branch != nil || event != .all }
    }

    // MARK: - Rows

    public struct RunListRow: Equatable, Sendable {
        public let id: String
        public let status: CiRun.Status
        public let statusLabel: String
        public let glyph: PrChecks.Glyph
        /// The catalog tone (`statusTones`).
        public let tone: String
        /// A tag run's tag, else the commit / PR line (`title`), else the
        /// merge queue batch, else the pipeline's name.
        public let title: String
        /// `name #n`.
        public let workflow: String
        public let repositoryId: String
        public let repository: String
        /// The repository's own name (after the owner).
        public let repo: String
        public let ref: String
        public let sha: String
        public let trigger: String
        public let source: Source
        public let sourceLabel: String
        /// `github` | `brand-exponential`.
        public let sourceIcon: String
        /// nil before it started.
        public let duration: String?
        /// When it started, else when it was queued (the age, relative).
        public let at: String
        public let author: User?
        /// #EXP-2247: what it is for (`runKind`).
        public let kind: RunKind
        /// Its pull request's `#n`, else nil.
        public let identifier: String?
        /// Wide: `#n · repo · kind · workflow` (the kind is copy.kindWords,
        /// a branch run's own ref).
        public let subtitle: String
        /// Phones: `#n · repo · duration` (else copy.waitingForRunner);
        /// phones draw no trailing meta.
        public let phoneSubtitle: String
    }

    /// #EXP-2665: one row of THE runs list: the list row plus its runs-list
    /// strings.
    public struct RunsRow: Equatable, Sendable {
        public let row: RunListRow
        /// Wide subtitle: `repo · ref · trigger · workflow`.
        public let detail: String
        /// Phones: `repo · ref` (the age follows, drawn relative).
        public let phoneDetail: String
        /// The duration, else copy.runs.queued.
        public let meta: String
    }

    public struct Option: Equatable, Sendable {
        public let label: String
        public let value: String
    }

    /// #EXP-2665: the runs page's whole read (rows and pickers) in one call.
    public struct RunsSnapshot: Equatable, Sendable {
        public var rows: [RunsRow]
        /// The Repository picker (empty on the repo page).
        public var repoOptions: [Option]
        /// The Branch picker (of the fixed or picked repository).
        public var branchOptions: [Option]

        static let empty = RunsSnapshot(rows: [], repoOptions: [], branchOptions: [])
    }

    // MARK: - The core's rules (one call per list)

    /// The one status table (fixture `statusTones`, also the run page's):
    /// running is the only blue, moving mark. Tone = the catalog's Tone
    /// (`neutral` | `info` | `success` | `danger`).
    private static let statusTones: [CiRun.Status: (glyph: PrChecks.Glyph, tone: String)] = Dictionary(
        uniqueKeysWithValues: [CiRun.Status.queued, .running, .passed, .failed, .cancelled].map { status in
            let tone = dc(DcCiStatusTone(glyph: "ci-queued", tone: "neutral")) { try ciPageStatusTone(status: status.dc) }
            return (status, (glyph: PrChecks.Glyph(rawValue: tone.glyph) ?? .queued, tone: tone.tone))
        }
    )

    public static func statusTone(_ status: CiRun.Status) -> (glyph: PrChecks.Glyph, tone: String) {
        statusTones[status] ?? (.queued, "neutral")
    }

    /// A run's source; anything but `github` is ours.
    public static func source(_ provider: String) -> Source {
        Source(dc(.exponential) { try ciPageSource(provider: provider) })
    }

    /// #EXP-2214 (fixture `kindCases`): what a run is for.
    public static func runKind(_ run: Run, repos: [Repo]) -> RunKind {
        RunKind(dc(.branch) { try ciPageRunKind(run: run.dc, repos: repos.map(\.dc)) })
    }

    public static func repoName(_ repos: [Repo], _ id: String) -> String {
        dc(id) { try ciPageRepoName(repos: repos.map(\.dc), id: id) }
    }

    /// #EXP-2665 (ci-page.json `runsCases`): THE runs list, its Repository
    /// and Branch pickers, in one call (`repositoryId` = the repo page's one
    /// repository: no Repository picker). A screen keeps an `Index`.
    public static func runsSnapshot(_ input: Input, filter: RunsFilter, repositoryId: String? = nil) -> RunsSnapshot {
        dc(.empty) { RunsSnapshot(try ciPageRunsSnapshot(input: input.dc, filter: filter.dc, repositoryId: repositoryId)) }
    }

    /// #EXP-2665 (`runningJobsCases`, nav-badges.json destination `ci`): the
    /// jobs `in_progress` of the runs still pending, `muted`; 0 = no badge.
    public static func runningJobs(runs: [Run], jobs: [Job]) -> NavBadges.Value {
        let badge = dc(DcCountBadge(count: 0, tone: "muted")) { try ciPageRunningJobs(runs: runs.map(\.dc), jobs: jobs.map(\.dc)) }
        return NavBadges.Value(count: Int(badge.count), tone: NavBadges.Tone(rawValue: badge.tone) ?? .muted)
    }

    /// `/ci` (query + hash ignored): the CI page's path.
    public static func isPagePath(_ path: String) -> Bool {
        let bare = path.prefix { $0 != "#" && $0 != "?" }
        return bare.split(separator: "/").map(String.init) == ["ci"]
    }
}

// MARK: - The binding's values as ExpCore's (and back)

extension CiPage.RunsSnapshot {
    init(_ dc: DcCiRunsSnapshot) {
        self.init(
            rows: dc.rows.map(CiPage.RunsRow.init),
            repoOptions: dc.repoOptions.map { CiPage.Option(label: $0.label, value: $0.value) },
            branchOptions: dc.branchOptions.map { CiPage.Option(label: $0.label, value: $0.value) }
        )
    }
}

extension CiPage.RunsRow {
    init(_ dc: DcCiRunsRow) {
        self.init(row: CiPage.RunListRow(dc.row), detail: dc.detail, phoneDetail: dc.phoneDetail, meta: dc.meta)
    }
}

extension CiPage.RunsStatus {
    var dc: DcCiRunsStatus {
        switch self {
        case .all: .all
        case .running: .running
        case .queued: .queued
        case .passed: .passed
        case .failed: .failed
        case .cancelled: .cancelled
        }
    }
}

extension CiPage.RunsFilter {
    var dc: DcCiRunsFilter {
        DcCiRunsFilter(status: status.dc, repositoryId: repositoryId, branch: branch, event: event.kind?.dc)
    }
}

extension CiRun.Status {
    var dc: DcCiRunStatus {
        switch self {
        case .queued: .queued
        case .running: .running
        case .passed: .passed
        case .failed: .failed
        case .cancelled: .cancelled
        }
    }

    /// A status id (`failed`…) the core hands back as text.
    init(id: String) { self = CiRun.Status(rawValue: id) ?? .queued }
}

extension CiPage.Source {
    init(_ source: DcCiSource) {
        switch source {
        case .exponential: self = .exponential
        case .github: self = .github
        }
    }

    var dc: DcCiSource {
        switch self {
        case .exponential: .exponential
        case .github: .github
        }
    }
}

extension CiPage.RunKind {
    init(_ kind: DcCiRunKind) {
        switch kind {
        case .train: self = .train
        case .pullRequest: self = .pullRequest
        case .release: self = .release
        case .branch: self = .branch
        }
    }

    var dc: DcCiRunKind {
        switch self {
        case .train: .train
        case .pullRequest: .pullRequest
        case .release: .release
        case .branch: .branch
        }
    }
}

extension CiPage.Run {
    init(_ r: DcCiPageRun) {
        self.init(
            id: r.id, repositoryId: r.repositoryId, number: Int(r.number), name: r.name, sha: r.sha, ref: r.refName,
            trigger: r.trigger, state: r.state, pullRequestId: r.pullRequestId, createdByUserId: r.createdByUserId,
            provider: r.provider, startedAt: r.startedAt, completedAt: r.completedAt, createdAt: r.createdAt,
            title: r.title, mergeTrainId: r.mergeTrainId
        )
    }

    var dc: DcCiPageRun {
        DcCiPageRun(
            id: id, repositoryId: repositoryId, number: Int64(number), name: name, sha: sha, refName: ref, trigger: trigger,
            state: state, pullRequestId: pullRequestId, createdByUserId: createdByUserId, provider: provider,
            startedAt: startedAt, completedAt: completedAt, createdAt: createdAt, title: title, mergeTrainId: mergeTrainId
        )
    }
}

extension CiPage.Job {
    init(_ j: DcCiPageJob) {
        self.init(
            id: j.id, runId: j.runId, check: j.check, status: j.status, conclusion: j.conclusion, runsOn: j.runsOn,
            runnerDeviceId: j.runnerDeviceId, provider: j.provider
        )
    }

    var dc: DcCiPageJob {
        DcCiPageJob(
            id: id, runId: runId, check: check, status: status, conclusion: conclusion, runsOn: runsOn,
            runnerDeviceId: runnerDeviceId, provider: provider
        )
    }
}

extension CiPage.Repo {
    init(_ r: DcCiPageRepo) { self.init(id: r.id, fullName: r.fullName, defaultBranch: r.defaultBranch) }

    var dc: DcCiPageRepo { DcCiPageRepo(id: id, fullName: fullName, defaultBranch: defaultBranch) }
}

extension CiPage.Pr {
    init(_ p: DcCiPagePr) {
        self.init(
            id: p.id, number: Int(p.number), title: p.title, repositoryId: p.repositoryId, rootSessionId: p.rootSessionId,
            base: p.base, state: p.state, mergeState: p.mergeState, mergeWait: p.mergeWait, mergeHold: p.mergeHold,
            mergeNow: p.mergeNow, mergeAttempts: Int(p.mergeAttempts), mergePosition: p.mergePosition.map { Int($0) },
            mergeTrainId: p.mergeTrainId
        )
    }

    var dc: DcCiPagePr {
        DcCiPagePr(
            id: id, number: Int64(number), title: title, repositoryId: repositoryId, rootSessionId: rootSessionId, base: base,
            state: state, mergeState: mergeState, mergeWait: mergeWait, mergeHold: mergeHold, mergeNow: mergeNow,
            mergeAttempts: Int64(mergeAttempts), mergePosition: mergePosition.map { Int64($0) }, mergeTrainId: mergeTrainId
        )
    }
}

extension CiPage.Train {
    init(_ t: DcCiPageTrain) {
        self.init(
            id: t.id, repositoryId: t.repositoryId, base: t.base, baseSha: t.baseSha, units: t.units, state: t.state,
            attempt: Int(t.attempt), bisectOf: t.bisectOf, pending: t.pending, untested: t.untested, testedSha: t.testedSha,
            createdAt: t.createdAt, finishedAt: t.finishedAt
        )
    }

    var dc: DcCiPageTrain {
        DcCiPageTrain(
            id: id, repositoryId: repositoryId, base: base, baseSha: baseSha, units: units, state: state, attempt: Int64(attempt),
            bisectOf: bisectOf, pending: pending, untested: untested, testedSha: testedSha, createdAt: createdAt, finishedAt: finishedAt
        )
    }
}

extension CiPage.TrainEvent {
    init(_ e: DcCiPageTrainEvent) {
        self.init(
            id: e.id, repositoryId: e.repositoryId, pullRequestId: e.pullRequestId, mergeTrainId: e.mergeTrainId, kind: e.kind,
            base: e.base, attempt: Int(e.attempt), reason: e.reason, checks: e.checks, ciJobId: e.ciJobId, jobUrl: e.jobUrl,
            files: e.files, sha: e.sha, byUserId: e.byUserId, createdAt: e.createdAt
        )
    }

    var dc: DcCiPageTrainEvent {
        DcCiPageTrainEvent(
            id: id, repositoryId: repositoryId, pullRequestId: pullRequestId, mergeTrainId: mergeTrainId, kind: kind, base: base,
            attempt: Int64(attempt), reason: reason, checks: checks, ciJobId: ciJobId, jobUrl: jobUrl, files: files, sha: sha,
            byUserId: byUserId, createdAt: createdAt
        )
    }
}

extension CiPage.Session {
    init(_ s: DcCiPageSession) { self.init(id: s.id, userId: s.userId) }

    var dc: DcCiPageSession { DcCiPageSession(id: id, userId: userId) }
}

extension CiPage.Runner {
    init(_ r: DcCiPageRunner) {
        self.init(id: r.id, label: r.label, platform: r.platform, labels: r.labels, slots: Int(r.slots), lastSeenAt: r.lastSeenAt)
    }

    var dc: DcCiPageRunner {
        DcCiPageRunner(id: id, label: label, platform: platform, labels: labels, slots: Int64(slots), lastSeenAt: lastSeenAt)
    }
}

extension CiPage.User {
    init(_ u: DcCiPageUser) { self.init(id: u.id, name: u.name, image: u.image) }

    var dc: DcCiPageUser { DcCiPageUser(id: id, name: name, image: image) }
}

extension CiPage.Input {
    init(_ i: DcCiPageInput) {
        self.init(
            runs: i.runs.map(CiPage.Run.init), jobs: i.jobs.map(CiPage.Job.init), repos: i.repos.map(CiPage.Repo.init),
            pullRequests: i.pullRequests.map(CiPage.Pr.init), sessions: i.sessions.map(CiPage.Session.init),
            runners: i.runners.map(CiPage.Runner.init), users: i.users.map(CiPage.User.init),
            trains: i.trains.map(CiPage.Train.init), trainEvents: i.trainEvents.map(CiPage.TrainEvent.init),
            viewerId: i.viewerId, now: i.now, utcOffsetMinutes: Int(i.utcOffsetMinutes)
        )
    }

    /// The whole input as the core reads it (one crossing per list call).
    var dc: DcCiPageInput {
        DcCiPageInput(
            runs: runs.map(\.dc), jobs: jobs.map(\.dc), repos: repos.map(\.dc), pullRequests: pullRequests.map(\.dc),
            sessions: sessions.map(\.dc), runners: runners.map(\.dc), users: users.map(\.dc), trains: trains.map(\.dc),
            trainEvents: trainEvents.map(\.dc), viewerId: viewerId, now: now, utcOffsetMinutes: Int64(utcOffsetMinutes)
        )
    }
}

extension CiPage.RunListRow {
    init(_ r: DcCiRunListRow) {
        self.init(
            id: r.id, status: CiRun.Status(id: r.status), statusLabel: r.statusLabel,
            glyph: PrChecks.Glyph(rawValue: r.glyph) ?? .queued, tone: r.tone, title: r.title, workflow: r.workflow,
            repositoryId: r.repositoryId, repository: r.repository, repo: r.repo, ref: r.refName, sha: r.sha,
            trigger: r.trigger, source: CiPage.Source(rawValue: r.source) ?? .exponential, sourceLabel: r.sourceLabel,
            sourceIcon: r.sourceIcon, duration: r.duration, at: r.at, author: r.author.map(CiPage.User.init),
            kind: CiPage.RunKind(r.kind), identifier: r.identifier, subtitle: r.subtitle, phoneSubtitle: r.phoneSubtitle
        )
    }
}

