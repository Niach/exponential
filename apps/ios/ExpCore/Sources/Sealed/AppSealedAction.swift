import Foundation

/// #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
/// `exponential_sessions_send` sealed like the composer's send and card
/// answer, then run as its tools/call (`call`: the via-app claim and all).
/// The `answer` first (a sealed card's answer re-sealed inside the card,
/// `AppActions.sealedAnswerArg`), then the text with the sealer's keys
/// (`AppActions.sealedCallArgs`). No sealer, no form to seal, a card this
/// install cannot open or none found in a keyed tree = `SealedOnlyError`,
/// the call never made; a refused result (`isError`) throws its sentence,
/// so a tree that moved on is re-sealed once; the result's `sessionId`
/// keeps a key the send created. The web's `sendSealedAction`.
public enum AppSealedAction {
    /// A refused tools/call (`isError: true`): its sentence.
    public struct Refused: LocalizedError, Equatable, Sendable {
        public let message: String
        public var errorDescription: String? { message }
    }

    /// The card an app's `answer` answers: its message id, its JSON (nil =
    /// a message without a card) and its tree's root.
    public struct ActionCard: Equatable, Sendable {
        public let id: String
        public let card: CardJSON?
        public let rootId: String
    }

    /// The call through the sealer when `AppActions.callSeals`, else as
    /// given. `findCard(sessionId, messageId)` = the card an answer answers
    /// (`cardInTree` over an `exponential_sessions get`).
    public static func run(
        isolation: isolated (any Actor)? = #isolation,
        name: String,
        args given: [String: CardJSON],
        accountId: String,
        sealer: SessionSealer?,
        findCard: (_ sessionId: String, _ messageId: String?) async throws -> ActionCard? = { _, _ in nil },
        call: (_ args: [String: CardJSON]) async throws -> CardJSON
    ) async throws -> CardJSON {
        guard AppActions.callSeals(name, args: given) else { return try await call(given) }
        guard let sealer else { throw SealedOnlyError() }
        let args = try await sealedAnswer(given, accountId: accountId, sealer: sealer, findCard: findCard)
        let refused = { (result: CardJSON) throws in
            if let failure = AppActions.actionFailure(name, args: given, result: result) { throw Refused(message: failure.description) }
        }
        guard AppActions.textSeals(args) else {
            let result = try await call(args)
            try refused(result)
            return result
        }
        guard let input = sendInput(args) else { throw SealedOnlyError() }
        // A new root's name: no form carries it (a child's does).
        let rootName: String? = if case .child = input { nil } else { args["name"]?.filledString }
        return try await StaleTreeResend.send { fresh in
            let prepared = try await sealer.prepare(accountId: accountId, input, fresh: fresh, name: rootName)
            let sealed = try wire(prepared.input)
            let result = try await call(AppActions.sealedCallArgs(args, sealed: sealed))
            try refused(result)
            let sessionId = resultSessionId(result)
            // A new root's key needs the root it became.
            if !sessionId.isEmpty || prepared.newKey == nil {
                await sealer.completed(prepared, result: SessionsSendResult(sessionId: sessionId))
            }
            return result
        }
    }

    /// The call with its `answer` to a SEALED card re-sealed inside the card;
    /// a plaintext card's answer (or a call without one) as given.
    static func sealedAnswer(
        isolation: isolated (any Actor)? = #isolation,
        _ args: [String: CardJSON],
        accountId: String,
        sealer: SessionSealer,
        findCard: (_ sessionId: String, _ messageId: String?) async throws -> ActionCard?
    ) async throws -> [String: CardJSON] {
        guard AppActions.answerSeals(args), case let .object(answer)? = args["answer"] else { return args }
        guard let sessionId = args["sessionId"]?.filledString else { return args }
        guard let found = try await findCard(sessionId, answer["messageId"]?.filledString) else {
            if sealer.treeKeyed(accountId: accountId, sessionId: sessionId) { throw SealedOnlyError() }
            return args
        }
        guard let card = found.card, case let .object(fields) = card, case .string? = fields["sealed"] else { return args }
        guard let sealed = try await sealer.sealAnswer(
            accountId: accountId, answerInput(answer, messageId: found.id), card: card.compactString, rootId: found.rootId
        ) else { throw SealedOnlyError() }
        var out = args
        out["answer"] = .object(AppActions.sealedAnswerArg(answer, messageId: found.id, sealedCard: sealed.sealedCard))
        return out
    }

