import Foundation

// MARK: - Input/Output types

public struct CreateIssueInput: Encodable, Sendable {
    /// #EXP-3045: files uploaded to the board's team before the issue exists
    /// (the New composer's); they become its Files. Nil is omitted.
    public var attachmentIds: [String]?
    public let boardId: String
    public let title: String
    /// The builtin ANCHOR enum value. Mutually exclusive with `statusId`
    /// server-side — send one or the other, never both (EXP-314).
    public var status: String?
    /// A team `issue_statuses` row id (EXP-314). Status pickers send this;
    /// the enum-only conveniences (swipes, toggles) keep sending `status`.
    public var statusId: String?
    public var priority: String?
    public var assigneeId: String?
    /// #EXP-1383: a team AGENT assignee (exclusive with `assigneeId`; the
    /// server takes the agent when both are set). Nil is omitted.
    public var assigneeAgentId: String?
    public var description: String?
    public var dueDate: String?
    public var labelIds: [String]?
    /// EXP-878: the draft this issue is being filed FROM. The server reparents
    /// the draft's attachments onto the new issue and deletes the draft in the
    /// same transaction — so with it set, `description` images MUST already be
    /// `/api/attachments/{id}` URLs owned by that draft (the create path
    /// uploads nothing). Nil is omitted from the wire.
    public var draftId: String?
    /// EXP-760/EXP-1097: file the issue as a SUB-ISSUE of this one (same
    /// team, server-checked); the server writes the `parent` relation in the
    /// create's transaction. Nil is omitted from the wire.
    public var parentId: String?
    /// EXP-1291: file the issue INTO this session's chat
    /// (`issues.create({sessionId})` links it to the session's ROOT, source
    /// `user`) — the chat's "New issue". Nil is omitted from the wire.
    public var sessionId: String?

    public init(
        boardId: String,
        title: String,
        status: String? = nil,
        statusId: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        description: String? = nil,
        dueDate: String? = nil,
        labelIds: [String]? = nil,
        draftId: String? = nil,
        parentId: String? = nil,
        sessionId: String? = nil,
        assigneeAgentId: String? = nil,
        attachmentIds: [String]? = nil
    ) {
        self.attachmentIds = attachmentIds
        self.assigneeAgentId = assigneeAgentId
        self.boardId = boardId
        self.title = title
        self.status = status
        self.statusId = statusId
        self.priority = priority
        self.assigneeId = assigneeId
        self.description = description
        self.dueDate = dueDate
        self.labelIds = labelIds
        self.draftId = draftId
        self.parentId = parentId
        self.sessionId = sessionId
    }
}

public struct UpdateIssueInput: Encodable, Sendable {
    public let id: String
    public var title: String?
    /// The builtin ANCHOR enum value. Mutually exclusive with `statusId`
    /// server-side, and with a non-null `duplicateOfId` (EXP-314).
    public var status: String?
    /// A team `issue_statuses` row id (EXP-314) — what status pickers send.
    public var statusId: String?
    public var priority: String?
    public var assigneeId: String?
    /// #EXP-1383: a team AGENT assignee (exclusive with `assigneeId`).
    public var assigneeAgentId: String?
    public var description: String?
    public var dueDate: String?
    /// Canonical issue this one duplicates — set together with
    /// `status = "duplicate"` in ONE update so the marking is atomic.
    public var duplicateOfId: String?
    /// EXP-630: story points on the team's scale. Nil = untouched; listed in
    /// `explicitNulls` = clear (the due-date convention).
    public var estimate: Int?

    // Fields listed here are encoded as JSON null (not omitted).
    // Use this when the server must distinguish "clear this field" from "don't touch it".
    public var explicitNulls: Set<String> = []

