import ExpCore
import Foundation
import GRDB

/// Live completion state of Getting started (EXP-698 r5, EXP-1270).
///
/// Every signal but two is a synced table this client already holds, so the
/// block ticks itself off the moment the desktop registers, a board appears or
/// the first run starts: no polling, no refresh button. The exceptions are the
/// GitHub connection (installations list live off the member's GitHub
/// account) and #EXP-2175's `hasPushedCode` (`repositories.hasCode`: refs never
/// sync): one tRPC read each on mount, re-asked on `refresh()`.
///
/// EXP-1270 (EXP-1259 D6): the derivation is ExpCore's
/// `GettingStarted.derive` (the fixture-locked port of web's
/// `deriveGettingStarted`) on the `phone` platform: the eight steps minus the
/// two web-managed ones, the next one highlighted, no locked state.
/// `canManageMembers` = the viewer OWNS the team (web `use-team-permissions`),
/// read off their own `team_members` row.
@Observable
@MainActor
final class GettingStartedProgress {
    /// The raw signals the phones can observe (MCP + widget never show here).
    private struct Signals: Equatable {
        var model = GettingStarted.Signals()
        var isOwner = false
        /// The Push your code sheet's words: the team's slug and its first
        /// hosted repository (sidebar order) with its default branch.
        var push: PushTarget?
        var work: WorkItem?
        /// The board New issue opens on (the team's first).
        var firstBoardId: String?
    }

    /// #EXP-2973: the team's first session or issue, what the work row opens.
    struct WorkItem: Equatable {
        let id: String
        let title: String
    }

    /// What `GettingStarted.pushCommands` fills in.
    struct PushTarget: Equatable {
        let team: String
        let fullName: String
        let branch: String
    }

    /// The block as the model derives it (nil until bound).
    private(set) var state: GettingStarted.State?
    /// True until the first observation emission lands: the block stays
    /// hidden rather than flashing every step as open.
    private(set) var loading = true

    var entries: [GettingStarted.Entry] { state?.entries ?? [] }
    /// The block (and its entry) disappear once every visible step is done.
    var complete: Bool { state?.complete ?? false }
    /// The Push your code sheet's repository (nil = no hosted one yet).
    var push: PushTarget? { signals.push }
    var work: WorkItem? { signals.work }
    var firstBoardId: String? { signals.firstBoardId }

    private var signals = Signals()
    /// The one-shot `integrations.github.status` answer, kept apart from the
    /// observed board rule so a re-emission never drops it.
    private var githubStatusInstalled = false
    /// The one-shot `repositories.hasCode` answer, kept apart the same way.
    private var hasCodeAnswer = false
    private var hasCodeInFlight = false
    private var repositoriesApi: RepositoriesApi?
    private var boundKey: String?
    /// What the GitHub retry needs to re-run itself after a transient failure.
    private var boundAccountId: String?
    private var boundTeamId: String?
    private var integrationsApi: IntegrationsApi?

    /// The observation tasks. They live in a nonisolated Sendable bag rather
    /// than in main-actor state because `deinit` has to cancel them and cannot
    /// touch main-actor properties: `AppNavigator` is `.id(activeAccountId)`,
    /// so switching servers DROPS this model without anyone calling `stop()`,
    /// and an orphaned `ValueObservation` would keep streaming the old
    /// account's pool.
    private let tasks = TaskBag()

    init() {}

    deinit {
        tasks.cancelAll()
    }

