import Foundation
import GRDB
import os

private let logger = Logger(subsystem: "at.exponential", category: "DatabaseManager")

/// Multi-account database manager. Holds one open `DatabasePool` per signed-in
/// account (keyed by accountId). There is no global "active" pool — callers
/// must always pass an accountId so writes land in the right per-server file.
public final class DatabaseManager: @unchecked Sendable {
    private let lock = NSLock()
    private var pools: [String: DatabasePool] = [:]
    private var shared: [String: SharedReads] = [:]

    public init() {}

    /// Get (or open) the pool for the given account. Subsequent calls for the
    /// same accountId return the cached pool.
    @discardableResult
    public func pool(forAccountId accountId: String) throws -> DatabasePool {
        lock.lock()
        defer { lock.unlock() }
        if let existing = pools[accountId] { return existing }

        let path = try DatabaseManager.fileURL(for: accountId).path
        var config = Configuration()
        config.foreignKeysEnabled = true
        config.journalMode = .wal
        MainThreadDatabaseAccess.watch(&config)
        let pool = try MainThreadDatabaseAccess.exempting {
            let pool = try DatabasePool(path: path, configuration: config)
            try DatabaseManager.runMigrations(on: pool)
            return pool
        }
        pools[accountId] = pool
        logger.info("Opened DB pool for account \(accountId, privacy: .public)")
        return pool
    }

    /// Pool lookup without opening. Returns nil if not yet opened for this
    /// account.
    public func poolIfOpen(forAccountId accountId: String) -> DatabasePool? {
        lock.withLock { pools[accountId] }
    }

    /// Close the pool for an account (e.g., after sign-out or removal). The
    /// underlying SQLite file stays on disk; use `deleteFiles(forAccountId:)`
    /// to also wipe it.
    public func closePool(forAccountId accountId: String) {
        lock.lock()
        defer { lock.unlock() }
        pools[accountId] = nil
        shared[accountId] = nil
        logger.info("Closed DB pool for account \(accountId, privacy: .public)")
    }

    /// #ERR-26: the account database's shared reads (one per open pool: a
    /// reopened pool gets new ones).
    public func sharedReads(forAccountId accountId: String) throws -> SharedReads {
        let pool = try pool(forAccountId: accountId)
        return lock.withLock {
            if let existing = shared[accountId], existing.writer === pool { return existing }
            let reads = SharedReads(writer: pool)
            shared[accountId] = reads
            return reads
        }
    }

    /// The accounts whose pool is open.
    public var openAccountIds: [String] {
        lock.withLock { Array(pools.keys) }
    }

    /// Delete the underlying SQLite files for the given account.
    public static func deleteFiles(forAccountId accountId: String) {
        let fm = FileManager.default
        guard let url = try? fileURL(for: accountId) else { return }
        let parent = url.deletingLastPathComponent()
        let base = url.lastPathComponent
        // Wipe the main file plus -wal / -shm side files. The exists-check
        // matters under XCTest: removeItem on a missing file materializes an
        // ENOENT NSError (even though try? swallows it), and when this runs in
        // a test's deferred cleanup that error can shadow the test's real
        // failure in the failure report.
        for suffix in ["", "-wal", "-shm"] {
            let target = parent.appendingPathComponent(base + suffix)
            if fm.fileExists(atPath: target.path) {
                try? fm.removeItem(at: target)
            }
        }
    }

    public static func fileURL(for accountId: String) throws -> URL {
        let fm = FileManager.default
        let appSupportDir = try fm.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        let dbDir = appSupportDir.appendingPathComponent("Exponential", isDirectory: true)
        try fm.createDirectory(at: dbDir, withIntermediateDirectories: true)
        // The `-vN` suffix marks the canonical file naming. Bumping the suffix is
        // how we force a wipe-and-resync on every existing device when the local
        // schema is fundamentally reshaped (table renames, dropped columns).
        // `-v5` (EXP-180 great rename): workspaces→teams, projects→boards,
        // workspace_members→team_members, workspace_invites→team_invites, and
        // the workspace_id/project_id columns→team_id/board_id everywhere. The
        // migration list was collapsed back to a single v1_initial that creates
        // the renamed schema directly (the store is a resyncable cache — the
        // documented precedent for breaking local-schema changes).
        return dbDir.appendingPathComponent("exponential-\(accountId)-v5.sqlite")
    }

    static func runMigrations(on dbPool: DatabasePool) throws {
        try makeMigrator().migrate(dbPool)
        // #EXP-2431: then the generated schema (a missing synced column is
        // added, an incompatible synced table rebuilt and re-snapshotted).
        try dbPool.write { db in try SyncedSchema.reconcile(db) }
    }