    public init(
        id: String,
        title: String? = nil,
        status: String? = nil,
        statusId: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        description: String? = nil,
        dueDate: String? = nil,
        duplicateOfId: String? = nil,
        estimate: Int? = nil,
        explicitNulls: Set<String> = []
    ) {
        self.id = id
        self.title = title
        self.status = status
        self.statusId = statusId
        self.priority = priority
        self.assigneeId = assigneeId
        self.description = description
        self.dueDate = dueDate
        self.duplicateOfId = duplicateOfId
        self.estimate = estimate
        self.explicitNulls = explicitNulls
    }

    enum CodingKeys: String, CodingKey {
        case id, title, status, statusId, priority, assigneeId, assigneeAgentId, description
        case dueDate
        case duplicateOfId
        case estimate
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encodeIfPresent(title, forKey: .title)
        try c.encodeIfPresent(status, forKey: .status)
        try c.encodeIfPresent(statusId, forKey: .statusId)
        try c.encodeIfPresent(priority, forKey: .priority)
        try encodeNullable(assigneeId, forKey: .assigneeId, in: &c)
        try encodeNullable(assigneeAgentId, forKey: .assigneeAgentId, in: &c)
        try encodeNullable(description, forKey: .description, in: &c)
        try encodeNullable(dueDate, forKey: .dueDate, in: &c)
        try encodeNullable(duplicateOfId, forKey: .duplicateOfId, in: &c)
        try encodeNullable(estimate, forKey: .estimate, in: &c)
    }

    private func encodeNullable<T: Encodable>(_ value: T?, forKey key: CodingKeys, in container: inout KeyedEncodingContainer<CodingKeys>) throws {
        if value != nil {
            try container.encode(value, forKey: key)
        } else if explicitNulls.contains(key.rawValue) {
            try container.encodeNil(forKey: key)
        }
    }
}

/// Input for `issues.bulkUpdate` — one transactional property write across a
/// whole selection (`issueIds` is capped at 200 server-side; EXP-707 renamed
/// the wire key from `ids`). Hand-encoded for the
/// same reason `UpdateIssueInput` is: `assigneeId` must be OMITTED to leave
/// the assignee alone but sent as JSON null to unassign, and the two cases are
/// indistinguishable to the synthesized encoder.
public struct BulkDeleteIssuesInput: Encodable, Sendable {
    public let issueIds: [String]

    public init(issueIds: [String]) {
        self.issueIds = issueIds
    }
}

public struct BulkUpdateIssuesInput: Encodable, Sendable {
    public let ids: [String]
    /// The builtin ANCHOR enum value; mutually exclusive with `statusId`.
    public var status: String?
    /// A team `issue_statuses` row id (EXP-314) — what the bulk bar sends.
    public var statusId: String?
    public var priority: String?
    public var assigneeId: String?
    /// #EXP-1383: a team AGENT assignee (exclusive with `assigneeId`).
    public var assigneeAgentId: String?

    /// Fields listed here are encoded as JSON null (not omitted).
    public var explicitNulls: Set<String> = []

    public init(
        ids: [String],
        status: String? = nil,
        statusId: String? = nil,
        priority: String? = nil,
        assigneeId: String? = nil,
        explicitNulls: Set<String> = []
    ) {
        self.ids = ids
        self.status = status
        self.statusId = statusId
        self.priority = priority
        self.assigneeId = assigneeId
        self.explicitNulls = explicitNulls
    }

    enum CodingKeys: String, CodingKey {
        // EXP-707: the wire name is `issueIds` (renamed from `ids`).
        case ids = "issueIds"
        case status, statusId, priority, assigneeId, assigneeAgentId
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(ids, forKey: .ids)
        try c.encodeIfPresent(status, forKey: .status)
        try c.encodeIfPresent(statusId, forKey: .statusId)
        try c.encodeIfPresent(priority, forKey: .priority)
        if assigneeId != nil {
            try c.encode(assigneeId, forKey: .assigneeId)
        } else if explicitNulls.contains(CodingKeys.assigneeId.rawValue) {
            try c.encodeNil(forKey: .assigneeId)
        }
        if assigneeAgentId != nil {
            try c.encode(assigneeAgentId, forKey: .assigneeAgentId)
        } else if explicitNulls.contains(CodingKeys.assigneeAgentId.rawValue) {
            try c.encodeNil(forKey: .assigneeAgentId)
        }
    }
}

