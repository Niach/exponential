import Foundation

// EXP-878 — issue drafts: a composed-but-unfiled issue, owned by ONE user.
// Rows arrive over the 22nd Electric shape (`issue_drafts`, static
// `user_id = me`); the three writes live here.
//
// The DTO + its `entity()` mapping deliberately sit in THIS file rather than in
// `IssuesApi.swift`. #EXP-3045: the Share Extension compiles both (a share with
// files is a draft until they are up), without the store's half.

/// The camelCase draft row `issueDrafts.upsert` answers with. Everything but
/// the identity columns is tolerated absent so a leaner server response never
/// fails the call — the write already happened.
public struct IssueDraftDto: Decodable, Sendable {
    public let id: String
    public let userId: String
    public let teamId: String
    public let boardId: String
    public let title: String?
    public let description: String?
    public let statusId: String?
    public let priority: String?
    public let assigneeId: String?
    public let labelIds: [String]?
    public let dueDate: String?
    /// EXP-1291: the root session (chat) the draft files into.
    public let sessionId: String?
    public let createdAt: String?
    public let updatedAt: String?
    /// #EXP-1383: a team AGENT assignee (exclusive with `assigneeId`).
    public let assigneeAgentId: String?

    public init(
        id: String,
        userId: String,
        teamId: String,
        boardId: String,
        title: String? = nil,
        description: String? = nil,
        statusId: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        labelIds: [String]? = nil,
        dueDate: String? = nil,
        sessionId: String? = nil,
        createdAt: String? = nil,
        updatedAt: String? = nil,
        assigneeAgentId: String? = nil
    ) {
        self.assigneeAgentId = assigneeAgentId
        self.id = id
        self.userId = userId
        self.teamId = teamId
        self.boardId = boardId
        self.title = title
        self.description = description
        self.statusId = statusId
        self.priority = priority
        self.assigneeId = assigneeId
        self.labelIds = labelIds
        self.dueDate = dueDate
        self.sessionId = sessionId
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    #if !SHARE_EXTENSION
    /// Mirror the server's row into the local store so the Drafts list and a
    /// re-open render before the Electric long-poll delivers it (the
    /// `mirrorCreatedIssue` pattern). Sync re-delivers the same row and
    /// overwrites this one.
    public func entity() -> IssueDraftEntity {
        IssueDraftEntity(
            id: id,
            userId: userId,
            teamId: teamId,
            boardId: boardId,
            title: title ?? "",
            description: description,
            statusId: statusId,
            priority: priority ?? IssuePriority.none.rawValue,
            assigneeId: assigneeId,
            labelIds: labelIds ?? [],
            dueDate: dueDate,
            sessionId: sessionId,
            createdAt: createdAt ?? "",
            updatedAt: updatedAt ?? "",
            assigneeAgentId: assigneeAgentId
        )
    }
    #endif
}

#if !SHARE_EXTENSION
/// One attachment already uploaded against a draft (`issueDrafts.listAttachments`).
/// The drafts' rows are EXCLUDED from the attachments shape (`issue_id IS NOT
/// NULL`), so this tRPC read is the only way to see them — `issueId`/`boardId`
/// come back null and are simply not decoded.
public struct DraftAttachmentDto: Decodable, Identifiable, Sendable {
    public let id: String
    public let filename: String
    public let contentType: String
    public let sizeBytes: Int
    public let url: String
    public let width: Int?
    public let height: Int?
    public let durationMs: Int?
    public let posterStorageKey: String?
    /// EXP-1247: uploaded through a FILE button.
    public let asFile: Bool
    public let createdAt: String?

    public init(
        id: String,
        filename: String,
        contentType: String,
        sizeBytes: Int,
        url: String,
        width: Int? = nil,
        height: Int? = nil,
        durationMs: Int? = nil,
        posterStorageKey: String? = nil,
        asFile: Bool = false,
        createdAt: String? = nil
    ) {
        self.asFile = asFile
        self.id = id
        self.filename = filename
        self.contentType = contentType
        self.sizeBytes = sizeBytes
        self.url = url
        self.width = width
        self.height = height
        self.durationMs = durationMs
        self.posterStorageKey = posterStorageKey
        self.createdAt = createdAt
    }