    /// The canonical migrator. Extracted (and `internal`, not `private`) so the
    /// migration test suite can build fixture DBs and prove a full `migrate`
    /// runs green.
    static func makeMigrator() -> DatabaseMigrator {
        var migrator = DatabaseMigrator()

        // Single canonical schema (collapsed into one migration — the `-v5` file
        // suffix forces a clean wipe-and-resync, so there's no upgrade path to
        // preserve; the old v2…v11 incremental migrations died with the `-v4`
        // file). Mirrors the Postgres tables Electric syncs to mobile, with
        // column names and nullability matching packages/db-schema. SQLite type
        // affinities are looser than Postgres — uuid/timestamp/date columns are
        // stored as text (ISO-8601 for timestamps), enums as text, jsonb
        // (issue_events.payload) as text.
        migrator.registerMigration("v1_initial") { db in
            try db.create(table: "electric_offsets", ifNotExists: true) { t in
                t.primaryKey("shape", .text)
                t.column("handle", .text).notNull()
                t.column("offset", .text).notNull()
                // A 409 / must-refetch happened and the next poll must refetch
                // from scratch (offset -1, atomic DELETE+reinsert). Persisted so
                // a quit between the 409 and the refetch can't strand stale rows.
                t.column("needs_refetch", .boolean).notNull().defaults(to: false)
                // True once up-to-date was seen for the current handle — only
                // then do polls switch to live long-polling.
                t.column("is_live", .boolean).notNull().defaults(to: false)
            }

            try db.create(table: "teams", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("name", .text).notNull()
                t.column("slug", .text).notNull()
                t.column("icon_url", .text)
                // EXP-1105: yolo mode (auto-merge; hides Reviews unless a
                // PR is open). Synced on the teams shape.
                t.column("yolo_mode", .boolean).notNull().defaults(to: false)
                // EXP-630: the estimate scale (contract `issueEstimation`);
                // nullable, NULL reads as `none` = estimates off.
                t.column("estimation_type", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "boards", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("name", .text).notNull()
                t.column("slug", .text).notNull()
                t.column("prefix", .text).notNull()
                t.column("color", .text).notNull().defaults(to: "#6366f1")
                t.column("sort_order", .double).notNull().defaults(to: 0)
                // The repo backing this board (Electric ride-along on the
                // boards shape). Nullable — repos are optional on every board;
                // coding affordances gate on presence.
                t.column("repository_id", .text)
                // Curated glyph name (nullable — nil falls back to a derived icon).
                t.column("icon", .text)
                // EXP-712: the board's own branch (worktree base + PR target).
                // Nullable — nil follows the repo's default branch.
                t.column("default_branch", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "issues", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("board_id", .text).notNull().indexed()
                t.column("number", .integer).notNull().defaults(to: 0)
                t.column("identifier", .text).notNull().defaults(to: "")
                t.column("title", .text).notNull()
                t.column("description", .text)
                t.column("status", .text).notNull().defaults(to: "backlog")
                t.column("priority", .text).notNull().defaults(to: "none")
                t.column("assignee_id", .text)
                // Nullable: a widget-sourced issue has no human creator.
                t.column("creator_id", .text)
                // Issue origin ('user' | 'widget').
                t.column("source", .text)
                t.column("due_date", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("completed_at", .text)
                // Duplicate resolution (pairs with status='duplicate').
                t.column("duplicate_of_id", .text)
                // PR linkage (one issue = one PR); all nullable.
                t.column("pr_url", .text)
                t.column("pr_number", .integer)
                t.column("pr_state", .text)
                t.column("branch", .text)
                // EXP-897: the stack edge — the branch this issue's PR is
                // based on (`child.pr_base_branch == lower.branch`).
                t.column("pr_base_branch", .text)
                t.column("pr_merged_at", .text)
                // EXP-630: story points; the team's scale renders them.
                t.column("estimate", .integer)
                // EXP-1231: the draft the issue was created from.
                t.column("draft_id", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "labels", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("name", .text).notNull()
                t.column("color", .text).notNull().defaults(to: "#6366f1")
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            // Composite PK matches Postgres exactly. The shape proxy sends
            // (issue_id, label_id, team_id) — no synthetic surrogate `id`.
            try db.create(table: "issue_labels", ifNotExists: true) { t in
                t.column("issue_id", .text).notNull()
                t.column("label_id", .text).notNull().indexed()
                t.column("team_id", .text).notNull().indexed()
                t.primaryKey(["issue_id", "label_id"])
            }

            try db.create(table: "users", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("name", .text)
                t.column("email", .text).notNull()
                t.column("image", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "team_members", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("user_id", .text).notNull().indexed()
                t.column("role", .text).notNull()
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "team_invites", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("role", .text).notNull()
                // Nullable: the shape's server-side columns allowlist excludes
                // the bearer token (REV-4/14) — synced rows never carry it.
                t.column("token", .text).indexed()
                // Optional recipient address (EXP-188 invite-by-email) —
                // synced for the pending-invite list.
                t.column("email", .text)
                // The placeholder member the invite created (EXP-630) —
                // NULL for link invites and invites to an existing account.
                t.column("placeholder_user_id", .text)
                // When the link was issued (EXP-1076) — NULL for a roster
                // row nobody was ever invited (the Linear import).
                t.column("sent_at", .text)
                t.column("expires_at", .text).notNull()
                t.column("accepted_at", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "comments", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("issue_id", .text).notNull().indexed()
                t.column("team_id", .text).notNull().indexed()
                // Nullable (SLOP-4, v61 heals older stores): a reporter's
                // reply has no member author.
                t.column("author_id", .text)
                t.column("body", .text)
                t.column("kind", .text).notNull().defaults(to: "regular")
                t.column("edited_at", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
                // EXP-741 (v28 heals older stores): reply parent + user|mcp.
                t.column("parent_id", .text).indexed()
                t.column("source", .text)
                // SLOP-4 (v61 heals older stores): team | reporter.
                t.column("audience", .text).notNull().defaults(to: "team")
            }

            try db.create(table: "attachments", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("issue_id", .text).notNull().indexed()
                t.column("comment_id", .text)
                // Nullable (REV-7): widget screenshot attachments have no human
                // uploader, and the server FK is ON DELETE SET NULL.
                t.column("uploader_id", .text)
                t.column("filename", .text).notNull()
                t.column("content_type", .text).notNull()
                t.column("size_bytes", .integer).notNull()
                t.column("storage_key", .text).notNull()
                t.column("url", .text).notNull()
                // Intrinsic image dimensions (nullable for non-image rows).
                t.column("width", .integer)
                t.column("height", .integer)
                // EXP-824 (v35 heals older stores): media length + poster.
                t.column("duration_ms", .integer)
                t.column("poster_storage_key", .text)
                // EXP-1247 (v64 heals older stores): a FILE-button upload.
                t.column("as_file", .boolean).notNull().defaults(to: false)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "notifications", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("user_id", .text).notNull()
                t.column("issue_id", .text)
                // Set on issue-less agent_message / session_blocked rows (their
                // team); NULL on issue-anchored rows. Rides the notifications shape.
                t.column("team_id", .text)
                t.column("type", .text).notNull()
                t.column("title", .text).notNull()
                t.column("body", .text)
                t.column("read_at", .text)
                t.column("pushed_at", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            try db.create(
                index: "idx_notifications_user_unread",
                on: "notifications",
                columns: ["user_id", "read_at"],
                options: .ifNotExists
            )

            try db.create(table: "issue_subscribers", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("issue_id", .text).notNull()
                // Nullable: widget_reporter rows carry `email` instead.
                t.column("user_id", .text).indexed()
                t.column("email", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("source", .text).notNull()
                t.column("unsubscribed", .boolean).notNull().defaults(to: false)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.create(table: "issue_events", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("issue_id", .text).notNull().indexed()
                t.column("team_id", .text).notNull().indexed()
                t.column("actor_user_id", .text)
                t.column("type", .text).notNull()
                t.column("payload", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            // The live "coding now" record — one row per interactive desktop
            // coding session (14th shape). issue_id/board_id are nullable: a
            // desktop batch (multi-issue) run spawns an issueless session.
            try db.create(table: "coding_sessions", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("issue_id", .text).indexed()
                t.column("board_id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("user_id", .text).notNull().indexed()
                t.column("device_label", .text)
                t.column("status", .text).notNull().defaults(to: "running")
                // EXP-484: the coding agent the run was launched with
                // (contract `codingAgent`); NULL on rows that never named one.
                t.column("agent", .text)
                // EXP-545: the pr_open batch flip's stamped head branch — the
                // batch row's own-PR linkage for the Merge shortcut.
                t.column("branch", .text)
                // EXP-549/550: the host machine's steer deviceId — the join
                // key onto the live `devices` row (renamed label + offline
                // detection).
                t.column("device_id", .text)
                t.column("needs_input", .boolean).notNull().defaults(to: false)
                // EXP-848: device-written on every turn edge, cleared by every
                // server end path — what a session row's pulsing dot keys on
                // (`status = running` only means the row is live).
                t.column("agent_busy", .boolean).notNull().defaults(to: false)
                // EXP-850 §8: the run's live caption (the running workflow's
                // §7 sentence), device-written and cleared by every server end
                // path — the second line of every session list row.
                t.column("agent_caption", .text)
                // EXP-905: the agent CLI's own auto-title for the run,
                // device-written — a chat run's subject.
                t.column("agent_title", .text)
                // EXP-804: the agent's usage wall as row state (raw jsonb
                // text, NULL = not blocked). A blocked run still reads
                // `running`, so this is what tells a walled run from a
                // healthy one.
                t.column("blocked", .text)
                // EXP-879: the run's published RESULTS — the agent's
                // screenshots as raw jsonb text (a flat ordered array);
                // NULL / `[]` = no Results face.
                t.column("results", .text)
                // EXP-876: the issues a BATCH run covers as raw jsonb text —
                // what names the row; nil / `[]` = "Batch run".
                t.column("batch_issue_ids", .text)
                // EXP-909: the agent account profile the run spends
                // (`system` = the ambient login, else a device-local profile
                // id); NULL = unknown, never "the ambient login".
                t.column("agent_account", .text)
                // Action run linkage (EXP-253): both NULL on ordinary
                // issue/batch sessions; action_name outlives a deleted action
                // (server FK SET NULL keeps the snapshot label).
                t.column("action_id", .text)
                t.column("action_name", .text)
                // EXP-637: the agent's own close-out (`exponential_sessions_end`
                // writes the summary; EXP-686 dropped the outcome beside it),
                // who ended the run, and the ended run this one resumed.
                t.column("summary", .text)
                t.column("ended_by", .text)
                t.column("resumed_from_id", .text)
                // EXP-818: the run that spawned this one (`sessions_start`).
                t.column("parent_session_id", .text)
                // EXP-1082: workflow membership (contract `wfSessionRole`)
                // and the run's open question (raw jsonb text, NULL = none).
                t.column("workflow_id", .text)
                t.column("workflow_node_id", .text)
                t.column("workflow_role", .text)
                t.column("pending_question", .text)
                // EXP-734: the run's OWN pull request — stamped only when the
                // PR links no issue (an action or chat run's chore PR).
                t.column("pr_url", .text)
                t.column("pr_number", .integer)
                t.column("pr_state", .text)
                t.column("started_at", .text).notNull()
                t.column("ended_at", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            // EXP-1082: `workflow_events` (the 25th shape) is created by v55,
            // which OWNS the table like v47 owns `workflows` — a fresh store
            // gets it there too.
        }

        // v2 (EXP-180, for the helpdesk (gone, SLOP-4)): `notifications.team_id`
        // rides along on the notifications shape — set on issue-less
        // agent_message / session_blocked rows, NULL otherwise. Additive ALTER for `-v5` stores created before the
        // column existed; guarded on column presence so fresh installs (which
        // get it from the v1 create above) converge on the same schema. Never
        // bump the `-v5` file suffix for an additive column (that would wipe
        // every local snapshot; ALTER TABLE preserves rows + cursors).
        migrator.registerMigration("v2_notification_team_id") { db in
            // Table-existence guard (old v3-v6 precedent): migration-fixture
            // DBs that carry only the minimal schema don't have the table.
            guard try db.tableExists("notifications") else { return }
            let existing = Set(try db.columns(in: "notifications").map(\.name))
            if !existing.contains("team_id") {
                try db.alter(table: "notifications") { t in
                    t.add(column: "team_id", .text)
                }
            }
            // The server-side columns allowlist change rotates the shape handle
            // anyway (409 → refetch), but mark the notifications offset
            // needs_refetch here too — mirroring ShapeClient's must-refetch
            // write (handle="", offset="-1", needs_refetch set, is_live
            // cleared) — so already-synced rows re-snapshot with team_id even
            // without waiting on the server round-trip. WHERE-guarded: a fresh
            // install has no offset row yet and snapshots from scratch anyway.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'notifications'
                    """)
            }
        }

        // v3 (EXP-188 invite-by-email): `team_invites.email` rides along on
        // the team-invites shape — set when the owner sent the invite by
        // email, NULL otherwise. Additive ALTER for `-v5` stores created
        // before the column existed; guarded on column presence so fresh
        // installs (which get it from the v1 create above) converge on the
        // same schema. Never bump the `-v5` file suffix for an additive
        // column (that would wipe every local snapshot; ALTER TABLE preserves
        // rows + cursors).
        migrator.registerMigration("v3_team_invite_email") { db in
            // Table-existence guard (old v3-v6 precedent): migration-fixture
            // DBs that carry only the minimal schema don't have the table.
            guard try db.tableExists("team_invites") else { return }
            let existing = Set(try db.columns(in: "team_invites").map(\.name))
            if !existing.contains("email") {
                try db.alter(table: "team_invites") { t in
                    t.add(column: "email", .text)
                }
            }
            // The server-side columns allowlist change rotates the shape handle
            // anyway (409 → refetch), but mark the team-invites offset
            // needs_refetch here too — mirroring ShapeClient's must-refetch
            // write (handle="", offset="-1", needs_refetch set, is_live
            // cleared) — so already-synced rows re-snapshot with email even
            // without waiting on the server round-trip. WHERE-guarded: a fresh
            // install has no offset row yet and snapshots from scratch anyway.
            // NOTE: the shape key is 'team-invites' WITH A DASH (the proxy
            // route name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'team-invites'
                    """)
            }
        }

        // v4 (EXP-214 needs-input): `coding_sessions.needs_input` rides along
        // on the coding-sessions shape — the desktop-written attention flag
        // while the agent waits on a plan-approval / question picker.
        // Additive ALTER for stores created before the column existed;
        // guarded on column presence so fresh installs (which get it from the
        // v1 create above) converge on the same schema.
        migrator.registerMigration("v4_coding_session_needs_input") { db in
            // Table-existence guard (old v3-v6 precedent): migration-fixture
            // DBs that carry only the minimal schema don't have the table.
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("needs_input") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "needs_input", .boolean).notNull().defaults(to: false)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the new
            // column (mirrors the v2/v3 refetch write). NOTE: the shape key
            // is 'coding-sessions' WITH A DASH (the proxy route name), not
            // the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v5 (users.is_agent removal): the users shape dropped `is_agent` (the
        // synced users shape is now 6 columns). Drop the now-dead column from
        // the local cache. Guarded on presence so fresh installs (which never
        // create it above) and re-runs are both no-ops. SQLite 3.35+ (shipped
        // on every supported iOS) supports ALTER TABLE ... DROP COLUMN, which
        // GRDB's `t.drop(column:)` emits.
        migrator.registerMigration("v5_drop_user_is_agent") { db in
            guard try db.tableExists("users") else { return }
            let existing = Set(try db.columns(in: "users").map(\.name))
            if existing.contains("is_agent") {
                try db.alter(table: "users") { t in
                    t.drop(column: "is_agent")
                }
            }
        }

        // v6 (issues.creator_id nullable + issues.source): a widget-sourced
        // issue has a NULL creator, which the old NOT NULL constraint would
        // reject, and issues now carry a `source` origin column. SQLite can't
        // relax a NOT NULL via ALTER, so rebuild the table (create nullable +
        // source, copy rows, drop, rename), then force a full re-snapshot so
        // already-synced rows re-arrive with `source`.
        migrator.registerMigration("v6_issue_source_nullable_creator") { db in
            guard try db.tableExists("issues") else { return }
            let cols = try db.columns(in: "issues")
            let creatorNotNull = cols.first { $0.name == "creator_id" }?.isNotNull ?? false
            let hasSource = cols.contains { $0.name == "source" }
            // Already converged (fresh installs get the v1 create shape).
            if !creatorNotNull && hasSource { return }

            try db.create(table: "issues_new") { t in
                t.primaryKey("id", .text)
                t.column("board_id", .text).notNull().indexed()
                t.column("number", .integer).notNull().defaults(to: 0)
                t.column("identifier", .text).notNull().defaults(to: "")
                t.column("title", .text).notNull()
                t.column("description", .text)
                t.column("status", .text).notNull().defaults(to: "backlog")
                t.column("priority", .text).notNull().defaults(to: "none")
                t.column("assignee_id", .text)
                // Nullable: a widget-sourced issue has no human creator.
                t.column("creator_id", .text)
                // Issue origin ('user' | 'widget').
                t.column("source", .text)
                t.column("due_date", .text)
                t.column("due_time", .text)
                t.column("end_time", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("completed_at", .text)
                t.column("archived_at", .text)
                t.column("duplicate_of_id", .text)
                t.column("pr_url", .text)
                t.column("pr_number", .integer)
                t.column("pr_state", .text)
                t.column("branch", .text)
                t.column("pr_merged_at", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            // Copy the shared columns (source is new → left NULL).
            try db.execute(sql: """
                INSERT INTO "issues_new" (
                    "id", "board_id", "number", "identifier", "title", "description",
                    "status", "priority", "assignee_id", "creator_id", "due_date",
                    "due_time", "end_time", "sort_order", "completed_at", "archived_at",
                    "duplicate_of_id", "pr_url", "pr_number", "pr_state", "branch",
                    "pr_merged_at", "created_at", "updated_at"
                )
                SELECT
                    "id", "board_id", "number", "identifier", "title", "description",
                    "status", "priority", "assignee_id", "creator_id", "due_date",
                    "due_time", "end_time", "sort_order", "completed_at", "archived_at",
                    "duplicate_of_id", "pr_url", "pr_number", "pr_state", "branch",
                    "pr_merged_at", "created_at", "updated_at"
                FROM "issues"
                """)

            try db.drop(table: "issues")
            try db.rename(table: "issues_new", to: "issues")

            // Force a re-snapshot so already-synced rows re-arrive with the
            // `source` column (mirrors the v2/v3/v4 refetch write).
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'issues'
                    """)
            }
        }

        // v7 (REV2-91 JSONB-era cleanup): `boards.github_repo` (repos live in
        // the server-only registry) and `boards.preview_config` (the deleted
        // releases-era preview feature) no longer exist server-side and the
        // boards shape's columns allowlist never carried them — nothing ever
        // populated the local columns. Drop them from the cache (the
        // v5_drop_user_is_agent precedent); guarded on presence so fresh
        // installs (which never create them above) and re-runs are no-ops.
        migrator.registerMigration("v7_drop_board_dead_columns") { db in
            guard try db.tableExists("boards") else { return }
            let existing = Set(try db.columns(in: "boards").map(\.name))
            for column in ["github_repo", "preview_config"] where existing.contains(column) {
                try db.alter(table: "boards") { t in
                    t.drop(column: column)
                }
            }
        }

        // v8 (EXP-253 actions): `coding_sessions.action_id` + `action_name`
        // ride along on the coding-sessions shape — an action run's row is
        // batch-shaped (issue_id NULL) with action_name labeling it. Additive
        // ALTERs for stores created before the columns existed; guarded on
        // column presence so fresh installs (which get them from the v1
        // create above) converge on the same schema.
        migrator.registerMigration("v8_coding_session_action_fields") { db in
            // Table-existence guard (old v3-v6 precedent): migration-fixture
            // DBs that carry only the minimal schema don't have the table.
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("action_id") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "action_id", .text)
                }
            }
            if !existing.contains("action_name") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "action_name", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the new
            // columns (mirrors the v2/v3/v4 refetch write). NOTE: the shape
            // key is 'coding-sessions' WITH A DASH (the proxy route name),
            // not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v9 (EXP-268 actions shape): team action prompts became the 15th
        // Electric shape, so they get a local table. The server-side columns
        // allowlist deliberately EXCLUDES `body` (the ≤64KB markdown prompt
        // never rides sync — tRPC `actions.get` stays the only body path).
        // Additive new table for stores created before it existed; ifNotExists
        // keeps re-runs converging. Never bump the `-v5` file suffix for an
        // additive table (that would wipe every local snapshot). No offset
        // reset needed — a brand-new shape has no offset row and snapshots
        // from scratch.
        migrator.registerMigration("v9_actions") { db in
            try db.create(table: "actions", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                // Nil for repo-less actions (scratch-dir runs).
                t.column("repository_id", .text)
                t.column("name", .text).notNull()
                t.column("description", .text)
                // Typed inputs schema (jsonb) stored as stringified JSON.
                t.column("inputs", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
        }

        // EXP-273: the action's curated registry glyph — the same set
        // boards.icon draws from. Additive column on the existing actions
        // shape; a fresh install gets it from v9 above, an upgrade here.
        migrator.registerMigration("v10_action_icon") { db in
            try db.alter(table: "actions") { t in
                t.add(column: "icon", .text)
            }
        }

        // v11 (REV2-103): the SYNCED archiving columns are gone —
        // `boards.archived_at` / `issues.archived_at` no longer reach any
        // client. Drop the dead columns from the cache (the
        // v5_drop_user_is_agent / v7_drop_board_dead_columns precedent); guarded
        // on presence so fresh installs (which never create them above) and
        // re-runs are no-ops. Stale stores that only now run the v6 issues
        // rebuild still get the column from that historical create — this drops
        // it right after. Board TRASH (`deleted_at`) is a different feature and
        // is filtered server-side by the boards shape, so nothing here touches it.
        //
        // EXP-500 later brought BOARD archiving back, but deliberately without
        // a synced column: the boards shape excludes archived boards and the
        // archive fan-out pulls their issues out of the issue-child shapes, so
        // an archived board just stops arriving and iOS needs no filter and no
        // new migration. This drop stays correct — do not resurrect the column
        // (syncing it and filtering per-client is what leaked in the first
        // place). Never rename this migration identifier: it is applied
        // history.
        migrator.registerMigration("v11_drop_archived_at") { db in
            for table in ["boards", "issues"] {
                guard try db.tableExists(table) else { continue }
                let existing = Set(try db.columns(in: table).map(\.name))
                guard existing.contains("archived_at") else { continue }
                try db.alter(table: table) { t in
                    t.drop(column: "archived_at")
                }
            }
        }

        // v12 (REV2-103 / REV2-49): time-of-day on issues is gone from the
        // product — `issues.due_time` / `issues.end_time` no longer exist
        // server-side and the issues shape no longer carries them. Drop the
        // dead columns from the cache (the v11_drop_archived_at precedent);
        // guarded on presence so fresh installs (which never create them
        // above) and re-runs are no-ops. A stale store that only now runs the
        // v6 issues rebuild still gets them from that historical create —
        // this drops them right after. Due DATE (`due_date`) is untouched.
        migrator.registerMigration("v12_drop_issue_times") { db in
            guard try db.tableExists("issues") else { return }
            let existing = Set(try db.columns(in: "issues").map(\.name))
            for column in ["due_time", "end_time"] where existing.contains(column) {
                try db.alter(table: "issues") { t in
                    t.drop(column: column)
                }
            }
        }

        // v13 (EXP-314 custom issue statuses): the 16th Electric shape
        // `issue_statuses` (team-scoped, 7 locked builtin rows + customs) gets
        // a local table, and `issues` gains the nullable `status_id` FK the
        // shape now carries. Both additive: `ifNotExists` for the table, a
        // presence guard for the column (the v11 pattern) so fresh installs —
        // which create `issues` without it above — and re-runs converge. Never
        // bump the `-v5` file suffix for an additive change (that would wipe
        // every local snapshot). The brand-new shape has no offset row and
        // snapshots from scratch; `issues` rotates its shape identity
        // server-side, so the atomic refetch backfills status_id.
        migrator.registerMigration("v13_issue_statuses") { db in
            try db.create(table: "issue_statuses", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("category", .text).notNull()
                t.column("name", .text).notNull()
                // Only CUSTOM rows render this hex; builtins keep the
                // platform's design-token colors.
                t.column("color", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                // Non-null on the 7 locked builtin rows, null on customs.
                t.column("builtin_key", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            guard try db.tableExists("issues") else { return }
            let existing = Set(try db.columns(in: "issues").map(\.name))
            guard !existing.contains("status_id") else { return }
            try db.alter(table: "issues") { t in
                t.add(column: "status_id", .text)
            }
        }

        // v14 (EXP-364): protected boards are gone from the product —
        // `boards.is_protected` no longer exists server-side and the boards
        // shape no longer carries it. Drop the dead column from the cache (the
        // v7_drop_board_dead_columns / v11_drop_archived_at precedent); guarded
        // on presence so fresh installs (which never create it above) and
        // re-runs are no-ops. No offset reset — a column going AWAY needs no
        // re-snapshot, and the decoder ignores the key if a stale live stream
        // still emits it.
        migrator.registerMigration("v14_drop_board_is_protected") { db in
            guard try db.tableExists("boards") else { return }
            let existing = Set(try db.columns(in: "boards").map(\.name))
            guard existing.contains("is_protected") else { return }
            try db.alter(table: "boards") { t in
                t.drop(column: "is_protected")
            }
        }

        // v15 (REV-7): `attachments.uploader_id` is NULLABLE server-side — a
        // widget screenshot attachment has no human uploader, and the FK is ON
        // DELETE SET NULL, so deleting an account nulls the uploader on the
        // attachments it left behind in a surviving team. The local NOT NULL
        // turned both into sync failures: a full-row insert with a null uploader
        // was decode-dropped forever, and a SET NULL update bound NULL into the
        // constrained column, throwing inside applyBatch BEFORE the offset save
        // — the same batch refetched and refailed on every poll, permanently
        // stalling the attachments shape. SQLite can't relax a NOT NULL via
        // ALTER, so rebuild the table (the v6_issue_source_nullable_creator
        // precedent), then force a full re-snapshot so the rows that were
        // dropped on the way in finally land.
        migrator.registerMigration("v15_attachment_nullable_uploader") { db in
            guard try db.tableExists("attachments") else { return }
            let cols = try db.columns(in: "attachments")
            let uploaderNotNull = cols.first { $0.name == "uploader_id" }?.isNotNull ?? false
            // Already converged (fresh installs get the v1 create shape).
            guard uploaderNotNull else { return }

            try db.create(table: "attachments_new") { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("issue_id", .text).notNull().indexed()
                t.column("comment_id", .text)
                // Nullable: widget screenshots + SET NULL on account deletion.
                t.column("uploader_id", .text)
                t.column("filename", .text).notNull()
                t.column("content_type", .text).notNull()
                t.column("size_bytes", .integer).notNull()
                t.column("storage_key", .text).notNull()
                t.column("url", .text).notNull()
                t.column("width", .integer)
                t.column("height", .integer)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }

            try db.execute(sql: """
                INSERT INTO "attachments_new" (
                    "id", "team_id", "issue_id", "comment_id", "uploader_id",
                    "filename", "content_type", "size_bytes", "storage_key",
                    "url", "width", "height", "created_at", "updated_at"
                )
                SELECT
                    "id", "team_id", "issue_id", "comment_id", "uploader_id",
                    "filename", "content_type", "size_bytes", "storage_key",
                    "url", "width", "height", "created_at", "updated_at"
                FROM "attachments"
                """)

            try db.drop(table: "attachments")
            try db.rename(table: "attachments_new", to: "attachments")

            // Force a re-snapshot so the inserts this store dropped (widget
            // screenshots) re-arrive — nothing else ever refetches them.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'attachments'
                    """)
            }
        }

        // v16 (EXP-481 device management): `devices` + `device_worktrees`
        // became the 17th/18th Electric shapes (server-authoritative device
        // state — launch defaults, worktree inventory; online-ness derives
        // from last_seen_at freshness client-side). Additive new tables for
        // stores created before they existed; ifNotExists keeps re-runs
        // converging. Never bump the `-v5` file suffix for an additive table
        // (that would wipe every local snapshot). Brand-new shapes have no
        // offset rows and snapshot from scratch. `busy` is declared .boolean
        // so the partial-update wire-bool mapping engages (the
        // coding_sessions `needs_input` precedent); jsonb columns store
        // stringified JSON.
        migrator.registerMigration("v16_devices_worktrees") { db in
            try db.create(table: "devices", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("user_id", .text).notNull().indexed()
                // The steer deviceId (start target) — not the row id.
                t.column("device_id", .text).notNull()
                t.column("label", .text).notNull().defaults(to: "")
                t.column("kind", .text)
                t.column("platform", .text)
                t.column("version", .text)
                t.column("agents", .text)
                t.column("caps", .text)
                t.column("unauthed_agents", .text)
                // EXP-749: the subset of `agents` the machine's ACP engine can
                // drive (jsonb string[]); NULL = never reported.
                t.column("acp_agents", .text)
                t.column("launch_defaults", .text)
                t.column("launch_defaults_updated_at", .text)
                // EXP-484: the machine's per-agent auth status + rate-limit
                // usage (jsonb, stored as stringified JSON) and when the
                // server last stored the usage.
                t.column("agent_accounts", .text)
                t.column("agent_usage", .text)
                t.column("agent_usage_at", .text)
                t.column("active_sessions", .integer).notNull().defaults(to: 0)
                t.column("last_seen_at", .text)
                // Pre-FEED-33 single share; kept for old stores, never read.
                t.column("shared_team_id", .text)
                // FEED-33: the teams the machine is shared with (uuid[] on
                // the wire, stored as JSON text).
                t.column("shared_team_ids", .text)
                t.column("update_requested_at", .text)
                t.column("created_at", .text)
                t.column("updated_at", .text)
            }
            try db.create(table: "device_worktrees", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                // The devices ROW id (uuid), never the steer device-id string.
                t.column("device_row_id", .text).notNull().indexed()
                t.column("repo_full_name", .text).notNull()
                t.column("branch", .text).notNull()
                t.column("issue_identifier", .text)
                t.column("agents", .text)
                t.column("dirty", .text)
                t.column("busy", .boolean).notNull().defaults(to: false)
                t.column("reported_at", .text)
                t.column("created_at", .text)
                t.column("updated_at", .text)
            }
        }

        // v17 (EXP-545 batch↔PR linkage): `coding_sessions.branch` rides
        // along on the coding-sessions shape — the head branch the server's
        // pr_open batch flip stamps so a batch row's Merge shortcut targets
        // its OWN PR (not "the team's sole open batch PR", which could be a
        // teammate's once the session's own PR closed unmerged). Additive
        // ALTER for stores created before the column existed; guarded on
        // column presence so fresh installs (which get it from the v1 create
        // above) converge on the same schema.
        migrator.registerMigration("v17_coding_session_branch") { db in
            // Table-existence guard (old v3-v6 precedent): migration-fixture
            // DBs that carry only the minimal schema don't have the table.
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("branch") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "branch", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the new
            // column (the v4 needs_input precedent). NOTE: the shape key is
            // 'coding-sessions' WITH A DASH (the proxy route name), not the
            // SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v18 (EXP-530 action automations): `actions.trigger` (jsonb stored
        // as stringified JSON — the schedule/event automation config) and
        // `coding_sessions.started_reason` (non-null on automation-started
        // runs) ride along on their shapes. Additive ALTERs — fresh installs
        // get the columns HERE too (the v9/v1 creates predate them); guarded
        // on table + column presence so migration-fixture DBs converge.
        migrator.registerMigration("v18_action_automations") { db in
            if try db.tableExists("actions") {
                let existing = Set(try db.columns(in: "actions").map(\.name))
                if !existing.contains("trigger") {
                    try db.alter(table: "actions") { t in
                        t.add(column: "trigger", .text)
                    }
                }
            }
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                if !existing.contains("started_reason") {
                    try db.alter(table: "coding_sessions") { t in
                        t.add(column: "started_reason", .text)
                    }
                }
            }
            // Force re-snapshots so already-synced rows pick up the new
            // columns (the v17 precedent). NOTE: the coding-sessions shape
            // key has A DASH (the proxy route name), not the table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'actions'
                    """)
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v19 (EXP-549/EXP-550 session host device): `coding_sessions.device_id`
        // rides along on the coding-sessions shape — the host machine's steer
        // deviceId, which joins a session to its LIVE `devices` row so the
        // Agents list shows the RENAMED label (not the start-time hostname
        // snapshot) and a session whose machine stopped heartbeating reads
        // "paused · offline" instead of a live dot. Additive ALTER for stores
        // created before the column existed; guarded on table + column
        // presence so fresh installs (which get it from the v1 create above)
        // and migration-fixture DBs converge on the same schema.
        migrator.registerMigration("v19_coding_session_device_id") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("device_id") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "device_id", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the new
            // column (the v17/v18 precedent). NOTE: the shape key is
            // 'coding-sessions' WITH A DASH (the proxy route name), not the
            // SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v20 (EXP-583 automations): automations became their own entity — a
        // new team-scoped table for the 19th Electric shape, plus
        // `coding_sessions.automation_id` (which automation fired the run)
        // riding along on the coding-sessions shape. The server dropped
        // `actions.trigger`; the local column from v18 stays (a table rebuild
        // for a column nobody reads is not worth it) and simply decodes nil
        // forever. A brand-new shape has no offset row and snapshots from
        // scratch, so only the coding-sessions offset needs the reset.
        migrator.registerMigration("v20_automations") { db in
            try db.create(table: "automations", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                t.column("action_id", .text).notNull().indexed()
                // The steer device id (text), not the devices ROW id.
                t.column("device_id", .text).notNull()
                t.column("enabled", .boolean).notNull().defaults(to: true)
                // The when-part jsonb, stored as stringified JSON.
                t.column("trigger", .text)
                // Null = the device's launch defaults.
                t.column("agent", .text)
                t.column("model", .text)
                t.column("effort", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                if !existing.contains("automation_id") {
                    try db.alter(table: "coding_sessions") { t in
                        t.add(column: "automation_id", .text)
                    }
                }
            }
            // Force a re-snapshot so already-synced rows pick up the new
            // column (the v17/v18/v19 precedent). NOTE: the shape key is
            // 'coding-sessions' WITH A DASH (the proxy route name), not the
            // SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v21 (EXP-622 default device): `devices.is_default` — the owner's
        // default machine, which every device picker prefills. Rides the
        // existing devices shape, so the offset reset re-snapshots the rows
        // already stored without it (the v19/v20 precedent).
        migrator.registerMigration("v21_device_is_default") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            if !existing.contains("is_default") {
                try db.alter(table: "devices") { t in
                    t.add(column: "is_default", .boolean).notNull().defaults(to: false)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v22 (EXP-637 agent run close-outs): three columns ride along on the
        // coding-sessions shape — `summary`, written by the agent's own
        // `exponential_sessions_end` call, `ended_by` (which path ended the
        // run) and `resumed_from_id` (the ended run a resume continues).
        // EXP-686 removed the fourth (`outcome`) from the list rather than
        // adding a column v24 immediately drops again — stores that already
        // ran v22 keep it until v24.
        // Additive ALTERs guarded on column presence so fresh installs (which
        // get them from the v1 create above) and migration-fixture DBs converge
        // on the same schema, then the offset reset so already-synced rows
        // re-arrive carrying them (the v17/v18/v19/v20 precedent).
        migrator.registerMigration("v22_coding_session_outcome") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            for column in ["summary", "ended_by", "resumed_from_id"]
            where !existing.contains(column) {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: column, .text)
                }
            }
            // NOTE: the shape key is 'coding-sessions' WITH A DASH (the proxy
            // route name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v23 (EXP-484 agent auth status + usage): the machine's per-agent
        // account/usage report rides the devices shape
        // (`agent_accounts`/`agent_usage` jsonb + `agent_usage_at`), and the
        // agent a run was launched with rides the coding-sessions shape
        // (`coding_sessions.agent`). Guarded additive ALTERs so fresh installs
        // (which get the columns from the v1 create above) and older stores
        // converge, then BOTH shape offsets reset so the rows already synced
        // re-arrive carrying them (the v17/v18/v19/v20/v21/v22 precedent).
        migrator.registerMigration("v23_agent_status") { db in
            if try db.tableExists("devices") {
                let existing = Set(try db.columns(in: "devices").map(\.name))
                for column in ["agent_accounts", "agent_usage", "agent_usage_at"]
                where !existing.contains(column) {
                    try db.alter(table: "devices") { t in
                        t.add(column: column, .text)
                    }
                }
            }
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                if !existing.contains("agent") {
                    try db.alter(table: "coding_sessions") { t in
                        t.add(column: "agent", .text)
                    }
                }
            }
            // Two shapes rotate here. NOTE: the coding-sessions shape key has
            // A DASH (the proxy route name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" IN ('devices', 'coding-sessions')
                    """)
            }
        }

        // v24 (EXP-686): the self-reported run `outcome` is gone from the
        // server, the shape allowlist and every client. Drop the local column
        // so an old store converges on the same schema a fresh install gets
        // from the v1 create above. Guarded on presence (a v1 install made
        // after EXP-686 never had it). No offset reset: nothing new arrives,
        // the wire simply stops carrying a key the decoder no longer reads.
        migrator.registerMigration("v24_drop_coding_session_outcome") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            guard existing.contains("outcome") else { return }
            try db.alter(table: "coding_sessions") { t in
                t.drop(column: "outcome")
            }
        }

        // v25 (EXP-712): a board carries its OWN branch — the branch its
        // coding sessions start from and its PRs target (NULL = follow the
        // repo). Guarded additive ALTER so fresh installs (which get the
        // column from the v1 create above) and older stores converge, then the
        // boards shape offset resets so the rows already synced re-arrive
        // carrying it (the v17…v23 precedent).
        migrator.registerMigration("v25_board_default_branch") { db in
            guard try db.tableExists("boards") else { return }
            let existing = Set(try db.columns(in: "boards").map(\.name))
            if !existing.contains("default_branch") {
                try db.alter(table: "boards") { t in
                    t.add(column: "default_branch", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'boards'
                    """)
            }
        }

        // v26 (EXP-734): a run parks its OWN pull request — `pr_url`,
        // `pr_number`, `pr_state` ride the coding-sessions shape, populated
        // only for runs whose PR links no issue (action + chat runs that
        // opened one through `exponential_pr_open({repositoryId, head})`).
        // Guarded additive ALTERs so an older store converges on the schema a
        // fresh install gets from the v1 create above, then the
        // coding-sessions offset resets so already-synced rows re-arrive
        // carrying the columns (the v17 precedent; the shape key is
        // 'coding-sessions' WITH A DASH — the proxy route name).
        migrator.registerMigration("v26_coding_session_pr") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("pr_url") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "pr_url", .text)
                }
            }
            if !existing.contains("pr_number") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "pr_number", .integer)
                }
            }
            if !existing.contains("pr_state") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "pr_state", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v27 (EXP-736 issue relations): typed links between two issues
        // (blocks / parent / duplicate / related) arrive as the 20th shape.
        // A brand-new table for a brand-new shape — it has no
        // `electric_offsets` row yet, so it snapshots from scratch on its own
        // and NOTHING resets here (the v20 `automations` precedent).
        migrator.registerMigration("v27_issue_relations") { db in
            try db.create(table: "issue_relations", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                // The FORWARD side of the canonical direction; the row is
                // read from either side, hence both indexes.
                t.column("issue_id", .text).notNull().indexed()
                t.column("related_issue_id", .text).notNull().indexed()
                t.column("type", .text).notNull()
                t.column("source", .text).notNull()
                t.column("team_id", .text).notNull().indexed()
                // The SOURCE issue's board — nullable, mirroring the server.
                t.column("board_id", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
        }

        // v28 (EXP-741 nested comments): comments.parent_id (the top-level
        // comment a reply hangs off) + comments.source (user | mcp, the "via
        // MCP" caption). Guarded additive ALTERs so an older store converges
        // on the schema a fresh install gets from the v1 create above, then
        // the comments offset resets so already-synced rows re-arrive
        // carrying the columns (the v26 precedent).
        migrator.registerMigration("v28_comment_threads") { db in
            guard try db.tableExists("comments") else { return }
            let existing = Set(try db.columns(in: "comments").map(\.name))
            if !existing.contains("parent_id") {
                try db.alter(table: "comments") { t in
                    t.add(column: "parent_id", .text).indexed()
                }
            }
            if !existing.contains("source") {
                try db.alter(table: "comments") { t in
                    t.add(column: "source", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'comments'
                    """)
            }
        }

        // v29 (EXP-749): a device reports WHICH of its runnable agents its ACP
        // engine can drive — the rest cannot start there (EXP-773). Guarded
        // additive ALTER so an older store converges on the schema a fresh
        // install gets from the v1 create above, then the devices offset
        // resets so the rows already synced re-arrive carrying it (the
        // v23_agent_status precedent).
        migrator.registerMigration("v29_device_acp_agents") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            if !existing.contains("acp_agents") {
                try db.alter(table: "devices") { t in
                    t.add(column: "acp_agents", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // EXP-804: the agent's usage wall as coding_sessions row state.
        migrator.registerMigration("v30_coding_session_blocked") { db in
            // Table-existence guard (the v4 precedent): migration-fixture DBs
            // carry only the minimal schema and have no coding_sessions.
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("blocked") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "blocked", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            // The shape key is 'coding-sessions' WITH A DASH (the proxy route
            // name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v31 (EXP-818 session tree): `parent_session_id` rides along on the
        // coding-sessions shape — the run that spawned this one through
        // `exponential_sessions_start`, so the session lists can nest a child
        // under its parent. Same additive-ALTER-then-refetch shape as v30.
        migrator.registerMigration("v31_coding_session_parent") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("parent_session_id") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "parent_session_id", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v32 (EXP-825 composer hint): `actions.prompt_placeholder` — what the
        // requester should type beside the action, shown as the composer's
        // field placeholder while it is picked. Additive column on the
        // actions shape (v10's shape), plus a re-snapshot so already-synced
        // rows pick it up (the v30 pattern; the shape key is `actions`).
        migrator.registerMigration("v32_action_prompt_placeholder") { db in
            guard try db.tableExists("actions") else { return }
            let existing = Set(try db.columns(in: "actions").map(\.name))
            if !existing.contains("prompt_placeholder") {
                try db.alter(table: "actions") { t in
                    t.add(column: "prompt_placeholder", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'actions'
                    """)
            }
        }

        // v33: a per-user table (retired in v113). A brand-new shape has no
        // offset row, so no reset (the v20 precedent).
        migrator.registerMigration("v33_pins") { db in
            try db.create(table: "pins", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("user_id", .text).notNull()
                t.column("team_id", .text).notNull()
                t.column("kind", .text).notNull()
                // Exactly one of the three is set.
                t.column("issue_id", .text)
                t.column("session_id", .text)
                t.column("action_id", .text)
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            try db.create(
                index: "pins_user_team_idx", on: "pins", columns: ["user_id", "team_id"],
                ifNotExists: true
            )
        }

        // v34 (FEED-33): a server can be shared with SEVERAL teams —
        // `shared_team_ids` (uuid[] on the wire, stored as JSON text) replaces
        // `shared_team_id`, which stays declared but unread (dropping a SQLite
        // column is not worth it). Same additive-ALTER-then-refetch shape as
        // v29; the shape key is `devices`.
        migrator.registerMigration("v34_device_shared_team_ids") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            if !existing.contains("shared_team_ids") {
                try db.alter(table: "devices") { t in
                    t.add(column: "shared_team_ids", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v35 (EXP-824 inline video): `attachments.duration_ms` +
        // `attachments.poster_storage_key` ride the attachments shape — the
        // probed media length for the duration chip and the "a poster frame
        // exists" signal behind `?poster=1`. Guarded additive ALTERs so an
        // older store converges on the v1 create above, then the attachments
        // offset resets so already-synced rows re-arrive carrying both (the
        // v29/v30 precedent; the shape key is `attachments`).
        migrator.registerMigration("v35_attachment_video_metadata") { db in
            guard try db.tableExists("attachments") else { return }
            let existing = Set(try db.columns(in: "attachments").map(\.name))
            if !existing.contains("duration_ms") {
                try db.alter(table: "attachments") { t in
                    t.add(column: "duration_ms", .integer)
                }
            }
            if !existing.contains("poster_storage_key") {
                try db.alter(table: "attachments") { t in
                    t.add(column: "poster_storage_key", .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'attachments'
                    """)
            }
        }

        // v36 (EXP-848 turn state): `coding_sessions.agent_busy` rides along on
        // the coding-sessions shape — the device-written "a turn is open" flag
        // the session lists pulse on. Same additive-ALTER-then-refetch shape as
        // v30/v31; declared `.boolean` so the partial-update wire-bool mapping
        // engages (the v4 `needs_input` precedent).
        migrator.registerMigration("v36_coding_session_agent_busy") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("agent_busy") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "agent_busy", .boolean).notNull().defaults(to: false)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            // The shape key is 'coding-sessions' WITH A DASH (the proxy route
            // name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v37 (EXP-850 §8): `coding_sessions.agent_caption` rides along on the
        // coding-sessions shape — the device-written second line of every
        // session row. Same additive-ALTER-then-refetch shape as v36.
        migrator.registerMigration("v37_coding_session_agent_caption") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("agent_caption") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "agent_caption", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            // The shape key is 'coding-sessions' WITH A DASH (the proxy route
            // name), not the SQLite table name.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v38 (EXP-864): coding_sessions.summary is GONE — the agent's
        // close-out is reported to the run that started it (EXP-862), never
        // stored, and the server column was dropped. Guarded drop, like v24.
        migrator.registerMigration("v38_drop_coding_session_summary") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            guard existing.contains("summary") else { return }
            try db.alter(table: "coding_sessions") { t in
                t.drop(column: "summary")
            }
        }

        // v39 (EXP-878): issue drafts — a composed-but-unfiled issue, per USER
        // (the 22nd shape, static `user_id = me`). A brand-new
        // table, so no shape offset is reset. `label_ids` holds the Postgres
        // uuid[] the same way `devices.shared_team_ids` does (the wire literal
        // on a partial, GRDB's JSON on a full row) — both parse back.
        migrator.registerMigration("v39_issue_drafts") { db in
            try db.create(table: "issue_drafts", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("user_id", .text).notNull()
                t.column("team_id", .text).notNull()
                t.column("board_id", .text).notNull()
                t.column("title", .text).notNull().defaults(to: "")
                t.column("description", .text)
                // NULL = the team's Backlog builtin.
                t.column("status_id", .text)
                t.column("priority", .text).notNull().defaults(to: "none")
                t.column("assignee_id", .text)
                t.column("label_ids", .text)
                t.column("due_date", .text)
                t.column("created_at", .text).notNull().defaults(to: "")
                t.column("updated_at", .text).notNull().defaults(to: "")
            }
            try db.create(
                index: "issue_drafts_user_idx", on: "issue_drafts", columns: ["user_id"],
                ifNotExists: true
            )
            try db.create(
                index: "issue_drafts_team_idx", on: "issue_drafts", columns: ["team_id"],
                ifNotExists: true
            )
            try db.create(
                index: "issue_drafts_board_idx", on: "issue_drafts", columns: ["board_id"],
                ifNotExists: true
            )
        }

        // v40 (EXP-897): the PR STACK edge — `issues.pr_base_branch`, the
        // branch an issue's pull request is based on. Synced (it joined the
        // issues shape's columns allowlist), so an older store gains it via a
        // guarded additive ALTER and the issues offset resets, so already-synced
        // rows re-arrive carrying it (the v25/v26 pattern; the shape key is
        // 'issues', the proxy route name).
        //
        // The reset rides the ALTER rather than running unconditionally: the
        // ONLY store that can already have the column is one whose v1 create
        // declared it, i.e. a fresh install with nothing synced yet, and
        // re-snapshotting every issue for it would be pure cost. The desktop's
        // `heal_missing_columns` refetches on the same condition.
        migrator.registerMigration("v40_issue_pr_base_branch") { db in
            guard try db.tableExists("issues") else { return }
            let existing = Set(try db.columns(in: "issues").map(\.name))
            guard !existing.contains("pr_base_branch") else { return }
            try db.alter(table: "issues") { t in
                t.add(column: "pr_base_branch", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'issues'
                    """)
            }
        }

        // v41 (EXP-879 session results): `coding_sessions.results` rides along
        // on the coding-sessions shape — the screenshots the agent published
        // with `exponential_sessions_results`, the Results face's whole input.
        // Same additive-ALTER-then-refetch shape as v30's `blocked` (the shape
        // key is 'coding-sessions' WITH A DASH — the proxy route name, not the
        // SQLite table name).
        migrator.registerMigration("v41_coding_session_results") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("results") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "results", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v42 (EXP-876 batch run names): `coding_sessions.batch_issue_ids`
        // rides the coding-sessions shape — the issues a batch run covers,
        // and the only thing that tells two batch rows apart. Same
        // additive-ALTER-then-refetch shape as v41's `results` (shape key
        // 'coding-sessions' WITH A DASH — the proxy route name).
        migrator.registerMigration("v42_coding_session_batch_issue_ids") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("batch_issue_ids") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "batch_issue_ids", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v43 (EXP-909 the run's account): `coding_sessions.agent_account`
        // rides the coding-sessions shape — which agent login a run spends,
        // the header account of the usage overlay. Same
        // additive-ALTER-then-refetch shape as v41's `results` (shape key
        // 'coding-sessions' WITH A DASH — the proxy route name).
        migrator.registerMigration("v43_coding_session_agent_account") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("agent_account") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "agent_account", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v44 (EXP-905): `coding_sessions.agent_title` rides the coding-sessions
        // shape — the title the agent CLI auto-names a run with, a chat run's
        // subject. Same additive-ALTER-then-refetch shape as v37's
        // `agent_caption` (shape key 'coding-sessions' WITH A DASH).
        migrator.registerMigration("v44_coding_session_agent_title") { db in
            guard try db.tableExists("coding_sessions") else { return }
            let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
            if !existing.contains("agent_title") {
                try db.alter(table: "coding_sessions") { t in
                    t.add(column: "agent_title", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v45 (EXP-924): `devices.icon` rides the devices shape — the
        // owner-picked display glyph from the DEVICE icon set (contract
        // `deviceIcon`), NULL meaning the kind default every client derives.
        // Same guarded additive ALTER + offset reset as v21's `is_default`
        // (shape key `devices`).
        migrator.registerMigration("v45_device_icon") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            if !existing.contains("icon") {
                try db.alter(table: "devices") { t in
                    t.add(column: "icon", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v46 (EXP-980): `notifications.session_id` rides the notifications
        // shape — the run a `session_blocked` row is about, which is what its
        // inbox row taps into. NULL on every other type (and on a row whose
        // run has been pruned). Same guarded additive ALTER + offset reset as
        // v2's `team_id` on the very same shape.
        migrator.registerMigration("v46_notification_session_id") { db in
            guard try db.tableExists("notifications") else { return }
            let existing = Set(try db.columns(in: "notifications").map(\.name))
            if !existing.contains("session_id") {
                try db.alter(table: "notifications") { t in
                    t.add(column: "session_id", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'notifications'
                    """)
            }
        }

        // v47 (EXP-981 workflows): two brand-new team-scoped tables for the
        // 23rd and 24th Electric shapes — a `workflows` row (its plan's shape
        // and how it runs) and its `workflow_nodes` (the server-computed
        // `wave`/`lane` layout included). The `blocks` relations among the
        // covered issues ARE the edges and are never copied here. Brand-new
        // shapes have no offset row and snapshot from scratch, so — unlike an
        // added column — nothing resets here (the v20 `automations` precedent).
        migrator.registerMigration("v47_workflows") { db in
            try db.create(table: "workflows", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull().indexed()
                // SET NULL server-side once the repository is unlinked.
                t.column("repository_id", .text)
                t.column("name", .text).notNull().defaults(to: "")
                t.column("status", .text).notNull().defaults(to: "draft")
                // The steer device id (text), not the devices ROW id.
                t.column("device_id", .text)
                // The launch jsonb, stored as stringified JSON.
                t.column("launch", .text)
                t.column("integration_branch", .text).notNull().defaults(to: "")
                t.column("final_pr_url", .text)
                t.column("final_pr_number", .integer)
                t.column("final_pr_state", .text)
                t.column("decisions", .text).notNull().defaults(to: "")
                // The plan-shape jsonb, stored as stringified JSON.
                t.column("metrics", .text)
                t.column("started_at", .text)
                t.column("ended_at", .text)
                t.column("created_at", .text).notNull().defaults(to: "")
                t.column("updated_at", .text).notNull().defaults(to: "")
            }
            try db.create(table: "workflow_nodes", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("workflow_id", .text).notNull().indexed()
                t.column("team_id", .text).notNull().indexed()
                t.column("issue_id", .text).notNull().indexed()
                // jsonb string[] of a compound node's sub-issues.
                t.column("member_issue_ids", .text)
                t.column("kind", .text).notNull().defaults(to: "leaf")
                t.column("state", .text).notNull().defaults(to: "blocked")
                t.column("risk", .text).notNull().defaults(to: "medium")
                // The server-computed layout: column = wave, row = lane.
                t.column("wave", .integer).notNull().defaults(to: 0)
                t.column("lane", .integer).notNull().defaults(to: 0)
                t.column("on_cycle", .boolean).notNull().defaults(to: false)
                t.column("session_id", .text)
                t.column("attempt", .integer).notNull().defaults(to: 0)
                t.column("base_branch", .text)
                // text[] of the globs the node expects to change.
                t.column("touches", .text)
                t.column("created_at", .text).notNull().defaults(to: "")
                t.column("updated_at", .text).notNull().defaults(to: "")
            }
        }

        // v48 (EXP-982): `workflow_nodes.approved_at` + `.note` ride the
        // workflow-nodes shape — when a member cleared the node's PR for the
        // merge train, and why the node is `failed` / `waiting`. Same guarded
        // additive ALTERs + offset reset as v46's `session_id` (shape key
        // `workflow-nodes`).
        migrator.registerMigration("v48_workflow_node_approval") { db in
            guard try db.tableExists("workflow_nodes") else { return }
            let existing = Set(try db.columns(in: "workflow_nodes").map(\.name))
            if !existing.contains("approved_at") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "approved_at", .text)
                }
            }
            if !existing.contains("note") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "note", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the columns.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'workflow-nodes'
                    """)
            }
        }

        // v49 (EXP-983 speculative starts): `workflow_nodes.checkpoint_at` +
        // `.after_node_ids` ride the same shape — when the node announced its
        // contract (what a `contract` start waits for) and the serialization
        // edges the engine wrote after two siblings' work collided. Same
        // guarded additive ALTERs + offset reset as v48.
        migrator.registerMigration("v49_workflow_node_checkpoint") { db in
            guard try db.tableExists("workflow_nodes") else { return }
            let existing = Set(try db.columns(in: "workflow_nodes").map(\.name))
            if !existing.contains("checkpoint_at") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "checkpoint_at", .text)
                }
            }
            // jsonb string[] of NODE ids, stored as text like member_issue_ids.
            if !existing.contains("after_node_ids") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "after_node_ids", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the columns.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'workflow-nodes'
                    """)
            }
        }

        // v50 (EXP-984 agent review gate): `workflow_nodes.review_round` +
        // `.review` ride the same shape — how many review rounds the node has
        // been through and the latest submitted verdict (a jsonb payload stored
        // as text). Same guarded additive ALTERs + offset reset
        // as v49.
        migrator.registerMigration("v50_workflow_node_review") { db in
            guard try db.tableExists("workflow_nodes") else { return }
            let existing = Set(try db.columns(in: "workflow_nodes").map(\.name))
            // A counter, like `attempt`: NOT NULL with a 0 default, so a row
            // synced before the reviewer ever ran still reads as round 0.
            if !existing.contains("review_round") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "review_round", .integer).notNull().defaults(to: 0)
                }
            }
            if !existing.contains("review") {
                try db.alter(table: "workflow_nodes") { t in
                    t.add(column: "review", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the columns.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'workflow-nodes'
                    """)
            }
        }

        // v51 (EXP-995): automations.account — the agent profile id the run
        // spends on the bound device (the automation editor picks an ACCOUNT
        // now, the agent riding the pick). Nullable, new on the automations
        // shape allowlist. Same guarded additive ALTER + offset reset as v50.
        migrator.registerMigration("v51_automation_account") { db in
            guard try db.tableExists("automations") else { return }
            let existing = Set(try db.columns(in: "automations").map(\.name))
            if !existing.contains("account") {
                try db.alter(table: "automations") { t in
                    t.add(column: "account", .text)
                }
            }
            // Force a re-snapshot so already-synced rows pick up the column.
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'automations'
                    """)
            }
        }

        // v52 (EXP-630 estimates): `issues.estimate` (story points) and
        // `teams.estimation_type` (the scale rendering them) both joined their
        // shapes' column allowlists. Guarded additive ALTERs on both tables,
        // each resetting ITS shape's offset only when it actually added the
        // column (the v40 pattern: a fresh v1 store already declares both).
        migrator.registerMigration("v52_issue_estimate") { db in
            let hasOffsets = try db.tableExists("electric_offsets")
            if try db.tableExists("issues") {
                let existing = Set(try db.columns(in: "issues").map(\.name))
                if !existing.contains("estimate") {
                    try db.alter(table: "issues") { t in
                        t.add(column: "estimate", .integer)
                    }
                    if hasOffsets {
                        try db.execute(sql: """
                            UPDATE "electric_offsets"
                            SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                            WHERE "shape" = 'issues'
                            """)
                    }
                }
            }
            if try db.tableExists("teams") {
                let existing = Set(try db.columns(in: "teams").map(\.name))
                if !existing.contains("estimation_type") {
                    try db.alter(table: "teams") { t in
                        t.add(column: "estimation_type", .text)
                    }
                    if hasOffsets {
                        try db.execute(sql: """
                            UPDATE "electric_offsets"
                            SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                            WHERE "shape" = 'teams'
                            """)
                    }
                }
            }
        }

        // v53 (EXP-630 placeholder members): `team_invites.placeholder_user_id`
        // rides along on the team-invites shape — the credential-less roster
        // row an emailed invite created, so the member list can badge it
        // "Invited" / "Invite expired" until it is claimed. Additive ALTER for
        // stores created before the column existed; guarded on column presence
        // so fresh installs (which get it from the v1 create above) converge on
        // the same schema, and the team-invites offset resets so already-synced
        // rows re-snapshot carrying it (shape key 'team-invites' WITH A DASH).
        migrator.registerMigration("v53_invite_placeholder") { db in
            guard try db.tableExists("team_invites") else { return }
            let existing = Set(try db.columns(in: "team_invites").map(\.name))
            guard !existing.contains("placeholder_user_id") else { return }
            try db.alter(table: "team_invites") { t in
                t.add(column: "placeholder_user_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'team-invites'
                    """)
            }
        }

        // v54 (EXP-1076 "Not invited"): `team_invites.sent_at` rides along on
        // the team-invites shape — NULL marks a roster row nobody was ever
        // invited (the Linear import's placeholder members), which the member
        // list must badge "Not invited" rather than "Invite expired". Same
        // shape as v53: guarded additive ALTER, then the team-invites offset
        // resets so already-synced rows re-snapshot carrying the column
        // (shape key 'team-invites' WITH A DASH).
        migrator.registerMigration("v54_invite_sent_at") { db in
            guard try db.tableExists("team_invites") else { return }
            let existing = Set(try db.columns(in: "team_invites").map(\.name))
            guard !existing.contains("sent_at") else { return }
            try db.alter(table: "team_invites") { t in
                t.add(column: "sent_at", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'team-invites'
                    """)
            }
        }

        // v55 (EXP-1082 workflow contract): `coding_sessions` gains the run's
        // workflow membership (`workflow_id`/`workflow_node_id`/
        // `workflow_role`) and its open `pending_question` (jsonb), and the
        // brand-new `workflow_events` table backs the 25th shape. Guarded
        // additive ALTERs, then the coding-sessions offset resets so
        // already-synced rows re-snapshot carrying the columns (shape key
        // 'coding-sessions' WITH A DASH). The new table has no offset row and
        // snapshots from scratch.
        migrator.registerMigration("v55_workflow_session_membership_events") { db in
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                for column in ["workflow_id", "workflow_node_id", "workflow_role", "pending_question"]
                where !existing.contains(column) {
                    try db.alter(table: "coding_sessions") { t in
                        t.add(column: column, .text)
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = 'coding-sessions'
                        """)
                }
            }
            try Self.createWorkflowEventsTable(db)
        }

        // v56 (EXP-1066/EXP-1090): the workflows shape no longer carries
        // `start_on` (every node starts on its blocker's PR). Drop the dead
        // column from the cache (the v5/v7 precedent); guarded on presence so
        // fresh installs (which never create it in v47 any more) and re-runs
        // are no-ops. Rows keep their cursor: nothing else changed.
        migrator.registerMigration("v56_workflow_start_on_dropped") { db in
            guard try db.tableExists("workflows") else { return }
            let existing = Set(try db.columns(in: "workflows").map(\.name))
            if existing.contains("start_on") {
                try db.alter(table: "workflows") { t in
                    t.drop(column: "start_on")
                }
            }
        }

        // v57 (EXP-1105 yolo mode): `teams.yolo_mode` joined the teams
        // shape's column allowlist. Guarded additive ALTER (a fresh v1 store
        // already declares it), resetting the teams offset only when it
        // actually added the column so the next sync refetches the flag.
        migrator.registerMigration("v57_team_yolo_mode") { db in
            guard try db.tableExists("teams") else { return }
            let existing = Set(try db.columns(in: "teams").map(\.name))
            guard !existing.contains("yolo_mode") else { return }
            try db.alter(table: "teams") { t in
                t.add(column: "yolo_mode", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'teams'
                    """)
            }
        }

        // v58 (compat cleanup r29): the server dropped `workflows.gate`
        // (migration 0149) and no entity reads it, so the cache drops the
        // column too (the v56 precedent); guarded on presence so fresh
        // installs (which no longer create it) and re-runs are no-ops.
        migrator.registerMigration("v58_workflows_gate_dropped") { db in
            guard try db.tableExists("workflows") else { return }
            let existing = Set(try db.columns(in: "workflows").map(\.name))
            if existing.contains("gate") {
                try db.alter(table: "workflows") { t in
                    t.drop(column: "gate")
                }
            }
        }

        // v59 (SLOP-2 action triggers): an action carries its own triggers
        // now — `actions.triggers` (a jsonb array, stored as stringified
        // JSON) joined the actions shape, and the `automations` shape is no
        // longer synced, so its local table goes (the server keeps one only
        // as a legacy mirror for old clients). The `actions.trigger` column,
        // dead since v20, goes with it. Guarded so fresh installs and re-runs
        // converge; the actions offset resets so already-synced rows re-arrive
        // with the column, and the retired shape's cursor is dropped.
        // `coding_sessions.automation_id` stays: it names the TRIGGER that
        // fired the run.
        migrator.registerMigration("v59_action_triggers") { db in
            if try db.tableExists("actions") {
                let existing = Set(try db.columns(in: "actions").map(\.name))
                if !existing.contains("triggers") {
                    try db.alter(table: "actions") { t in
                        t.add(column: "triggers", .text).notNull().defaults(to: "[]")
                    }
                }
                if existing.contains("trigger") {
                    try db.alter(table: "actions") { t in
                        t.drop(column: "trigger")
                    }
                }
            }
            if try db.tableExists("automations") {
                try db.drop(table: "automations")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    DELETE FROM "electric_offsets" WHERE "shape" = 'automations'
                    """)
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'actions'
                    """)
            }
        }

        // v60 (SLOP-3): workflows and stacked starts are gone. The app syncs
        // 21 shapes: the `workflows`, `workflow-nodes` and `workflow-events`
        // tables and their cursors go, as do the run's workflow membership
        // columns (`coding_sessions.workflow_id`/`workflow_node_id`/
        // `workflow_role`; `pending_question` stays). `issues.pr_base_branch`
        // STAYS: the related-work badge reads the stack edge. No index covers a dropped column, and
        // SQLite >= 3.35 (iOS 15+) drops columns in place, so every surviving
        // row and offset keeps its cursor. Guarded so fresh installs and
        // re-runs converge.
        migrator.registerMigration("v60_drop_workflows_and_stacks") { db in
            for table in ["workflow_events", "workflow_nodes", "workflows"] {
                try db.execute(sql: "DROP TABLE IF EXISTS \"\(table)\"")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    DELETE FROM "electric_offsets"
                    WHERE "shape" IN ('workflows', 'workflow-nodes', 'workflow-events')
                    """)
            }
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                for column in ["workflow_id", "workflow_node_id", "workflow_role"]
                where existing.contains(column) {
                    try db.alter(table: "coding_sessions") { t in
                        t.drop(column: column)
                    }
                }
            }
        }

        // v61 (SLOP-4 one path): a widget submission IS an issue and the
        // conversation with its reporter is COMMENTS. `comments.author_id`
        // went nullable server-side (a reporter's reply has no member) and
        // `comments.audience` (team | reporter) joined the comments shape;
        // SQLite can't relax a NOT NULL via ALTER, so an older store rebuilds
        // the table (the v6/v15 precedent) and resets the comments offset so
        // every synced row re-arrives carrying `audience`. The team's
        // helpdesk (gone, SLOP-4) flag left the teams shape, so the local
        // column goes (the v7 precedent). Guarded so fresh installs
        // (the v1 create above) and re-runs converge.
        migrator.registerMigration("v61_one_path") { db in
            if try db.tableExists("comments") {
                let cols = try db.columns(in: "comments")
                let authorNotNull = cols.first { $0.name == "author_id" }?.isNotNull ?? false
                let hasAudience = cols.contains { $0.name == "audience" }
                if authorNotNull || !hasAudience {
                    try db.create(table: "comments_new") { t in
                        t.primaryKey("id", .text)
                        t.column("issue_id", .text).notNull().indexed()
                        t.column("team_id", .text).notNull().indexed()
                        t.column("author_id", .text)
                        t.column("body", .text)
                        t.column("kind", .text).notNull().defaults(to: "regular")
                        t.column("edited_at", .text)
                        t.column("created_at", .text).notNull()
                        t.column("updated_at", .text).notNull()
                        t.column("parent_id", .text).indexed()
                        t.column("source", .text)
                        t.column("audience", .text).notNull().defaults(to: "team")
                    }
                    // Copy the shared columns (audience is new → the default).
                    try db.execute(sql: """
                        INSERT INTO "comments_new" (
                            "id", "issue_id", "team_id", "author_id", "body", "kind",
                            "edited_at", "created_at", "updated_at", "parent_id", "source"
                        )
                        SELECT
                            "id", "issue_id", "team_id", "author_id", "body", "kind",
                            "edited_at", "created_at", "updated_at", "parent_id", "source"
                        FROM "comments"
                        """)
                    try db.drop(table: "comments")
                    try db.rename(table: "comments_new", to: "comments")
                    if try db.tableExists("electric_offsets") {
                        try db.execute(sql: """
                            UPDATE "electric_offsets"
                            SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                            WHERE "shape" = 'comments'
                            """)
                    }
                }
            }
            if try db.tableExists("teams") {
                let existing = Set(try db.columns(in: "teams").map(\.name))
                if existing.contains("helpdesk_enabled") {
                    try db.alter(table: "teams") { t in
                        t.drop(column: "helpdesk_enabled")
                    }
                }
            }
        }

        // v62 (EXP-1196): `devices.doctor` rides the devices shape — the
        // machine's readiness report (jsonb, stored as stringified JSON),
        // NULL on a build that reports none. Same guarded additive ALTER +
        // offset reset as v45's `icon` (shape key `devices`).
        migrator.registerMigration("v62_device_doctor") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            guard !existing.contains("doctor") else { return }
            try db.alter(table: "devices") { t in
                t.add(column: "doctor", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v63 (EXP-1231 draft concurrency): `issues.draft_id`, the draft an
        // issue was created from. Synced (it joined the issues shape's columns
        // allowlist) so every open draft page can see its draft was created
        // elsewhere and replace itself with that issue. The v40 pattern: a
        // guarded additive ALTER, and the issues offset resets only when the
        // column was added (a fresh v1 store already declares it and has
        // nothing synced), so already-synced rows re-arrive carrying it.
        migrator.registerMigration("v63_issue_draft_id") { db in
            guard try db.tableExists("issues") else { return }
            let existing = Set(try db.columns(in: "issues").map(\.name))
            guard !existing.contains("draft_id") else { return }
            try db.alter(table: "issues") { t in
                t.add(column: "draft_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'issues'
                    """)
            }
        }

        // v64 (EXP-1247 draft files): `attachments.as_file`, set by the FILE
        // buttons so an image picked there lists under Files and never
        // inlines. The v63 pattern: a guarded additive ALTER, and the
        // attachments offset resets only when the column was added, so
        // already-synced rows re-arrive carrying it.
        migrator.registerMigration("v64_attachment_as_file") { db in
            guard try db.tableExists("attachments") else { return }
            let existing = Set(try db.columns(in: "attachments").map(\.name))
            guard !existing.contains("as_file") else { return }
            try db.alter(table: "attachments") { t in
                t.add(column: "as_file", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'attachments'
                    """)
            }
        }

        // v65 (SLOP-17 automations → triggers): the server renamed
        // `coding_sessions.automation_id` to `trigger_id` and the
        // coding-sessions shape serves only the new name. Renamed in place
        // (SQLite >= 3.25) so synced rows keep the trigger that fired them,
        // added when a store somehow lacks both; the coding-sessions offset
        // resets so every row re-arrives under the new column (the shape's
        // columns changed, so its handle rotates server-side anyway). The
        // `automations` table and its cursor, retired by v59, are swept again
        // (guarded, a no-op on any store v59 already cleaned).
        migrator.registerMigration("v65_trigger_id") { db in
            if try db.tableExists("coding_sessions") {
                let existing = Set(try db.columns(in: "coding_sessions").map(\.name))
                if !existing.contains("trigger_id") {
                    try db.alter(table: "coding_sessions") { t in
                        if existing.contains("automation_id") {
                            t.rename(column: "automation_id", to: "trigger_id")
                        } else {
                            t.add(column: "trigger_id", .text)
                        }
                    }
                } else if existing.contains("automation_id") {
                    try db.alter(table: "coding_sessions") { t in
                        t.drop(column: "automation_id")
                    }
                }
            }
            try db.execute(sql: "DROP TABLE IF EXISTS \"automations\"")
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    DELETE FROM "electric_offsets" WHERE "shape" = 'automations'
                    """)
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'coding-sessions'
                    """)
            }
        }

        // v66 (EXP-1284 threads): the unit of work — `threads` (the 22nd
        // shape, team-scoped; `results` = THE thread's Guide, raw jsonb TEXT
        // like `coding_sessions.results`) and their children `thread_items`
        // (the 23rd, team-scoped with the static board trash/archive
        // predicates; exactly one of issue_id / session_id per `kind`). Two
        // brand-new tables for two brand-new shapes — neither has an
        // `electric_offsets` row yet, so NOTHING resets here (the v27/v39
        // precedent).
        migrator.registerMigration("v66_threads") { db in
            try db.create(table: "threads", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("team_id", .text).notNull()
                // NULL = derived for display (first issue's title, else the
                // first run's name).
                t.column("title", .text)
                t.column("created_by", .text)
                t.column("results", .text)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            try db.create(
                index: "threads_team_idx", on: "threads", columns: ["team_id"],
                ifNotExists: true
            )
            try db.create(table: "thread_items", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("thread_id", .text).notNull()
                // issue | run (contract threadItemKind).
                t.column("kind", .text).notNull()
                // Exactly one of the two is set, by kind.
                t.column("issue_id", .text)
                t.column("session_id", .text)
                t.column("team_id", .text).notNull()
                // The issue's board — issue items only, NULL on run items.
                t.column("board_id", .text)
                t.column("added_by", .text)
                t.column("added_by_session_id", .text)
                // user | agent (contract threadItemSource).
                t.column("source", .text).notNull().defaults(to: "user")
                t.column("sort_order", .double).notNull().defaults(to: 0)
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
            try db.create(
                index: "thread_items_thread_idx", on: "thread_items", columns: ["thread_id"],
                ifNotExists: true
            )
            try db.create(
                index: "thread_items_team_idx", on: "thread_items", columns: ["team_id"],
                ifNotExists: true
            )
            try db.create(
                index: "thread_items_issue_idx", on: "thread_items", columns: ["issue_id"],
                ifNotExists: true
            )
            try db.create(
                index: "thread_items_session_idx", on: "thread_items", columns: ["session_id"],
                ifNotExists: true
            )
        }

        // v67 (EXP-1284): `issue_drafts.thread_id`, the thread a "New issue
        // in this thread" draft files into — synced (it joined the
        // issue-drafts shape's columns), so a draft left and reopened from
        // Drafts keeps its thread. The v63 pattern: a guarded additive ALTER,
        // and the issue-drafts offset resets only when the column was added,
        // so already-synced rows re-arrive carrying it.
        migrator.registerMigration("v67_issue_draft_thread") { db in
            guard try db.tableExists("issue_drafts") else { return }
            let existing = Set(try db.columns(in: "issue_drafts").map(\.name))
            guard !existing.contains("thread_id") else { return }
            try db.alter(table: "issue_drafts") { t in
                t.add(column: "thread_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'issue-drafts'
                    """)
            }
        }

        // v68 (EXP-1291 Threads v2): ONE session tree replaces runs and
        // threads. HARD BREAK, no data carried over: `coding_sessions`,
        // `threads` and `thread_items` drop with their cursors, and the five
        // new shapes get brand-new tables (no offset row yet, so they
        // snapshot from scratch — the v27/v66 precedent). PR and branch
        // state left `issues` (it lives on `pull_requests`) and actions lost
        // their repository, triggers and description, so those columns drop in place (no
        // index covers them; SQLite >= 3.35, the v60 precedent) — surviving
        // rows keep their cursors. Guarded so fresh installs and re-runs
        // converge.
        migrator.registerMigration("v68_session_tree") { db in
            for table in ["thread_items", "threads", "coding_sessions"] {
                try db.execute(sql: "DROP TABLE IF EXISTS \"\(table)\"")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    DELETE FROM "electric_offsets"
                    WHERE "shape" IN ('coding-sessions', 'threads', 'thread-items')
                    """)
            }
            // `issue_drafts.thread_id` (v67) became `session_id` (the root
            // session); the drafts re-snapshot so synced rows carry it.
            if try db.tableExists("issue_drafts") {
                let existing = Set(try db.columns(in: "issue_drafts").map(\.name))
                if existing.contains("thread_id") {
                    try db.alter(table: "issue_drafts") { t in
                        t.rename(column: "thread_id", to: "session_id")
                    }
                } else if !existing.contains("session_id") {
                    try db.alter(table: "issue_drafts") { t in
                        t.add(column: "session_id", .text)
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = 'issue-drafts'
                        """)
                }
            }
            let deadColumns = [
                "issues": ["pr_url", "pr_number", "pr_state", "branch", "pr_merged_at", "pr_base_branch"],
                "actions": ["repository_id", "triggers", "description"],
            ]
            for (table, columns) in deadColumns {
                guard try db.tableExists(table) else { continue }
                let existing = Set(try db.columns(in: table).map(\.name))
                for column in columns where existing.contains(column) {
                    try db.alter(table: table) { t in
                        t.drop(column: column)
                    }
                }
            }
            try createSessionTreeTables(db)
        }

        // v69 (dispatcher roots): `sessions.dispatch` — every new root (a
        // chat or a team agent) dispatches its work to children, so its
        // composer hides the plan chip. The v64 pattern: a guarded additive
        // ALTER, and the sessions offset resets only when the column was
        // added, so already-synced rows re-arrive carrying it.
        migrator.registerMigration("v69_session_dispatch") { db in
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("dispatch") else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "dispatch", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v70 (EXP-1323): the live caption + `/btw` asides on `sessions`, the
        // posting session on `messages` (guarded additive ALTERs; a cursor
        // resets only when its column was added, the v63 pattern), and the
        // per-user `session_reads` table (a brand-new table, no cursor yet).
        migrator.registerMigration("v70_session_talk") { db in
            let additions: [(table: String, shape: String, columns: [(String, Database.ColumnType)])] = [
                ("sessions", "sessions", [("caption", .text), ("aside", .boolean)]),
                ("messages", "messages", [("author_session_id", .text)]),
            ]
            for addition in additions {
                guard try db.tableExists(addition.table) else { continue }
                let existing = Set(try db.columns(in: addition.table).map(\.name))
                let missing = addition.columns.filter { !existing.contains($0.0) }
                guard !missing.isEmpty else { continue }
                try db.alter(table: addition.table) { t in
                    for (name, type) in missing {
                        if type == .boolean {
                            t.add(column: name, type).notNull().defaults(to: false)
                        } else {
                            t.add(column: name, type)
                        }
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(
                        sql: """
                            UPDATE "electric_offsets"
                            SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                            WHERE "shape" = ?
                            """,
                        arguments: [addition.shape]
                    )
                }
            }
            try db.create(table: "session_reads", ifNotExists: true) { t in
                t.primaryKey("id", .text)
                t.column("user_id", .text).notNull()
                t.column("session_id", .text).notNull().indexed()
                t.column("read_at", .text).notNull()
                t.column("created_at", .text).notNull()
                t.column("updated_at", .text).notNull()
            }
        }

        // v71 (EXP-1341): `session_issues.assigned_session_id` — the tree
        // session working on a link (names a child by its issues). A guarded
        // additive ALTER; the cursor resets only when the column was added,
        // so already-synced links re-arrive carrying it.
        migrator.registerMigration("v71_session_issue_assignee") { db in
            guard try db.tableExists("session_issues") else { return }
            let existing = Set(try db.columns(in: "session_issues").map(\.name))
            guard !existing.contains("assigned_session_id") else { return }
            try db.alter(table: "session_issues") { t in
                t.add(column: "assigned_session_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'session-issues'
                    """)
            }
        }

        // v72 (EXP-1252): `sessions.move_to_device_id` — a pending move to
        // another device (the composer's Device pin reads "Moving to X…").
        // A guarded additive ALTER; the cursor resets only when the column
        // was added, so already-synced sessions re-arrive carrying it.
        migrator.registerMigration("v72_session_move_to_device") { db in
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("move_to_device_id") else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "move_to_device_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // EXP-1358: the `#EXP-123` chip lookup matches `upper(identifier)`;
        // without this expression index every miss (each keystroke of a ref
        // being typed) scanned the whole issues table on the main actor.
        migrator.registerMigration("v73_issue_identifier_upper_index") { db in
            guard try db.tableExists("issues") else { return }
            try db.execute(sql: """
                CREATE INDEX IF NOT EXISTS "issues_identifier_upper"
                ON "issues"(upper("identifier"))
                """)
        }

        // v74 (NEW-2): agents are DEFINITIONS (`agents`), prompts replace
        // actions (`prompts`), and `events` are the new primitive — three
        // brand-new synced tables (no cursor yet) mirroring the shape
        // allowlists; `sessions.agent_id` marks an agent's conversation
        // session (a guarded additive ALTER; the sessions cursor resets only
        // when the column was added, so synced rows re-arrive carrying it).
        migrator.registerMigration("v74_agents_events_prompts") { db in
            try createAgentDefinitionTables(db)
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("agent_id") else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "agent_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v75 (NEW-3): `conversations` (the chat primitive; in step 1 every
        // row is a session's own, kind `session`) — a brand-new synced table
        // mirroring the shape allowlist — and `messages.conversation_id`
        // beside the kept `session_id` (a guarded additive ALTER; the
        // messages cursor resets only when the column was added).
        migrator.registerMigration("v75_conversations") { db in
            try createConversationsTable(db)
            guard try db.tableExists("messages") else { return }
            let existing = Set(try db.columns(in: "messages").map(\.name))
            guard !existing.contains("conversation_id") else { return }
            try db.alter(table: "messages") { t in
                t.add(column: "conversation_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'messages'
                    """)
            }
        }

        // v76 (VAPP-110): `apps` + `app_versions` — two brand-new synced
        // tables (no cursor yet) mirroring the shape allowlists — and
        // `sessions.app_id` (a member's editor session of an app; a guarded
        // additive ALTER, the sessions cursor resets only when it was added).
        migrator.registerMigration("v76_apps") { db in
            try createAppsTables(db)
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("app_id") else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "app_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v77 (NEW-8): a message lives in a CONVERSATION; its session is the
        // conversation's (`SessionQueries.keyedMessagesSQL`). The local
        // `messages.session_id` goes (index first, then the column), and
        // `conversation_id` gets an index. A pre-NEW-3 row without a
        // conversation can never be keyed: it is dropped, and the messages
        // cursor resets only when one was.
        migrator.registerMigration("v77_message_conversation") { db in
            guard try db.tableExists("messages") else { return }
            let existing = Set(try db.columns(in: "messages").map(\.name))
            if !existing.contains("conversation_id") {
                try db.alter(table: "messages") { t in
                    t.add(column: "conversation_id", .text)
                }
            }
            try db.execute(sql: "DELETE FROM \"messages\" WHERE \"conversation_id\" IS NULL")
            let dropped = db.changesCount > 0
            if existing.contains("session_id") {
                for index in try db.indexes(on: "messages") where index.columns.contains("session_id") {
                    try db.execute(sql: "DROP INDEX IF EXISTS \"\(index.name)\"")
                }
                try db.alter(table: "messages") { t in
                    t.drop(column: "session_id")
                }
            }
            try db.execute(sql: """
                CREATE INDEX IF NOT EXISTS "messages_on_conversation_id"
                ON "messages"("conversation_id")
                """)
            if dropped, try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'messages'
                    """)
            }
        }

        // v78 (NEW-8): actions and the legacy session columns leave the
        // client. The `actions` table drops with its cursor (the shape is no
        // longer subscribed); the v33 table loses `action_id` and its `action`
        // rows; `sessions` drops the columns the server
        // drops in NEW-8 step 4 (kind, dispatch, the move/handoff, caption and
        // aside, the action, the agent mirrors), and `session_issues` drops
        // `assigned_session_id`. Indexes covering a dropped column go first;
        // guarded so fresh installs and re-runs converge. Surviving rows keep
        // their cursors.
        migrator.registerMigration("v78_drop_actions_and_legacy_session_columns") { db in
            try db.execute(sql: "DROP TABLE IF EXISTS \"actions\"")
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: "DELETE FROM \"electric_offsets\" WHERE \"shape\" = 'actions'")
            }
            if try db.tableExists("pins") {
                try db.execute(sql: "DELETE FROM \"pins\" WHERE \"kind\" = 'action'")
            }
            for (table, columns) in DatabaseManager.newEightDeadColumns {
                guard try db.tableExists(table) else { continue }
                let existing = Set(try db.columns(in: table).map(\.name))
                let dead = columns.filter { existing.contains($0) }
                guard !dead.isEmpty else { continue }
                for index in try db.indexes(on: table) where index.columns.contains(where: dead.contains) {
                    try db.execute(sql: "DROP INDEX IF EXISTS \"\(index.name)\"")
                }
                try db.alter(table: table) { t in
                    for column in dead {
                        t.drop(column: column)
                    }
                }
            }
        }

        // v79 (VAPP-122): `app_records` — an app's own data, a brand-new
        // synced table (no cursor yet, nothing to reset) mirroring the shape
        // allowlist (`/api/shapes/app-records`).
        migrator.registerMigration("v79_app_records") { db in
            try createAppRecordsTable(db)
        }

        // v80 (#EXP-1383): agents act as themselves and take assignments —
        // the synced agent-actor columns, each a guarded additive ALTER; a
        // shape's cursor resets only when one of its columns was added, so
        // synced rows re-arrive carrying them.
        migrator.registerMigration("v80_agent_actors") { db in
            for addition in DatabaseManager.agentActorColumns {
                guard try db.tableExists(addition.table) else { continue }
                let existing = Set(try db.columns(in: addition.table).map(\.name))
                let missing = addition.columns.filter { !existing.contains($0) }
                guard !missing.isEmpty else { continue }
                try db.alter(table: addition.table) { t in
                    for column in missing {
                        t.add(column: column, .text)
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(
                        sql: """
                            UPDATE "electric_offsets"
                            SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                            WHERE "shape" = ?
                            """,
                        arguments: [addition.shape]
                    )
                }
            }
        }

        // v81 (session e4a04d22): `conversations.digest` — the server-kept
        // list digest every Chats list reads (JSON text, like `messages.card`).
        // A guarded additive ALTER; the conversations cursor resets only when
        // the column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v81_conversation_digest") { db in
            guard try db.tableExists("conversations") else { return }
            let existing = Set(try db.columns(in: "conversations").map(\.name))
            guard !existing.contains("digest") else { return }
            try db.alter(table: "conversations") { t in
                t.add(column: "digest", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'conversations'
                    """)
            }
        }

        // v82 (VAPP-120): `apps.granted_tools` (jsonb string[] on the wire,
        // stored as its JSON text, '[]' = none): the typed host actions an
        // app may run as the viewer without the consent card. A new feature
        // = no grant exists yet, so no cursor reset: a grant arrives as the
        // row's update.
        migrator.registerMigration("v82_apps_granted_tools") { db in
            if try db.columns(in: "apps").contains(where: { $0.name == "granted_tools" }) == false {
                try db.alter(table: "apps") { t in
                    t.add(column: "granted_tools", .text).notNull().defaults(to: "[]")
                }
            }
        }

        // v83 (EXP-1374): `sessions.background` — busy only because
        // background tasks still run after the turn (the session card's
        // Background task state and its Dock banner). A guarded additive
        // ALTER; the sessions cursor resets only when the column was added,
        // so synced rows re-arrive carrying it.
        migrator.registerMigration("v83_session_background") { db in
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("background") else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "background", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v84 (#EXP-1388): `session_reads.archived_at`, the viewer's
        // per-chat archive beside read_at. Rows already synced lack it, so
        // the session-reads cursor resets and they re-arrive with it.
        migrator.registerMigration("v84_session_read_archived_at") { db in
            guard try db.tableExists("session_reads") else { return }
            guard try db.columns(in: "session_reads").contains(where: { $0.name == "archived_at" }) == false else { return }
            try db.alter(table: "session_reads") { t in
                t.add(column: "archived_at", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'session-reads'
                    """)
            }
        }

        // v85 (S-3): `agents.role` (contract `agentRole`; existing rows =
        // `agent`). Rows already synced lack it, so the agents cursor resets
        // and they re-arrive with it (the viewer's Assistant included).
        migrator.registerMigration("v85_agent_role") { db in
            guard try db.tableExists("agents") else { return }
            guard try db.columns(in: "agents").contains(where: { $0.name == "role" }) == false else { return }
            try db.alter(table: "agents") { t in
                t.add(column: "role", .text).notNull().defaults(to: DomainContract.agentRoleAgent)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'agents'
                    """)
            }
        }

        // v86 (S-3): `session_reads.story_seen_at`, a mark beside read_at
        // (no longer read since #FEED-191). Rows already synced lack it, so
        // the session-reads cursor resets and they re-arrive with it.
        migrator.registerMigration("v86_session_read_story_seen_at") { db in
            guard try db.tableExists("session_reads") else { return }
            guard try db.columns(in: "session_reads").contains(where: { $0.name == "story_seen_at" }) == false else { return }
            try db.alter(table: "session_reads") { t in
                t.add(column: "story_seen_at", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'session-reads'
                    """)
            }
        }

        // v87 (EXP-1458): sealed session content. The ROOT row carries the
        // tree's public key + epoch and the sealed title; rows already synced
        // lack them, so the sessions cursor resets and they re-arrive.
        migrator.registerMigration("v87_session_seal") { db in
            guard try db.tableExists("sessions") else { return }
            let existing = Set(try db.columns(in: "sessions").map(\.name))
            guard !existing.contains("sealed_title") else { return }
            try db.alter(table: "sessions") { t in
                if !existing.contains("seal_public_key") { t.add(column: "seal_public_key", .text) }
                if !existing.contains("seal_epoch") { t.add(column: "seal_epoch", .integer) }
                t.add(column: "sealed_title", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v88 (#VAPP-186): `comments.via_app_id` — the app whose MCP tool
        // wrote the comment ("via <app>"); the comments cursor resets so
        // synced rows re-arrive carrying it.
        migrator.registerMigration("v88_comment_via_app") { db in
            guard try db.tableExists("comments") else { return }
            guard try db.columns(in: "comments").contains(where: { $0.name == "via_app_id" }) == false else { return }
            try db.alter(table: "comments") { t in
                t.add(column: "via_app_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'comments'
                    """)
            }
        }

        // v89 (#EXP-1534): `notifications.device_id` — the devices row an
        // `agent_signed_out` row is about (its tap opens that device's
        // settings); NULL on every other type and once the device is removed.
        // The notifications cursor resets so synced rows re-arrive carrying it.
        migrator.registerMigration("v89_notification_device_id") { db in
            guard try db.tableExists("notifications") else { return }
            guard try db.columns(in: "notifications").contains(where: { $0.name == "device_id" }) == false else { return }
            try db.alter(table: "notifications") { t in
                t.add(column: "device_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'notifications'
                    """)
            }
        }

        // v90 (#EXP-1611): CI on pull requests — the new `pull_request_checks`
        // table (shape `pull-request-checks`) and `pull_requests.checks_state`
        // (the aggregate the Merge pill reads). The pull-requests cursor
        // resets so synced rows re-arrive carrying it.
        migrator.registerMigration("v90_pull_request_checks") { db in
            try createPullRequestChecksTable(db)
            guard try db.tableExists("pull_requests") else { return }
            guard try db.columns(in: "pull_requests").contains(where: { $0.name == "checks_state" }) == false else { return }
            try db.alter(table: "pull_requests") { t in
                t.add(column: "checks_state", .text).notNull().defaults(to: "none")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'pull-requests'
                    """)
            }
        }

        // v91 (#VAPP-187): record OWNERSHIP — `app_records.author_id` (whose
        // record it is; a legacy row without one reads `created_by`) and
        // `updated_by` (the last writer). The app-records cursor resets only
        // when a column was added, so synced rows re-arrive carrying them.
        migrator.registerMigration("v91_app_record_ownership") { db in
            guard try db.tableExists("app_records") else { return }
            let existing = Set(try db.columns(in: "app_records").map(\.name))
            let missing = ["author_id", "updated_by"].filter { !existing.contains($0) }
            guard !missing.isEmpty else { return }
            try db.alter(table: "app_records") { t in
                for column in missing {
                    t.add(column: column, .text)
                }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'app-records'
                    """)
            }
        }

        // v92 (#EXP-1661): team skills — the brand-new synced `skills` table
        // (no cursor yet) and `agents.skill_ids` (jsonb text, "[]" = none).
        // The agents cursor resets only when the column was added, so synced
        // definitions re-arrive carrying it.
        migrator.registerMigration("v92_skills") { db in
            try createSkillsTable(db)
            guard try db.tableExists("agents") else { return }
            guard try db.columns(in: "agents").contains(where: { $0.name == "skill_ids" }) == false else { return }
            try db.alter(table: "agents") { t in
                t.add(column: "skill_ids", .text).notNull().defaults(to: "[]")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'agents'
                    """)
            }
        }

        // v93 (eApps V1, #VAPP-210): `apps.published_version` (0 = never
        // published) + `apps.draft_package` (the head's jsonb text while it
        // is ahead of the published version). The apps cursor resets only
        // when a column was added, so synced rows re-arrive carrying them
        // (the server published every existing app's head).
        migrator.registerMigration("v93_apps_published") { db in
            guard try db.tableExists("apps") else { return }
            let existing = Set(try db.columns(in: "apps").map(\.name))
            let addPublished = !existing.contains("published_version")
            let addDraft = !existing.contains("draft_package")
            guard addPublished || addDraft else { return }
            try db.alter(table: "apps") { t in
                if addPublished { t.add(column: "published_version", .integer).notNull().defaults(to: 0) }
                if addDraft { t.add(column: "draft_package", .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'apps'
                    """)
            }
        }

        // v94 (#VAPP-213): `skills.builtin` (a built-in skill, shipped with the
        // server; existing rows = false). The skills cursor resets only when
        // the column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v94_skill_builtin") { db in
            guard try db.tableExists("skills") else { return }
            guard try db.columns(in: "skills").contains(where: { $0.name == "builtin" }) == false else { return }
            try db.alter(table: "skills") { t in
                t.add(column: "builtin", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'skills'
                    """)
            }
        }

        // v95 (#VAPP-201): `teams.time_zone` (the team time zone app hosts
        // read dates in; NULL = the device's). The teams cursor resets only
        // when the column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v95_team_time_zone") { db in
            guard try db.tableExists("teams") else { return }
            let existing = Set(try db.columns(in: "teams").map(\.name))
            guard !existing.contains("time_zone") else { return }
            try db.alter(table: "teams") { t in
                t.add(column: "time_zone", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'teams'
                    """)
            }
        }

        // v96 (#VAPP-229): `via_app_id` on issues, sessions and app records —
        // the app whose exposed tool caused the row ("via <app>",
        // via-app.json). Each table's cursor resets only when its column was
        // added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v96_via_app_id") { db in
            for (table, shape) in [("issues", "issues"), ("sessions", "sessions"), ("app_records", "app-records")] {
                guard try db.tableExists(table) else { continue }
                guard try db.columns(in: table).contains(where: { $0.name == "via_app_id" }) == false else { continue }
                try db.alter(table: table) { t in
                    t.add(column: "via_app_id", .text)
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = ?
                        """, arguments: [shape])
                }
            }
        }

        // v97 (#VAPP-235, eApps O1): the app host's offline outbox, LOCAL
        // ONLY (no shape, no cursor): one row per queued `records.*` call,
        // replayed FIFO by `seq` (app-records.json `outbox`).
        migrator.registerMigration("v97_app_record_outbox") { db in
            try createAppRecordOutboxTable(db)
        }

        // v98 (#VAPP-233, eApps R8): a version's record sweep progress on
        // `app_versions` (apps.json `migrationCases`). The app-versions
        // cursor resets only when the columns were added.
        migrator.registerMigration("v98_app_version_migration") { db in
            guard try db.tableExists("app_versions") else { return }
            guard try db.columns(in: "app_versions").contains(where: { $0.name == "migration_state" }) == false else { return }
            try db.alter(table: "app_versions") { t in
                t.add(column: "migration_state", .text)
                t.add(column: "migration_total", .integer).notNull().defaults(to: 0)
                t.add(column: "migration_done", .integer).notNull().defaults(to: 0)
                t.add(column: "migration_error", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'app-versions'
                    """)
            }
        }

        // v99 (#EXP-1682): `messages.attachment_ids` (uuid[] on the wire,
        // stored as JSON text like `issue_drafts.label_ids`): a sealed or
        // main-composer message keeps its files ONLY there, and the chat
        // row embeds them (session-chat.json "ATTACHMENTS"). The messages
        // cursor resets only when the column was added.
        migrator.registerMigration("v99_message_attachment_ids") { db in
            guard try db.tableExists("messages") else { return }
            guard try db.columns(in: "messages").contains(where: { $0.name == "attachment_ids" }) == false else { return }
            try db.alter(table: "messages") { t in
                t.add(column: "attachment_ids", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'messages'
                    """)
            }
        }

        // v100 (#VAPP-241): `app_records.share_name`, the public link that
        // created the record (app-share.json: the By/author label reads
        // Guest). The app-records cursor resets only when the column was
        // added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v100_app_record_share_name") { db in
            guard try db.tableExists("app_records") else { return }
            guard try db.columns(in: "app_records").contains(where: { $0.name == "share_name" }) == false else { return }
            try db.alter(table: "app_records") { t in
                t.add(column: "share_name", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'app-records'
                    """)
            }
        }

        // v101 (#EXP-1709/#EXP-1710): the merge train — `pull_requests`
        // gains the train's state columns (merge-train.json STATE) and
        // `teams.merge_mode` (auto | approval) replaces the yolo switch. The
        // pull-requests and teams cursors reset only for the table that
        // gained columns, so synced rows re-arrive carrying them.
        migrator.registerMigration("v101_merge_train") { db in
            var reset: [String] = []
            if try db.tableExists("pull_requests"),
               try db.columns(in: "pull_requests").contains(where: { $0.name == "merge_state" }) == false {
                try db.alter(table: "pull_requests") { t in
                    t.add(column: "merge_state", .text).notNull().defaults(to: "checks")
                    t.add(column: "merge_wait", .text)
                    t.add(column: "merge_attempts", .integer).notNull().defaults(to: 0)
                    t.add(column: "merge_hold", .text)
                    t.add(column: "merge_queued_since", .text)
                    t.add(column: "merge_now", .boolean).notNull().defaults(to: false)
                    t.add(column: "merge_position", .integer)
                    t.add(column: "merge_train_id", .text)
                }
                reset.append("pull-requests")
            }
            if try db.tableExists("teams"),
               try db.columns(in: "teams").contains(where: { $0.name == "merge_mode" }) == false {
                try db.alter(table: "teams") { t in
                    t.add(column: "merge_mode", .text).notNull().defaults(to: "auto")
                }
                reset.append("teams")
            }
            if try db.tableExists("electric_offsets") {
                for shape in reset {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = ?
                        """, arguments: [shape])
                }
            }
        }

        // v102 (#EXP-1715): `sessions.scope_team_ids` (uuid[] on the wire,
        // JSON text here like `messages.attachment_ids`): the Assistant
        // conversation root's Teams pick (null = every team) the composer
        // seeds from. The sessions cursor resets only when the column was
        // added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v102_session_scope_team_ids") { db in
            guard try db.tableExists("sessions") else { return }
            guard try db.columns(in: "sessions").contains(where: { $0.name == "scope_team_ids" }) == false else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "scope_team_ids", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v103 (#EXP-1730 phase A, the one-tree model): the readers move off
        // `conversations` onto the session tree. `messages.session_id` (NULL
        // only on a dm/channel row), `sessions.digest` (the list digest, JSON
        // text), `agents.defaults` (the runner defaults object, JSON text,
        // '{}' = none) and `apps.agent_id` arrive as guarded additive ALTERs,
        // backfilled from the local rows so nothing blanks before the resync,
        // and each shape's cursor resets only when its column was added so
        // synced rows re-arrive carrying the server's values. Then the
        // `conversations` table drops with its cursor: nothing reads it, the
        // shape is no longer subscribed.
        migrator.registerMigration("v103_one_tree_additive") { db in
            var reset: [String] = []
            let hasConversations = try db.tableExists("conversations")
            if try db.tableExists("messages"),
               try db.columns(in: "messages").contains(where: { $0.name == "session_id" }) == false {
                try db.alter(table: "messages") { t in
                    t.add(column: "session_id", .text)
                }
                if hasConversations {
                    try db.execute(sql: """
                        UPDATE "messages" SET "session_id" = (
                            SELECT NULLIF("c"."session_id", '') FROM "conversations" "c"
                            WHERE "c"."id" = "messages"."conversation_id"
                        )
                        """)
                }
                reset.append("messages")
            }
            if try db.tableExists("messages") {
                try db.execute(sql: """
                    CREATE INDEX IF NOT EXISTS "messages_on_session_id"
                    ON "messages"("session_id")
                    """)
            }
            if try db.tableExists("sessions"),
               try db.columns(in: "sessions").contains(where: { $0.name == "digest" }) == false {
                try db.alter(table: "sessions") { t in
                    t.add(column: "digest", .text)
                }
                if hasConversations,
                   try db.columns(in: "conversations").contains(where: { $0.name == "digest" }) {
                    try db.execute(sql: """
                        UPDATE "sessions" SET "digest" = (
                            SELECT "c"."digest" FROM "conversations" "c"
                            WHERE "c"."session_id" = "sessions"."id" AND "c"."digest" IS NOT NULL
                            LIMIT 1
                        )
                        """)
                }
                reset.append("sessions")
            }
            if try db.tableExists("agents"),
               try db.columns(in: "agents").contains(where: { $0.name == "defaults" }) == false {
                try db.alter(table: "agents") { t in
                    t.add(column: "defaults", .text).notNull().defaults(to: "{}")
                }
                let legacy = Set(try db.columns(in: "agents").map(\.name))
                if legacy.isSuperset(of: ["device_id", "cli", "account", "model"]) {
                    try db.execute(sql: """
                        UPDATE "agents" SET "defaults" = json_object(
                            'deviceId', "device_id", 'cli', "cli", 'account', "account", 'model', "model"
                        )
                        """)
                }
                reset.append("agents")
            }
            if try db.tableExists("apps"),
               try db.columns(in: "apps").contains(where: { $0.name == "agent_id" }) == false {
                try db.alter(table: "apps") { t in
                    t.add(column: "agent_id", .text)
                }
                reset.append("apps")
            }
            try db.execute(sql: "DROP TABLE IF EXISTS \"conversations\"")
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: "DELETE FROM \"electric_offsets\" WHERE \"shape\" = 'conversations'")
                for shape in reset {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = ?
                        """, arguments: [shape])
                }
            }
        }

        // v104 (#EXP-1793): `agents.mcp_server_ids` (jsonb text, "[]" = none),
        // skill_ids' twin. The agents cursor resets only when the column was
        // added, so synced definitions re-arrive carrying it.
        migrator.registerMigration("v104_agent_mcp_servers") { db in
            guard try db.tableExists("agents") else { return }
            guard try db.columns(in: "agents").contains(where: { $0.name == "mcp_server_ids" }) == false else { return }
            try db.alter(table: "agents") { t in
                t.add(column: "mcp_server_ids", .text).notNull().defaults(to: "[]")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'agents'
                    """)
            }
        }

        // v105 (#FEED-219): the synced `composer_drafts` table (a brand-new
        // table, no cursor yet): every composer's draft, per (user, key).
        migrator.registerMigration("v105_composer_drafts") { db in
            try createComposerDraftsTable(db)
        }

        // v106 (#EXP-1617 / #EXP-1804): eCode's own CI — the synced `ci_runs`
        // and `ci_jobs` tables (brand-new, no cursor yet) and `devices.runner`
        // (the CI runner settings). The devices cursor resets only when the
        // column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v106_ci_runs") { db in
            try createCiTables(db)
            guard try db.tableExists("devices") else { return }
            guard try db.columns(in: "devices").contains(where: { $0.name == "runner" }) == false else { return }
            try db.alter(table: "devices") { t in
                t.add(column: "runner", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v107 (#FEED-237, message-delivery.json): `messages.delivered_at`
        // (the device received it: one check) and the LOCAL `outbox` table
        // (a person's message from the press until its row syncs). The
        // messages cursor resets only when the column was added.
        migrator.registerMigration("v107_message_delivery") { db in
            try createMessageOutboxTable(db)
            guard try db.tableExists("messages") else { return }
            guard try db.columns(in: "messages").contains(where: { $0.name == "delivered_at" }) == false else { return }
            try db.alter(table: "messages") { t in
                t.add(column: "delivered_at", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'messages'
                    """)
            }
        }

        // v108 (#EXP-1832, sidebar-folders.json): the synced `sidebar_layout`
        // table (a brand-new table, no cursor yet): the member's folders and
        // the order of their boards, agents and apps.
        migrator.registerMigration("v108_sidebar_layout") { db in
            try createSidebarLayoutTable(db)
        }

        // v109 (#EXP-1847): `agents.voice` (jsonb text, "{}" = the member's
        // voice), mcp_server_ids' twin: the agents cursor resets only when
        // the column was added, so synced definitions re-arrive carrying it.
        migrator.registerMigration("v109_agent_voice") { db in
            guard try db.tableExists("agents") else { return }
            guard try db.columns(in: "agents").contains(where: { $0.name == "voice" }) == false else { return }
            try db.alter(table: "agents") { t in
                t.add(column: "voice", .text).notNull().defaults(to: "{}")
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'agents'
                    """)
            }
        }

        // v110 (#NEW-49): `sessions.watching` (jsonb, JSON text here like
        // `sessions.digest`): what a session waits on. The sessions cursor
        // resets only when the column was added, so synced rows re-arrive
        // carrying it.
        migrator.registerMigration("v110_session_watching") { db in
            guard try db.tableExists("sessions") else { return }
            guard try db.columns(in: "sessions").contains(where: { $0.name == "watching" }) == false else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "watching", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v111 (#EDE-97): `sessions.clear_tree` (root rows: an outside MCP
        // client's tree, in clear for life). The sessions cursor resets only
        // when the column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v111_session_clear_tree") { db in
            guard try db.tableExists("sessions") else { return }
            guard try db.columns(in: "sessions").contains(where: { $0.name == "clear_tree" }) == false else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "clear_tree", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v112 (#EXP-1943): `sessions.voice_call` (jsonb, JSON text here like
        // `sessions.watching`): a call session's call. The sessions cursor
        // resets only when the column was added, so synced rows re-arrive
        // carrying it.
        migrator.registerMigration("v112_session_voice_call") { db in
            guard try db.tableExists("sessions") else { return }
            guard try db.columns(in: "sessions").contains(where: { $0.name == "voice_call" }) == false else { return }
            try db.alter(table: "sessions") { t in
                t.add(column: "voice_call", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'sessions'
                    """)
            }
        }

        // v113 (#EXP-2027): the v33 table drops with its cursor (the shape is
        // no longer subscribed); guarded so fresh installs and re-runs
        // converge.
        migrator.registerMigration("v113_drop_pins") { db in
            try db.execute(sql: "DROP TABLE IF EXISTS \"pins\"")
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: "DELETE FROM \"electric_offsets\" WHERE \"shape\" = 'pins'")
            }
        }

        // v114 (#EXP-1990, agent-settings.json `groupChat`): `agents.group_chat_id`
        // (a team agent's group chat root; NULL = none), voice's twin: the
        // agents cursor resets only when the column was added, so synced
        // definitions re-arrive carrying it.
        migrator.registerMigration("v114_agent_group_chat") { db in
            guard try db.tableExists("agents") else { return }
            guard try db.columns(in: "agents").contains(where: { $0.name == "group_chat_id" }) == false else { return }
            try db.alter(table: "agents") { t in
                t.add(column: "group_chat_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'agents'
                    """)
            }
        }

        // v115 (#EXP-2161, member-space.json): `devices.assistant_team_ids`
        // (uuid[] as JSON text, like `shared_team_ids`), `space_host_id` and
        // `space_team_id` (a member space: never listed); the devices cursor
        // resets only when the columns were added.
        migrator.registerMigration("v115_device_member_spaces") { db in
            guard try db.tableExists("devices") else { return }
            let existing = Set(try db.columns(in: "devices").map(\.name))
            let added = ["assistant_team_ids", "space_host_id", "space_team_id"].filter { !existing.contains($0) }
            guard !added.isEmpty else { return }
            try db.alter(table: "devices") { t in
                for column in added { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v116 (#EXP-2171, sidebar-tree.json `teamItems`): the synced
        // `repositories` table (the repositories shape; a brand-new table, no
        // cursor yet): the Teams tab's repository rows.
        migrator.registerMigration("v116_repositories") { db in
            try createRepositoriesTable(db)
        }

        // v117 (#EXP-2172, ci-page.json): GitHub Actions runs share the CI
        // tables: `ci_runs.provider`, `external_id`, `external_url`,
        // `external_attempt`, `external_access` and `ci_jobs.provider`,
        // `external_id`, `external_url`; each table's cursor resets only when
        // its columns were added, so synced rows re-arrive carrying them.
        migrator.registerMigration("v117_ci_external") { db in
            let tables: [(table: String, shape: String, columns: [(String, Database.ColumnType)])] = [
                ("ci_runs", "ci-runs", [
                    ("provider", .text), ("external_id", .text), ("external_url", .text),
                    ("external_attempt", .integer), ("external_access", .text),
                ]),
                ("ci_jobs", "ci-jobs", [("provider", .text), ("external_id", .text), ("external_url", .text)]),
            ]
            for entry in tables {
                guard try db.tableExists(entry.table) else { continue }
                let existing = Set(try db.columns(in: entry.table).map(\.name))
                let added = entry.columns.filter { !existing.contains($0.0) }
                guard !added.isEmpty else { continue }
                try db.alter(table: entry.table) { t in
                    for (column, type) in added {
                        if column == "provider" {
                            t.add(column: column, type).notNull().defaults(to: "exponential")
                        } else {
                            t.add(column: column, type)
                        }
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = ?
                        """, arguments: [entry.shape])
                }
            }
        }

        // v118 (#EXP-2172 redesign, ci-page.json): `ci_runs.title`, what the
        // run is about (the head commit's first line, the PR's title,
        // GitHub's display_title); the ci-runs cursor resets so synced rows
        // re-arrive carrying it.
        migrator.registerMigration("v118_ci_run_title") { db in
            guard try db.tableExists("ci_runs") else { return }
            guard try db.columns(in: "ci_runs").contains(where: { $0.name == "title" }) == false else { return }
            try db.alter(table: "ci_runs") { t in
                t.add(column: "title", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'ci-runs'
                    """)
            }
        }

        // v119 (#EXP-2214, ci-page.json MERGE QUEUE TAB): `ci_runs.merge_train_id`
        // (the merge queue run it tests; the ci-runs cursor resets only when
        // it was added, so synced rows re-arrive carrying it) and the synced
        // `merge_trains` + `merge_train_events` tables (brand-new shapes, no
        // cursor yet).
        migrator.registerMigration("v119_merge_queue") { db in
            if try db.tableExists("ci_runs"),
               try db.columns(in: "ci_runs").contains(where: { $0.name == "merge_train_id" }) == false {
                try db.alter(table: "ci_runs") { t in
                    t.add(column: "merge_train_id", .text)
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = 'ci-runs'
                        """)
                }
            }
            try createMergeQueueTables(db)
        }

        // v120 (#EXP-2231, device-sandbox.json): `devices.sandbox` +
        // `devices.sandbox_hosts` (text[] as JSON text, like
        // `shared_team_ids`) and `sessions.sandboxed`; each table's cursor
        // resets only when its columns were added, so synced rows re-arrive
        // carrying them.
        migrator.registerMigration("v120_device_sandbox") { db in
            let tables: [(table: String, shape: String, columns: [String])] = [
                ("devices", "devices", ["sandbox", "sandbox_hosts"]),
                ("sessions", "sessions", ["sandboxed"]),
            ]
            for entry in tables {
                guard try db.tableExists(entry.table) else { continue }
                let existing = Set(try db.columns(in: entry.table).map(\.name))
                let added = entry.columns.filter { !existing.contains($0) }
                guard !added.isEmpty else { continue }
                try db.alter(table: entry.table) { t in
                    for column in added {
                        if column == "sandbox_hosts" {
                            t.add(column: column, .text)
                        } else {
                            t.add(column: column, .boolean).notNull().defaults(to: false)
                        }
                    }
                }
                if try db.tableExists("electric_offsets") {
                    try db.execute(sql: """
                        UPDATE "electric_offsets"
                        SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                        WHERE "shape" = ?
                        """, arguments: [entry.shape])
                }
            }
        }

        // v121 (#EXP-2248, device-models.json): `devices.models` (jsonb as
        // JSON text, like `doctor`); the devices cursor resets only when the
        // column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v121_device_models") { db in
            guard try db.tableExists("devices") else { return }
            guard try db.columns(in: "devices").contains(where: { $0.name == "models" }) == false else { return }
            try db.alter(table: "devices") { t in
                t.add(column: "models", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v122 (#VAPP-324, express-host.json): `apps.express` /
        // `apps.express_draft` (the format 7 envelopes, jsonb as JSON text)
        // and `apps.express_hash`; the apps cursor resets only when a column
        // was added, so synced rows re-arrive carrying them.
        migrator.registerMigration("v122_apps_express") { db in
            guard try db.tableExists("apps") else { return }
            let existing = Set(try db.columns(in: "apps").map(\.name))
            let added = ["express", "express_draft", "express_hash"].filter { !existing.contains($0) }
            guard !added.isEmpty else { return }
            try db.alter(table: "apps") { t in
                for column in added { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'apps'
                    """)
            }
        }

        // v123 (#EXP-2329, design-system-pages.json): the team's design
        // systems, their published versions and the defaults (brand-new
        // synced tables, no cursor yet).
        migrator.registerMigration("v123_design_systems") { db in
            try createDesignSystemTables(db)
        }

        // v124 (#EXP-2363, cloud-device.json): the synced `cloud_devices`
        // table (the cloud-devices shape; a brand-new table, no cursor yet):
        // the member's cloud device and the shared ones.
        migrator.registerMigration("v124_cloud_devices") { db in
            try createCloudDevicesTable(db)
        }

        // v125 (#EXP-2372, cloud-device.json ZERO-SETUP ONBOARDING):
        // `cloud_devices.starter_repository_id` (the starter hosted
        // repository the device cloned); the cloud-devices cursor resets only
        // when the column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v125_cloud_device_starter") { db in
            guard try db.tableExists("cloud_devices") else { return }
            guard try db.columns(in: "cloud_devices").contains(where: { $0.name == "starter_repository_id" }) == false else { return }
            try db.alter(table: "cloud_devices") { t in
                t.add(column: "starter_repository_id", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'cloud-devices'
                    """)
            }
        }

        // v126 (#EXP-2307): the sessions shape no longer carries `ultracode`
        // (never read) and the session-reads shape no longer carries
        // `story_seen_at` (v86's, unread since #FEED-191). Drop both dead
        // columns from the cache (the v56 precedent); guarded on presence so
        // fresh installs (createSessionTreeTables no longer declares
        // `ultracode`) and re-runs are no-ops. Neither is indexed or in a
        // trigger/view, so SQLite's ALTER TABLE ... DROP COLUMN applies. Rows
        // keep their cursors: nothing they carry changed. Reconcile never
        // drops a column, so this has to be a migration.
        migrator.registerMigration("v126_drop_ultracode_story_seen_at") { db in
            for (table, column) in [("sessions", "ultracode"), ("session_reads", "story_seen_at")] {
                guard try db.tableExists(table) else { continue }
                let existing = Set(try db.columns(in: table).map(\.name))
                guard existing.contains(column) else { continue }
                try db.alter(table: table) { t in
                    t.drop(column: column)
                }
            }
        }

        // v127 (#EXP-2512, pr-checks.json HELD): `ci_jobs.held_by` +
        // `held_reason` (a queued job a paused runner declined); the ci-jobs
        // cursor resets only when the columns were added, so synced rows
        // re-arrive carrying them.
        migrator.registerMigration("v127_ci_job_held") { db in
            guard try db.tableExists("ci_jobs") else { return }
            let existing = Set(try db.columns(in: "ci_jobs").map(\.name))
            let added = ["held_by", "held_reason"].filter { !existing.contains($0) }
            guard !added.isEmpty else { return }
            try db.alter(table: "ci_jobs") { t in
                for column in added { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'ci-jobs'
                    """)
            }
        }

        // v128 (#EXP-2516, app-link.json `teamSlugCases`): `teams.previous_slugs`
        // (the slugs a renamed team went by, a Postgres text[] stored as text);
        // the teams cursor resets only when the column was added, so synced
        // rows re-arrive carrying it.
        migrator.registerMigration("v128_team_previous_slugs") { db in
            guard try db.tableExists("teams") else { return }
            let existing = Set(try db.columns(in: "teams").map(\.name))
            guard !existing.contains("previous_slugs") else { return }
            try db.alter(table: "teams") { t in
                t.add(column: "previous_slugs", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'teams'
                    """)
            }
        }

        // v129 (#EXP-2709, iOS floor 0.14.153): the local columns no shape
        // sends any more (`RowsManifestDriftTests` listed them "until a floor
        // bump") go, the v126 way: guarded on presence, an index over one
        // dropped first. Rows keep their cursors: nothing synced changed.
        migrator.registerMigration("v129_drop_unsynced_columns") { db in
            for (table, column) in DatabaseManager.floorDeadColumns {
                guard try db.tableExists(table) else { continue }
                guard try db.columns(in: table).contains(where: { $0.name == column }) else { continue }
                for index in try db.indexes(on: table) where index.columns.contains(column) {
                    try db.drop(index: index.name)
                }
                try db.alter(table: table) { t in
                    t.drop(column: column)
                }
            }
        }

        // v130 (#EXP-2724, ci-run.json `runStatus`): `ci_runs.conclusion`
        // (the stored outcome: a finished run needs no jobs); the ci-runs
        // cursor resets only when the column was added, so synced rows
        // re-arrive carrying it.
        migrator.registerMigration("v130_ci_run_conclusion") { db in
            guard try db.tableExists("ci_runs") else { return }
            guard try db.columns(in: "ci_runs").contains(where: { $0.name == "conclusion" }) == false else { return }
            try db.alter(table: "ci_runs") { t in
                t.add(column: "conclusion", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'ci-runs'
                    """)
            }
        }

        // v131 (#EXP-2696, composer-draft.json `new` kind): `composer_drafts.state`
        // (the New composer's restorable state, a jsonb stored as JSON text);
        // the composer-drafts cursor resets only when the column was added, so
        // synced rows re-arrive carrying it.
        migrator.registerMigration("v131_composer_draft_state") { db in
            guard try db.tableExists("composer_drafts") else { return }
            let existing = Set(try db.columns(in: "composer_drafts").map(\.name))
            guard !existing.contains("state") else { return }
            try db.alter(table: "composer_drafts") { t in
                t.add(column: "state", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'composer-drafts'
                    """)
            }
        }

        // v132 (#EXP-2767, renames.json): `boards.previous_slugs` and
        // `boards.previous_prefixes` (the slugs and prefixes a renamed board
        // went by, Postgres text[] stored as text); the boards cursor resets
        // only when a column was added, so synced rows re-arrive carrying them.
        migrator.registerMigration("v132_board_previous_names") { db in
            guard try db.tableExists("boards") else { return }
            let existing = Set(try db.columns(in: "boards").map(\.name))
            let missing = ["previous_slugs", "previous_prefixes"].filter { !existing.contains($0) }
            guard !missing.isEmpty else { return }
            try db.alter(table: "boards") { t in
                for column in missing { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'boards'
                    """)
            }
        }

        // v133 (#EXP-2305, device-sharing.json): `devices.runner_team_ids`
        // (the CI set, Postgres uuid[] stored as text like `shared_team_ids`);
        // the devices cursor resets only when the column was added, so synced
        // rows re-arrive carrying it.
        migrator.registerMigration("v133_device_runner_teams") { db in
            guard try db.tableExists("devices") else { return }
            guard try db.columns(in: "devices").contains(where: { $0.name == "runner_team_ids" }) == false else { return }
            try db.alter(table: "devices") { t in
                t.add(column: "runner_team_ids", .text)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v134 (#VAPP-356, inbox-route.json `app`): `notifications.app_id`,
        // `app_screen` and `app_params` (jsonb stored as JSON text), the app
        // screen an app's own notification opens; the notifications cursor
        // resets only when a column was added, so synced rows re-arrive
        // carrying them.
        migrator.registerMigration("v134_notification_app") { db in
            guard try db.tableExists("notifications") else { return }
            let existing = Set(try db.columns(in: "notifications").map(\.name))
            let missing = ["app_id", "app_screen", "app_params"].filter { !existing.contains($0) }
            guard !missing.isEmpty else { return }
            try db.alter(table: "notifications") { t in
                for column in missing { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'notifications'
                    """)
            }
        }

        // v135 (#EXP-2873, devices-list.json `signedOut`):
        // `devices.signed_out`; the devices cursor resets only when the
        // column was added, so synced rows re-arrive carrying it.
        migrator.registerMigration("v135_device_signed_out") { db in
            guard try db.tableExists("devices") else { return }
            guard try db.columns(in: "devices").contains(where: { $0.name == "signed_out" }) == false else { return }
            try db.alter(table: "devices") { t in
                t.add(column: "signed_out", .boolean).notNull().defaults(to: false)
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'devices'
                    """)
            }
        }

        // v136 (#EXP-2994, pr-checks.json FIRST): `pull_requests.checks_first_at`
        // + `checks_first_by` (its checks go first, who chose it); the
        // pull_requests cursor resets only when a column was added, so synced
        // rows re-arrive carrying them.
        migrator.registerMigration("v136_pull_request_checks_first") { db in
            guard try db.tableExists("pull_requests") else { return }
            let existing = Set(try db.columns(in: "pull_requests").map(\.name))
            let missing = ["checks_first_at", "checks_first_by"].filter { !existing.contains($0) }
            guard !missing.isEmpty else { return }
            try db.alter(table: "pull_requests") { t in
                for column in missing { t.add(column: column, .text) }
            }
            if try db.tableExists("electric_offsets") {
                try db.execute(sql: """
                    UPDATE "electric_offsets"
                    SET "handle" = '', "offset" = '-1', "needs_refetch" = 1, "is_live" = 0
                    WHERE "shape" = 'pull_requests'
                    """)
            }
        }

        return migrator
    }

    /// v129: (table, column) the server stopped sending before the 0.14.153 floor.
    static let floorDeadColumns = [
        ("team_invites", "token"), ("comments", "kind"), ("issue_subscribers", "email"), ("sessions", "plan_mode"),
    ]

    /// #EXP-2329: the `design_systems` / `design_system_versions` /
    /// `design_system_defaults` tables, mirroring the shape allowlists
    /// (`/api/shapes/design-systems`, …); the draft as JSON text, published
    /// documents never sync.
    static func createDesignSystemTables(_ db: Database) throws {
        try db.create(table: "design_systems", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("name", .text).notNull().defaults(to: "")
            t.column("description", .text).notNull().defaults(to: "")
            t.column("draft", .text)
            t.column("revision", .integer).notNull().defaults(to: 1)
            t.column("published_version", .integer).notNull().defaults(to: 0)
            t.column("created_by_id", .text)
            t.column("updated_by_id", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
            t.column("updated_at", .text).notNull().defaults(to: "")
        }
        try db.create(table: "design_system_versions", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("design_system_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            t.column("number", .integer).notNull().defaults(to: 0)
            t.column("note", .text)
            t.column("published_by_id", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
        }
        try db.create(table: "design_system_defaults", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("repository_id", .text)
            t.column("state", .text).notNull().defaults(to: "")
            t.column("design_system_id", .text)
            t.column("version_id", .text)
            t.column("set_by_id", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
            t.column("updated_at", .text).notNull().defaults(to: "")
        }
    }

    /// #EXP-2214: the `merge_trains` / `merge_train_events` tables, mirroring
    /// the shape allowlists (`/api/shapes/merge-trains`,
    /// `/api/shapes/merge-train-events`); jsonb columns as JSON text.
    static func createMergeQueueTables(_ db: Database) throws {
        try db.create(table: "merge_trains", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("repository_id", .text).notNull().defaults(to: "")
            t.column("base", .text).notNull().defaults(to: "")
            t.column("base_sha", .text)
            t.column("units", .text)
            t.column("state", .text).notNull().defaults(to: "")
            t.column("attempt", .integer).notNull().defaults(to: 0)
            t.column("bisect_of", .text)
            t.column("pending", .text)
            t.column("untested", .boolean).notNull().defaults(to: false)
            t.column("tested_sha", .text)
            t.column("finished_at", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
            t.column("updated_at", .text).notNull().defaults(to: "")
        }
        try db.create(table: "merge_train_events", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("repository_id", .text).notNull().defaults(to: "")
            t.column("pull_request_id", .text).notNull().defaults(to: "")
            t.column("merge_train_id", .text).indexed()
            t.column("kind", .text).notNull().defaults(to: "")
            t.column("base", .text).notNull().defaults(to: "")
            t.column("attempt", .integer).notNull().defaults(to: 0)
            t.column("reason", .text)
            t.column("checks", .text)
            t.column("ci_job_id", .text)
            t.column("job_url", .text)
            t.column("files", .text)
            t.column("sha", .text)
            t.column("by_user_id", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
        }
    }

    /// #EXP-2363: the `cloud_devices` table, mirroring the shape allowlist
    /// (`/api/shapes/cloud-devices`); bigint counters as INTEGER.
    static func createCloudDevicesTable(_ db: Database) throws {
        try db.create(table: "cloud_devices", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("user_id", .text).notNull().indexed()
            t.column("device_row_id", .text)
            t.column("tier", .text).notNull().defaults(to: "s")
            t.column("state", .text).notNull().defaults(to: "creating")
            t.column("queued", .boolean).notNull().defaults(to: false)
            t.column("step", .text)
            t.column("image_version", .text)
            t.column("period_start", .text).notNull().defaults(to: "")
            t.column("active_seconds", .integer).notNull().defaults(to: 0)
            t.column("egress_bytes", .integer).notNull().defaults(to: 0)
            t.column("disk_bytes", .integer).notNull().defaults(to: 0)
            t.column("last_active_at", .text)
            t.column("created_at", .text).notNull().defaults(to: "")
            t.column("updated_at", .text).notNull().defaults(to: "")
        }
    }

    /// #EXP-2171: the `repositories` table, mirroring the shape allowlist
    /// (`/api/shapes/repositories`); jsonb `sync` as JSON text.
    static func createRepositoriesTable(_ db: Database) throws {
        try db.create(table: "repositories", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("provider", .text).notNull().defaults(to: "github")
            t.column("full_name", .text).notNull().defaults(to: "")
            t.column("slug", .text).notNull().defaults(to: "")
            t.column("description", .text)
            t.column("sync", .text)
            t.column("default_branch", .text).notNull().defaults(to: "main")
            t.column("default_branch_override", .text)
            t.column("private", .boolean).notNull().defaults(to: false)
            t.column("inaccessible_at", .text)
            t.column("shared_by_user_id", .text)
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// #EXP-1832: the `sidebar_layout` table, mirroring the shape allowlist
    /// (`/api/shapes/sidebar-layout`).
    static func createSidebarLayoutTable(_ db: Database) throws {
        try db.create(table: "sidebar_layout", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("user_id", .text).notNull()
            t.column("team_id", .text).notNull()
            t.column("section", .text).notNull().defaults(to: "")
            t.column("kind", .text).notNull().defaults(to: "")
            t.column("target_id", .text)
            t.column("parent_id", .text)
            t.column("name", .text)
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(
            index: "sidebar_layout_team_section_idx", on: "sidebar_layout", columns: ["team_id", "section"],
            ifNotExists: true
        )
    }

    /// #FEED-237: the local `outbox` table (never synced).
    static func createMessageOutboxTable(_ db: Database) throws {
        try db.create(table: "outbox", ifNotExists: true) { t in
            t.primaryKey("client_id", .text)
            t.column("session_id", .text).notNull().indexed()
            t.column("text", .text).notNull().defaults(to: "")
            t.column("created_at", .text).notNull()
            // sending | failed.
            t.column("state", .text).notNull().defaults(to: "sending")
            t.column("message_id", .text)
            // The send's attachment ids as JSON text (a resend carries them).
            t.column("attachment_ids", .text).notNull().defaults(to: "[]")
        }
    }

    /// #EXP-1617 / #EXP-1804: the `ci_runs` / `ci_jobs` tables, mirroring the
    /// shape allowlists (`/api/shapes/ci-runs`, `/api/shapes/ci-jobs`); jsonb
    /// columns as JSON text.
    static func createCiTables(_ db: Database) throws {
        try db.create(table: "ci_runs", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("repository_id", .text).notNull().defaults(to: "")
            t.column("number", .integer).notNull().defaults(to: 0)
            t.column("name", .text).notNull().defaults(to: "")
            t.column("sha", .text).notNull().defaults(to: "")
            t.column("ref", .text)
            t.column("trigger", .text).notNull().defaults(to: "push")
            t.column("pull_request_id", .text)
            t.column("state", .text).notNull().defaults(to: "pending")
            t.column("error", .text)
            t.column("rerun_of", .text)
            t.column("created_by_user_id", .text)
            t.column("started_at", .text)
            t.column("completed_at", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "ci_jobs", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("run_id", .text).notNull().indexed()
            t.column("key", .text).notNull().defaults(to: "")
            t.column("check", .text).notNull().defaults(to: "")
            t.column("position", .integer).notNull().defaults(to: 0)
            t.column("runs_on", .text)
            t.column("needs", .text)
            t.column("matrix", .text)
            t.column("timeout_min", .integer).notNull().defaults(to: 60)
            t.column("status", .text).notNull().defaults(to: "queued")
            t.column("conclusion", .text)
            t.column("reason", .text)
            t.column("runner_device_id", .text).indexed()
            t.column("steps", .text)
            t.column("log_key", .text)
            t.column("log_bytes", .integer).notNull().defaults(to: 0)
            t.column("queued_at", .text)
            t.column("started_at", .text)
            t.column("completed_at", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// #FEED-219: the `composer_drafts` table, mirroring the shape allowlist
    /// (`/api/shapes/composer-drafts`).
    static func createComposerDraftsTable(_ db: Database) throws {
        try db.create(table: "composer_drafts", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("user_id", .text).notNull()
            t.column("team_id", .text).notNull()
            t.column("key", .text).notNull().indexed()
            t.column("text", .text).notNull().defaults(to: "")
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// #EXP-1661: the `skills` table, mirroring the shape allowlist
    /// (`/api/shapes/skills`); the SKILL.md `body` never arrives.
    static func createSkillsTable(_ db: Database) throws {
        try db.create(table: "skills", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("name", .text).notNull().defaults(to: "")
            t.column("description", .text).notNull().defaults(to: "")
            t.column("enabled_by_default", .boolean).notNull().defaults(to: false)
            t.column("created_by_id", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// #EXP-1611: the `pull_request_checks` table, mirroring the shape
    /// allowlist (`/api/shapes/pull-request-checks`).
    static func createPullRequestChecksTable(_ db: Database) throws {
        try db.create(table: "pull_request_checks", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("pull_request_id", .text).notNull().indexed()
            t.column("head_sha", .text).notNull().defaults(to: "")
            t.column("name", .text).notNull().defaults(to: "")
            // queued | in_progress | completed (contract prCheckStatus).
            t.column("status", .text).notNull().defaults(to: "queued")
            t.column("conclusion", .text)
            t.column("required", .boolean).notNull().defaults(to: false)
            t.column("started_at", .text)
            t.column("completed_at", .text)
            t.column("details_url", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// #EXP-1383: the columns v80 adds (table, its shape, the text columns).
    static let agentActorColumns: [(table: String, shape: String, columns: [String])] = [
        ("agents", "agents", ["instructions_updated_at"]),
        ("sessions", "sessions", ["agent_instructions_at", "started_by_agent_id"]),
        ("issues", "issues", ["assignee_agent_id", "creator_agent_id"]),
        ("issue_drafts", "issue-drafts", ["assignee_agent_id"]),
        ("issue_events", "issue-events", ["actor_agent_id"]),
        ("comments", "comments", ["author_agent_id"]),
    ]

    /// NEW-8: the local columns v78 drops (the server drops them in step 4).
    static let newEightDeadColumns: [(table: String, columns: [String])] = [
        ("sessions", [
            "kind", "dispatch", "move_to_device_id", "handoff_restored_at", "caption", "aside",
            "action_id", "action_name", "action_inputs", "spawned_by_session_id",
            "name", "icon", "color", "triggers", "sort_order",
        ]),
        ("session_issues", ["assigned_session_id"]),
        ("pins", ["action_id"]),
    ]

    /// VAPP-110: the `apps` / `app_versions` tables, mirroring the shape
    /// allowlists (`/api/shapes/{apps,app-versions}`). The head `package`
    /// (jsonb) is stored as its JSON text; a version's package never syncs.
    static func createAppsTables(_ db: Database) throws {
        try db.create(table: "apps", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("slug", .text).notNull().defaults(to: "")
            t.column("name", .text).notNull().defaults(to: "")
            t.column("icon", .text)
            t.column("color", .text)
            t.column("description", .text).notNull().defaults(to: "")
            t.column("package", .text)
            t.column("head_version", .integer).notNull().defaults(to: 0)
            t.column("created_by", .text).notNull().defaults(to: "")
            t.column("deleted_at", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "app_versions", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("app_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            t.column("number", .integer).notNull().defaults(to: 0)
            t.column("note", .text)
            t.column("session_id", .text)
            t.column("created_by", .text)
            t.column("created_at", .text).notNull()
        }
    }

    /// #VAPP-235: the local `app_record_outbox` table (never synced).
    static func createAppRecordOutboxTable(_ db: Database) throws {
        try db.create(table: "app_record_outbox", ifNotExists: true) { t in
            t.primaryKey("write_id", .text)
            t.column("seq", .integer).notNull()
            t.column("app_id", .text).notNull().indexed()
            // upsert | delete | batch.
            t.column("call", .text).notNull()
            // The entry's writes as JSON text.
            t.column("writes", .text).notNull().defaults(to: "[]")
            t.column("at", .text).notNull()
            // pending | acked.
            t.column("state", .text).notNull().defaults(to: "pending")
            t.column("acked_at", .text)
        }
    }

    /// VAPP-122: the `app_records` table, mirroring the shape allowlist
    /// (`/api/shapes/app-records`); `data` (jsonb) is stored as its JSON text.
    static func createAppRecordsTable(_ db: Database) throws {
        try db.create(table: "app_records", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("app_id", .text).notNull()
            t.column("team_id", .text).notNull().indexed()
            t.column("kind", .text).notNull().defaults(to: "")
            t.column("data", .text).notNull().defaults(to: "{}")
            t.column("created_by", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.execute(sql: """
            CREATE INDEX IF NOT EXISTS "app_records_on_app_id_kind"
            ON "app_records"("app_id", "kind")
            """)
    }

    /// NEW-3: the `conversations` table, mirroring the shape allowlist
    /// (`/api/shapes/conversations`); `conversation_members` stays server-only.
    static func createConversationsTable(_ db: Database) throws {
        try db.create(table: "conversations", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            // dm | channel | session (contract conversationKind).
            t.column("kind", .text).notNull().defaults(to: "session")
            t.column("session_id", .text).indexed()
            t.column("title", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// NEW-2: the `agents` / `events` / `prompts` tables, mirroring the shape
    /// allowlists (`/api/shapes/{agents,events,prompts}`). jsonb columns
    /// (triggers, payload) are stored as their JSON text; the server-only
    /// columns (`instructions`, `trigger_state`, `body`) never arrive.
    static func createAgentDefinitionTables(_ db: Database) throws {
        try db.create(table: "agents", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("name", .text).notNull().defaults(to: "")
            t.column("icon", .text)
            t.column("color", .text)
            t.column("triggers", .text).notNull().defaults(to: "[]")
            t.column("device_id", .text)
            t.column("cli", .text)
            t.column("account", .text)
            t.column("model", .text)
            t.column("owner_id", .text)
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "events", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("name", .text).notNull().defaults(to: "")
            t.column("payload", .text)
            // session | user | server (contract eventEmitter).
            t.column("emitted_by", .text).notNull().defaults(to: "server")
            t.column("session_id", .text)
            t.column("user_id", .text)
            t.column("created_at", .text).notNull()
        }
        try db.create(table: "prompts", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("name", .text).notNull().defaults(to: "")
            t.column("icon", .text)
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// EXP-1291: the five session-tree tables, mirroring the shape
    /// allowlists (`/api/shapes/{sessions,session-issues,messages,
    /// pull-requests,pull-request-issues}`). jsonb columns (guide, triggers,
    /// blocked, action_inputs, card) are stored as their JSON text; every
    /// bool is `.boolean` so partial updates coerce the wire's "t"/"f".
    static func createSessionTreeTables(_ db: Database) throws {
        try db.create(table: "sessions", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("parent_id", .text).indexed()
            t.column("root_id", .text).notNull().indexed()
            t.column("depth", .integer).notNull().defaults(to: 0)
            // thread | agent (contract sessionKind).
            t.column("kind", .text).notNull().defaults(to: "thread")
            t.column("user_id", .text).notNull()
            t.column("device_id", .text).notNull()
            t.column("cli", .text)
            t.column("account", .text)
            t.column("model", .text)
            t.column("effort", .text)
            t.column("computer_use", .boolean).notNull().defaults(to: false)
            t.column("repository_id", .text)
            t.column("branch", .text)
            // queued | running | idle | ended (contract sessionStatus).
            t.column("status", .text).notNull().defaults(to: "queued")
            t.column("busy", .boolean).notNull().defaults(to: false)
            t.column("needs_input", .boolean).notNull().defaults(to: false)
            t.column("blocked", .text)
            t.column("started_at", .text)
            t.column("last_turn_at", .text)
            t.column("ended_at", .text)
            t.column("shared", .boolean).notNull().defaults(to: false)
            t.column("title", .text)
            t.column("guide", .text)
            t.column("action_id", .text)
            t.column("action_name", .text)
            t.column("action_inputs", .text)
            t.column("spawned_by_session_id", .text)
            t.column("name", .text)
            t.column("icon", .text)
            t.column("color", .text)
            t.column("triggers", .text).notNull().defaults(to: "[]")
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "session_issues", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            // The ROOT session.
            t.column("session_id", .text).notNull().indexed()
            t.column("issue_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            // user | agent (contract sessionIssueSource).
            t.column("source", .text).notNull().defaults(to: "user")
            t.column("added_by", .text)
            t.column("added_by_session_id", .text)
            t.column("sort_order", .double).notNull().defaults(to: 0)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "messages", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("session_id", .text).notNull().indexed()
            t.column("root_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            // user | agent | system (contract messageAuthorKind).
            t.column("author_kind", .text).notNull()
            t.column("author_id", .text)
            t.column("body", .text).notNull().defaults(to: "")
            t.column("card", .text)
            t.column("answered_at", .text)
            t.column("consumed_at", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "pull_requests", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("team_id", .text).notNull().indexed()
            t.column("root_session_id", .text).indexed()
            t.column("session_id", .text)
            t.column("repository_id", .text).notNull()
            t.column("number", .integer).notNull()
            t.column("url", .text).notNull()
            t.column("title", .text)
            t.column("head", .text).notNull()
            t.column("base", .text).notNull()
            t.column("base_pull_request_id", .text)
            // open | closed | merged (contract prState).
            t.column("state", .text).notNull().defaults(to: "open")
            t.column("merged_at", .text)
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
        try db.create(table: "pull_request_issues", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("pull_request_id", .text).notNull().indexed()
            t.column("issue_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            t.column("created_at", .text).notNull()
            t.column("updated_at", .text).notNull()
        }
    }

    /// EXP-1082: the `workflow_events` table — shared by the v1 base schema
    /// and the v55 migration so both converge on one shape.
    static func createWorkflowEventsTable(_ db: Database) throws {
        try db.create(table: "workflow_events", ifNotExists: true) { t in
            t.primaryKey("id", .text)
            t.column("workflow_id", .text).notNull().indexed()
            t.column("team_id", .text).notNull().indexed()
            t.column("node_id", .text)
            t.column("session_id", .text)
            t.column("at", .text).notNull().defaults(to: "")
            t.column("kind", .text).notNull().defaults(to: "")
            t.column("message", .text).notNull().defaults(to: "")
        }
    }

    public func clearAllData(forAccountId accountId: String) async throws {
        guard let pool = lock.withLock({ pools[accountId] }) else { return }
        try await pool.write { db in
            try db.execute(sql: "DELETE FROM electric_offsets")
            // EXP-878: drafts resolve a board — wiped with the rest.
            try db.execute(sql: "DELETE FROM issue_drafts")
            // #FEED-219: the composers' drafts.
            try db.execute(sql: "DELETE FROM composer_drafts")
            // #EXP-1832: the sidebar layout places boards, agents and apps.
            try db.execute(sql: "DELETE FROM sidebar_layout")
            // #EXP-2214: the merge trains (events first), with their repositories.
            try db.execute(sql: "DELETE FROM merge_train_events")
            try db.execute(sql: "DELETE FROM merge_trains")
            // #EXP-2171: the team's repositories.
            try db.execute(sql: "DELETE FROM repositories")
            // #EXP-2363: the cloud devices.
            try db.execute(sql: "DELETE FROM cloud_devices")
            // EXP-1291: the session tree's children before the sessions they
            // hang off, all before the issues they reference.
            try db.execute(sql: "DELETE FROM session_reads")
            try db.execute(sql: "DELETE FROM pull_request_issues")
            // #EXP-1611: a PR's CI rows, wiped with their PR.
            try db.execute(sql: "DELETE FROM pull_request_checks")
            // #EXP-1804: eCode's CI, jobs before their runs.
            try db.execute(sql: "DELETE FROM ci_jobs")
            try db.execute(sql: "DELETE FROM ci_runs")
            try db.execute(sql: "DELETE FROM pull_requests")
            try db.execute(sql: "DELETE FROM messages")
            try db.execute(sql: "DELETE FROM session_issues")
            try db.execute(sql: "DELETE FROM sessions")
            // VAPP-110: the team's apps, their records (VAPP-122) and versions.
            try db.execute(sql: "DELETE FROM app_records")
            try db.execute(sql: "DELETE FROM app_versions")
            try db.execute(sql: "DELETE FROM apps")
            // EXP-481: child before parent, like the issue tables below.
            try db.execute(sql: "DELETE FROM device_worktrees")
            try db.execute(sql: "DELETE FROM devices")
            // NEW-2: agent definitions, events and prompts.
            try db.execute(sql: "DELETE FROM agents")
            try db.execute(sql: "DELETE FROM events")
            try db.execute(sql: "DELETE FROM prompts")
            // #EXP-1661: the team's skills.
            try db.execute(sql: "DELETE FROM skills")
            // #EXP-2329: the team's design systems.
            try db.execute(sql: "DELETE FROM design_system_defaults")
            try db.execute(sql: "DELETE FROM design_system_versions")
            try db.execute(sql: "DELETE FROM design_systems")
            try db.execute(sql: "DELETE FROM notifications")
            try db.execute(sql: "DELETE FROM issue_events")
            try db.execute(sql: "DELETE FROM issue_subscribers")
            try db.execute(sql: "DELETE FROM attachments")
            try db.execute(sql: "DELETE FROM comments")
            try db.execute(sql: "DELETE FROM issue_labels")
            // EXP-736: relation rows reference issues from both sides.
            try db.execute(sql: "DELETE FROM issue_relations")
            // EXP-314: must be wiped with everything else — a "Resync now" that
            // left stale status rows behind would keep resolving issues into
            // statuses the server has since renamed or deleted.
            try db.execute(sql: "DELETE FROM issue_statuses")
            try db.execute(sql: "DELETE FROM issues")
            try db.execute(sql: "DELETE FROM labels")
            try db.execute(sql: "DELETE FROM boards")
            try db.execute(sql: "DELETE FROM team_members")
            try db.execute(sql: "DELETE FROM team_invites")
            try db.execute(sql: "DELETE FROM teams")
            try db.execute(sql: "DELETE FROM users")
        }
    }
}
