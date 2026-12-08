import Foundation

/// #EXP-2214 / #EXP-2247 (fixtures/ci-page.json `queueCases`, `etaCases`,
/// `typicalTrainMs`, `runContextCases`): the Merge queue tab and the run
/// page's context. #EXP-2453: the core's (`ci_page_queue`,
/// `ci_page_run_context`…), one call over the whole input.
extension CiPage {
    // MARK: - Flaky checks (#EXP-2580, fixture FLAKY CHECKS, `flakeCases`)

    /// One registry row (`ci.flakes`): a train check that passed on its retry.
    public struct Flake: Equatable, Sendable, Decodable {
        public let repositoryId: String
        public let name: String
        public let flakes: Int
        public let lastSeenAt: String

        public init(repositoryId: String, name: String, flakes: Int, lastSeenAt: String) {
            self.repositoryId = repositoryId
            self.name = name
            self.flakes = flakes
            self.lastSeenAt = lastSeenAt
        }
    }

    /// A row of the merge queue tab's Flaky checks Section.
    public struct FlakeRow: Equatable, Sendable {
        public let id: String
        public let title: String
        /// The repository's last segment; nil on the repo page (one repository).
        public let repo: String?
        /// copy.flakes.one | copy.flakes.other with {count}.
        public let badge: String
        public let lastSeenAt: String
    }

    /// ci-page.json `limits.flakes`.
    public static let flakesLimit = 20

    /// The flaky checks, most flakes first (then the newest, then by name),
    /// at most `limits.flakes`; one repository's on the repo page. A port of
    /// the TS reference `ciFlakeRows` (`CiPageTests` replays `flakeCases`).
    public static func flakeRows(_ input: Input, repositoryId: String? = nil) -> [FlakeRow] {
        let copy = Copy.Flakes.self
        return input.flakes
            .filter { repositoryId == nil || $0.repositoryId == repositoryId }
            .sorted { a, b in
                if a.flakes != b.flakes { return a.flakes > b.flakes }
                if a.lastSeenAt != b.lastSeenAt { return a.lastSeenAt > b.lastSeenAt }
                return a.name < b.name
            }
            .prefix(flakesLimit)
            .map { flake in
                let full = repoName(input.repos, flake.repositoryId)
                return FlakeRow(
                    id: "\(flake.repositoryId):\(flake.name)",
                    title: flake.name,
                    repo: repositoryId == nil ? (full.split(separator: "/", omittingEmptySubsequences: false).last.map(String.init) ?? full) : nil,
                    badge: flake.flakes == 1 ? copy.one : copy.other.replacingOccurrences(of: "{count}", with: String(flake.flakes)),
                    lastSeenAt: flake.lastSeenAt
                )
            }
    }

    // MARK: - Merge queue tab

    public struct QueueMember: Equatable, Sendable {
        public let pullRequestId: String
        public let identifier: String
        public let title: String
        public let author: User?
    }

    /// The run testing now (one Card).
    public struct QueueNow: Equatable, Sendable {
        public let trainId: String
        /// The PR's title, else `Testing #a, #b together`.
        public let title: String
        /// `main @ 3db841e` (+ ` · re-run`, ` · split: …`, ` · Merge now, untested`).
        public let subtitle: String
        public let members: [QueueMember]
        public let status: CiRun.Status
        /// The run Open run opens; nil before one exists.
        public let runId: String?
        /// `Running for 2m 40s`, else copy.waitingForRunner.
        public let elapsed: String
        /// `about 3 min left` | copy.queue.almostDone; nil without history.
        public let eta: String?
        /// 0–99 against the typical run; nil without history.
        public let progress: Int?
    }

    public enum QueueAction: String, Sendable, Equatable { case openLog = "open-log", resume }

    public struct QueueRow: Equatable, Sendable {
        public let id: String
        public let pullRequestId: String
        public let identifier: String
        public let title: String
        /// #EXP-2247: `#n · what` (the wait of a Not ready yet row; no pills).
        public let subtitle: String
        public let glyph: String
        /// neutral | info | success | danger | warning.
        public let tone: String
        /// History rows: when it happened (drawn relative).
        public let at: String?
        public let action: QueueAction?
        public let runId: String?
        public let jobId: String?
        public let url: String?
        /// Up next: the ⋯ menu (Merge now, Hold).
        public let menu: Bool

        init(
            id: String, pullRequestId: String, identifier: String, title: String, subtitle: String, glyph: String,
            tone: String, at: String? = nil, action: QueueAction? = nil, runId: String? = nil,
            jobId: String? = nil, url: String? = nil, menu: Bool = false
        ) {
            self.id = id
            self.pullRequestId = pullRequestId
            self.identifier = identifier
            self.title = title
            self.subtitle = subtitle
            self.glyph = glyph
            self.tone = tone
            self.at = at
            self.action = action
            self.runId = runId
            self.jobId = jobId
            self.url = url
            self.menu = menu
        }
    }

    public struct QueueRepo: Equatable, Sendable {
        public let repositoryId: String
        public let title: String
        /// #EXP-2247: `into main · 2 landed today · typical run 7m 0s` (the
        /// last two only when there are any).
        public let caption: String
        /// Phones: `main · 2 landed today`.
        public let phoneCaption: String
        /// The PRs testing + up next (the tab's count).
        public let inQueue: Int
        /// Nothing testing, up next, not ready or sent back: folded into
        /// Quiet as one row.
        public let quiet: Bool
        /// `Nothing queued` (+ ` · {n} landed today`).
        public let quietCaption: String
        public let testing: [QueueNow]
        public let upNext: [QueueRow]
        public let waiting: [QueueRow]
        public let sentBack: [QueueRow]
        public let landed: [QueueRow]
    }

