import Foundation
import GRDB

// MARK: - Electric Offset

public struct ElectricOffset: Codable, FetchableRecord, PersistableRecord, Equatable, Sendable {
    public static let databaseTableName = "electric_offsets"

    public let shape: String
    public let handle: String
    public let offset: String
    /// A 409 / must-refetch happened and the next poll must refetch from
    /// scratch (offset -1, atomic DELETE+reinsert). Persisted so a quit
    /// between the 409 and the refetch can't strand stale rows. `handle` then
    /// holds the replacement handle from the 409 response ("" when unknown).
    public let needsRefetch: Bool
    /// True once up-to-date was seen for the current handle — only then do
    /// polls switch to live long-polling.
    public let isLive: Bool

    public init(shape: String, handle: String, offset: String, needsRefetch: Bool = false, isLive: Bool = false) {
        self.shape = shape
        self.handle = handle
        self.offset = offset
        self.needsRefetch = needsRefetch
        self.isLive = isLive
    }

    /// The shape refetches from scratch on its next poll (offset -1, the
    /// atomic DELETE + reinsert), rows staying until replaced.
    public static func refetch(shape: String) -> ElectricOffset {
        ElectricOffset(shape: shape, handle: "", offset: "-1", needsRefetch: true, isLive: false)
    }

    enum CodingKeys: String, CodingKey {
        case shape, handle, offset
        case needsRefetch = "needs_refetch"
        case isLive = "is_live"
    }
}

// MARK: - Session (EXP-1291)

extension SessionEntity {
    public var isRoot: Bool { parentId == nil }

    /// NEW-2: an agent's conversation session (`agentId` set).
    public var isAgent: Bool { sessionKindOf(agentId: agentId) == DomainContract.sessionKindAgent }

    /// EXP-1341: the kind's traits (`persistent`, `triggers`): branch on
    /// these, never on the kind string (NEW-2: the kind derives from `agentId`).
    public var traits: SessionTraits { SessionKind.traits(sessionKindOf(agentId: agentId)) }

    /// Not `ended` (queued, running and idle sessions all take messages).
    public var isLive: Bool { status != DomainContract.sessionStatusEnded }
}

// MARK: - Message (EXP-1291)

// #EXP-1730: a message KEYED to its session (`messages.session_id`):
// fetched by `SessionQueries.messages` (`keyedMessagesSQL`) — a dm/channel
// message (no session) never reaches it.
@dynamicMemberLookup
public struct SessionMessage: FetchableRecord, Identifiable, Equatable, Sendable {
    public let message: MessageEntity
    /// The session it lives in (`messages.session_id`).
    public let sessionId: String

    public var id: String { message.id }

    public init(message: MessageEntity, sessionId: String) {
        self.message = message
        self.sessionId = sessionId
    }

    /// A `messages` row with a session (`SessionQueries.keyedMessagesSQL`).
    public init(row: Row) throws {
        message = try MessageEntity(row: row)
        sessionId = message.sessionId ?? ""
    }

    public subscript<T>(dynamicMember keyPath: KeyPath<MessageEntity, T>) -> T {
        message[keyPath: keyPath]
    }
}

// MARK: - PullRequest (EXP-1291)

extension PullRequestEntity {
    public var isOpen: Bool { state == DomainContract.prStateOpen }
}

// MARK: - Agents, events, prompts (NEW-2)

