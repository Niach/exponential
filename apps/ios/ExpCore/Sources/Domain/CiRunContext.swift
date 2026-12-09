import Foundation

/// #EXP-2214 (fixtures/ci-page.json `runContextCases`): the run page's
/// context (its kind, a merge queue run's batch and What happened), the
/// core's `ci_page_run_context`.
extension CiPage {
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
