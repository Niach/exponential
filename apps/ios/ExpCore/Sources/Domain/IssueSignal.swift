import Foundation

/// #EXP-2974 THE CHATS CHIP (`packages/domain-contract/fixtures/issue-signal.json`,
/// TS reference `src/issue-signal.ts`, Android `domain/IssueSignal.kt`, desktop
/// `domain::issue_signal`): the issue page's chip while a decision waits in its
/// chat. The phones draw no pill on an issue row, so they mirror
/// `issueChatAsk` only (`chatCases`).
public enum IssueSignal {
    public enum Copy {
        public static let question = "Question"
        public static let plan = "Plan"
        public static let separator = " · "
    }

    /// One of THE Needs you list's rows.
    public struct Waiting: Equatable, Sendable {
        public let messageId: String
        public let kind: NeedsYou.Kind
        public let rootId: String

        public init(messageId: String, kind: NeedsYou.Kind, rootId: String) {
            self.messageId = messageId
            self.kind = kind
            self.rootId = rootId
        }

        public init(_ row: NeedsYou.Row) {
            self.init(messageId: row.messageId, kind: row.kind, rootId: row.rootId)
        }
    }

    public struct ChatAsk: Equatable, Sendable {
        public let kind: NeedsYou.Kind
        public let label: String
        /// The card the chip opens at.
        public let messageId: String

        public init(kind: NeedsYou.Kind, label: String, messageId: String) {
            self.kind = kind
            self.label = label
            self.messageId = messageId
        }
    }

    /// The newest of `waiting` (newest first) in the chat `rootId`, its
    /// children's included; nil = the ordinary chip.
    public static func issueChatAsk(_ waiting: [Waiting], rootId: String, title: String) -> ChatAsk? {
        guard let row = waiting.first(where: { $0.rootId == rootId }) else { return nil }
        let word = switch row.kind {
        case .question: Copy.question
        case .plan: Copy.plan
        }
        return ChatAsk(kind: row.kind, label: "\(word)\(Copy.separator)\(title)", messageId: row.messageId)
    }
}