extension AgentDefinitionEntity {
    public init(
        id: String,
        teamId: String,
        name: String,
        icon: String? = nil,
        color: String? = nil,
        triggers: String = "[]",
        deviceId: String? = nil,
        cli: String? = nil,
        account: String? = nil,
        model: String? = nil,
        ownerId: String? = nil,
        sortOrder: Double = 0,
        createdAt: String,
        updatedAt: String,
        instructionsUpdatedAt: String? = nil,
        role: String = DomainContract.agentRoleAgent,
        skillIds: [String] = [],
        mcpServerIds: [String] = [],
        voice: AgentVoice = AgentVoice(),
        groupChatId: String? = nil
    ) {
        self.voice = voice
        self.groupChatId = groupChatId
        self.instructionsUpdatedAt = instructionsUpdatedAt
        self.role = role
        self.skillIds = skillIds
        self.mcpServerIds = mcpServerIds
        self.id = id
        self.teamId = teamId
        self.name = name
        self.icon = icon
        self.color = color
        self.triggers = triggers
        self.defaults = AgentDefaults(deviceId: deviceId, cli: cli, account: account, model: model)
        self.ownerId = ownerId
        self.sortOrder = sortOrder
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    /// S-3: the member's own Assistant (`agents.role = assistant`).
    public var isAssistant: Bool { role == DomainContract.agentRoleAssistant }

    /// The steer device its conversations run on; nil = unset.
    public var deviceId: String? { defaults.deviceId }

    public var cli: String? { defaults.cli }

    public var account: String? { defaults.account }

    public var model: String? { defaults.model }
}

/// #EXP-1730 (one-tree model): an agent's runner defaults, the picks every
/// run of it starts with (`agents.defaults` jsonb, domain `AgentDefaults`).
/// Encodes as one JSON object (GRDB stores it as JSON text); a nil pick is
/// omitted.
public struct AgentDefaults: Codable, Equatable, Hashable, Sendable {
    public let deviceId: String?
    public let cli: String?
    public let account: String?
    public let model: String?

    public init(deviceId: String? = nil, cli: String? = nil, account: String? = nil, model: String? = nil) {
        self.deviceId = deviceId
        self.cli = cli
        self.account = account
        self.model = model
    }

    /// The jsonb's JSON text; nil, garbage or a non-object = no defaults
    /// (an empty string reads as unset too).
    public static func parse(_ raw: String?) -> AgentDefaults {
        guard let raw, let data = raw.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return AgentDefaults() }
        func pick(_ key: String) -> String? {
            guard let value = object[key] as? String, !value.isEmpty else { return nil }
            return value
        }
        return AgentDefaults(deviceId: pick("deviceId"), cli: pick("cli"), account: pick("account"), model: pick("model"))
    }
}

// MARK: - SidebarLayout (#EXP-1832)

extension SidebarLayoutEntity {
    /// The row as a `SidebarFolders` entry; nil = an unknown kind (ignored).
    public var entry: SidebarFolders.Entry? {
        SidebarFolders.Kind(rawValue: kind).map {
            SidebarFolders.Entry(id: id, kind: $0, targetId: targetId, parentId: parentId, name: name, sortOrder: sortOrder)
        }
    }
}

// MARK: - Apps (VAPP-110)

extension AppEntity {
    /// eApps V1: the two pointers (`Apps.shownVersion`, `listPill`, …).
    public var versions: Apps.Versions {
        Apps.Versions(headVersion: headVersion, publishedVersion: publishedVersion)
    }

    /// eApps V1: the HEAD's package (the draft, else the published one).
    public var headPackage: String? { draftPackage ?? package }

    /// #VAPP-324: the HEAD's format 7 envelope (the draft, else the published one).
    public var headExpress: String? { expressDraft ?? express }
}

// #FEED-237 (message-delivery.json): a person's message from the press of
// Send until its synced row takes its place, PERSISTED so an app restart
// keeps it. LOCAL ONLY (never synced; a resync's `clearAllData` keeps it).
// `state` = sending | failed; `message_id` = the row the server stored it
// as (nil until `sessions.send` answers); `client_id` = the
// `clientMessageId` of every (re)send.
public struct MessageOutboxEntity: Codable, FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "outbox"

    public var id: String { clientId }
    public let clientId: String
    public let sessionId: String
    public let text: String
    public let createdAt: String
    /// `sending` | `failed`.
    public var state: String
    public var messageId: String?
    /// The send's attachment ids as JSON text (`[]` = none).
    public let attachmentIds: String

    public init(
        clientId: String, sessionId: String, text: String, createdAt: String, state: String = "sending",
        messageId: String? = nil, attachmentIds: [String] = []
    ) {
        self.attachmentIds = (try? String(data: JSONEncoder().encode(attachmentIds), encoding: .utf8)) ?? "[]"
        self.clientId = clientId
        self.sessionId = sessionId
        self.text = text
        self.createdAt = createdAt
        self.state = state
        self.messageId = messageId
    }

    enum CodingKeys: String, CodingKey {
        case text, state
        case clientId = "client_id"
        case sessionId = "session_id"
        case createdAt = "created_at"
        case messageId = "message_id"
        case attachmentIds = "attachment_ids"
    }

    public var attachmentIdList: [String] {
        (try? JSONDecoder().decode([String].self, from: Data(attachmentIds.utf8))) ?? []
    }

    /// The domain entry (an unknown state reads as `sending`).
    public var entry: MessageDelivery.OutboxEntry {
        MessageDelivery.OutboxEntry(
            clientId: clientId, text: text, createdAt: createdAt,
            state: MessageDelivery.LocalState(rawValue: state) ?? .sending, messageId: messageId
        )
    }
}