    /// The composer's answer input of a call's `answer` (`answer`, `answers`:
    /// a question's labels or a plan's picks by question, `decision`,
    /// `fresh`, `feedback`, `surfaceData`, `attachmentIds`).
    static func answerInput(_ answer: [String: CardJSON], messageId: String) -> AnswerMessageInput {
        let answers: CardAnswers? = switch answer["answers"] {
        case let .array(labels)?: .question(labels.compactMap(\.filledString))
        case let .object(picks)?: .plan(picks.compactMapValues(\.stringList))
        default: nil
        }
        let fresh: Bool? = if case let .bool(value)? = answer["fresh"] { value } else { nil }
        return AnswerMessageInput(
            messageId: messageId,
            answer: answer["answer"]?.filledString,
            decision: answer["decision"]?.filledString.flatMap(PlanDecision.init(rawValue:)),
            fresh: fresh,
            feedback: answer["feedback"]?.filledString,
            answers: answers,
            surfaceData: answer["surfaceData"].flatMap { $0 == .null ? nil : $0 },
            attachmentIds: answer["attachmentIds"]?.stringList
        )
    }

    /// The card a call answers out of an `exponential_sessions get` result:
    /// `messageId`, else `sessionId`'s newest unanswered question or plan
    /// card (the gateway's `find_card`, the web's `cardInTree`).
    public static func cardInTree(_ result: CardJSON, sessionId: String, messageId: String?) -> ActionCard? {
        guard case let .object(tree)? = resultJson(result),
              case let .object(root)? = tree["root"], case let .string(rootId)? = root["id"] else { return nil }
        guard case let .array(messages)? = tree["messages"] else { return nil }
        for case let .object(m) in messages.reversed() {
            guard case let .string(id)? = m["id"] else { continue }
            let card: CardJSON? = if case .object? = m["card"] { m["card"] } else { nil }
            let pick: Bool
            if let messageId {
                pick = id == messageId
            } else {
                var kind: CardJSON?
                if case let .object(fields)? = card { kind = fields["kind"] }
                let unanswered = m["answeredAt"] == nil || m["answeredAt"] == .null
                pick = m["sessionId"] == .string(sessionId) && unanswered && (kind == .string("question") || kind == .string("plan"))
            }
            if pick { return ActionCard(id: id, card: card, rootId: rootId) }
        }
        return nil
    }

    /// The composer's form of a call's args: what picks the tree and what
    /// is sealed (the call's other args ride as given). Nil = no form.
    static func sendInput(_ args: [String: CardJSON]) -> SessionsSendInput? {
        let text = args["text"]?.filledString
        let attachmentIds = args["attachmentIds"]?.stringList
        let deviceId = args["deviceId"]?.filledString
        if let sessionId = args["sessionId"]?.filledString {
            return .message(sessionId: sessionId, text: text, attachmentIds: attachmentIds)
        }
        if let parentId = args["parentId"]?.filledString {
            return .child(parentId: parentId, deviceId: deviceId, text: text, name: args["name"]?.filledString)
        }
        if let agentId = args["agentId"]?.filledString {
            return .agent(agentId: agentId, text: text, attachmentIds: attachmentIds)
        }
        if let appId = args["appId"]?.filledString {
            return .app(appId: appId, deviceId: deviceId, text: text, attachmentIds: attachmentIds)
        }
        guard let deviceId else { return nil }
        return .newChat(teamId: args["teamId"]?.filledString ?? "", deviceId: deviceId, text: text, attachmentIds: attachmentIds)
    }

    /// The sealer's output as the call's JSON args.
    private static func wire(_ input: SealedSendInput) throws -> [String: CardJSON] {
        let object = try JSONSerialization.jsonObject(with: JSONEncoder().encode(input))
        guard case let .object(fields)? = CardJSON(any: object) else { throw SealedOnlyError() }
        return fields
    }

    /// A tools/call result's JSON text, parsed (nil = a sentence or none).
    static func resultJson(_ result: CardJSON) -> CardJSON? {
        guard case let .object(object) = result, case let .array(items)? = object["content"] else { return nil }
        for case let .object(item) in items {
            guard case let .string(text)? = item["text"],
                  let parsed = try? JSONSerialization.jsonObject(with: Data(text.utf8)) else { continue }
            return CardJSON(any: parsed)
        }
        return nil
    }

    /// A tools/call result's `sessionId` (its JSON text), else ``.
    static func resultSessionId(_ result: CardJSON) -> String {
        guard case let .object(fields)? = resultJson(result), case let .string(id)? = fields["sessionId"] else { return "" }
        return id
    }
}

private extension CardJSON {
    var filledString: String? {
        if case let .string(value) = self, !value.isEmpty { return value }
        return nil
    }

    var stringList: [String]? {
        guard case let .array(values) = self else { return nil }
        return values.compactMap(\.filledString)
    }
}
