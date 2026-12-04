import Foundation
import GRDB

// MARK: - Design systems (#EXP-2328 / #EXP-2329)

// The team's design systems (design-systems.json): three member-only shapes
// mirroring the server allowlists (`DESIGN_SYSTEM_COLUMNS`, …). The draft
// document rides on `design_systems` (jsonb as JSON text); published
// documents never sync (tRPC `designSystems.get`). Every non-PK field decodes
// permissively.

extension DesignSystemEntity {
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
