import Foundation

/// #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
/// `exponential_sessions_send` sealed like the composer's send, then run as
/// its tools/call (`call`: the via-app claim and all) with the call's args
/// and the sealer's keys (`AppActions.sealedCallArgs`). No sealer or no form
/// to seal = `SealedOnlyError`, the call never made; a refused result
/// (`isError`) throws its sentence, so a tree that moved on is re-sealed
/// once; the result's `sessionId` keeps a key the send created. The web's
/// `sendSealedAction`.
public enum AppSealedAction {
    /// A refused tools/call (`isError: true`): its sentence.
    public struct Refused: LocalizedError, Equatable, Sendable {
        public let message: String
        public var errorDescription: String? { message }
    }

    /// The call through the sealer when `AppActions.callSeals`, else as given.
    public static func run(
        isolation: isolated (any Actor)? = #isolation,
        name: String,
        args: [String: CardJSON],
        accountId: String,
        sealer: SessionSealer?,
        call: (_ args: [String: CardJSON]) async throws -> CardJSON
    ) async throws -> CardJSON {
        guard AppActions.callSeals(name, args: args) else { return try await call(args) }
        guard let sealer, let input = sendInput(args) else { throw SealedOnlyError() }
        // A new root's name: no form carries it (a child's does).
        let rootName: String? = if case .child = input { nil } else { args["name"]?.filledString }
        return try await StaleTreeResend.send { fresh in
            let prepared = try await sealer.prepare(accountId: accountId, input, fresh: fresh, name: rootName)
            let sealed = try wire(prepared.input)
            let result = try await call(AppActions.sealedCallArgs(args, sealed: sealed))
            if let failure = AppActions.actionFailure(name, args: args, result: result) {
                throw Refused(message: failure.description)
            }
            let sessionId = resultSessionId(result)
            // A new root's key needs the root it became.
            if !sessionId.isEmpty || prepared.newKey == nil {
                await sealer.completed(prepared, result: SessionsSendResult(sessionId: sessionId))
            }
            return result
        }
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

    /// A tools/call result's `sessionId` (its JSON text), else ``.
    static func resultSessionId(_ result: CardJSON) -> String {
        guard case let .object(object) = result, case let .array(items)? = object["content"] else { return "" }
        for case let .object(item) in items {
            guard case let .string(text)? = item["text"],
                  let parsed = try? JSONSerialization.jsonObject(with: Data(text.utf8)),
                  case let .object(fields)? = CardJSON(any: parsed),
                  case let .string(id)? = fields["sessionId"] else { continue }
            return id
        }
        return ""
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
