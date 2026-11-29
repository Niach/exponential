import Foundation

/// THE ask cards ×4 (`packages/domain-contract/fixtures/ask-dock.json`, TS
/// reference `src/ask-dock.ts`): N-12: a question or plan card waiting on the
/// viewer is a DockCard of THE Dock (ExpCore `Dock`, fixtures/dock.json); the
/// composer never leaves. This keeps the cards' own words and models: the
/// row's label and title, the plan options ONE list ×4 (`planOptions`), a
/// chat's waiting cards. `AskDockTests` replays every fixture case.
public enum AskDock {
    public enum Kind: String, Equatable, Sendable {
        case plan, question
    }

    /// One card waiting on the viewer.
    public struct Pending: Equatable, Sendable, Identifiable {
        /// The card's id (a `messages.id`, or the session view's ask id).
        public let id: String
        public let kind: Kind
        /// The plan, or the question's text (markdown).
        public let text: String
        /// The asking session's name in a chat; nil in the session view.
        public let sessionName: String?
        /// Stack order, oldest first.
        public let createdAt: Double
        /// A plan's question count (a question: nil).
        public let questions: Int?

        public init(
            id: String, kind: Kind, text: String, sessionName: String?, createdAt: Double, questions: Int? = nil
        ) {
            self.id = id
            self.kind = kind
            self.text = text
            self.sessionName = sessionName
            self.createdAt = createdAt
            self.questions = questions
        }

        /// The Dock's source for this card.
        public var dockSource: Dock.Source {
            kind == .plan
                ? .plan(id: id, text: text, sessionName: sessionName, questions: questions ?? 0, createdAt: createdAt)
                : .question(id: id, text: text, sessionName: sessionName, createdAt: createdAt)
        }
    }

    public struct PlanOption: Equatable, Sendable, Identifiable {
        public let key: String
        public let label: String
        public let description: String?
        public let decision: String
        public let fresh: Bool
        public var id: String { key }
    }

    // MARK: - Fixture constants

    public enum Copy {
        public static let planReady = "Plan ready"
        public static let question = "Question"
        public static let back = "Back to all cards"
        public static let feedbackPlaceholder = "Tell the agent what to change…"
        public static let cancel = "Cancel"
        /// FEED-140: a plan the agent replaced with a newer one.
        public static let superseded = "Replaced by a newer plan"
        /// #EXP-1561: a person dismissed it (waiting-cards.json).
        public static let dismissed = "Dismissed"
    }

    public enum Icons {
        public static let plan = "coding-plan"
        public static let question = "ui-help"
    }

    /// THE plan card's options ×4 (the claude adapter's ExitPlanMode menu):
    /// Yes (the footer's primary) · Yes, and start with a fresh context (its
    /// menu) · No, keep planning (the secondary; opens the feedback field).
    public static let planOptions: [PlanOption] = [
        PlanOption(key: "approve", label: "Yes", description: nil, decision: "approved", fresh: false),
        PlanOption(
            key: "approve-fresh", label: "Yes, and start with a fresh context", description: nil,
            decision: "approved", fresh: true
        ),
        PlanOption(
            key: "reject", label: "No, keep planning",
            description: "Your feedback goes back with it", decision: "rejected", fresh: false
        ),
    ]

    /// The plan option that opens the feedback field.
    public static let planRejectKey = "reject"

    // MARK: - Model

    /// The option a decided plan card names as its answer.
    public static func planDecisionLabel(decision: String, fresh: Bool) -> String {
        // FEED-140: a plan the agent replaced with a newer one.
        if decision == "superseded" { return Copy.superseded }
        // #EXP-1561: a person dismissed it (waiting-cards.json).
        if decision == "dismissed" { return Copy.dismissed }
        let wantsFresh = decision == "approved" && fresh
        return planOptions.first { $0.decision == decision && $0.fresh == wantsFresh }?.label ?? ""
    }

    public static func label(_ kind: Kind) -> String {
        kind == .plan ? Copy.planReady : Copy.question
    }

