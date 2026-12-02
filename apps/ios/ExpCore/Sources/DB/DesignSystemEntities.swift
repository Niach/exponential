import Foundation
import GRDB

// MARK: - Design systems (#EXP-2328 / #EXP-2329)

// The team's design systems (design-systems.json): three member-only shapes
// mirroring the server allowlists (`DESIGN_SYSTEM_COLUMNS`, …). The draft
// document rides on `design_systems` (jsonb as JSON text); published
// documents never sync (tRPC `designSystems.get`). Every non-PK field decodes
// permissively.

public struct DesignSystemEntity: FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "design_systems"

    public let id: String
    public let teamId: String
    public let name: String
    public let description: String
    /// THE one editable draft document (jsonb as JSON text), nil = none.
    public let draft: String?
    /// The optimistic counter every write names (`expectedRevision`).
    public let revision: Int
    /// The newest published number, 0 = never published.
    public let publishedVersion: Int
    public let createdById: String?
    public let updatedById: String?
    public let createdAt: String
    public let updatedAt: String

    public init(
        id: String, teamId: String, name: String = "", description: String = "", draft: String? = nil,
        revision: Int = 1, publishedVersion: Int = 0, createdById: String? = nil, updatedById: String? = nil,
        createdAt: String = "", updatedAt: String = ""
    ) {
        self.id = id
        self.teamId = teamId
        self.name = name
        self.description = description
        self.draft = draft
        self.revision = revision
        self.publishedVersion = publishedVersion
        self.createdById = createdById
        self.updatedById = updatedById
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case id, name, description, draft, revision
        case teamId = "team_id"
        case publishedVersion = "published_version"
        case createdById = "created_by_id"
        case updatedById = "updated_by_id"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }

    /// The draft document, parsed (nil = none or unreadable).
    public var draftDocument: CardJSON? {
        guard let draft, let data = draft.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]),
              let value = CardJSON(any: object), value.objectValue != nil
        else { return nil }
        return value
    }

    public var hasDraft: Bool { draft != nil && draft != "null" }

    /// THE LIST's input (`DesignSystems.listRows`).
    public var listInput: DesignSystems.ListInput {
        DesignSystems.ListInput(
            id: id, name: name, description: description, publishedVersion: publishedVersion, hasDraft: hasDraft
        )
    }
}

extension DesignSystemEntity: Codable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        teamId = try c.decode(String.self, forKey: .teamId)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        draft = c.decodeWireJsonString(forKey: .draft)
        revision = (try? c.decodeWireInt(forKey: .revision)) ?? 1
        publishedVersion = (try? c.decodeWireInt(forKey: .publishedVersion)) ?? 0
        createdById = try c.decodeIfPresent(String.self, forKey: .createdById)
        updatedById = try c.decodeIfPresent(String.self, forKey: .updatedById)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }
}

/// A published snapshot's synced columns (no `document`).
public struct DesignSystemVersionEntity: FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "design_system_versions"

    public let id: String
    public let designSystemId: String
    public let teamId: String
    public let number: Int
    public let note: String?
    public let publishedById: String?
    public let createdAt: String

    public init(
        id: String, designSystemId: String, teamId: String, number: Int, note: String? = nil,
        publishedById: String? = nil, createdAt: String = ""
    ) {
        self.id = id
        self.designSystemId = designSystemId
        self.teamId = teamId
        self.number = number
        self.note = note
        self.publishedById = publishedById
        self.createdAt = createdAt
    }

    enum CodingKeys: String, CodingKey {
        case id, number, note
        case designSystemId = "design_system_id"
        case teamId = "team_id"
        case publishedById = "published_by_id"
        case createdAt = "created_at"
    }
}

extension DesignSystemVersionEntity: Codable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        designSystemId = try c.decodeIfPresent(String.self, forKey: .designSystemId) ?? ""
        teamId = try c.decode(String.self, forKey: .teamId)
        number = (try? c.decodeWireInt(forKey: .number)) ?? 0
        note = try c.decodeIfPresent(String.self, forKey: .note)
        publishedById = try c.decodeIfPresent(String.self, forKey: .publishedById)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
    }
}

/// The team default (`repository_id` nil) and each repository override.
public struct DesignSystemDefaultEntity: FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "design_system_defaults"

    public let id: String
    public let teamId: String
    public let repositoryId: String?
    /// pinned | none | inherit (a team row: pinned).
    public let state: String
    public let designSystemId: String?
    public let versionId: String?
    public let setById: String?
    public let createdAt: String
    public let updatedAt: String

    public init(
        id: String, teamId: String, repositoryId: String? = nil, state: String = "pinned",
        designSystemId: String? = nil, versionId: String? = nil, setById: String? = nil,
        createdAt: String = "", updatedAt: String = ""
    ) {
        self.id = id
        self.teamId = teamId
        self.repositoryId = repositoryId
        self.state = state
        self.designSystemId = designSystemId
        self.versionId = versionId
        self.setById = setById
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case id, state
        case teamId = "team_id"
        case repositoryId = "repository_id"
        case designSystemId = "design_system_id"
        case versionId = "version_id"
        case setById = "set_by_id"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }
}

extension DesignSystemDefaultEntity: Codable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        teamId = try c.decode(String.self, forKey: .teamId)
        repositoryId = try c.decodeIfPresent(String.self, forKey: .repositoryId)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? ""
        designSystemId = try c.decodeIfPresent(String.self, forKey: .designSystemId)
        versionId = try c.decodeIfPresent(String.self, forKey: .versionId)
        setById = try c.decodeIfPresent(String.self, forKey: .setById)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }
}

/// The store's design system reads (Settings › Design systems).
public enum DesignSystemQueries {
    /// The team's systems (any order; THE LIST sorts) and the team default's id.
    public static func list(_ db: Database, teamId: String) throws -> (systems: [DesignSystemEntity], teamDefaultId: String?) {
        let systems = try DesignSystemEntity.filter(Column("team_id") == teamId).fetchAll(db)
        return (systems, try teamDefaultId(db, teamId: teamId))
    }

    /// The team default (the row with no repository), nil = none.
    public static func teamDefaultId(_ db: Database, teamId: String) throws -> String? {
        try DesignSystemDefaultEntity
            .filter(Column("team_id") == teamId && Column("repository_id") == nil)
            .fetchOne(db)?
            .designSystemId
    }

    public static func system(_ db: Database, id: String) throws -> DesignSystemEntity? {
        try DesignSystemEntity.fetchOne(db, key: id)
    }
}