    /// (Re)bind to one account+team. Idempotent for the same pair, so the view
    /// can call it from `task(id:)` on every render pass.
    func bind(accountId: String, teamId: String, deps: AppDependencies) {
        let key = "\(accountId)/\(teamId)"
        guard boundKey != key else { return }
        stop()
        boundKey = key
        loading = true
        signals = Signals()
        githubStatusInstalled = false
        hasCodeAnswer = false
        hasCodeInFlight = false
        recompute()

        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let userId = deps.auth.userId(forAccountId: accountId)
        boundAccountId = accountId
        boundTeamId = teamId
        integrationsApi = deps.integrationsApi
        repositoriesApi = deps.repositoriesApi

        // ONE observation over the five tables: GRDB tracks every region the
        // fetch reads, so a device registering, the first board and the first
        // run all re-emit through the same stream.
        let observation = ValueObservation.tracking { db -> Signals in
            var next = Signals()
            // OWN machines only. The devices shape also carries teammates'
            // SHARED servers, and an unknown viewer id must read as "no
            // machine of mine" rather than counting somebody else's.
            let devices = DeviceEntity.listed(try DeviceEntity.fetchAll(db))
            if let userId {
                for device in devices where device.userId == userId {
                    if DesktopApp.isOn(kind: device.kind, capsJSON: device.caps) { next.model.hasDesktopDevice = true }
                    if device.kind == "server" { next.model.hasServerDevice = true }
                }
            }
            // #EXP-2175: ANY synced device (own or shared with the team) with
            // its runner on.
            next.model.hasRunner = devices.contains { RunnerSettings.Settings(json: $0.runner).enabled }
            let repositories = try RepositoryEntity
                .filter(Column("team_id") == teamId)
                .order(Column("sort_order"), Column("full_name"))
                .fetchAll(db)
            next.model.hasRepository = !repositories.isEmpty
            next.model.hasGreenRun = try CiRunEntity
                .filter(Column("team_id") == teamId && Column("state") == "success")
                .fetchCount(db) > 0
            if let hosted = repositories.first(where: { $0.isEcode || $0.provider == "exponential" }),
               let team = try TeamEntity.fetchOne(db, key: teamId) {
                next.push = PushTarget(team: team.slug, fullName: hosted.fullName, branch: hosted.branch)
            }
            let boards = try BoardEntity.fetchAll(db).filter { $0.teamId == teamId }
            next.model.hasBoard = !boards.isEmpty
            // A repo-backed board proves a teammate connected GitHub for the
            // team: the step is done for everyone, not only for whoever
            // linked it.
            next.model.githubInstalled = boards.contains { $0.repositoryId != nil }
            next.firstBoardId = boards.min { ($0.sortOrder ?? .infinity, $0.id) < ($1.sortOrder ?? .infinity, $1.id) }?.id
            // #EXP-2973: the first root chat (an agent's own conversation and
            // an app's editor are none), else the first issue.
            let issue = try IssueEntity
                .filter(boards.map(\.id).contains(Column("board_id")))
                .order(Column("created_at"), Column("id"))
                .fetchOne(db)
            next.model.hasIssue = issue != nil
            let session = try SessionEntity
                .filter(
                    Column("team_id") == teamId && Column("parent_id") == nil
                        && Column("agent_id") == nil && Column("app_id") == nil
                )
                .order(Column("created_at"), Column("id"))
                .fetchOne(db)
            next.model.hasCodingSession = session != nil
            if let session {
                next.work = WorkItem(id: session.id, title: try SessionTree.sessionTitle(db: db, session: session))
            } else if let issue {
                next.work = WorkItem(id: issue.id, title: issue.title)
            }
            let members = try TeamMemberEntity.fetchAll(db).filter { $0.teamId == teamId }
            let invites = try TeamInviteEntity.fetchAll(db).filter { $0.teamId == teamId }
            next.model.hasInvitedTeam = members.count > 1 || !invites.isEmpty
            next.isOwner = members.contains { $0.userId == userId && $0.role == "owner" }
            return next
        }

        tasks.add(Task { [weak self] in
            do {
                for try await next in observation.values(in: pool) {
                    guard let self else { return }
                    // The one-shot GitHub read below counts too; keep it.
                    var merged = next
                    merged.model.githubInstalled = next.model.githubInstalled || self.githubStatusInstalled
                    merged.model.hasPushedCode = self.hasCodeAnswer
                    self.signals = merged
                    self.loading = false
                    self.recompute()
                }
            } catch {
                // Observation ended (pool closed on sign-out) — keep the last
                // snapshot; `bind` restarts it on the next account/team.
            }
        })

        readGithubStatus(accountId: accountId, teamId: teamId, api: deps.integrationsApi)
        readHasCode(accountId: accountId, teamId: teamId, api: deps.repositoriesApi)
    }

    /// The GitHub install state is server-only — `repositories` is never
    /// synced and installations list live off GitHub — so it can only ever
    /// arrive through a tRPC read. A transient failure at bind time would
    /// otherwise leave the step "available" for the whole session, so the host
    /// re-runs this when the app comes back to the foreground (and after a
    /// trip to team settings, where the install actually happens).
    /// #EXP-2175: `hasPushedCode` is server-only too (a push lands from a
    /// terminal elsewhere), so the same re-ask covers it.
    func refresh() {
        guard let accountId = boundAccountId, let teamId = boundTeamId else { return }
        if !signals.model.githubInstalled, let api = integrationsApi {
            readGithubStatus(accountId: accountId, teamId: teamId, api: api)
        }
        if !hasCodeAnswer, let api = repositoriesApi {
            readHasCode(accountId: accountId, teamId: teamId, api: api)
        }
    }

    private func readHasCode(accountId: String, teamId: String, api: RepositoriesApi) {
        guard !hasCodeInFlight else { return }
        hasCodeInFlight = true
        tasks.add(Task { [weak self] in
            let hasCode = try? await api.hasCode(accountId: accountId, teamId: teamId)
            guard let self else { return }
            self.hasCodeInFlight = false
            guard hasCode == true, self.boundTeamId == teamId else { return }
            self.hasCodeAnswer = true
            self.signals.model.hasPushedCode = true
            self.recompute()
        })
    }

    private func readGithubStatus(accountId: String, teamId: String, api: IntegrationsApi) {
        tasks.add(Task { [weak self] in
            let status = try? await api.githubStatus(accountId: accountId, teamId: teamId)
            guard let self, let status, status.installed else { return }
            self.githubStatusInstalled = true
            self.signals.model.githubInstalled = true
            self.recompute()
        })
    }

    func stop() {
        tasks.cancelAll()
        boundKey = nil
        boundAccountId = nil
        boundTeamId = nil
        integrationsApi = nil
        repositoriesApi = nil
        hasCodeInFlight = false
    }

    // MARK: - Derivation

    private func recompute() {
        state = GettingStarted.derive(
            signals.model,
            permissions: GettingStarted.Permissions(
                canManageMembers: signals.isOwner,
                // The widget step never shows on a phone.
                canManageWidgets: signals.isOwner
            ),
            platform: .phone
        )
    }
}

/// A nonisolated, lock-guarded bag of cancellable tasks.
///
/// `GettingStartedProgress` is `@MainActor`, so its own stored properties are
/// unreachable from the nonisolated `deinit` that has to cancel them. The bag
/// is the smallest thing that closes that gap: `Sendable`, no actor hop, and
/// cancelling twice (an explicit `stop()` followed by deallocation) is free.
private final class TaskBag: @unchecked Sendable {
    private let lock = NSLock()
    private var tasks: [Task<Void, Never>] = []

    func add(_ task: Task<Void, Never>) {
        lock.lock()
        defer { lock.unlock() }
        tasks.append(task)
    }

    func cancelAll() {
        lock.lock()
        let drained = tasks
        tasks = []
        lock.unlock()
        for task in drained { task.cancel() }
    }
}