public struct DeleteIssueInput: Encodable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }
}

/// Input for `issues.move` (EXP-57) and `issues.movePreview`: move an issue
/// to another board, in its team or (#EXP-2255) across teams. The server renumbers the issue in the target board
/// (Linear-style, EXP-42 → ABC-17) — the issue keeps its id but changes
/// `boardId`/`number`/`identifier`, which Electric echoes back into GRDB.
public struct MoveIssueInput: Encodable, Sendable {
    public let id: String
    public let boardId: String

    public init(id: String, boardId: String) {
        self.id = id
        self.boardId = boardId
    }
}

public struct IssueResult: Decodable, Sendable {
    public let issue: IssueResultData

    public init(issue: IssueResultData) {
        self.issue = issue
    }
}

public struct IssueResultData: Decodable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }
}

// MARK: - GitHub PullFile (the contract's `pullFile` diff cases)

public struct PrFile: Decodable, Sendable, Identifiable {
    public let filename: String
    /// EXP-895: where a renamed/copied file came from — GitHub's
    /// `previous_filename`. Absent on every other status.
    public let previousFilename: String?
    public let status: String
    public let additions: Int
    public let deletions: Int
    public let patch: String?

    public var id: String { filename }

    // The PullFile keys are GitHub's own snake_case and reach us verbatim.
    enum CodingKeys: String, CodingKey {
        case filename
        case previousFilename = "previous_filename"
        case status
        case additions
        case deletions
        case patch
    }
}

// MARK: - Server search (issues.search)

public struct SearchIssuesInput: Encodable, Sendable {
    /// Exactly one of `teamId` and `teamIds` is sent.
    public let teamId: String?
    public let teamIds: [String]?
    public let query: String
    /// Server default 20, max 50. Omitted from the JSON when nil.
    public var limit: Int?

    public init(teamId: String, query: String, limit: Int? = nil) {
        self.teamId = teamId
        teamIds = nil
        self.query = query
        self.limit = limit
    }

    public init(teamIds: [String], query: String, limit: Int? = nil) {
        teamId = nil
        self.teamIds = teamIds
        self.query = query
        self.limit = limit
    }
}

/// One relevance-ordered hit from `issues.search` — a slim projection, not the
/// full issue row. Full data comes from the local GRDB store when the id is
/// already synced.
public struct SearchIssueHit: Decodable, Sendable, Identifiable {
    public let id: String
    public let identifier: String
    public let title: String
    public let boardId: String
    public let status: String
    public let priority: String

    public init(id: String, identifier: String, title: String, boardId: String, status: String, priority: String) {
        self.id = id
        self.identifier = identifier
        self.title = title
        self.boardId = boardId
        self.status = status
        self.priority = priority
    }
}

// MARK: - Point read (issues.get)

public struct GetIssueInput: Encodable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }
}

