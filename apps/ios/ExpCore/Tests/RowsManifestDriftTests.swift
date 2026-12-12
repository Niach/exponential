import GRDB
import XCTest
@testable import ExpCore

/// #EXP-2409 (domain core P0): the iOS cache's synced columns against the rows
/// manifest (`packages/domain-contract/fixtures/rows.json`, generated from the
/// shape proxies' allowlists + db-schema by `apps/web/scripts/rows-manifest.ts`).
///
/// iOS applies a shape row onto the columns the migrated table has
/// (`SyncManager`, `db.columns(in:)`), so the synced columns ARE a fresh
/// install's migrated schema. Today's intended differences are listed one by
/// one with the reason, never a blanket ignore, and every listed entry must
/// still BE a difference, so a fixed drift drops out of the list. Same shape
/// as the desktop (`crates/sync/tests/rows_manifest.rs`) and Android
/// (`RowsManifestDriftTest.kt`) tests. On a mismatch the message prints the
/// exact pairs to add or remove.
final class RowsManifestDriftTests: XCTestCase {
    private struct Diff: Hashable {
        let table: String
        let column: String
        let reason: String
    }

    /// Manifest tables iOS does not sync.
    private let tablesNotSynced: [Diff] = [
        Diff(table: "conversations", column: "*", reason: "NEW-3 legacy shape served for old builds; v103 dropped the local table (chats are sessions, #EXP-1730)"),
    ]

    /// Columns the proxy sends that the migrated table does not have.
    private let notStored: [Diff] = [
        Diff(table: "attachments", column: "board_id", reason: "denormalized trash fan-out key; iOS scopes attachments by issue/comment"),
        Diff(table: "attachments", column: "session_id", reason: "#EXP-1730 a result's session; no iOS code reads it"),
        Diff(table: "boards", column: "deleted_at", reason: "board trash stamp; the shape's where clause already drops trashed boards"),
        Diff(table: "comments", column: "board_id", reason: "denormalized trash fan-out key; iOS scopes comments by issue_id"),
        Diff(table: "issue_events", column: "board_id", reason: "denormalized trash fan-out key; iOS scopes events by issue_id"),
        Diff(table: "issue_labels", column: "board_id", reason: "denormalized trash fan-out key; iOS scopes labels by issue_id"),
        Diff(table: "messages", column: "issue_brief", reason: "#EXP-1584 the forwarded issues' section only the device hands the agent"),
        Diff(table: "sessions", column: "seal_rotate_epoch", reason: "#FEED-177 a private turn's rotation flag; phones learn due roots from sessionKeys.due, never the row (sealed-content.json rotation, #EXP-2411)"),
        Diff(table: "sessions", column: "subagent_key", reason: "#EXP-1731 a CLI subagent row the device writes; it lists like any child and the server redirects a send to its parent (subagents.json), no phone reader (#EXP-2411)"),
        Diff(table: "sessions", column: "subagent_model", reason: "EXP-1583 the daemon reads it at launch"),
        Diff(table: "team_invites", column: "invited_by_id", reason: "the inviter; not read on iOS"),
        Diff(table: "teams", column: "end_sessions_on_merge", reason: "EXP-711 merge-ends-sessions toggle; not read on iOS"),
        Diff(table: "teams", column: "lead_assistant_id", reason: "#EXP-1730 the team's lead Assistant; not read from the shape on iOS"),
        Diff(table: "teams", column: "pr_merged_automation", reason: "EXP-319 PR automation target; not read on iOS"),
        Diff(table: "teams", column: "pr_merged_status_id", reason: "EXP-319 PR automation target; not read on iOS"),
        Diff(table: "teams", column: "pr_opened_automation", reason: "EXP-319 PR automation target; not read on iOS"),
        Diff(table: "teams", column: "pr_opened_status_id", reason: "EXP-319 PR automation target; not read on iOS"),
    ]

    /// Migrated columns the proxy no longer sends (always their default).
    private let localOnly: [Diff] = [
        Diff(table: "agents", column: "account", reason: "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff(table: "agents", column: "cli", reason: "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff(table: "agents", column: "device_id", reason: "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff(table: "agents", column: "model", reason: "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff(table: "comments", column: "kind", reason: "the column left the server table; the local default `regular` stays"),
        Diff(table: "devices", column: "shared_team_id", reason: "v34 replaced it with shared_team_ids; it stays declared but unread"),
        Diff(table: "issue_subscribers", column: "email", reason: "the proxy excludes the widget reporter's email (PII); a pre-exclusion local column"),
        Diff(table: "sessions", column: "plan_mode", reason: "retired server-side (#2655, NEW-14); the local column stays until a floor bump"),
        Diff(table: "team_invites", column: "token", reason: "the proxy excludes the bearer invite token; a pre-exclusion local column"),
    ]

    private var tempDir: URL!

    override func setUpWithError() throws {
        tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("rows-manifest-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: tempDir)
        tempDir = nil
    }

    /// The committed manifest, read through `#filePath` because the unit-test
    /// bundle carries no repo resources: table → the columns its shape sends.
    private func manifest() throws -> [String: Set<String>] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/rows.json")
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let tables = try XCTUnwrap(json["tables"] as? [String: [String: Any]])
        return try tables.mapValues { table in
            Set(try XCTUnwrap(table["columns"] as? [String: Any]).keys)
        }
    }

    private func pairs(_ list: [Diff]) -> Set<String> {
        for diff in list {
            XCTAssertFalse(diff.reason.trimmingCharacters(in: .whitespaces).isEmpty, "\(diff.table).\(diff.column) needs a reason")
        }
        return Set(list.map { "\($0.table).\($0.column)" })
    }

    private func report(_ actual: Set<String>, _ listed: Set<String>) -> String {
        "add: \(actual.subtracting(listed).sorted()) remove: \(listed.subtracting(actual).sorted())"
    }

    func testSyncedColumnsMatchTheManifest() throws {
        let manifest = try manifest()
        let pool = try DatabasePool(path: tempDir.appendingPathComponent("fresh.sqlite").path)
        try DatabaseManager.runMigrations(on: pool)

        var missingTables = Set<String>()
        var missing = Set<String>()
        var extra = Set<String>()
        try pool.read { db in
            for (table, sent) in manifest {
                guard try db.tableExists(table) else {
                    missingTables.insert("\(table).*")
                    continue
                }
                let stored = Set(try db.columns(in: table).map(\.name))
                missing.formUnion(sent.subtracting(stored).map { "\(table).\($0)" })
                extra.formUnion(stored.subtracting(sent).map { "\(table).\($0)" })
            }
        }

        let listedTables = pairs(tablesNotSynced)
        XCTAssertEqual(missingTables, listedTables, "manifest tables iOS does not create — \(report(missingTables, listedTables))")
        let listedMissing = pairs(notStored)
        XCTAssertEqual(missing, listedMissing, "sent by the proxy, not a migrated column — \(report(missing, listedMissing))")
        let listedExtra = pairs(localOnly)
        XCTAssertEqual(extra, listedExtra, "migrated column the proxy does not send — \(report(extra, listedExtra))")
    }
}
