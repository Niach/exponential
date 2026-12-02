import Foundation

// #EXP-2329 (design-system-pages.json): mirrors apps/web/src/lib/trpc/design-systems.ts
// as far as a phone uses it. The list, the drafts and the defaults SYNC
// (`design_systems`, `design_system_versions`, `design_system_defaults`);
// tRPC carries the writes and the published documents.

extension CardJSON: Decodable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let value = try? c.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? c.decode(Double.self) {
            self = .number(value)
        } else if let value = try? c.decode(String.self) {
            self = .string(value)
        } else if let value = try? c.decode([CardJSON].self) {
            self = .array(value)
        } else {
            self = .object(try c.decode([String: CardJSON].self))
        }
    }
}

/// `designSystems.get`: the system's row, the version's document and its
/// stamped theme, the published versions.
public struct DesignSystemGetResult: Decodable, Sendable, Equatable {
    public struct Version: Decodable, Sendable, Equatable {
        public let number: Int
    }

    public let document: CardJSON?
    public let theme: CardJSON?
    public let versions: [Version]

    enum CodingKeys: String, CodingKey { case document, theme, versions }

    public init(document: CardJSON?, theme: CardJSON?, versions: [Version] = []) {
        self.document = document
        self.theme = theme
        self.versions = versions
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        document = try c.decodeIfPresent(CardJSON.self, forKey: .document)
        theme = try c.decodeIfPresent(CardJSON.self, forKey: .theme)
        versions = (try? c.decodeIfPresent([Version].self, forKey: .versions)) ?? []
    }
}

/// A created / imported system: its id (and an import's warning count).
public struct DesignSystemCreated: Sendable, Equatable {
    public let id: String
    public let warnings: Int
}

private struct IdRow: Decodable { let id: String }
private struct CreateResult: Decodable { let designSystem: IdRow }
private struct ImportResult: Decodable {
    let designSystem: IdRow
    let warnings: [CardJSON]?
}
private struct PublishResult: Decodable {
    struct Number: Decodable { let number: Int }
    let version: Number
}
private struct EditorSessionResult: Decodable { let sessionId: String? }
private struct EditorSendInput: Encodable {
    let designSystemId: String
    let deviceId: String?
    let text: String?
    let attachmentIds: [String]?
}

private struct GetInput: Encodable {
    let id: String
    let version: CardJSON
}
private struct TeamInput: Encodable { let teamId: String }
private struct IdInput: Encodable { let id: String }
private struct PublishInput: Encodable {
    let id: String
    let expectedRevision: Int
}
private struct UpdateInput: Encodable {
    let id: String
    let expectedRevision: Int
    let document: CardJSON?
    let name: String?
    let description: String?
    let unlink: [String]?

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(expectedRevision, forKey: .expectedRevision)
        try c.encodeIfPresent(document, forKey: .document)
        try c.encodeIfPresent(name, forKey: .name)
        try c.encodeIfPresent(description, forKey: .description)
        try c.encodeIfPresent(unlink.flatMap { $0.isEmpty ? nil : $0 }, forKey: .unlink)
    }

    enum CodingKeys: String, CodingKey { case id, expectedRevision, document, name, description, unlink }
}
private struct SetDefaultInput: Encodable {
    let teamId: String
    let scope = "team"
    let designSystemId: String?

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(scope, forKey: .scope)
        // null = clear the team default (never omitted).
        try c.encode(designSystemId, forKey: .designSystemId)
    }

    enum CodingKeys: String, CodingKey { case teamId, scope, designSystemId }
}

/// `designSystems.import`'s input: `kind` css | tailwind | app | package | screenshot.
public struct DesignSystemImportInput: Encodable, Sendable, Equatable {
    public let teamId: String
    public let kind: String
    public let name: String?
    public let content: String?
    public let appId: String?
    public let fileName: String?

    public init(teamId: String, kind: String, name: String? = nil, content: String? = nil, appId: String? = nil, fileName: String? = nil) {
        self.teamId = teamId
        self.kind = kind
        self.name = name.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 }
        self.content = content
        self.appId = appId
        self.fileName = fileName
    }
}

public final class DesignSystemsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// A version's document + stamped theme (`version` = `draft` or a number).
    public func get(accountId: String, id: String, version: DesignSystems.VersionPick) async throws -> DesignSystemGetResult {
        let pick: CardJSON = switch version {
        case .draft: .string("draft")
        case let .number(n): .number(Double(n))
        }
        return try await trpc.query(accountId: accountId, path: "designSystems.get", input: GetInput(id: id, version: pick))
    }

    /// NEW: the server names it (`copy.untitled`, de-duplicated).
    public func create(accountId: String, teamId: String) async throws -> String {
        let result: CreateResult = try await trpc.mutation(
            accountId: accountId, path: "designSystems.create", input: TeamInput(teamId: teamId)
        )
        return result.designSystem.id
    }

    /// SAVE: the draft (and name / description), never a publish.
    public func update(
        accountId: String, id: String, expectedRevision: Int, document: CardJSON? = nil,
        name: String? = nil, description: String? = nil, unlink: [String]? = nil
    ) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "designSystems.update",
            input: UpdateInput(
                id: id, expectedRevision: expectedRevision, document: document, name: name,
                description: description, unlink: unlink
            )
        )
    }

    /// Publish the draft; the new version's number.
    public func publish(accountId: String, id: String, expectedRevision: Int) async throws -> Int {
        let result: PublishResult = try await trpc.mutation(
            accountId: accountId, path: "designSystems.publish",
            input: PublishInput(id: id, expectedRevision: expectedRevision)
        )
        return result.version.number
    }

    /// The team default (nil = clear it).
    public func setTeamDefault(accountId: String, teamId: String, designSystemId: String?) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "designSystems.setDefault",
            input: SetDefaultInput(teamId: teamId, designSystemId: designSystemId)
        )
    }

    public func delete(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "designSystems.delete", input: IdInput(id: id))
    }

    /// An import: the new system and its warning count.
    public func importSystem(accountId: String, _ input: DesignSystemImportInput) async throws -> DesignSystemCreated {
        let result: ImportResult = try await trpc.mutation(
            accountId: accountId, path: "designSystems.import", input: input
        )
        return DesignSystemCreated(id: result.designSystem.id, warnings: result.warnings?.count ?? 0)
    }

    /// The viewer's editor chat with the system (nil = none yet).
    public func editorSession(accountId: String, id: String) async throws -> String? {
        let result: EditorSessionResult = try await trpc.query(
            accountId: accountId, path: "designSystems.editorSession", input: IdInput(id: id)
        )
        return result.sessionId
    }

    /// EDITOR CHAT's first message: `sessions.send {designSystemId, deviceId?,
    /// text, attachmentIds?}` (tRPC only, like the app editor's `appId`
    /// send): no editor session yet = a NEW ROOT, started in clear (a tree
    /// started in clear is sealed only once a client keys it); an existing
    /// one is messaged through its own session view, which seals.
    @discardableResult
    public func sendToEditor(
        accountId: String, designSystemId: String, deviceId: String?, text: String?, attachmentIds: [String]? = nil
    ) async throws -> SessionsSendResult {
        try await trpc.mutation(
            accountId: accountId, path: "sessions.send",
            input: EditorSendInput(
                designSystemId: designSystemId, deviceId: deviceId,
                text: text.flatMap { $0.isEmpty ? nil : $0 },
                attachmentIds: attachmentIds.flatMap { $0.isEmpty ? nil : $0 }
            )
        )
    }
}