    enum CodingKeys: String, CodingKey {
        case id, filename, contentType, sizeBytes, url, width, height
        case durationMs, posterStorageKey, asFile, createdAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        filename = (try? c.decode(String.self, forKey: .filename)) ?? "file"
        contentType = (try? c.decode(String.self, forKey: .contentType))
            ?? "application/octet-stream"
        sizeBytes = (try? c.decodeWireInt(forKey: .sizeBytes)) ?? 0
        url = (try? c.decode(String.self, forKey: .url)) ?? ""
        width = try? c.decodeWireInt(forKey: .width)
        height = try? c.decodeWireInt(forKey: .height)
        durationMs = try? c.decodeWireInt(forKey: .durationMs)
        posterStorageKey = try c.decodeIfPresent(String.self, forKey: .posterStorageKey)
        asFile = (try? c.decodeIfPresent(Bool.self, forKey: .asFile)) ?? false
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt)
    }
}

#endif

/// The full snapshot ONE close (or the first eager upload) writes. A draft is
/// rewritten whole, never patched: `labelIds` always rides along, and the
/// nullable picks are omitted when unset.
public struct UpsertIssueDraftInput: Encodable, Sendable {
    public let id: String
    public let teamId: String
    public let boardId: String
    public let title: String
    public let description: String
    public var statusId: String?
    public var priority: String?
    public var assigneeId: String?
    public var labelIds: [String]
    public var dueDate: String?
    /// EXP-1291: the root session (chat) the draft files into. Omitted
    /// when nil, which KEEPS the row's session server-side (null would clear
    /// it; nothing on iOS clears it).
    public var sessionId: String?
    /// #EXP-1383: a team AGENT assignee, exclusive with `assigneeId`. Always
    /// on the wire (nil = an explicit null that clears it), so a person pick
    /// or Unassigned never leaves an agent behind.
    public var assigneeAgentId: String?

    public init(
        id: String,
        teamId: String,
        boardId: String,
        title: String,
        description: String,
        statusId: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        labelIds: [String] = [],
        dueDate: String? = nil,
        sessionId: String? = nil,
        assigneeAgentId: String? = nil
    ) {
        self.assigneeAgentId = assigneeAgentId
        self.id = id
        self.teamId = teamId
        self.boardId = boardId
        self.title = title
        self.description = description
        self.statusId = statusId
        self.priority = priority
        self.assigneeId = assigneeId
        self.labelIds = labelIds
        self.dueDate = dueDate
        self.sessionId = sessionId
    }

    enum CodingKeys: String, CodingKey {
        case id, teamId, boardId, title, description, statusId, priority, assigneeId
        case assigneeAgentId, labelIds, dueDate, sessionId
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(boardId, forKey: .boardId)
        try c.encode(title, forKey: .title)
        try c.encode(description, forKey: .description)
        try c.encodeIfPresent(statusId, forKey: .statusId)
        try c.encodeIfPresent(priority, forKey: .priority)
        try c.encodeIfPresent(assigneeAgentId == nil ? assigneeId : nil, forKey: .assigneeId)
        try c.encode(assigneeAgentId, forKey: .assigneeAgentId)
        try c.encode(labelIds, forKey: .labelIds)
        try c.encodeIfPresent(dueDate, forKey: .dueDate)
        try c.encodeIfPresent(sessionId, forKey: .sessionId)
    }
}

/// Server envelope: `issueDrafts.upsert` returns `{ draft, txId }`.
public struct IssueDraftResult: Decodable, Sendable {
    public let draft: IssueDraftDto

    public init(draft: IssueDraftDto) {
        self.draft = draft
    }
}

private struct IssueDraftIdInput: Encodable {
    let id: String
}

public final class IssueDraftsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// Write the whole draft (create or replace). Returns the server row so
    /// the caller can mirror it locally without waiting for sync.
    public func upsert(accountId: String, _ input: UpsertIssueDraftInput) async throws -> IssueDraftDto {
        let result: IssueDraftResult = try await trpc.mutation(
            accountId: accountId, path: "issueDrafts.upsert", input: input
        )
        return result.draft
    }

    /// Drop a draft and everything bound to it. The `{txId, deleted}` body
    /// carries nothing the client needs.
    public func delete(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "issueDrafts.delete", input: IssueDraftIdInput(id: id)
        )
    }

    #if !SHARE_EXTENSION
    /// The draft's own attachments — never synced (the attachments shape is
    /// scoped to `issue_id IS NOT NULL`), so re-opening a draft reads them here.
    public func listAttachments(accountId: String, id: String) async throws -> [DraftAttachmentDto] {
        try await trpc.query(
            accountId: accountId, path: "issueDrafts.listAttachments",
            input: IssueDraftIdInput(id: id)
        )
    }
    #endif
}
