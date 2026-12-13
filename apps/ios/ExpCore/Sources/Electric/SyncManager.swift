import Foundation
import GRDB
import os

private let logger = Logger(subsystem: "at.exponential", category: "SyncManager")

// One TanStack Start instance, one shape protocol for every client.
// Web uses @electric-sql/client; iOS and Android implement the same wire
// format by hand. See packages/electric-protocol/README.md for the contract.
//
// Multi-account: each signed-in account runs its own set of 23 shape Tasks in
// parallel, each writing to that account's per-account SQLite pool. There is
// no global active account here — sign-out on one account just cancels its
// pipeline without affecting any others.
public final class SyncManager: @unchecked Sendable {
    private let auth: AuthRepository
    public let db: DatabaseManager

    private let lock = NSLock()
    private var pipelines: [String: [Task<Void, Never>]] = [:]
    // EXP-656: the URLSession each account's 23 shapes share, so a park can
    // `invalidateAndCancel()` it (which is what actually kills the in-flight
    // long-polls and drops their sockets) and a relaunch can invalidate the
    // one it replaces — every restart used to build a new session and leak the
    // old one, holding its zombie connections open.
    private var sessions: [String: URLSession] = [:]
    private var observationTask: Task<Void, Never>?
    // Accounts with a resync in flight — a concurrent second resync would
    // relaunch the pipeline and overwrite `pipelines[accountId]`, orphaning
    // 23 uncancellable shape Tasks (duplicate long-polls racing the wipe).
    private var resyncing: Set<String> = []
    // Parked-ness + the last all-account restart stamp, as the pure rule in
    // SyncLifecycle.swift. Lock-guarded like everything else here: the scene
    // callbacks arrive on the main actor while the restart itself runs off it.
    private var lifecycle = SyncLifecycleState()

    /// Floor between all-account restarts. Waking up and regaining the network
    /// co-fire on resume (the path monitor reports the transition just as the
    /// scene activates) — collapse the pair into one restart.
    private static let restartAllFloor: TimeInterval = 5

    public init(auth: AuthRepository, db: DatabaseManager) {
        self.auth = auth
        self.db = db
        SessionChildren.shared.configure(auth: auth, db: db)
    }

