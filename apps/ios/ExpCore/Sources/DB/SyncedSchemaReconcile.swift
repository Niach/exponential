import Foundation
import GRDB

// #EXP-2431 (domain core P3): every open holds the synced tables to
// `SyncedSchema` (generated from rows.json + rows-swift.json), after the
// hand-written migrations. A missing column is added (rows kept, the shape
// re-snapshots so they carry it); a table an older schema can't absorb (a
// column's type changed, a NOT NULL the entity no longer fills, another
// primary key) is dropped, recreated and re-snapshotted: an offline user sees
// that one list empty until the next sync (approved 2026-12-04). Local-only
// tables (`electric_offsets`, the outboxes) are never in `SyncedSchema`.
extension SyncedSchema {
    public struct Column: Sendable, Equatable {
        public let name: String
        public let type: String
        public let notNull: Bool
        /// The SQLite DEFAULT expression as `PRAGMA table_info` reports it.
        public let defaultValue: String?

        public init(_ name: String, _ type: String, notNull: Bool, default defaultValue: String?) {
            self.name = name
            self.type = type
            self.notNull = notNull
            self.defaultValue = defaultValue
        }

        var definition: String {
            var sql = "\"\(name)\" \(type)"
            if notNull { sql += " NOT NULL" }
            if let defaultValue { sql += " DEFAULT \(defaultValue)" }
            return sql
        }
    }

    public struct Table: Sendable {
        public let name: String
        /// The shape's name (its `electric_offsets` row).
        public let shape: String
        public let primaryKey: [String]
        public let columns: [Column]

        public init(name: String, shape: String, primaryKey: [String], columns: [Column]) {
            self.name = name
            self.shape = shape
            self.primaryKey = primaryKey
            self.columns = columns
        }

        var createSQL: String {
            let key = primaryKey.map { "\"\($0)\"" }.joined(separator: ", ")
            return "CREATE TABLE \"\(name)\" (\(columns.map(\.definition).joined(separator: ", ")), PRIMARY KEY (\(key)))"
        }
    }

    /// What `reconcile` did to one table.
    public enum Repair: Equatable, Sendable {
        /// It did not exist: created empty.
        case created
        /// These columns were added; the rows stay.
        case added([String])
        /// An incompatible change: dropped and recreated empty.
        case rebuilt(reason: String)
    }

    /// Brings every synced table in line with `tables`; each repaired table's
    /// shape is marked for a fresh snapshot. Returns the repairs by table.
    @discardableResult
    public static func reconcile(_ db: Database) throws -> [String: Repair] {
        var repairs: [String: Repair] = [:]
        for table in tables {
            guard let repair = try reconcile(table, db) else { continue }
            repairs[table.name] = repair
            try markForResync(shape: table.shape, db)
        }
        return repairs
    }

    private static func reconcile(_ table: Table, _ db: Database) throws -> Repair? {
        guard try db.tableExists(table.name) else {
            try db.execute(sql: table.createSQL)
            return .created
        }
        let existing = try db.columns(in: table.name)
        if let reason = try incompatibility(table, existing, db) {
            try rebuild(table, db)
            return .rebuilt(reason: reason)
        }
        let have = Set(existing.map(\.name))
        let missing = table.columns.filter { !have.contains($0.name) }
        guard !missing.isEmpty else { return nil }
        for column in missing {
            try db.execute(sql: "ALTER TABLE \"\(table.name)\" ADD COLUMN \(column.definition)")
        }
        return .added(missing.map(\.name))
    }

    /// Why the local table can't take the entity's rows as it stands; nil = it can.
    static func incompatibility(_ table: Table, _ existing: [ColumnInfo], _ db: Database) throws -> String? {
        let key = try db.primaryKey(table.name).columns
        if key != table.primaryKey { return "primary key \(key) is not \(table.primaryKey)" }
        let wanted = Dictionary(uniqueKeysWithValues: table.columns.map { ($0.name, $0) })
        for column in existing {
            guard let want = wanted[column.name] else {
                // A column the entity no longer writes must take the default.
                if column.isNotNull && column.defaultValueSQL == nil {
                    return "\(column.name) is NOT NULL without a default and no longer written"
                }
                continue
            }
            if affinity(column.type) != affinity(want.type) {
                return "\(column.name) is \(column.type), not \(want.type)"
            }
            if column.isNotNull && !want.notNull { return "\(column.name) dropped NOT NULL" }
        }
        let have = Set(existing.map(\.name))
        for column in table.columns where !have.contains(column.name) && column.notNull && column.defaultValue == nil {
            return "\(column.name) is NOT NULL without a default (ALTER TABLE can't add it)"
        }
        return nil
    }

    /// Drop and recreate the table, keeping its indexes whose columns survive.
    private static func rebuild(_ table: Table, _ db: Database) throws {
        let indexes = try String.fetchAll(
            db,
            sql: "SELECT sql FROM sqlite_master WHERE type = 'index' AND tbl_name = ? AND sql IS NOT NULL",
            arguments: [table.name]
        )
        try db.execute(sql: "DROP TABLE \"\(table.name)\"")
        try db.execute(sql: table.createSQL)
        for sql in indexes {
            // An index over a column the new table lacks stays gone.
            try? db.execute(sql: sql)
        }
    }

    /// The sync code's reset (`ShapeClient.persistNeedsRefetch`): the next poll
    /// refetches the shape from scratch with an atomic DELETE + reinsert.
    static func markForResync(shape: String, _ db: Database) throws {
        guard try db.tableExists(ElectricOffset.databaseTableName) else { return }
        for reader in readers(of: shape) {
            try ElectricOffset.refetch(shape: reader).save(db)
        }
    }

    /// The shape loops that write a table's rows: #EXP-2744 `sessions` is
    /// written by its roots' shape and its children's stream.
    static func readers(of shape: String) -> [String] {
        shape == "sessions" ? ["session-roots", "session-children"] : [shape]
    }

    /// SQLite's column affinity of a declared type (datatype3 §3.1).
    static func affinity(_ declared: String) -> String {
        let type = declared.uppercased()
        if type.contains("INT") { return "INTEGER" }
        if type.contains("CHAR") || type.contains("CLOB") || type.contains("TEXT") { return "TEXT" }
        if type.isEmpty || type.contains("BLOB") { return "BLOB" }
        if type.contains("REAL") || type.contains("FLOA") || type.contains("DOUB") { return "REAL" }
        return "NUMERIC"
    }
}