// VAPP-235 (eApps O1, app-records.json `outbox`): the app host's OFFLINE
// OUTBOX, one row per queued `records.*` call. LOCAL ONLY (never synced, and
// a resync's `clearAllData` keeps it: the pending writes outlive the wipe);
// per account because the database is. `seq` = FIFO order (AUTOINCREMENT-
// like: max + 1 on insert); `writes` = the entry's writes as JSON text;
// `state` = pending | acked.
public struct AppRecordOutboxEntity: Codable, FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "app_record_outbox"

    public var id: String { writeId }
    public let writeId: String
    public let seq: Int64
    public let appId: String
    /// `upsert` | `delete` | `batch`.
    public let call: String
    /// The writes as JSON text (`[{op, id, kind?, data?}]`).
    public let writes: String
    public let at: String
    /// `pending` | `acked`.
    public let state: String
    public let ackedAt: String?

    public init(
        writeId: String, seq: Int64, appId: String, call: String, writes: String, at: String,
        state: String = "pending", ackedAt: String? = nil
    ) {
        self.writeId = writeId
        self.seq = seq
        self.appId = appId
        self.call = call
        self.writes = writes
        self.at = at
        self.state = state
        self.ackedAt = ackedAt
    }

    /// From a domain entry at position `seq`.
    public init(_ entry: AppRecords.OutboxEntry, seq: Int64) {
        self.init(
            writeId: entry.writeId, seq: seq, appId: entry.appId, call: entry.call.rawValue,
            writes: CardJSON.array(entry.writes.map(\.json)).compactString, at: entry.at,
            state: entry.state.rawValue, ackedAt: entry.ackedAt
        )
    }

    /// The domain entry (nil = an unreadable row).
    public var entry: AppRecords.OutboxEntry? {
        guard let call = AppRecords.OutboxCall(rawValue: call) else { return nil }
        let parsed = (try? JSONSerialization.jsonObject(with: Data(writes.utf8), options: [.fragmentsAllowed]))
        guard case let .array(list)? = CardJSON(any: parsed) else { return nil }
        // A write that does not parse makes the whole row unreadable: dropping
        // it would replay the rest (a batch's other writes land without it,
        // an upsert with none is refused as a delete).
        let writes = list.compactMap(AppRecords.OutboxWrite.init(json:))
        guard writes.count == list.count, call == .batch || writes.count == 1 else { return nil }
        // A create / update without a kind cannot replay either.
        for write in list {
            guard let object = write.objectValue else { return nil }
            if case .string("delete")? = object["op"] { continue }
            guard case .string? = object["kind"] else { return nil }
        }
        return AppRecords.OutboxEntry(
            writeId: writeId, appId: appId, call: call, writes: writes,
            at: at, state: AppRecords.OutboxEntry.State(rawValue: state) ?? .pending, ackedAt: ackedAt
        )
    }

    enum CodingKeys: String, CodingKey {
        case seq, call, writes, at, state
        case writeId = "write_id"
        case appId = "app_id"
        case ackedAt = "acked_at"
    }
}

// MARK: - Comment

public enum CommentKind: String, Codable, Sendable {
    case regular
    case question
    case plan

    public init(rawString: String?) {
        switch rawString {
        case "question": self = .question
        case "plan": self = .plan
        default: self = .regular
        }
    }
}

extension CommentEntity {
    public var commentKind: CommentKind { CommentKind(rawString: kind) }

