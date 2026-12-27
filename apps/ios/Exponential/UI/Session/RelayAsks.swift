import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2741 (transcript-grouping.json ASK INPUTS): a child's forwarded ask
/// in this session's feed draws THE origin card. The viewed session's
/// synced `ask` mirrors (what `askOrigin` reads) and, by origin id, the
/// origin's session and its Conversation row; the origins come in by id
/// with the chat's window (`ChatRows.load`, as the #EXP-1399 escalated
/// cards do).
struct RelayAsks: Equatable, Sendable {
    struct Origin: Equatable, Sendable {
        let sessionId: String
        let row: SessionChatRow
    }

    var mirrors: [TranscriptGrouping.AskMirror] = []
    var origins: [String: Origin] = [:]

    static func read(_ messages: [SessionMessage], sessionId: String) -> RelayAsks {
        var byId: [String: SessionMessage] = [:]
        for message in messages { byId[message.id] = message }
        let mirrors = messages.filter { $0.sessionId == sessionId && $0.card != nil }.map(TreeMessage.init(messageRow:))
        return read(mirrors: mirrors) { id in byId[id].map(TreeMessage.init(messageRow:)) }
    }

    /// The `ask` mirrors among `mirrors` and their synced origins (`origin`
    /// by id).
    static func read(mirrors: [TreeMessage], origin load: (String) -> TreeMessage?) -> RelayAsks {
        var result = RelayAsks()
        for mirror in mirrors {
            guard let card = mirror.card, card.kind == "ask" else { continue }
            result.mirrors.append(TranscriptGrouping.AskMirror(
                id: mirror.id, body: mirror.body, card: card, createdAt: mirror.createdAt
            ))
            guard let originId = card.messageId, result.origins[originId] == nil,
                  let synced = load(originId)
            else { continue }
            let origin = synced.opened(escalated: mirror.escalated)
            guard origin.card?.kind == "question" || origin.card?.kind == "plan",
                  let chatRow = SessionChatRow.askCard(origin)
            else { continue }
            result.origins[originId] = Origin(sessionId: origin.sessionId, row: chatRow)
        }
        return result
    }

    /// A relay that is a forwarded ask: THE origin card's row when its origin
    /// is synced and belongs to that child, else nil.
    func card(_ input: TranscriptGrouping.CrossSessionInput) -> SessionChatRow? {
        guard input.kind == .message, TranscriptGrouping.askInput(input.body) != nil,
              let id = TranscriptGrouping.askOrigin(sessionId: input.sessionId, body: input.body, messages: mirrors),
              let origin = origins[id], origin.sessionId == input.sessionId
        else { return nil }
        return origin.row
    }

    /// The text a relay bubble reads: a forwarded ask's without its
    /// agent-only lines, any other relay's body whole.
    static func bubbleText(_ input: TranscriptGrouping.CrossSessionInput) -> String {
        guard input.kind == .message, let ask = TranscriptGrouping.askInput(input.body) else { return input.body }
        return ask.text
    }
}

/// #EXP-2741 (transcript-grouping.json ASK INPUTS): a child's forwarded ask
/// = THE origin card under the relay's name line, in the relay's layout: a
/// waiting one THE decision card (the band's own while it waits there: the
/// chat row), an answered one the chat row; an answer goes to the origin
/// through `sessions.answer`.
struct RelayAskCard: View {
    let row: SessionChatRow
    /// The relay's name line (nil = inside a group: none).
    let name: String?
    var onOpenSender: (() -> Void)?
    let canAnswer: Bool
    var answeringId: String?
    /// The same card waits in the session's band.
    var docked = false
    var markdownContext: AgentMarkdownContext?
    var maxBodyHeight: CGFloat = 480
    var onOpenFull: (() -> Void)?
    let onSubmit: (ChatCardAnswer) -> Void

    private var waiting: Bool {
        switch row {
        case let .plan(card): card.decision == nil
        case let .question(card): !card.answered && card.dismissed != true
        default: false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let name, !name.isEmpty {
                RelayNameLine(name: name) { onOpenSender?() }
            }
            if waiting, !docked, let decision = DecisionModel(row) {
                DecisionCardView(
                    model: decision,
                    canAnswer: canAnswer,
                    busy: answeringId == row.id || AnswerOutbox.shared.locked.contains(row.id),
                    markdownContext: markdownContext,
                    maxBodyHeight: maxBodyHeight,
                    onOpenFull: onOpenFull,
                    onSubmit: onSubmit
                )
            } else {
                ChatAskCard(
                    row: row,
                    canAnswer: canAnswer,
                    answeringId: answeringId,
                    markdownContext: markdownContext,
                    onSubmit: onSubmit
                )
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("relay-ask-card")
    }
}