/// One issue row read straight from the server (EXP-264) — the fallback for a
/// screen asked to show an issue the Electric shape hasn't delivered yet (a
/// push tap on a brand-new issue, a deep link into a board this account is
/// still syncing). The field list mirrors the issues shape's server-pinned
/// column allowlist EXACTLY, so the row can be merged into the local store
/// verbatim; `entity()` does that mapping. Timestamps arrive as ISO strings
/// (tRPC JSON-stringifies Dates) rather than the Postgres text the wire
/// protocol carries — WireTimestamps parses both, and the synced row
/// overwrites this one the moment it lands.
public struct FetchedIssue: Decodable, Sendable {
    public let id: String
    public let boardId: String
    public let number: Int?
    public let identifier: String?
    public let title: String
    public let description: String?
    public let status: String
    /// EXP-314 — nullable: the precise `issue_statuses` row, if the issue has
    /// one.
    public let statusId: String?
    public let priority: String
    public let assigneeId: String?
    public let creatorId: String?
    public let source: String?
    public let dueDate: String?
    public let sortOrder: Double?
    public let completedAt: String?
    public let duplicateOfId: String?
    /// EXP-630: story points (`issues.estimate`). Optional, so a server that
    /// predates the column decodes as nil rather than throwing.
    public let estimate: Int?
    /// EXP-1231: the draft this issue was created from (`issues.draft_id`).
    /// Optional, so a server that predates the column decodes as nil.
    public let draftId: String?
    public let createdAt: String
    public let updatedAt: String
    /// #EXP-1383: optional, so a server that predates the columns decodes.
    public let assigneeAgentId: String?
    public let creatorAgentId: String?
    /// #VAPP-229: optional, so a server that predates the column decodes.
    public let viaAppId: String?
}

/// `issues.create`'s envelope. The id is the only REQUIRED part; the full
/// inserted row is decoded best-effort so the creating client can mirror the
/// new issue into its local store and open it immediately (EXP-596) instead of
/// waiting for the Electric long-poll. A row this build can't decode must
/// never turn a committed create into a client-side
/// failure — the mirror is simply skipped and sync delivers the row.
public struct IssueCreateResult: Decodable, Sendable {
    public let id: String
    public let issue: FetchedIssue?

    private enum CodingKeys: String, CodingKey {
        case issue
    }

    private struct IdOnly: Decodable {
        let id: String
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(IdOnly.self, forKey: .issue).id
        issue = try? container.decode(FetchedIssue.self, forKey: .issue)
    }
}

/// `issues.get`'s envelope. `teamId` is TOP-LEVEL, not a field of the issue:
/// it isn't part of the synced row, but the local `issue_labels` rows carry it
/// denormalized, so writing the labels needs it.
public struct IssueGetResult: Decodable, Sendable {
    public let issue: FetchedIssue
    public let labelIds: [String]
    public let teamId: String
}

// MARK: - API