    public func start() {
        // Self-heal, once per launch: collapse signed-out account records whose
        // instance already has a signed-in one (the duplicate "Signed out" server
        // row a re-login after a server-side account deletion used to strand).
        // Here rather than in the reconcile tick because it is a one-shot repair,
        // and here rather than in AuthRepository.init because the app wires
        // `reclaimLocalCache` in between, so the dropped record's local DB goes too.
        auth.pruneDuplicateSignedOutAccounts()
        observationTask = Task { [weak self] in
            guard let self else { return }
            // Snapshot of the signed-in accountIds we've launched pipelines for.
            var running: Set<String> = []

            // Spin once immediately so the active account's shapes start before
            // the first poll tick (matches the previous launch-on-start behavior).
            self.reconcile(running: &running)

            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                self.reconcile(running: &running)
            }
        }
    }

    public func stop() {
        observationTask?.cancel()
        observationTask = nil
        cancelAll()
    }

    public func signOut(accountId: String) async {
        // With per-account DBs and per-account pipelines, signing out just
        // cancels that one account's shape tasks. The local cache outlives the
        // sign-out only for a row that is still the instance's re-login target:
        // a signed-out DUPLICATE (same instance already has a signed-in row) is
        // dropped together with its cache by the launch prune below. Full
        // deletion on demand: DatabaseManager.deleteFiles(forAccountId:) from
        // Settings.
        let tasks = lock.withLock { pipelines.removeValue(forKey: accountId) ?? [] }
        for task in tasks { task.cancel() }
        discardSession(accountId: accountId)
    }

    /// Full local resync ("Resync now"): cancel the account's pipeline, purge
    /// any URL-cached shape responses (poisoned-cache guard), wipe every synced
    /// row + saved offset, then relaunch so all 23 shapes refetch from scratch.
    public func resync(accountId: String) async {
        // Serialize per account: bail if a resync is already running so a
        // double-trigger can never launch a second pipeline over the first.
        let alreadyResyncing = lock.withLock { !resyncing.insert(accountId).inserted }
        if alreadyResyncing {
            SyncDebug.shared.log("[resync] already in flight for account, ignoring")
            return
        }
        defer { lock.withLock { _ = resyncing.remove(accountId) } }

        let tasks = lock.withLock { pipelines.removeValue(forKey: accountId) ?? [] }
        for task in tasks { task.cancel() }
        // Give any in-flight batch write a beat to drain before wiping.
        try? await Task.sleep(for: .milliseconds(250))
        URLCache.shared.removeAllCachedResponses()
        do {
            try await db.clearAllData(forAccountId: accountId)
        } catch {
            logger.error("Resync: clearAllData failed for \(accountId, privacy: .public): \(error.localizedDescription)")
            SyncDebug.shared.log("[resync] clearAllData failed: \(error.localizedDescription)")
        }
        // Report instead of no-op: a missing token or a pool-open/migration
        // failure here is exactly the silent blackout §9.1 chased — surface it
        // so "Resync now" tells the user (and us) why nothing happened.
        guard auth.accounts.first(where: { $0.id == accountId })?.token != nil else {
            SyncDebug.shared.reportFatal("Resync couldn't relaunch: no auth token for this account")
            return
        }
        let pool: DatabasePool
        do {
            pool = try db.pool(forAccountId: accountId)
        } catch {
            logger.error("Resync: pool open failed for \(accountId, privacy: .public): \(error.localizedDescription)")
            SyncDebug.shared.reportFatal("Resync couldn't open the local database: \(error.localizedDescription)")
            return
        }
        SyncDebug.shared.log("[resync] wiped local data, relaunching pipeline")
        launchPipeline(accountId: accountId, pool: pool)
    }

    /// Cancel + relaunch an account's shape pipeline WITHOUT wiping local
    /// data. Used after a membership change (e.g. accepting an invite):
    /// every shape's where clause is derived server-side from membership,
    /// so in-flight live long-polls keep the old scope until they
    /// drain (up to ~60s). Relaunching re-requests immediately — Electric
    /// 409s each rotated shape and the client refetches atomically via the
    /// needs_refetch path, so the new team appears in seconds. This is
    /// the iOS analog of the web join gate's hard reload.
    public func restartPipeline(accountId: String, reason: String = "membership change") async {
        // Reuse the resync guard: a concurrent resync/restart would relaunch
        // the pipeline over this one and orphan 23 uncancellable shape Tasks.
        let alreadyBusy = lock.withLock { !resyncing.insert(accountId).inserted }
        if alreadyBusy {
            SyncDebug.shared.log("[restart] resync/restart already in flight, ignoring")
            return
        }
        defer { lock.withLock { _ = resyncing.remove(accountId) } }

        let tasks = lock.withLock { pipelines.removeValue(forKey: accountId) ?? [] }
        for task in tasks { task.cancel() }
        // Give any in-flight batch write a beat to drain before relaunching.
        try? await Task.sleep(for: .milliseconds(250))
        guard auth.accounts.first(where: { $0.id == accountId })?.token != nil,
              let pool = try? db.pool(forAccountId: accountId) else { return }
        SyncDebug.shared.log("[restart] relaunching pipeline (\(reason))")
        launchPipeline(accountId: accountId, pool: pool)
    }

    // MARK: - Leaving a team (#FEED-328)

    /// The tables the shapes write, in launch order (`launchPipeline`): the
    /// "synced tables" of fixtures/team-leave.json. Local-only tables
    /// (`electric_offsets`, outboxes) are never listed.
    public static let shapeTables = [
        "teams", "boards", "issues", "labels", "issue_labels", "users", "team_members", "team_invites",
        "comments", "attachments", "notifications", "issue_events", "issue_subscribers", "issue_statuses",
        "devices", "device_worktrees", "issue_relations", "issue_drafts", "sessions", "session_issues",
        "messages", "pull_requests", "pull_request_issues", "session_reads", "agents", "events", "prompts",
        "apps", "app_versions", "app_records", "pull_request_checks", "skills", "composer_drafts",
        "ci_runs", "ci_jobs", "sidebar_layout", "repositories", "merge_trains", "merge_train_events",
        "design_systems", "design_system_versions", "design_system_defaults", "cloud_devices",
    ]

    /// #FEED-328 (team-leave.json): after the viewer's own leave succeeded,
    /// drop the team from this account's store in ONE write, so it leaves the
    /// team list, the switcher and Needs you at once; the caller then
    /// `restartPipeline`s so the rotated shapes re-snapshot it out for good.
    public func dropLeftTeam(accountId: String, teamId: String) async throws {
        let pool = try db.pool(forAccountId: accountId)
        try await pool.write { db in
            let tables = try Self.shapeTables.filter { try db.tableExists($0) }.map {
                TeamLeave.SyncedTable(name: $0, columns: try db.columns(in: $0).map(\.name))
            }
            for drop in teamLeaveDrops(tables: tables) {
                try db.execute(sql: "DELETE FROM \(drop.table) WHERE \(drop.column) = ?", arguments: [teamId])
            }
        }
    }

    // MARK: - Wake / connectivity kicks (EXP-264, EXP-656)

    /// The scene left the foreground: PARK, immediately (EXP-656). Every
    /// account's shape tasks are cancelled and its session invalidated, so the
    /// 23 long-polls are torn down instead of being carried into suspension on
    /// sockets the OS then kills silently — the shape of the "stale for 5-10s
    /// after coming back" report, and Electric's own client contract
    /// (packages/electric-protocol/README.md §4).
    ///
    /// There is deliberately no grace window: a "park after N seconds" timer
    /// runs on a clock that stops in deep sleep, so on the phones that need it
    /// most it never fires at all.
    public func sceneDidEnterBackground() {
        let action = lock.withLock { () -> SyncLifecycleAction in
            let outcome = lifecycle.onBackground()
            lifecycle = outcome.state
            return outcome.action
        }
        guard action == .park else { return }
        parkPipelines()
    }

    /// The scene became active again. A parked manager relaunches every
    /// signed-in account right away on a FRESH session — no drain sleep (there
    /// is nothing in flight to drain: the park cancelled it) and no restart
    /// floor, since the user is waiting on exactly this. Every fresh `run()`
    /// starts with `confirmFreshness = true`, so the resume is a non-live
    /// catch-up poll per shape by construction.
    public func sceneDidBecomeActive() {
        let action = lock.withLock { () -> SyncLifecycleAction in
            let outcome = lifecycle.onForeground(now: Date())
            lifecycle = outcome.state
            return outcome.action
        }
        guard action == .relaunchAll else { return }
        SyncDebug.shared.log("[lifecycle] foreground: relaunching parked pipelines")
        Task { [weak self] in
            self?.relaunchAllNow(reason: "app became active")
        }
    }

    /// Cancel every account's shape tasks and invalidate its session, keeping
    /// the `pipelines` keys (with empty task arrays) so a parked account is
    /// still a known one — the reconcile tick tracks its own `running` set and
    /// launches nothing new while backgrounded.
    private func parkPipelines() {
        let snapshot = lock.withLock { () -> ([String: [Task<Void, Never>]], [URLSession]) in
            let tasks = pipelines
            for accountId in pipelines.keys { pipelines[accountId] = [] }
            let openSessions = Array(sessions.values)
            sessions.removeAll()
            return (tasks, openSessions)
        }
        for (_, tasks) in snapshot.0 { tasks.forEach { $0.cancel() } }
        // Cancelling the Tasks unwinds the loops; invalidating the session is
        // what closes the sockets those loops are parked on.
        for session in snapshot.1 { session.invalidateAndCancel() }
        SyncDebug.shared.log("[lifecycle] parked \(snapshot.0.count) pipeline(s) on background")
    }

    /// Relaunch every signed-in account's pipeline NOW (the foreground path).
    /// Unlike `restartPipeline` there is no 250ms drain wait: the park already
    /// cancelled everything, and the whole point is to be back on the wire
    /// before the user has finished looking at the screen.
    private func relaunchAllNow(reason: String) {
        for accountId in auth.accounts.filter({ $0.token != nil }).map(\.id) {
            // A resync/restart in flight owns this account's pipeline and will
            // launch its own — stepping in would orphan 23 uncancellable tasks.
            let busy = lock.withLock { resyncing.contains(accountId) }
            if busy { continue }
            guard let pool = try? db.pool(forAccountId: accountId) else { continue }
            let tasks = lock.withLock { pipelines.removeValue(forKey: accountId) ?? [] }
            for task in tasks { task.cancel() }
            SyncDebug.shared.log("[restart-all] relaunching pipeline (\(reason))")
            launchPipeline(accountId: accountId, pool: pool)
        }
    }

    /// Cancel + relaunch EVERY signed-in account's pipeline without wiping
    /// anything — the multi-account form of `restartPipeline`, for events that
    /// invalidate every account's sockets at once (regaining the network, a
    /// path change). Serial on purpose: each account's restart drains its own
    /// in-flight batch write before relaunching. Foregrounding does NOT come
    /// through here since EXP-656 — it takes the immediate path above.
    public func restartAllPipelines(reason: String) async {
        let action = lock.withLock { () -> SyncLifecycleAction in
            let outcome = lifecycle.onNetworkEdge(now: Date(), floor: Self.restartAllFloor)
            lifecycle = outcome.state
            return outcome.action
        }
        guard action == .relaunchAll else {
            // Parked (backgrounded — the resume relaunches), or one just ran.
            SyncDebug.shared.log("[restart-all] skipped (\(reason))")
            return
        }
        SyncDebug.shared.log("[restart-all] \(reason)")
        // Same source of truth as `reconcile()`: accounts holding a token.
        for accountId in auth.accounts.filter({ $0.token != nil }).map(\.id) {
            await restartPipeline(accountId: accountId, reason: reason)
        }
    }

    /// Wait up to ~5s for the active account's teams shape to land its
    /// initial snapshot. Live sync runs automatically — this exists so UI
    /// loading indicators have a meaningful signal to wait on. Resolves the
    /// active account's pool directly via `db.pool(forAccountId:)`.
    public func initialSync() async {
        guard let activeId = auth.activeAccountId,
              let pool = try? db.pool(forAccountId: activeId) else { return }
        let start = Date()
        while Date().timeIntervalSince(start) < 5 {
            let hasData = (try? await pool.read { db in
                try TeamEntity.fetchCount(db) > 0
            }) ?? false
            if hasData { return }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    // MARK: - Reconciliation

    private func reconcile(running: inout Set<String>) {
        applyInvalidatedSessions()
        let signedIn = Set(auth.accounts.filter { $0.token != nil }.map { $0.id })

        // Cancel pipelines for accounts no longer signed in.
        for accountId in running.subtracting(signedIn) {
            cancelPipeline(accountId: accountId)
            running.remove(accountId)
        }

        // Launch pipelines for newly signed-in accounts.
        for accountId in signedIn.subtracting(running) {
            do {
                let pool = try db.pool(forAccountId: accountId)
                launchPipeline(accountId: accountId, pool: pool)
                running.insert(accountId)
            } catch {
                // Pool open == running GRDB migrations. A throw here (the §9.1
                // duplicate-column blackout) previously vanished into os.Logger
                // and left the diagnostics screen showing "no shape activity".
                // Surface it as a fatal so it's never silent again.
                logger.error(
                    "Failed to open DB pool for account \(accountId, privacy: .public): \(error.localizedDescription)"
                )
                SyncDebug.shared.reportFatal("Local database open/migration failed: \(error.localizedDescription)")
            }
        }
    }

    /// Turn a tripped `SessionGate` entry into a local sign-out of that one
    /// account. Runs at the head of every reconcile tick because that is also
    /// where the resulting tokenless account gets its pipeline cancelled — one
    /// pass takes the app from "401ing forever" to LoginView. Entries are
    /// CONSUMED, so signing back into the same account is not undone by a stale
    /// gate entry, and the local DB is left alone (the same "resume offline
    /// browsing" stance `signOut(accountId:)` documents).
    private func applyInvalidatedSessions() {
        for accountId in SessionGate.shared.consumeAll() {
            guard auth.accounts.contains(where: { $0.id == accountId && $0.token != nil }) else {
                continue
            }
            SyncDebug.shared.log("[auth] session rejected by server, signing this account out")
            auth.signOutLocally(accountId: accountId)
        }
    }

    private func cancelAll() {
        let snapshot = lock.withLock { () -> ([String: [Task<Void, Never>]], [URLSession]) in
            let copy = pipelines
            pipelines.removeAll()
            let openSessions = Array(sessions.values)
            sessions.removeAll()
            return (copy, openSessions)
        }
        for (_, tasks) in snapshot.0 { tasks.forEach { $0.cancel() } }
        for session in snapshot.1 { session.invalidateAndCancel() }
    }

    private func cancelPipeline(accountId: String) {
        let tasks = lock.withLock { pipelines.removeValue(forKey: accountId) ?? [] }
        for task in tasks { task.cancel() }
        // EXP-656: the account is gone from the pipeline set, so its session has
        // nothing left to serve — invalidate it instead of leaking it.
        discardSession(accountId: accountId)
        logger.info("Cancelled shape pipeline for account \(accountId, privacy: .public)")
    }

    /// Invalidate (and forget) an account's shape session.
    private func discardSession(accountId: String) {
        let session = lock.withLock { sessions.removeValue(forKey: accountId) }
        session?.invalidateAndCancel()
    }

    // MARK: - Per-account shape launch

    private func launchPipeline(accountId: String, pool: DatabasePool) {
        logger.info("Launching live shape sync (39 shapes) for account \(accountId, privacy: .public)")
        // A visible "we got past pool open + migrations and started polling"
        // marker in the diagnostics log — the positive counterpart to the
        // fatal path above (§9.1: pipeline launched must never be ambiguous).
        SyncDebug.shared.log("[pipeline] launched 39 shapes")
        SyncDebug.shared.clearFatal()

        let auth = self.auth
        // Per-account credential providers: read the specific account's URL +
        // token from AuthRepository at call time, so a token refresh or a
        // sign-out picked up by the next poll naturally flows through.
        let baseUrl: @Sendable () -> String? = {
            auth.accounts.first { $0.id == accountId }?.instanceUrl
        }
        let token: @Sendable () -> String? = {
            auth.accounts.first { $0.id == accountId }?.token
        }

        // ONE session for all 23 shapes of this account (EXP-304). Per shape it
        // meant 23 separate connections, so every launch fired 23 simultaneous
        // cold DNS lookups + TLS handshakes at the same host — the storm behind
        // "~10s before fresh data shows up". Sharing lets URLSession negotiate
        // HTTP/2 and multiplex them over a single connection. Per ACCOUNT, not
        // global: the session is cookie-less by design and that is a
        // cross-account leak guard (see makeShapeSession).
        //
        // EXP-656: the session this one replaces is invalidated rather than
        // dropped on the floor. Every restart used to build a fresh one and
        // leave the old one alive with its connections (and any long-poll a
        // cancelled Task hadn't unwound yet) open.
        let session = makeShapeSession()
        let replaced = lock.withLock { () -> URLSession? in
            let previous = sessions[accountId]
            sessions[accountId] = session
            return previous
        }
        replaced?.invalidateAndCancel()

        var tasks: [Task<Void, Never>] = []
        tasks.append(makeShapeTask(
            name: "teams", path: "/api/shapes/teams", table: "teams",
            type: TeamEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "boards", path: "/api/shapes/boards", table: "boards",
            type: BoardEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "issues", path: "/api/shapes/issues", table: "issues",
            type: IssueEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "labels", path: "/api/shapes/labels", table: "labels",
            type: LabelEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "issue-labels", path: "/api/shapes/issue-labels", table: "issue_labels",
            type: IssueLabelEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "users", path: "/api/shapes/users", table: "users",
            type: UserEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "team-members", path: "/api/shapes/team-members", table: "team_members",
            type: TeamMemberEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "team-invites", path: "/api/shapes/team-invites", table: "team_invites",
            type: TeamInviteEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "comments", path: "/api/shapes/comments", table: "comments",
            type: CommentEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "attachments", path: "/api/shapes/attachments", table: "attachments",
            type: AttachmentEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "notifications", path: "/api/shapes/notifications", table: "notifications",
            type: NotificationEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "issue-events", path: "/api/shapes/issue-events", table: "issue_events",
            type: IssueEventEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "issue-subscribers", path: "/api/shapes/issue-subscribers", table: "issue_subscribers",
            type: IssueSubscriberEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // EXP-314: custom issue statuses — team-scoped like labels.
        tasks.append(makeShapeTask(
            name: "issue-statuses", path: "/api/shapes/issue-statuses", table: "issue_statuses",
            type: IssueStatusEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // EXP-481: the per-user device registry + its worktree inventory —
        // own rows plus teammates' team-shared server rows (scope is
        // server-side; online-ness derives from last_seen_at client-side).
        tasks.append(makeShapeTask(
            name: "devices", path: "/api/shapes/devices", table: "devices",
            type: DeviceEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "device-worktrees", path: "/api/shapes/device-worktrees", table: "device_worktrees",
            type: DeviceWorktreeEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // EXP-736: issue relations — a board-scoped child of the SOURCE issue,
        // the 19th shape.
        tasks.append(makeShapeTask(
            name: "issue-relations", path: "/api/shapes/issue-relations", table: "issue_relations",
            type: IssueRelationEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        // EXP-878: issue drafts — static per user (`user_id = me`),
        // the 21st shape. A row renders only where its board resolves.
        tasks.append(makeShapeTask(
            name: "issue-drafts", path: "/api/shapes/issue-drafts", table: "issue_drafts",
            type: IssueDraftEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        // EXP-1291: the session tree — chats, agents and their
        // sub-sessions (`shared OR user_id = me` within the member's teams),
        // their issues, the Conversation, and the PRs that left `issues`.
        // #EXP-2744: the ROOTS sync whole (they own only the roots of the
        // table); the CHILDREN load on demand (`SessionChildren`) and the
        // `sessions` stream, changes only, keeps the held ones current.
        tasks.append(makeShapeTask(
            name: "session-roots", path: "/api/shapes/session-roots", table: "sessions",
            type: SessionEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session, scope: #""parent_id" IS NULL"#
        ))
        tasks.append(makeShapeTask(
            name: "session-children", path: "/api/shapes/sessions", table: "sessions",
            type: SessionEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session, changesOnly: true
        ))
        tasks.append(makeShapeTask(
            name: "session-issues", path: "/api/shapes/session-issues", table: "session_issues",
            type: SessionIssueEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "messages", path: "/api/shapes/messages", table: "messages",
            type: MessageEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "pull-requests", path: "/api/shapes/pull-requests", table: "pull_requests",
            type: PullRequestEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "pull-request-issues", path: "/api/shapes/pull-request-issues", table: "pull_request_issues",
            type: PullRequestIssueEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // EXP-1323: the viewer's read marks — static per user like issue drafts.
        tasks.append(makeShapeTask(
            name: "session-reads", path: "/api/shapes/session-reads", table: "session_reads",
            type: SessionReadEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        // NEW-2: agent DEFINITIONS (a member's conversation with one is a
        // `sessions` row with `agent_id`), the team's events, and the saved
        // prompts that replace actions (NEW-8: the legacy `actions` shape is
        // no longer subscribed). All team-scoped; `instructions`,
        // `trigger_state` and prompt `body` stay server-only.
        tasks.append(makeShapeTask(
            name: "agents", path: "/api/shapes/agents", table: "agents",
            type: AgentDefinitionEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "events", path: "/api/shapes/events", table: "events",
            type: EventEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "prompts", path: "/api/shapes/prompts", table: "prompts",
            type: PromptEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        // #EXP-1730: `conversations` is no longer subscribed: a message names
        // its session (`messages.session_id`) and the list digest rides on
        // `sessions.digest` (v103 drops the local table).

        // VAPP-110: the team's apps (the head package rides along, so the
        // editor's preview repaints on every upsert) and their versions'
        // metadata (31st and 32nd shapes).
        tasks.append(makeShapeTask(
            name: "apps", path: "/api/shapes/apps", table: "apps",
            type: AppEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "app-versions", path: "/api/shapes/app-versions", table: "app_versions",
            type: AppVersionEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // VAPP-122: the apps' RECORDS (the `records:<kind>` bindings read them;
        // trash never syncs).
        tasks.append(makeShapeTask(
            name: "app-records", path: "/api/shapes/app-records", table: "app_records",
            type: AppRecordEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-1611: CI on every PR of the member's teams (33rd shape): the
        // chat header's Checks submenu reads them.
        tasks.append(makeShapeTask(
            name: "pull-request-checks", path: "/api/shapes/pull-request-checks", table: "pull_request_checks",
            type: PullRequestCheckEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-1661: the team's skills (34th shape; `body` stays server-only):
        // Settings › Skills, the + menu pick, the agent page.
        tasks.append(makeShapeTask(
            name: "skills", path: "/api/shapes/skills", table: "skills",
            type: SkillEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        // #FEED-219: every composer's draft — static per user like issue drafts
        // (35th shape). A server without it answers 404 and the shape just
        // asks again later (#EXP-1623); the others never wait on it.
        tasks.append(makeShapeTask(
            name: "composer-drafts", path: "/api/shapes/composer-drafts", table: "composer_drafts",
            type: ComposerDraftEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-1617 / #EXP-1804: eCode's own CI, member-only by team (36th and
        // 37th shapes): the run page and a device's CI runner section read
        // them; logs never sync (`ci.log`).
        tasks.append(makeShapeTask(
            name: "ci-runs", path: "/api/shapes/ci-runs", table: "ci_runs",
            type: CiRunEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "ci-jobs", path: "/api/shapes/ci-jobs", table: "ci_jobs",
            type: CiJobEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-1832: the member's sidebar layout — static per user like issue drafts
        // (38th shape). Phones only read it: the board pickers and the Apps
        // list fold its folders.
        tasks.append(makeShapeTask(
            name: "sidebar-layout", path: "/api/shapes/sidebar-layout", table: "sidebar_layout",
            type: SidebarLayoutEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-2171: the team's repositories, member-only by team (39th
        // shape): the Teams tab's repository rows and the repo pages' slugs.
        tasks.append(makeShapeTask(
            name: "repositories", path: "/api/shapes/repositories", table: "repositories",
            type: RepositoryEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-2214: the merge queue's runs and history, member-only by team
        // (40th and 41st shapes): the CI page's Merge queue tab and the run
        // page's What happened.
        tasks.append(makeShapeTask(
            name: "merge-trains", path: "/api/shapes/merge-trains", table: "merge_trains",
            type: MergeTrainEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "merge-train-events", path: "/api/shapes/merge-train-events", table: "merge_train_events",
            type: MergeTrainEventEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-2329: the team's design systems (draft included), their
        // published versions (no document) and the defaults, member-only by
        // team: Settings › Design systems and its editor.
        tasks.append(makeShapeTask(
            name: "design-systems", path: "/api/shapes/design-systems", table: "design_systems",
            type: DesignSystemEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "design-system-versions", path: "/api/shapes/design-system-versions",
            table: "design_system_versions",
            type: DesignSystemVersionEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        tasks.append(makeShapeTask(
            name: "design-system-defaults", path: "/api/shapes/design-system-defaults",
            table: "design_system_defaults",
            type: DesignSystemDefaultEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))
        // #EXP-2363: the member's cloud device and the ones shared with their
        // teams (cloud-device.json; `host_id`, `flags`, `vm_state` stay
        // server-side): the device pages' cloud card.
        tasks.append(makeShapeTask(
            name: "cloud-devices", path: "/api/shapes/cloud-devices", table: "cloud_devices",
            type: CloudDeviceEntity.self, accountId: accountId, pool: pool, baseUrl: baseUrl, token: token,
            session: session
        ))

        lock.withLock { pipelines[accountId] = tasks }
    }

    private func makeShapeTask<T: Codable & FetchableRecord & PersistableRecord & Sendable>(
        name: String, path: String, table: String, type: T.Type,
        accountId: String,
        pool: DatabasePool,
        baseUrl: @escaping @Sendable () -> String?,
        token: @escaping @Sendable () -> String?,
        session: URLSession,
        scope: String? = nil,
        changesOnly: Bool = false
    ) -> Task<Void, Never> {
        assert(Self.shapeTables.contains(table), "\(table) missing from SyncManager.shapeTables (#FEED-328)")
        var onFreshStream: (@Sendable () async -> Void)?
        if changesOnly {
            onFreshStream = { await SessionChildren.shared.streamStarted(accountId: accountId) }
        }
        let applyMessages: @Sendable (Database, [ShapeMessage<T>]) throws -> Void = { db, messages in
            // #EXP-2744: a subset snapshot in flight may be older than what
            // this batch writes into `sessions`.
            if table == "sessions" {
                let ids: [String] = messages.compactMap { $0.key.flatMap(electricKeyId) }
                SessionChildren.shared.streamTouched(accountId: accountId, ids: ids)
            }
            try ExpCore.applyMessages(messages, name: name, table: table, scope: scope, db: db)
        }
        let client = ShapeClient<T>(
            shapeName: name,
            urlPath: path,
            accountId: accountId,
            baseUrlProvider: baseUrl,
            tokenProvider: token,
            pool: pool,
            session: session,
            changesOnly: changesOnly,
            onFreshStream: onFreshStream,
            applyMessages: applyMessages
        )
        return Task {
            do {
                try await client.run()
            } catch is CancellationError {
                // Expected on sign-out / stop()
            } catch {
                logger.error("[\(name)] shape task ended: \(error.localizedDescription)")
            }
        }
    }
}

// One transaction per long-poll batch — never one transaction per row.
// Per-row writes from the concurrent shape loops were what starved the GRDB
// writer and forced live sync off in the first place. Keep batched.
// Internal (not private) so the tolerant-apply tests can drive it against a
// real in-memory pool.
// #EXP-2744: `scope` = the rows of `table` this shape owns (a SQL predicate,
// nil = all of them): a refetch replaces only those (`session-roots` owns the
// roots of `sessions`, the children are `SessionChildren`'s).
func applyBatch<T: PersistableRecord & Sendable>(
    messages: [ShapeMessage<T>], name: String, table: String, pool: DatabasePool,
    offset: ElectricOffset? = nil, scope: String? = nil
) async throws {
    guard !messages.isEmpty || offset != nil else { return }
    try await pool.write { gdb in
        // EXP-1358: the shape's new offset lands in the SAME commit as the
        // rows it covers — one observation tick per poll, and a quit between
        // the two writes can no longer replay a batch it already applied.
        if let offset { try offset.save(gdb) }
        try applyMessages(messages, name: name, table: table, scope: scope, db: gdb)
    }
}

/// One batch of a response, inside the response's transaction (#ERR-54:
/// `ShapeClient.applyBody` hands a response over `shapeApplyBatch` messages
/// at a time).
func applyMessages<T: PersistableRecord & Sendable>(
    _ messages: [ShapeMessage<T>], name: String, table: String, scope: String? = nil, db gdb: Database
) throws {
    for message in messages {
        switch message {
        case let .insert(_, value):
            try value.save(gdb)
        case let .update(_, value):
            try value.save(gdb)
        case let .partialUpdate(key, columnData):
            try applyPartialUpdate(name: name, key: key, columnData: columnData, table: table, db: gdb)
        case let .delete(key, value):
            if let value {
                try value.delete(gdb)
            } else {
                try deleteByKey(key: key, table: table, db: gdb)
            }
        case .upToDate:
            break
        case .mustRefetch:
            try gdb.execute(sql: "DELETE FROM \(table)" + (scope.map { " WHERE \($0)" } ?? ""))
        }
    }
}

// Delete a row by its Electric key when the message carries no value. Handles
// composite primary keys (e.g. issue_labels has no surrogate `id`): the key
// encodes each PK value as a `/`-separated, quoted segment after the table
// segment, in PK-column order — `"public"."issue_labels"/"<issue_id>"/"<label_id>"`.
private func deleteByKey(key: String, table: String, db: Database) throws {
    let pkColumns = (try? db.primaryKey(table).columns) ?? []
    let values = parseKeyComponents(key)
    guard !pkColumns.isEmpty, values.count == pkColumns.count else { return }
    let whereClause = pkColumns.map { "\"\($0)\" = ?" }.joined(separator: " AND ")
    try db.execute(sql: "DELETE FROM \"\(table)\" WHERE \(whereClause)",
                   arguments: StatementArguments(values))
}

// Value segments of an Electric key (everything after the table segment), unquoted.
private func parseKeyComponents(_ key: String) -> [String] {
    let parts = key.split(separator: "/").map(String.init)
    guard parts.count > 1 else { return [] }
    return parts.dropFirst().map { $0.trimmingCharacters(in: CharacterSet(charactersIn: "\"")) }
}

// Per-table schema snapshot (primary-key columns + full column set), read once
// via GRDB's PRAGMA-backed introspection and cached for the app run. Keyed by
// table name only — every account's DB runs the same migrations, so the schema
// is identical across pools. Lock-guarded because concurrent shape loops (across
// accounts) can populate it in parallel.
private final class SchemaCache: @unchecked Sendable {
    static let shared = SchemaCache()
    private let lock = NSLock()
    private var tables: [String: (pk: [String], cols: Set<String>, boolCols: Set<String>)] = [:]

    func schema(for table: String, db: Database) throws -> (pk: [String], cols: Set<String>, boolCols: Set<String>) {
        if let cached = lock.withLock({ tables[table] }) { return cached }
        let columnInfos = try db.columns(in: table)
        let pk = try db.primaryKey(table).columns
        let cols = Set(columnInfos.map(\.name))
        // Boolean columns need explicit t/true/1//f/false/0 mapping on the
        // partial-update path: a raw wire "true" isn't numeric text, so SQLite
        // affinity would store it AS TEXT in the INTEGER-affinity BOOLEAN column
        // and GRDB's Bool read would then fail. Every bool column is declared
        // `.boolean` → "BOOLEAN" in the migration DDL.
        let boolCols = Set(columnInfos.filter { $0.type.uppercased().contains("BOOL") }.map(\.name))
        let entry = (pk: pk, cols: cols, boolCols: boolCols)
        lock.withLock { tables[table] = entry }
        return entry
    }
}

private func applyPartialUpdate(name: String, key: String, columnData: Data, table: String, db: Database) throws {
    // Resolve the local schema once per table (cached). If it can't be read the
    // table is genuinely absent — there's no safe row to target, so skip.
    guard let schema = try? SchemaCache.shared.schema(for: table, db: db) else { return }
    // Only single-`id` tables get partial updates here; composite-PK tables
    // (e.g. issue_labels) are insert/delete-only — skip rather than run a
    // `WHERE id` the table doesn't have.
    guard schema.pk == ["id"] else { return }
    guard let id = parseIdFromKey(key) else { return }
    guard let columns = try? JSONSerialization.jsonObject(with: columnData) as? [String: Any] else { return }

    // Filter the SET columns to those this build's schema actually has. A
    // partial touching a server-only column (e.g. users.onboarding_completed_at
    // on a build whose users table predates it) used to throw `no such column`,
    // abort the batch transaction before the offset save, and refail forever.
    // Now unknown columns are dropped + reported; a pure-unknown partial is a
    // no-op so the offset still advances.
    var known: [String: Any] = [:]
    var unknown: [String] = []
    for (col, val) in columns where col != "id" {
        if schema.cols.contains(col) {
            known[col] = val
        } else {
            unknown.append(col)
        }
    }
    if !unknown.isEmpty {
        SyncDebug.shared.reportDroppedColumns(name: name, columns: unknown)
    }
    guard !known.isEmpty else { return }

    let setClauses = known.keys.sorted().map { "\"\($0)\" = :\($0)" }
    let sql = "UPDATE \"\(table)\" SET \(setClauses.joined(separator: ", ")) WHERE \"id\" = :_pk_id"

    // Partial payloads are the RAW Electric wire values (strings). SQLite column
    // affinity converts numeric text for INTEGER/REAL columns, and TEXT columns
    // keep the exact bytes — so a title that merely looks numeric/boolean is
    // never corrupted. BOOLEAN columns are the exception (see sqlValue): a wire
    // "true" must map to a real Bool binding, not TEXT, or GRDB's read fails.
    var args: [String: (any DatabaseValueConvertible)?] = ["_pk_id": id]
    for (col, val) in known {
        args[col] = sqlValue(from: val, isBoolean: schema.boolCols.contains(col))
    }
    try db.execute(sql: sql, arguments: StatementArguments(args))
}

private func sqlValue(from value: Any, isBoolean: Bool) -> (any DatabaseValueConvertible)? {
    // Boolean columns only: map the raw Postgres text forms to a real Bool
    // binding (→ integer 1/0). Numeric/TEXT columns rely on SQLite affinity, so
    // they must NEVER be pre-coerced here — that is what used to store a title
    // "true" as the integer 1.
    if isBoolean, let s = value as? String {
        switch s.lowercased() {
        case "t", "true", "1": return true
        case "f", "false", "0": return false
        default: return s  // unrecognized: bind as-is (degenerate, no worse than before)
        }
    }
    switch value {
    case let s as String: return s
    case let i as Int: return i
    case let d as Double: return d
    case let b as Bool: return b
    case is NSNull: return nil
    default:
        if let data = try? JSONSerialization.data(withJSONObject: value),
           let str = String(data: data, encoding: .utf8) {
            return str
        }
        return nil
    }
}

// Electric shape keys arrive as `"table"/"id"` (quoted). Strip the table
// segment and the surrounding quotes to recover the bare primary key.
private func parseIdFromKey(_ key: String) -> String? {
    let parts = key.split(separator: "/")
    guard let last = parts.last else { return nil }
    return last.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
}
