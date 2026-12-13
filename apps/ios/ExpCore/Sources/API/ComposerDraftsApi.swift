import Foundation

// #FEED-219 (fixtures/composer-draft.json): every composer's synced draft.
// Rows arrive over the `composer-drafts` shape (static `user_id = me`); the
// two writes live here (`composerDrafts.upsert` refuses an empty text: that
// is a `delete`, `ComposerDraft.write`).

/// The camelCase row `composerDrafts.upsert` answers with.
public struct ComposerDraftDto: Decodable, Sendable {
    public let id: String
    public let userId: String
    public let teamId: String
    public let key: String
    public let text: String
    /// #EXP-2696: a `new:` row's restorable state (jsonb; nil elsewhere).
    public let state: CardJSON?
    public let createdAt: String?
    public let updatedAt: String?

    /// Mirror the server's row into the local store so a remount reads it
    /// before the long-poll delivers it; sync overwrites it with the same row.
    public func entity() -> ComposerDraftEntity {
        let stateText: String? = switch state {
        case nil, .null?: nil
        case let value?: value.compactString
        }
        return ComposerDraftEntity(
            id: id, userId: userId, teamId: teamId, key: key, text: text, state: stateText,
            createdAt: createdAt ?? "", updatedAt: updatedAt ?? ""
        )
    }
}

private struct ComposerDraftResult: Decodable {
    let draft: ComposerDraftDto
}

private struct ComposerDraftUpsertInput: Encodable {
    let teamId: String
    let key: String
    let text: String
    /// Omitted when nil (only `new:` keys carry one).
    let state: CardJSON?

    private enum Keys: String, CodingKey { case teamId, key, text, state }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(key, forKey: .key)
        try c.encode(text, forKey: .text)
        try c.encodeIfPresent(state, forKey: .state)
    }
}

private struct ComposerDraftKeyInput: Encodable {
    let key: String
}

public final class ComposerDraftsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// `state` = a `new:` row's state as JSON text (`ComposerDraft.State.jsonText`).
    public func upsert(accountId: String, teamId: String, key: String, text: String, state: String? = nil) async throws -> ComposerDraftDto {
        let stateJSON = state.flatMap { $0.data(using: .utf8) }
            .flatMap { try? JSONSerialization.jsonObject(with: $0) }
            .flatMap { CardJSON(any: $0) }
        let result: ComposerDraftResult = try await trpc.mutation(
            accountId: accountId, path: "composerDrafts.upsert",
            input: ComposerDraftUpsertInput(teamId: teamId, key: key, text: text, state: stateJSON)
        )
        return result.draft
    }

    /// Deleting nothing is fine; the `{txId, deleted}` body carries nothing
    /// the client needs.
    public func delete(accountId: String, key: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "composerDrafts.delete", input: ComposerDraftKeyInput(key: key)
        )
    }
}