public final class IssuesApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    public func create(accountId: String, _ input: CreateIssueInput) async throws -> IssueCreateResult {
        try await trpc.mutation(accountId: accountId, path: "issues.create", input: input)
    }

    public func update(accountId: String, _ input: UpdateIssueInput) async throws {
        let _: IssueResult = try await trpc.mutation(accountId: accountId, path: "issues.update", input: input)
    }

    /// Apply one property change to a whole selection through the same
    /// `issues.bulkUpdate` procedure web and desktop use. It runs the batch in
    /// ONE transaction and deliberately skips the per-issue notification
    /// fan-out past 25 ids — the client-side loop of `issues.update` calls it
    /// replaces had neither, so a 60-issue assign fired 60 pushes at one
    /// person and could half-apply. Callers chunk at the server's 200-id cap.
    public func bulkUpdate(accountId: String, _ input: BulkUpdateIssuesInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "issues.bulkUpdate", input: input)
    }

    public func delete(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "issues.delete", input: DeleteIssueInput(id: id))
    }

    /// Delete a whole selection through the same `issues.bulkDelete` procedure
    /// the web bulk bar uses (EXP-698 r5). Nothing is written locally: the rows
    /// vanish through Electric's delete messages, exactly like the single
    /// `delete`. Callers chunk at the server's 200-id cap.
    public func bulkDelete(accountId: String, _ input: BulkDeleteIssuesInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "issues.bulkDelete", input: input)
    }

    /// Move the issue to another board (EXP-57; #EXP-2255 across teams). The
    /// response also carries the fresh identity (`issue` + target slug); only
    /// the standard `{issue: {id}}` envelope is decoded — clients pick up the
    /// new identifier/boardId from Electric sync like every other mutation.
    public func move(accountId: String, id: String, boardId: String) async throws {
        let _: IssueResult = try await trpc.mutation(
            accountId: accountId,
            path: "issues.move",
            input: MoveIssueInput(id: id, boardId: boardId)
        )
    }

    /// #EXP-2265 (issue-move.json): what moving the issue to `boardId` would
    /// change (the move dialog's rows) and, when the server would refuse,
    /// why. A query: nothing moves.
    public func movePreview(accountId: String, id: String, boardId: String) async throws -> IssueMovePreview {
        try await trpc.query(
            accountId: accountId,
            path: "issues.movePreview",
            input: MoveIssueInput(id: id, boardId: boardId)
        )
    }

    /// Server-side full-text search (title + description + comment text) over
    /// one team, relevance-ordered. `issues.search` is a `.query`, so this
    /// uses the GET-with-input helper. Requires the caller to
    /// be a member of `teamId`.
    public func search(accountId: String, teamId: String, query: String, limit: Int? = nil) async throws -> [SearchIssueHit] {
        try await trpc.query(
            accountId: accountId,
            path: "issues.search",
            input: SearchIssuesInput(teamId: teamId, query: query, limit: limit)
        )
    }

    /// #EXP-2109: `search` over several teams in one request.
    public func search(accountId: String, teamIds: [String], query: String, limit: Int? = nil) async throws -> [SearchIssueHit] {
        try await trpc.query(
            accountId: accountId,
            path: "issues.search",
            input: SearchIssuesInput(teamIds: teamIds, query: query, limit: limit)
        )
    }

    /// Point-read ONE issue by row id or human identifier ("EXP-42"), for
    /// screens that must show an issue before sync delivers it (EXP-264).
    /// `issues.get` is a `.query`, so this takes the same GET-with-input
    /// helper `search` uses. Throws NOT_FOUND for an unknown or
    /// trashed issue, FORBIDDEN for a non-member — callers treat any error as
    /// "not available" rather than a failure worth surfacing.
    public func get(accountId: String, id: String) async throws -> IssueGetResult {
        try await trpc.query(
            accountId: accountId,
            path: "issues.get",
            input: GetIssueInput(id: id)
        )
    }
}

// MARK: - #EXP-1797: the issue trash

/// A trashed issue, as `issues.listDeleted` returns it (trashed issues are out
/// of every synced shape). Dates are ISO strings (no transformer).
public struct TrashedIssue: Decodable, Sendable, Equatable, Identifiable {
    public let id: String
    public let identifier: String
    public let title: String
    public let boardId: String
    public let deletedAt: String?
    public let deletedBy: String?
    public let deletedByAgentId: String?
    public let purgeAt: String?

    public init(
        id: String,
        identifier: String,
        title: String,
        boardId: String,
        deletedAt: String? = nil,
        deletedBy: String? = nil,
        deletedByAgentId: String? = nil,
        purgeAt: String? = nil
    ) {
        self.id = id
        self.identifier = identifier
        self.title = title
        self.boardId = boardId
        self.deletedAt = deletedAt
        self.deletedBy = deletedBy
        self.deletedByAgentId = deletedByAgentId
        self.purgeAt = purgeAt
    }
}

/// The ShareExtension compiles this file without TeamsApi.swift (`TeamIdInput`).
private struct IssueTrashTeamInput: Encodable { let teamId: String }

public extension IssuesApi {
    /// `issues.listDeleted` (any member): the team's issue trash, newest
    /// deleted first, each with its `purgeAt`.
    func listDeleted(accountId: String, teamId: String) async throws -> [TrashedIssue] {
        try await trpc.query(accountId: accountId, path: "issues.listDeleted", input: IssueTrashTeamInput(teamId: teamId))
    }

    /// `issues.restore` (any member): back out of the trash, identifier,
    /// comments and links intact; the row returns through Electric.
    func restore(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "issues.restore", input: DeleteIssueInput(id: id))
    }

    /// `issues.purge` (owners only): Delete forever, from the trash only.
    func purge(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "issues.purge", input: DeleteIssueInput(id: id))
    }
}