    public var isViaMcp: Bool { source == DomainContract.commentSourceMcp }

    /// The reporter wrote it (author NULL, named after the submission).
    public var isFromReporter: Bool { source == DomainContract.commentSourceReporter }

    /// A member wrote it FOR the reporter (the words left the team).
    public var isToReporter: Bool {
        !isFromReporter && audience == DomainContract.commentAudienceReporter
    }
}

// MARK: - Attachment

extension AttachmentEntity {
    /// Whether a poster frame exists for this row (EXP-824).
    public var hasPoster: Bool { posterStorageKey != nil }
}

// MARK: - DeviceWorktree (EXP-481)

// `issues.description` / `comments.body` are plain GFM markdown text — return
// them verbatim (mirrors the web helper in packages/db-schema/src/domain.ts;
// never parse: a body that happens to be a bare JSON object is legit content).
public func getIssueDescriptionText(_ description: String?) -> String {
    description ?? ""
}

public func getCommentBodyText(_ body: String?) -> String {
    body ?? ""
}

// MARK: - JSONWireValue (type-faithful JSONB re-encoding)

/// A faithful JSON tree for jsonb columns whose stored string is later parsed
/// back into TYPED data (e.g. `blocked`, a widget's `customData`). Unlike
/// AnyCodableValue below — which stringifies every nested scalar, fine for the
/// display-only issue_events payload — re-encoding this preserves
/// bools/numbers/null exactly, so a wire `"required": true` survives the
/// store-as-string round trip as a real boolean.
public indirect enum JSONWireValue: Codable, Sendable, Equatable {
    case string(String)
    case number(Double)
    case bool(Bool)
    case null
    case array([JSONWireValue])
    case object([String: JSONWireValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let bool = try? c.decode(Bool.self) {
            self = .bool(bool)
        } else if let string = try? c.decode(String.self) {
            self = .string(string)
        } else if let number = try? c.decode(Double.self) {
            self = .number(number)
        } else if let array = try? c.decode([JSONWireValue].self) {
            self = .array(array)
        } else if let object = try? c.decode([String: JSONWireValue].self) {
            self = .object(object)
        } else {
            throw DecodingError.dataCorruptedError(
                in: c, debugDescription: "Unsupported JSON value"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case let .string(value): try c.encode(value)
        case let .number(value): try c.encode(value)
        case let .bool(value): try c.encode(value)
        case .null: try c.encodeNil()
        case let .array(value): try c.encode(value)
        case let .object(value): try c.encode(value)
        }
    }
}

// MARK: - IssueEvent

extension IssueEventEntity {
    /// The jsonb `payload` for the generated decoder, kept verbatim: a string
    /// passes through; any other present value reads nil (`try? decodeNil`
    /// succeeds on it), absent reads nil.
    static func decodePayload(_ container: KeyedDecodingContainer<CodingKeys>) throws -> String? {
        guard container.contains(.payload) else { return nil }
        if let stringValue = try? container.decode(String.self, forKey: .payload) {
            return stringValue
        } else if let _ = try? container.decodeNil(forKey: .payload) {
            return nil
        } else {
            let rawJSON = try container.decode(AnyCodableValue.self, forKey: .payload)
            return rawJSON.jsonString
        }
    }
}

// MARK: - AnyCodableValue (for issue_events.payload JSONB handling)

public struct AnyCodableValue: Codable, Sendable {
    public let jsonString: String

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let dict = try? container.decode([String: AnyCodableValue].self) {
            let data = try JSONEncoder().encode(dict)
            jsonString = String(data: data, encoding: .utf8) ?? "{}"
        } else if let arr = try? container.decode([AnyCodableValue].self) {
            let data = try JSONEncoder().encode(arr)
            jsonString = String(data: data, encoding: .utf8) ?? "[]"
        } else if let str = try? container.decode(String.self) {
            jsonString = str
        } else if let num = try? container.decode(Double.self) {
            jsonString = String(num)
        } else if let bool = try? container.decode(Bool.self) {
            jsonString = String(bool)
        } else {
            jsonString = "null"
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(jsonString)
    }
}
