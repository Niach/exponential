import Foundation

/// #EXP-2172 (packages/domain-contract fixtures/ci-page.json is the spec):
/// THE CI page (one root destination across every member team) and its
/// badge. #EXP-2247: THREE tabs, OVERVIEW (Needs you, Running now, then every
/// finished run by day under ONE filter bar with a Kind picker), MERGE QUEUE
/// (`CiPageQueue.swift`) and RUNNERS; the CI badge = the Needs you rows.
/// #EXP-2453: the rules are the shared domain core's (`domain::ci_page`
/// through `domain-ffi`, which replays the fixture): each list is ONE core
/// call over the whole input; this file maps ExpCore's value types onto the
/// binding and back. The genUI trees (`CiPageView`) stay Swift and are
/// replayed by `CiPageTests`.
public enum CiPage {
    // MARK: - Copy and test ids (fixture `copy` / `testIds`), read once from the core

    public enum Copy {
        public static let title = text("title")
        public static let tabs = map("tabs", Tab.allCases.map(\.rawValue))
        /// Phones' tab labels.
        public static let phoneTabs = map("phoneTabs", Tab.allCases.map(\.rawValue))
        public static let filters = map("filters", Filter.allCases.map(\.rawValue))
        public static let filterLabels = map("filterLabels", ["kind", "status", "repository"])
        /// #EXP-2247: the overview's Kind picker.
        public static let kindFilters = map("kindFilters", KindFilter.allCases.map(\.rawValue))
        public static let needsYou = text("needsYou")
        public static let runningNow = text("runningNow")
        public static let waitingForRunner = text("waitingForRunner")
        public enum Queue {
            public static let openRun = text("queue.openRun")
            public static let upNext = text("queue.upNext")
            public static let notReady = text("queue.notReady")
            public static let sentBack = text("queue.sentBack")
            public static let landed = text("queue.landed")
            public static let openLog = text("queue.openLog")
            public static let resume = text("queue.resume")
            public static let more = text("queue.more")
            public static let menu = map("queue.menu", ["mergeNow", "hold"])
            public static let whatHappened = text("queue.whatHappened")
            public static let quietTitle = text("queue.quietTitle")
        }
        /// #EXP-2580 (fixture FLAKY CHECKS): the merge queue's flake registry.
        public enum Flakes {
            public static let title = text("flakes.title")
            public static let one = text("flakes.one")
            public static let other = text("flakes.other")
        }
        public enum Runners {
            public static let offlineSince = text("runners.offlineSince")
        }
        public enum Empty {
            public static let runs = text("empty.runs")
            public static let filtered = text("empty.filtered")
            public static let train = text("empty.train")
            public static let runners = text("empty.runners")
        }

        static func text(_ path: String) -> String { dc("") { try ciPageCopy(path: path) } }

        private static func map(_ path: String, _ keys: [String]) -> [String: String] {
            Dictionary(uniqueKeysWithValues: keys.map { ($0, text("\(path).\($0)")) })
        }
    }

    public enum TestIds {
        public static let page = id("page")
        public static let tabs = id("tabs")
        public static let filters = id("filters")
        public static let statusFilter = id("statusFilter")
        public static let repoFilter = id("repoFilter")
        public static let runs = id("runs")
        public static let runRow = id("runRow")
        public static let runners = id("runners")
        public static let runnerRow = id("runnerRow")
        public static let runnerChip = id("runnerChip")
        public static let queue = id("queue")
        public static let queueRepo = id("queueRepo")
        public static let queueNow = id("queueNow")
        public static let queueRow = id("queueRow")
        public static let overview = id("overview")
        public static let needs = id("needs")
        public static let needsRow = id("needsRow")
        public static let running = id("running")
        public static let liveRow = id("liveRow")
        public static let kindFilter = id("kindFilter")
        public static let queueQuiet = id("queueQuiet")
        public static let queueFlakes = id("queueFlakes")
        public static let flakeRow = id("flakeRow")

        private static func id(_ key: String) -> String { dc("") { try ciPageTestId(key: key) } }
    }

    // MARK: - Inputs

