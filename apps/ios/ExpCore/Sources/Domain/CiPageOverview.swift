import Foundation

/// #EXP-2247 (fixtures/ci-page.json `needsCases`, `runningCases`,
/// `badgeCases`): the overview's Needs you and Running now, and the CI badge
/// (= the Needs you rows). #EXP-2453: the core's, one call over the whole
/// input.
extension CiPage {
    /// One Needs you row: a thing waiting on the viewer, with its one action.
    public struct NeedsRow: Equatable, Sendable {
        /// `pr.<id>` | `run.<id>`.
        public let id: String
        public let pullRequestId: String?
        /// The run a press opens; nil = the press opens the PR.
        public let runId: String?
        public let title: String
        /// Wide: `#n · repo · what happened`.
        public let subtitle: String
        /// Phones: `#n · what happened`.
        public let phoneSubtitle: String
        public let glyph: String
        /// neutral | info | success | danger | warning.
        public let tone: String
        /// Open log (a red job of ours or a forge's page) or Resume.
        public let action: QueueAction?
        public let jobId: String?
        public let url: String?
        /// When it happened (the order).
        public let at: String
    }

    /// One Running now row: a live merge queue run, or a live run of any
    /// other kind.
    public struct LiveRow: Equatable, Sendable {
        /// `train.<id>` | `run.<id>`.
        public let id: String
        public let title: String
        public let subtitle: String
        public let phoneSubtitle: String
        public let glyph: PrChecks.Glyph
        public let tone: String
        /// Wide trailing: the ETA, else the elapsed time (a train), the
        /// duration, else copy.waitingForRunner (a run).
        public let meta: String
        /// 0–99 against the typical run (a train with history), else nil.
        public let progress: Int?
        /// The run a press opens; nil = nothing to open yet.
        public let runId: String?
    }

    /// NEEDS YOU (fixture `needsCases`): per open (or draft) PR of the
    /// viewer's, the first of conflict, held by the limits, failing in the
    /// queue, its checks red; then every release pipeline whose newest run
    /// failed. Newest first, ties by id.
    public static func needsYou(_ input: Input) -> [NeedsRow] {
        dc([]) { try ciPageNeedsYou(input: input.dc) }.map {
            NeedsRow(
                id: $0.id, pullRequestId: $0.pullRequestId, runId: $0.runId, title: $0.title, subtitle: $0.subtitle,
                phoneSubtitle: $0.phoneSubtitle, glyph: $0.glyph, tone: $0.tone,
                action: $0.action.flatMap(QueueAction.init(rawValue:)), jobId: $0.jobId, url: $0.url, at: $0.at
            )
        }
    }

    /// nav-badges.json destination `ci` (#EXP-2247): the Needs you rows,
    /// `attention`; none = no badge (live runs never badge).
    public static func ciBadge(_ input: Input) -> NavBadges.Value {
        let badge = dc(DcCountBadge(count: 0, tone: "attention")) { try ciPageBadge(input: input.dc) }
        return NavBadges.Value(count: Int(badge.count), tone: NavBadges.Tone(rawValue: badge.tone) ?? .attention)
    }

    /// RUNNING NOW (fixture `runningCases`): the live merge queue runs, then
    /// the running and queued runs that are not the queue's, newest first.
    /// `repositoryId` limits both.
    public static func runningNow(_ input: Input, repositoryId: String? = nil) -> [LiveRow] {
        dc([]) { try ciPageRunningNow(input: input.dc, repositoryId: repositoryId) }.map {
            LiveRow(
                id: $0.id, title: $0.title, subtitle: $0.subtitle, phoneSubtitle: $0.phoneSubtitle,
                glyph: PrChecks.Glyph(rawValue: $0.glyph) ?? .running, tone: $0.tone, meta: $0.meta,
                progress: $0.progress.map { Int($0) }, runId: $0.runId
            )
        }
    }
}