    private static let blockMarker = try! NSRegularExpression(
        pattern: #"^(#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+|\[[ xX]\]\s+)"#
    )
    private static let link = try! NSRegularExpression(pattern: #"\[([^\]]*)\]\([^)]*\)"#)

    private static func stripMarker(_ line: String) -> String {
        let range = NSRange(line.startIndex..., in: line)
        return blockMarker.stringByReplacingMatches(in: line, range: range, withTemplate: "")
    }

    /// The first plain line of a markdown body: fenced code blocks skipped
    /// whole, block markers (heading, quote, list, task box) stripped, links
    /// reduced to their text, `**` / `__` / backticks dropped.
    public static func title(_ text: String) -> String {
        var fenced = false
        for raw in text.components(separatedBy: "\n") {
            var line = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if line.hasPrefix("```") || line.hasPrefix("~~~") {
                fenced.toggle()
                continue
            }
            if fenced { continue }
            var stripped = stripMarker(line)
            while stripped != line {
                line = stripped
                stripped = stripMarker(line)
            }
            line = link.stringByReplacingMatches(
                in: line, range: NSRange(line.startIndex..., in: line), withTemplate: "$1"
            )
            line = line
                .replacingOccurrences(of: "**", with: "")
                .replacingOccurrences(of: "__", with: "")
                .replacingOccurrences(of: "`", with: "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if !line.isEmpty { return line }
        }
        return ""
    }

    /// A chat's waiting cards, in Conversation order: every `plan` row with
    /// no decision and every unanswered `question` row, of ANY session in the
    /// tree. `sessionName` names the asking session (nil = unnamed).
    public static func chatPendingAsks(
        _ rows: [SessionChatRow], sessionName: (String) -> String?
    ) -> [Pending] {
        var pending: [Pending] = []
        for (index, row) in rows.enumerated() {
            switch row {
            case let .plan(card) where card.decision == nil:
                pending.append(Pending(
                    id: card.id, kind: .plan, text: card.plan, sessionName: sessionName(card.sessionId),
                    createdAt: Double(index), questions: card.questions.count
                ))
            case let .question(card) where !card.answered:
                pending.append(Pending(
                    id: card.id, kind: .question, text: card.question, sessionName: sessionName(card.sessionId),
                    createdAt: Double(index)
                ))
            default:
                break
            }
        }
        return pending
    }

    // MARK: - EXP-1398: THE session view's cards ×4

    public enum SessionCardKind: String, Equatable, Sendable {
        case plan, question, surface

        /// The display row of the LEGACY call that posted a card of this
        /// kind (old transcripts; S-3 retired the three ops).
        public var postingCall: String {
            switch self {
            case .plan: "session_self_plan"
            case .question: "session_self_ask"
            case .surface: "session_self_show"
            }
        }
    }

    public struct SessionCard: Equatable, Sendable {
        /// The card's `messages.id`.
        public let id: String
        public let kind: SessionCardKind
        /// A plan with no decision / an unanswered question (Dock + answerable).
        public let waiting: Bool

        public init(id: String, kind: SessionCardKind, waiting: Bool) {
            self.id = id
            self.kind = kind
            self.waiting = waiting
        }
    }

    /// The session view's cards: its own conversation's `plan` / `question`
    /// cards a TOOL posted (no `questionId`) and its `surface` cards, oldest
    /// first (createdAt, then id). Each draws inline; a waiting one also docks.
    public static func sessionCards(_ messages: [TreeMessage]) -> [SessionCard] {
        var cards: [(card: SessionCard, at: Double)] = []
        for message in messages {
            // EXP-1459: a locked card can't be answered here: out of the dock.
            guard let card = message.card, !message.isLocked else { continue }
            let engine = card.questionId != nil
            let at = SessionTree.ms(message.createdAt) ?? 0
            switch card.kind {
            case "plan" where !engine:
                cards.append((SessionCard(id: message.id, kind: .plan, waiting: card.decision == nil), at))
            case "question" where !engine:
                cards.append((SessionCard(id: message.id, kind: .question, waiting: message.answeredAt == nil), at))
            case "surface":
                cards.append((SessionCard(id: message.id, kind: .surface, waiting: false), at))
            default:
                break
            }
        }
        cards.sort { $0.at != $1.at ? $0.at < $1.at : $0.card.id < $1.card.id }
        return cards.map(\.card)
    }

    /// A feed call as `anchorSessionCards` reads it.
    public struct FeedCall: Equatable, Sendable {
        public let id: Int
        public let name: String?
        public let settled: Bool
        public let failed: Bool
        /// #FEED-231: the card the call posted or edited (its `preview.id`).
        public let cardId: String?

        public init(id: Int, name: String?, settled: Bool, failed: Bool, cardId: String? = nil) {
            self.id = id
            self.name = name
            self.settled = settled
            self.failed = failed
            self.cardId = cardId
        }
    }

    /// The feed's tool calls, as `anchorSessionCards` reads them.
    public static func feedCalls(_ feed: [AgentFeedItem]) -> [FeedCall] {
        feed.compactMap { item in
            guard case let .tool(id, name, _, _, _, _, settled, failed, _, preview, _, _, _) = item else { return nil }
            return FeedCall(id: id, name: name, settled: settled, failed: failed, cardId: preview?.id)
        }
    }

    /// S-3: THE call that posts every kind now (`exponential_show`).
    public static let showCardCall = "show"

    /// The row a card-posting call resolves to: a contract row (`show`),
    /// else a retired legacy row by the same prefix rule (`exponential_`
    /// right in front), else nil (another server's tool).
    static func cardCallRow(_ name: String?) -> String? {
        guard let name else { return nil }
        if let display = ExpToolDisplay.resolve(toolName: name) { return display.row }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return [SessionCardKind.plan, .question, .surface].map(\.postingCall)
            .first { trimmed.hasSuffix(DomainContract.expToolPrefix + $0) }
    }

    /// Where each session card draws: right after the SETTLED, unfailed call
    /// that posted it. #FEED-231: a call naming its card (`cardId`, the
    /// device's `preview.id`) anchors exactly that card, the NEWEST such call
    /// winning, and never joins the count pool. The rest pair newest back PER
    /// KIND over the legacy calls, then over the shared `show` calls (S-3),
    /// counting only calls with no card id (an older device); a card with no
    /// call left = `unanchored` (card order, the transcript's head), a
    /// WAITING one = `tail` (#EXP-2087: after the transcript's last row).
    /// #FEED-327 HELD CARDS: while `older` transcript can still load, a
    /// no-call card is `held` (not drawn: the page bringing its call draws
    /// it), never piled at the head.
    /// `anchors` keys = feed item ids, each list oldest first.
    public static func anchorSessionCards(
        _ calls: [FeedCall], cards: [SessionCard], older: Bool = false
    ) -> (anchors: [Int: [String]], unanchored: [String], tail: [String], held: [String]) {
        // EXP-1358: nothing to anchor = no walk over the whole feed.
        guard !cards.isEmpty else { return ([:], [], [], []) }
        var byRow: [String: [Int]] = [:]
        var named: [String: Int] = [:]
        for call in calls where call.settled && !call.failed {
            guard let row = cardCallRow(call.name) else { continue }
            if let card = call.cardId, !card.isEmpty {
                named[card] = call.id
                continue
            }
            byRow[row, default: []].append(call.id)
        }
        var used: [String: Int] = [:]
        func take(_ row: String) -> Int? {
            let skip = used[row] ?? 0
            let ids = byRow[row] ?? []
            let index = ids.count - 1 - skip
            guard index >= 0 else { return nil }
            used[row] = skip + 1
            return ids[index]
        }
        var anchors: [Int: [String]] = [:]
        var unanchored: [String] = []
        var tail: [String] = []
        var held: [String] = []
        for card in cards.reversed() {
            if let call = named[card.id] ?? take(card.kind.postingCall) ?? take(showCardCall) {
                anchors[call, default: []].insert(card.id, at: 0)
            } else if card.waiting {
                tail.insert(card.id, at: 0)
            } else if older {
                held.insert(card.id, at: 0)
            } else {
                unanchored.insert(card.id, at: 0)
            }
        }
        return (anchors, unanchored, tail, held)
    }

    /// A chat's card captions: each session TAB's name (nested ones
    /// included); the root (no tab) = nil.
    public static func chatSessionNames(_ tabs: [ChatTab]) -> (String) -> String? {
        var names: [String: String] = [:]
        for tab in tabs {
            guard case let .session(sessionId, name, _, nested) = tab else { continue }
            names[sessionId] = name
            for child in nested { names[child.sessionId] = child.name }
        }
        return { names[$0] }
    }
}