    public enum Source: String, Sendable, Equatable { case exponential, github }
    public enum Filter: String, Sendable, Equatable, CaseIterable { case all, running, failed, mine }
    /// The tab order (#EXP-2247: the overview opens first).
    public enum Tab: String, Sendable, Equatable, CaseIterable { case overview, train, runners }
    /// #EXP-2214: what a run is for (`runKind`).
    public enum RunKind: String, Sendable, Equatable { case train, pullRequest = "pull_request", release, branch }
    /// #EXP-2247: the overview's Kind picker (`all` = every kind), in order.
    public enum KindFilter: String, Sendable, Equatable, CaseIterable {
        case all, pullRequest = "pull_request", train, release, branch

        /// The kinds it lets through; nil = every kind.
        public var kinds: [RunKind]? { RunKind(rawValue: rawValue).map { [$0] } }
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
        /// #EXP-2214: the merge queue's runs and history.
        public var trains: [Train]
        public var trainEvents: [TrainEvent]
        public var viewerId: String
        public var now: String
        /// The viewer's clock offset from UTC in minutes (Today / Yesterday).
        public var utcOffsetMinutes: Int
        /// #EXP-2580: the flake registry (`ci.flakes`, read on open; empty = none).
        public var flakes: [Flake]

        public init(
            runs: [Run], jobs: [Job], repos: [Repo], pullRequests: [Pr], sessions: [Session], runners: [Runner],
            users: [User] = [], trains: [Train] = [], trainEvents: [TrainEvent] = [], viewerId: String, now: String,
            utcOffsetMinutes: Int = 0, flakes: [Flake] = []
        ) {
            self.flakes = flakes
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

    public struct RunFilter: Equatable, Sendable {
        public var status: Filter
        public var repositoryId: String?
        public var source: Source?

        public init(status: Filter = .all, repositoryId: String? = nil, source: Source? = nil) {
            self.status = status
            self.repositoryId = repositoryId
            self.source = source
        }

        public static let all = RunFilter()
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

    public struct RunGroup: Equatable, Sendable {
        /// The local day `yyyy-mm-dd`.
        public let id: String
        public let title: String
        public var rows: [RunListRow]
    }

    public struct RunnerChip: Equatable, Sendable {
        public let label: String
        public let online: Bool
    }

    public struct Option: Equatable, Sendable {
        public let label: String
        public let value: String
    }

    public struct RunnerRow: Equatable, Sendable {
        public let id: String
        public let title: String
        /// The labels it takes jobs for, OS first.
        public let subtitle: String
        public let online: Bool
        /// `{busy} of {slots} busy` online; nil offline.
        public let busy: String?
        /// Our queued jobs this runner could take; nil when none.
        public let queue: String?
        /// The last beat of an offline runner (ISO); nil online or never seen.
        public let offlineSince: String?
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

    /// `mine`: the viewer started the run, or its pull request's chat is the
    /// viewer's.
    public static func isMine(_ run: Run, viewerId: String, pullRequests: [Pr], sessions: [Session]) -> Bool {
        dc(false) { try ciPageIsMine(run: run.dc, viewerId: viewerId, pullRequests: pullRequests.map(\.dc), sessions: sessions.map(\.dc)) }
    }

    /// #EXP-2214 (fixture `kindCases`): what a run is for.
    public static func runKind(_ run: Run, repos: [Repo]) -> RunKind {
        RunKind(dc(.branch) { try ciPageRunKind(run: run.dc, repos: repos.map(\.dc)) })
    }

    public static func repoName(_ repos: [Repo], _ id: String) -> String {
        dc(id) { try ciPageRepoName(repos: repos.map(\.dc), id: id) }
    }

    /// One row of the list (both form factors' strings).
    public static func runRow(_ run: Run, _ input: Input) -> RunListRow {
        RunListRow(dc(DcCiRunListRow.empty(run.id)) { try ciPageRunRow(run: run.dc, input: input.dc) })
    }

    /// The runs of the filter (#EXP-2214: of `kinds` when given), newest
    /// first, at most `limits.runs`.
    public static func runList(_ input: Input, filter: RunFilter, kinds: [RunKind]? = nil) -> [RunListRow] {
        dc([]) { try ciPageRunList(input: input.dc, filter: filter.dc, kinds: kinds?.map(\.dc)) }.map(RunListRow.init)
    }

    /// A day's section title: Today, Yesterday, else `27 Nov` (+ the year
    /// when it is not this year's).
    public static func dayTitle(_ day: String, now: String, utcOffsetMinutes: Int) -> String {
        dc(day) { try ciPageDayTitle(day: day, now: now, utcOffsetMinutes: Int64(utcOffsetMinutes)) }
    }

    /// #EXP-2247: the overview's history: the FINISHED runs of the filter,
    /// one section per local day, newest first.
    public static func runGroups(_ input: Input, filter: RunFilter, kinds: [RunKind]? = nil) -> [RunGroup] {
        dc([]) { try ciPageRunGroups(input: input.dc, filter: filter.dc, kinds: kinds?.map(\.dc)) }.map(RunGroup.init)
    }

    /// The repository pick: `All repositories`, then every repository that
    /// has a run, by name.
    public static func repoOptions(_ input: Input) -> [Option] {
        dc([]) { try ciPageRepoOptions(input: input.dc) }.map { Option(label: $0.label, value: $0.value) }
    }

    /// The toolbar's runner chip (it opens the Runners tab): `{online} of
    /// {total} runners`, a green dot while one is online. nil without runners.
    public static func runnerChip(_ input: Input) -> RunnerChip? {
        dc(nil) { try ciPageRunnerChip(input: input.dc) }.map { RunnerChip(label: $0.label, online: $0.online) }
    }

    /// A runner's labels: its OS, then its own, lower-cased.
    public static func runnerLabels(platform: String?, labels: [String]) -> [String] {
        let runner = DcCiPageRunner(id: "", label: "", platform: platform, labels: labels, slots: 0, lastSeenAt: nil)
        return dc(labels) { try ciPageRunnerLabels(runner: runner) }
    }

    /// The Runners tab: online first, then by name.
    public static func runnerRows(_ input: Input) -> [RunnerRow] {
        dc([]) { try ciPageRunnerRows(input: input.dc) }.map(RunnerRow.init)
    }

    /// `/ci` (query + hash ignored): the CI page's path.
    public static func isPagePath(_ path: String) -> Bool {
        let bare = path.prefix { $0 != "#" && $0 != "?" }
        return bare.split(separator: "/").map(String.init) == ["ci"]
    }

    /// #EXP-2247 tab counts (after each label, muted; 0 = none): the Needs
    /// you rows, the merge queue's PRs (testing + up next), the runners.
    public static func tabCounts(_ input: Input) -> [Tab: Int] {
        let counts = dc(DcCiTabCounts(overview: 0, train: 0, runners: 0)) { try ciPageTabCounts(input: input.dc) }
        return [.overview: Int(counts.overview), .train: Int(counts.train), .runners: Int(counts.runners)]
    }
}

// MARK: - The binding's values as ExpCore's (and back)

extension CiPage.RunGroup {
    init(_ dc: DcCiRunGroup) { self.init(id: dc.id, title: dc.title, rows: dc.rows.map(CiPage.RunListRow.init)) }
}

extension CiPage.RunnerRow {
    init(_ dc: DcCiRunnerRow) {
        self.init(
            id: dc.id, title: dc.title, subtitle: dc.subtitle, online: dc.online, busy: dc.busy, queue: dc.queue,
            offlineSince: dc.offlineSince
        )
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

extension CiPage.Filter {
    var dc: DcCiFilter {
        switch self {
        case .all: .all
        case .running: .running
        case .failed: .failed
        case .mine: .mine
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

extension CiPage.RunFilter {
    var dc: DcCiRunFilter { DcCiRunFilter(status: status.dc, repositoryId: repositoryId, source: source?.dc) }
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

extension DcCiRunListRow {
    /// The fallback row of a failed call (never drawn in practice).
    static func empty(_ id: String) -> DcCiRunListRow {
        DcCiRunListRow(
            id: id, status: "queued", statusLabel: "", glyph: "ci-queued", tone: "neutral", title: "", workflow: "",
            repositoryId: "", repository: "", repo: "", refName: "", sha: "", trigger: "", source: "exponential", sourceLabel: "",
            sourceIcon: "brand-exponential", duration: nil, at: "", author: nil, kind: .branch, identifier: nil, subtitle: "",
            phoneSubtitle: ""
        )
    }
}