    /// The median of the repository's finished green merge queue runs (the
    /// last `etaSamples * 2`), nil with fewer than `etaSamples`.
    public static func typicalTrainMs(_ input: Input, repositoryId: String) -> Double? {
        dc(nil) { try ciPageTypicalTrainMs(input: input.dc, repositoryId: repositoryId) }.map { Double($0) }
    }

    /// `trainEta` (fixture `etaCases`): what is left of a run going
    /// `elapsedMs` against the typical run; progress 0–99.
    public static func trainEta(typicalMs: Double?, elapsedMs: Double) -> (eta: String, progress: Int)? {
        dc(nil) { try ciPageTrainEta(typicalMs: typicalMs.map { Int64($0) }, elapsedMs: Int64(elapsedMs)) }.map { (eta: $0.eta, progress: Int($0.progress)) }
    }

    /// THE MERGE QUEUE TAB (fixture `queueCases`), per repository by name:
    /// Testing now, Up next, Not ready yet, Sent back, Landed and the captions.
    public static func queue(_ input: Input) -> [QueueRepo] {
        dc([]) { try ciPageQueue(input: input.dc) }.map(QueueRepo.init)
    }

    // MARK: - The run page's context

    public struct RunOutcome: Equatable, Sendable {
        public let pullRequestId: String
        public let identifier: String
        public let title: String
        public let text: String
        public let glyph: String
        public let tone: String
        /// A failing PR's red job IN THIS RUN (Open log selects it).
        public let jobId: String?

        public init(pullRequestId: String, identifier: String, title: String, text: String, glyph: String, tone: String, jobId: String?) {
            self.pullRequestId = pullRequestId
            self.identifier = identifier
            self.title = title
            self.text = text
            self.glyph = glyph
            self.tone = tone
            self.jobId = jobId
        }
    }

    public struct RunContext: Equatable, Sendable {
        public let kind: RunKind
        /// copy.kinds[kind]; a pull request run `Pull request #n`.
        public let badge: String
        /// A merge queue run's batch title, else nil.
        public let title: String?
        /// A merge queue run: `main @ 3db841e`.
        public let caption: String?
        /// A merge queue run: what happened to each PR of its train.
        public let outcome: [RunOutcome]

        public init(kind: RunKind, badge: String, title: String?, caption: String?, outcome: [RunOutcome]) {
            self.kind = kind
            self.badge = badge
            self.title = title
            self.caption = caption
            self.outcome = outcome
        }
    }

    /// `runContextCases`: what the run page says about WHY the run exists.
    public static func runContext(_ run: Run, _ input: Input) -> RunContext {
        let context = dc(DcCiRunContext(kind: .branch, badge: "", title: nil, caption: nil, outcome: [])) {
            try ciPageRunContext(run: run.dc, input: input.dc)
        }
        return RunContext(
            kind: RunKind(context.kind), badge: context.badge, title: context.title, caption: context.caption,
            outcome: context.outcome.map {
                RunOutcome(pullRequestId: $0.pullRequestId, identifier: $0.identifier, title: $0.title, text: $0.text, glyph: $0.glyph, tone: $0.tone, jobId: $0.jobId)
            }
        )
    }
}

extension CiPage.QueueMember {
    init(_ m: DcCiQueueMember) {
        self.init(pullRequestId: m.pullRequestId, identifier: m.identifier, title: m.title, author: m.author.map(CiPage.User.init))
    }
}

extension CiPage.QueueNow {
    init(_ n: DcCiQueueNow) {
        self.init(
            trainId: n.trainId, title: n.title, subtitle: n.subtitle, members: n.members.map(CiPage.QueueMember.init),
            status: CiRun.Status(id: n.status), runId: n.runId, elapsed: n.elapsed, eta: n.eta, progress: n.progress.map { Int($0) }
        )
    }
}

extension CiPage.QueueRow {
    init(_ r: DcCiQueueRow) {
        self.init(
            id: r.id, pullRequestId: r.pullRequestId, identifier: r.identifier, title: r.title, subtitle: r.subtitle, glyph: r.glyph,
            tone: r.tone, at: r.at, action: r.action.flatMap(CiPage.QueueAction.init(rawValue:)), runId: r.runId, jobId: r.jobId,
            url: r.url, menu: r.menu
        )
    }
}

extension CiPage.QueueRepo {
    init(_ r: DcCiQueueRepo) {
        self.init(
            repositoryId: r.repositoryId, title: r.title, caption: r.caption, phoneCaption: r.phoneCaption, inQueue: Int(r.inQueue),
            quiet: r.quiet, quietCaption: r.quietCaption, testing: r.testing.map(CiPage.QueueNow.init),
            upNext: r.upNext.map(CiPage.QueueRow.init), waiting: r.waiting.map(CiPage.QueueRow.init),
            sentBack: r.sentBack.map(CiPage.QueueRow.init), landed: r.landed.map(CiPage.QueueRow.init)
        )
    }
}
