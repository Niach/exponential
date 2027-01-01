import ExpUI
import ExpCore
import Foundation
import GRDB
import Observation
import UniformTypeIdentifiers

/// A file on the New issue page (EXP-327/878): an attachment row uploaded
/// against the draft, which `issues.create({draftId})` reparents onto the new
/// issue. Until it is up (#EXP-3045: also when its upload failed; EXP-1130: on
/// a SUB-ISSUE draft until Create) its bytes ride here (`heldData`) under a
/// local id.
struct IssueDraftFile: Identifiable, Sendable, Equatable {
    /// The real `attachments` row id, or a local UUID while `heldData` is set.
    let id: String
    let filename: String
    let contentType: String
    let sizeBytes: Int
    /// Non-nil = not uploaded yet; nil = a server row.
    let heldData: Data?
}

private enum DraftFileReadFailure: Error {
    case unreadable
    case tooLarge
}

/// File-scope so the off-main read captures nothing but the URL. The size is
/// checked before buffering: never read bytes the cap is going to reject.
private func readDraftFileBytes(from url: URL) -> Result<Data, DraftFileReadFailure> {
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    if let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize,
       size > AttachmentFiles.maxFileUploadBytes {
        return .failure(.tooLarge)
    }
    guard let data = try? Data(contentsOf: url) else { return .failure(.unreadable) }
    guard data.count <= AttachmentFiles.maxFileUploadBytes else { return .failure(.tooLarge) }
    return .success(data)
}

/// EXP-1231: what the page's store watch reads — the draft row's presence and
/// an issue created from it (`issues.draft_id`), wherever that happened.
private struct DraftWatch: Equatable, Sendable {
    let present: Bool
    let createdIssueId: String?
}

/// EXP-1231: the store watch's task, cancellable from the nonisolated
/// `deinit` (a `@MainActor` model's own state is unreachable there).
private final class DraftWatchHandle: @unchecked Sendable {
    private let lock = NSLock()
    private var task: Task<Void, Never>?

    func set(_ task: Task<Void, Never>?) {
        lock.lock()
        let old = self.task
        self.task = task
        lock.unlock()
        old?.cancel()
    }

    func cancel() { set(nil) }
}

/// EXP-1170 — the New issue page's model: a DRAFT (`issue_drafts` row, id
/// minted by the opener at tap time) edited in the issue face's layout.
///
/// AUTOSAVE is ONE coalesced, single-flight `issueDrafts.upsert` of the FULL
/// row (`saveState`): `IssueDraftPage.autosaveDebounceMs` after the last
/// title/description edit, at once on a chip change, on blur, on leaving and
/// before Create. A save requested while one is in flight marks it dirty and
/// the loop writes once more with the state AS IT THEN STANDS — so an older
/// snapshot never lands last. Only a title, description or attachment is
/// content: chips alone never create a row; a page left with its content
/// emptied deletes the row it had. A sub-issue draft (`parentId`) never
/// writes (EXP-1097/1130).
///
/// EXP-1231 CONCURRENCY: the same draft may be open on other clients. The
/// model watches its row in the local store (`IssueDraftPage.fate`): an issue
/// carrying this draft id = created elsewhere, a seen row gone for
/// `discardedGraceMs` with no such issue = discarded elsewhere. Either stops
/// every write and publishes `consumedElsewhere` for the page to act on.
@MainActor
@Observable
final class IssueDraftViewModel {
    let draftId: String
    /// #EXP-2267 (scope-picker.json `resolveCases` "a new issue with no
    /// default"): nil = NO default yet: the pill reads "Choose board", Create
    /// stays disabled and nothing is written until the viewer picks (a draft
    /// row needs a board); never silently the first board.
    private(set) var boardId: String?
    let parentId: String?
    /// EXP-1284: the chat the issue is filed INTO (the chat's "New issue
    /// in this chat", `issues.create({sessionId})`); nil = none. The route
    /// seeds it; a draft reopened from Drafts restores it off its row
    /// (`issue_drafts.session_id`), and every upsert carries it.
    private(set) var chatId: String?
    /// The chat (its title and state, `IssueChatLink`), the page's
    /// `In <chat>` line; nil while unresolved or with no chat.
    private(set) var chat: IssueChatLink?
    /// The route's pre-picked status row (nil = the team's Backlog builtin).
    private let initialStatusId: String?

    // MARK: Fields

    var title = ""
    let editor = IssueEditorModel()
    var status: ResolvedIssueStatus = IssueStatusResolver.builtinDefault(for: .backlog)
    var priority: IssuePriority = .none
    var assigneeId: String?
    /// #EXP-1383: a team AGENT assignee, exclusive with `assigneeId`.
    var assigneeAgentId: String?
    var labelIds: Set<String> = []
    /// Wire `yyyy-MM-dd`, like the issue row's.
    var dueDate: String?
    private(set) var attachments: [IssueDraftFile] = []

    // MARK: Team vocabulary

    private(set) var teamStatuses: [ResolvedIssueStatus] = IssueStatusResolver.builtinFallbackTeam
    private(set) var labels: [LabelEntity] = []
    private(set) var users: [UserEntity] = []
    /// #EXP-2125: what the board picker offers (`IssueDraftPage.boards`):
    /// every member team's boards, or the chat's / the parent's team's alone.
    private(set) var boards: [BoardEntity] = []
    /// #EXP-2263: the teams those boards belong to (the scope pill's world).
    private(set) var teams: [TeamEntity] = []
    /// #EXP-2263 (scope-picker.json): the issue surface's recents.
    private(set) var issueRecents: [ScopePicker.Entry] = []
    /// #EXP-2275 (scope-picker.json LIVE CUES): `boardId` came from THE
    /// resolver (not a board on screen, a parent or a chat).
    private let resolvedBoard: Bool
    /// The default the page opened with (nil = no live cues: a context, a
    /// reopened draft, a sub-issue, a chat's issue).
    private(set) var openedScope: ScopePicker.Default?
    /// What the pill shows while the title and description's cues change.
    private(set) var liveScope = ScopePicker.LiveScope()
    /// The board was picked by hand: final for this draft.
    private(set) var handPicked = false
    /// #EXP-2263: the picked board's next identifier (`FEED-307`), read per
    /// board (a cross-team pick moves `boardId` only once its team loaded).
    private var nextIdentifiers: [String: String] = [:]
    var nextIdentifier: String? { boardId.flatMap { nextIdentifiers[$0] } }
    private(set) var teamId: String?
    private(set) var singleMemberTeam = false
    /// #EXP-1383: the team's agents in the assignee picker's order.
    private(set) var agents: [AgentDefinitionEntity] = []
    /// #EXP-1383: a solo team hides the assignee chip only while it has no
    /// agents.
    var hidesAssignee: Bool { singleMemberTeam && agents.isEmpty }
    private(set) var permissions: TeamPermissions = .denied
    private(set) var parentIssue: IssueEntity?

    // MARK: Page state

    /// A row for `draftId` exists server-side.
    private(set) var rowExists = false
    /// EXP-1272: the row existed when the page opened (a Drafts list, a link
    /// to a saved draft): leaving saves at once instead of asking.
    private(set) var reopened = false
    /// An upsert was SENT since the last delete: a write whose answer never
    /// came back (a timeout, a dropped connection) may still have landed, so
    /// an emptied page deletes on the way out even when `rowExists` is false.
    @ObservationIgnored private var mayHaveRow = false
    private(set) var creating = false
    /// One-shot hand-off to the toaster; the view clears it once shown.
    var error: String?
    /// The draft's board is gone — the page pops.
    private(set) var loadFailed = false
    @ObservationIgnored private(set) var issueRefAugmentor: IssueRefAugmentor?

    /// EXP-1231: how another client consumed this draft.
    enum Consumed: Equatable {
        /// The issue it became: the page replaces itself with it.
        case created(issueId: String)
        /// Discarded: the page toasts and leaves.
        case discarded
    }

    /// EXP-1231: set once another client consumed the draft; the page acts.
    private(set) var consumedElsewhere: Consumed?

    // MARK: Plumbing

    @ObservationIgnored private var deps: AppDependencies?
    @ObservationIgnored private var accountId = ""
    @ObservationIgnored private var started = false
    @ObservationIgnored private var boardPicks = 0
    /// The page is being left: the final write may DELETE an emptied row.
    @ObservationIgnored private var leaving = false
    /// Create filed the issue / Discard dropped the draft: nothing more is
    /// ever written.
    @ObservationIgnored private var finished = false
    /// An upload needs the row even without content yet (`ensureDraft`).
    @ObservationIgnored private var ensureRequested = false
    /// The running upload of what is not on the draft yet; the next one waits
    /// for it, and so do Create and "Save draft".
    @ObservationIgnored private var uploadTask: Task<[UploadFailure], Never>?
    /// The picks still being read, one after the other.
    @ObservationIgnored private var readTask: Task<Void, Never>?
    private var reading = false
    /// Held files whose upload failed: theirs is Retry, Create or a save, not
    /// the next pick.
    @ObservationIgnored private var failedFiles: Set<String> = []
    @ObservationIgnored private let uploadToast = UploadToast()
    /// The toast's Retry after a Create: the page's Create (it opens the
    /// issue). Set while the page is on screen.
    @ObservationIgnored var onRetryCreate: (() -> Void)?
    /// A create got no answer: the issue may be there.
    @ObservationIgnored private var createUnanswered = false
    /// The draft's attachment list is KNOWN: it had no row, the list loaded,
    /// or this page created the row. Until then "no attachments" may just be
    /// "not loaded yet", so an emptied page must not delete the row.
    @ObservationIgnored private var attachmentsLoaded = false
    /// Create's own pre-request flush — the one save allowed while creating.
    @ObservationIgnored private var preCreateFlush = false
    @ObservationIgnored private var lastImageCommitKeys: Set<String> = []
    /// Why the newest upsert failed.
    @ObservationIgnored private var lastWriteReason: String?
    /// The newest upsert failed (cleared by the next one that lands):
    /// `flushForKeep` reads it.
    @ObservationIgnored private var lastWriteFailed = false
    /// The newest failed upsert was the server refusing a consumed draft.
    @ObservationIgnored private var lastWriteConsumed = false

    /// The autosave machine: nothing pending, a debounced save waiting, or a
    /// save loop running (`dirtyAgain` = run once more when it lands).
    private enum SaveState {
        case idle
        case scheduled(Task<Void, Never>)
        case saving(dirtyAgain: Bool)
    }

    @ObservationIgnored private var saveState: SaveState = .idle
    @ObservationIgnored private var saveLoopTask: Task<Void, Never>?

    // MARK: Concurrency (EXP-1231)

    private let watchHandle = DraftWatchHandle()
    /// The latest store reading, re-judged whenever the page's own state
    /// changes (a failed Create, coming back on screen).
    @ObservationIgnored private var lastWatch: DraftWatch?
    /// The row was in the local store during this page's life (its own
    /// mirrored upsert counts). A row never seen is never "gone".
    @ObservationIgnored private var rowSeen = false
    /// The seen row is gone: no write while the grace runs (one could
    /// resurrect a discarded draft).
    @ObservationIgnored private var holdWrites = false
    @ObservationIgnored private var graceTask: Task<Void, Never>?
    /// Concluded while the page was off screen (a route pushed over it):
    /// published when it is back, so its exit never pops the wrong screen.
    @ObservationIgnored private var deferredConsumed: Consumed?

    /// #EXP-2696: the New composer's Issue tab: the composer owns the draft
    /// (its `new:` row) and its files, so this model writes no `issue_drafts`
    /// row.
    let composer: Bool

    init(
        draftId: String, boardId: String?, statusId: String?, parentId: String?, chatId: String? = nil,
        resolved: Bool = false, composer: Bool = false
    ) {
        self.composer = composer
        self.draftId = draftId
        self.boardId = boardId
        self.resolvedBoard = resolved
        self.initialStatusId = statusId
        self.parentId = parentId
        self.chatId = chatId
    }

    deinit {
        watchHandle.cancel()
    }

    // MARK: - Derived

    var trimmedTitle: String {
        title.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The description as it would be stored: `draft://` placeholders (an
    /// image whose eager upload failed) never reach the server.
    var draftDescription: String {
        MarkdownImageUtils
            .stripUnknownDrafts(editor.currentMarkdown(), keep: [])
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// What the autosave writes: the draft's KNOWN content.
    var hasContent: Bool {
        IssueDraftPage.hasContent(
            title: title, description: draftDescription, attachmentCount: attachments.count
        )
    }

    /// EXP-1212: what an exit asks first. A create in flight owns the draft,
    /// and a draft already created or discarded has nothing left to ask about.
    /// A reopened draft (its row exists) whose file list has not loaded may
    /// be file-only, so it counts as content until the list is known; a
    /// brand-new draft (no row yet) is known to have no files. EXP-1272: a
    /// reopened draft answers `.keep` (save, then continue) instead of asking.
    func prompt(for exit: IssueDraftPage.Exit) -> IssueDraftPage.Prompt {
        guard !finished, !creating else { return .none }
        let content = IssueDraftPage.hasContent(
            title: title,
            description: draftDescription,
            // A picture still uploading is content too (#EXP-3045).
            attachmentCount: attachments.count + (reading || editor.hasUncommittedDrafts ? 1 : 0),
            attachmentsKnown: attachmentsLoaded || !rowExists
        )
        return IssueDraftPage.prompt(for: exit, hasContent: content, reopened: reopened)
    }

    /// EXP-1212: the leave dialog's answers. A sub-issue draft never writes
    /// a row, so "Keep as draft" would keep nothing: Create and Discard only.
    var leaveChoices: [IssueDraftPage.LeaveChoice] {
        IssueDraftPage.leaveChoices(canKeep: writesDraft && boardId != nil)
    }

    /// EXP-1130: a sub-issue draft holds its uploads in memory until the
    /// Create: only then a row exists to hang them off.
    var defersUploads: Bool { parentId != nil || composer }

    private var writesDraft: Bool { parentId == nil && !composer }

    /// #EXP-2696: the New composer's default board, once resolved, for an
    /// Issue tab that opened before it (no hand pick yet).
    func adoptDefaultBoard(_ id: String) {
        guard boardId == nil, !handPicked, boards.contains(where: { $0.id == id }) else { return }
        placeBoard(id)
    }

    /// #EXP-2696: the composer's text IS the description.
    func setDescription(_ markdown: String) {
        editor.load(markdown: markdown, baseURL: baseURL)
    }

    /// A create is in flight: no save may start (its upsert could land after
    /// the create's transaction deleted the row, resurrecting the draft) —
    /// except Create's own flush before the request.
    private var blockedByCreate: Bool { creating && !preCreateFlush }

    var canCreate: Bool { !trimmedTitle.isEmpty && !creating && boardId != nil }

    var board: BoardEntity? { boards.first { $0.id == boardId } }

    /// The board chip shows only when there is another board to pick.
    var showsBoardChip: Bool { boards.count > 1 }

    var assignee: UserEntity? { users.first { $0.id == assigneeId } }

    /// #EXP-1383: the draft's agent assignee's row.
    var assigneeAgent: AgentDefinitionEntity? { agents.first { $0.id == assigneeAgentId } }

    var assignedLabels: [LabelEntity] { labels.filter { labelIds.contains($0.id) } }

    var mentionMembers: [MentionMember] {
        AgentSettings.chatMembers(users).map { MentionMember(name: $0.name ?? $0.email, email: $0.email) }
    }

    /// The full row as it stands — a draft is rewritten WHOLE, never patched.
    func snapshot(teamId: String, boardId: String) -> UpsertIssueDraftInput {
        UpsertIssueDraftInput(
            id: draftId,
            teamId: teamId,
            boardId: boardId,
            title: trimmedTitle,
            description: draftDescription,
            // A CONSTRUCTED default has no row id — nil means "the team's
            // Backlog builtin", which is exactly what the column means.
            statusId: status.rowId,
            priority: priority.rawValue,
            assigneeId: assigneeAgentId == nil ? assigneeId : nil,
            // Only filter once the team's labels are here: an empty `labels`
            // means "not loaded yet", not "every label was deleted".
            labelIds: labels.isEmpty
                ? Array(labelIds)
                : Array(labelIds.filter { id in labels.contains { $0.id == id } }),
            dueDate: dueDate,
            sessionId: chatId,
            assigneeAgentId: assigneeAgentId
        )
    }

    // MARK: - Load

    /// Once per page: seed from the draft row (if it exists) ONCE — later sync
    /// echoes never re-seed over the user's edits — then the team vocabulary.
    func start(deps: AppDependencies, accountId: String) {
        guard !started else { return }
        started = true
        self.deps = deps
        self.accountId = accountId
        configureEditor()
        startWatching()
        Task { await load() }
    }

    private var baseURL: URL? {
        deps?.auth.instanceBaseURL(forAccountId: accountId)
    }

    private func load() async {
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let draftId = draftId
        var seededStatusId = initialStatusId

        if writesDraft {
            let row: IssueDraftEntity? = (try? await pool.read { db in
                try IssueDraftQueries.draft(db: db, id: draftId)
            }) ?? nil
            if let row {
                rowExists = true
                reopened = true
                boardId = row.boardId
                title = row.title
                editor.load(markdown: row.description ?? "", baseURL: baseURL)
                priority = IssuePriority.from(row.priority)
                assigneeId = row.assigneeId
                assigneeAgentId = row.assigneeAgentId
                labelIds = Set(row.labelIds)
                dueDate = row.dueDate
                // EXP-1284: the route's chat wins; else the row's.
                if chatId == nil { chatId = row.sessionId }
                seededStatusId = row.statusId
                if let files = try? await deps.issueDraftsApi.listAttachments(
                    accountId: accountId, id: draftId
                ) {
                    attachmentsLoaded = true
                    // EXP-1247: the server lists the Files rows only.
                    attachments = files.map {
                        IssueDraftFile(
                            id: $0.id,
                            filename: $0.filename,
                            contentType: $0.contentType,
                            sizeBytes: $0.sizeBytes,
                            heldData: nil
                        )
                    }
                }
            } else {
                attachmentsLoaded = true
            }
        } else {
            attachmentsLoaded = true
        }

        if let parentId {
            parentIssue = (try? await pool.read { db in
                try IssueEntity.fetchOne(db, key: parentId)
            }) ?? nil
        }

        // EXP-1284: name the chat the issue files into.
        if let chatId {
            chat = (try? await pool.read { db in
                try IssueChatLink.load(db: db, rootId: chatId)
            }) ?? nil
        }

        // #EXP-2267: no board yet = no team vocabulary yet; the pick loads it.
        guard let boardId else {
            await loadScopeWorld(only: nil)
            return
        }
        let board: BoardEntity? = (try? await pool.read { db in
            try BoardEntity.fetchOne(db, key: boardId)
        }) ?? nil
        guard let board else {
            // The draft's board is gone (deleted, archived, or no longer
            // ours): there is nothing to file it onto.
            loadFailed = true
            return
        }
        let teamId = board.teamId
        self.teamId = teamId
        guard let vocabulary = await loadVocabulary(teamId: teamId) else { return }
        apply(vocabulary)
        // Solo team (EXP-50): no assignee chip, and a NEW draft is pre-assigned
        // to the one member. A reopened draft already says who it is for.
        if let sole = vocabulary.soleMemberId, !rowExists { assigneeId = sole }
        // Drop an assignee who is no longer on the team (once it loaded).
        if !users.isEmpty, let id = assigneeId, !users.contains(where: { $0.id == id }) {
            assigneeId = nil
        }
        var picked = IssueStatusResolver.resolve(statusId: seededStatusId, anchor: nil, team: teamStatuses)
        // A draft can't be a duplicate (nothing to link yet).
        if picked.category == .duplicate {
            picked = IssueStatusResolver.resolve(statusId: nil, anchor: nil, team: teamStatuses)
        }
        status = picked
        // Drop labels deleted while the draft sat (once they loaded).
        if !labels.isEmpty {
            labelIds = labelIds.filter { id in labels.contains { $0.id == id } }
        }

        // A chat's or a parent's draft never leaves its team.
        await loadScopeWorld(only: parentId != nil || chatId != nil ? teamId : nil)
    }

    /// The scope pill's world: the boards it offers, their teams, the issue
    /// recents, and the picked board's next identifier.
    private func loadScopeWorld(only: String?) async {
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        if let (teams, rows) = try? await pool.read({ db in
            (try TeamEntity.fetchAll(db), try BoardEntity.fetchAll(db))
        }) {
            boards = IssueDraftPage.boards(teams: teams, boards: rows, only: only).boards
            let offered = Set(boards.map(\.teamId))
            self.teams = teams.filter { offered.contains($0.id) }
            issueRecents = ScopeRecents.read(accountId: accountId, surface: .issue)
            if openedScope == nil, resolvedBoard, !reopened, parentId == nil, chatId == nil {
                let me = deps.auth.userId(forAccountId: accountId)
                let activity = (try? await pool.read { db in try ScopeWorld.activity(db, userId: me) }) ?? [:]
                let opened = ScopePicker.resolveDefault(
                    world: ScopeWorld.world(teams: self.teams, boards: boards, activity: activity),
                    mode: .teamBoard, recents: issueRecents
                )
                // The route's default it is (else a sync moved the world: no cues).
                if opened.boardId == boardId, !handPicked {
                    openedScope = opened
                    liveScope = ScopePicker.LiveScope(scope: opened)
                }
            }
        }
        await loadNextIdentifier()
    }

    /// #EXP-2275: the title and description's cues, read again on every
    /// change (`ScopePicker.textCues`), resolve the board again; `follow`
    /// says what shows, and a cue's board moves the draft until a hand pick.
    func followCues(_ cues: ScopePicker.TextCues) async {
        guard let opened = openedScope, let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        var fresh = opened
        if !cues.issueRefs.isEmpty || cues.url != nil {
            let read = try? await pool.read { db in
                (try RepositoryEntity.fetchAll(db), try ScopeWorld.issues(db, identifiers: cues.issueRefs))
            }
            if let (repositories, issues) = read {
                fresh = ScopePicker.resolveDefault(
                    world: ScopeWorld.world(teams: teams, boards: boards, repositories: repositories, issues: issues),
                    mode: .teamBoard,
                    cues: ScopePicker.Cues(issueRefs: cues.issueRefs, url: cues.url),
                    recents: issueRecents
                )
            }
        }
        guard !Task.isCancelled else { return }
        let held = handPicked || reopened || creating || finished
        liveScope.update(opened: opened, fresh: fresh, picked: held)
        if !held, let target = liveScope.scope?.boardId, target != boardId { placeBoard(target) }
    }

    /// The reason the pill shows: the live pick's, while it is on show.
    var scopeReason: String? {
        guard !handPicked, let scope = liveScope.scope, scope.boardId != nil, scope.boardId == boardId else { return nil }
        return scope.reason
    }

    /// One team's vocabulary: what the chips and the pickers read.
    private struct Vocabulary {
        var users: [UserEntity]
        var soleMemberId: String?
        var agents: [AgentDefinitionEntity]
        var statuses: [ResolvedIssueStatus]
        var labels: [LabelEntity]
        var permissions: TeamPermissions
    }

    private func loadVocabulary(teamId: String) async -> Vocabulary? {
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return nil }
        let team: TeamEntity? = (try? await pool.read { db in
            try TeamEntity.fetchOne(db, key: teamId)
        }) ?? nil
        // Assignee/mention candidates are the TEAM's members (EXP-487).
        let members = (try? await pool.read { db in
            try teamMemberUsers(teamId: teamId, db: db)
        }) ?? []
        let humanIds = (try? await pool.read { db in
            try humanTeamMemberIds(teamId: teamId, db: db)
        }) ?? []
        let agents = (try? await pool.read { db in
            try AgentDefinitionEntity.filter(Column("team_id") == teamId).fetchAll(db)
        }) ?? []
        let statuses = (try? await pool.read { db in
            try IssueStatusEntity.filter(Column("team_id") == teamId).fetchAll(db)
        }) ?? []
        let labels = (try? await pool.read { db in
            try LabelEntity.filter(Column("team_id") == teamId).order(Column("name")).fetchAll(db)
        }) ?? []
        return Vocabulary(
            users: membersByDisplayName(members),
            soleMemberId: humanIds.count == 1 ? humanIds.first : nil,
            // #EXP-1383: the team's agents follow the members in the picker.
            agents: AgentSettings.assigneeAgents(agents),
            statuses: IssueStatusResolver.teamStatusesOrFallback(statuses),
            labels: labels.sorted {
                $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
            },
            permissions: await TeamPermissions.resolve(
                team: team,
                currentUserId: deps.auth.userId(forAccountId: accountId),
                isAdmin: deps.auth.isAdmin(forAccountId: accountId),
                dbPool: pool
            )
        )
    }

    private func apply(_ vocabulary: Vocabulary) {
        users = vocabulary.users
        singleMemberTeam = vocabulary.soleMemberId != nil
        agents = vocabulary.agents
        teamStatuses = vocabulary.statuses
        labels = vocabulary.labels
        permissions = vocabulary.permissions
    }

    private func configureEditor() {
        guard let deps else { return }
        let accountId = accountId
        let scopeBoard = boardId ?? ""
        // A user edit: an inserted image/media block uploads EAGERLY against
        // the draft (guarded on the pending set, so typing is a set
        // comparison), and the text schedules the debounced save.
        editor.onEdit = { [weak self] in
            self?.commitDraftMediaIfNeeded()
            self?.noteTextEdit()
        }
        editor.issueRefResolver = { identifier in
            IssueRefChipCache.chip(identifier, scope: .board(id: scopeBoard), db: deps.db, accountId: accountId)?
                .issueId
        }
        editor.issueRefTitleResolver = { identifier in
            IssueRefChipCache.chip(identifier, scope: .board(id: scopeBoard), db: deps.db, accountId: accountId)?
                .title
        }
        editor.issueRefStatusResolver = { identifier in
            IssueRefChipCache.statusInfo(
                identifier, scope: .board(id: scopeBoard), db: deps.db, accountId: accountId)
        }
        // EXP-892: local rows instantly, a debounced `issues.search` behind.
        let augmentor = issueRefAugmentor ?? IssueRefAugmentor(
            scope: .board(id: scopeBoard),
            db: deps.db,
            accountId: accountId,
            issuesApi: deps.issuesApi
        )
        issueRefAugmentor = augmentor
        augmentor.attach(to: editor)
    }

    // MARK: - Edits

    func setTitle(_ value: String) {
        guard value != title else { return }
        title = value
        noteTextEdit()
    }

    func setDueDate(_ date: Date?) {
        dueDate = date.map { AppDateFormatters.yyyyMMdd.string(from: $0) }
        noteChipChange()
    }

    /// #EXP-2263: the picked board's next identifier: its highest synced
    /// issue number + 1.
    private func loadNextIdentifier(_ id: String? = nil) async {
        guard let id = id ?? boardId, let deps, let board = boards.first(where: { $0.id == id }) else { return }
        let next = try? await deps.db.pool(forAccountId: accountId).read { db in
            try ScopeWorld.nextIdentifier(db, board: board)
        }
        nextIdentifiers[id] = next
    }

    /// THE scope pill's pick: final for this draft (#EXP-2275).
    func setBoard(_ id: String) {
        guard id != boardId else { return }
        handPicked = true
        placeBoard(id)
    }

    private func placeBoard(_ id: String) {
        guard id != boardId, let board = boards.first(where: { $0.id == id }) else { return }
        boardPicks += 1
        Task { await loadNextIdentifier(id) }
        guard board.teamId != teamId else {
            boardId = id
            noteChipChange()
            uploadEagerly()
            return
        }
        // #EXP-2125: the draft moves to that team in place, its vocabulary
        // in the same update (a later pick wins).
        let picks = boardPicks
        Task {
            guard let vocabulary = await loadVocabulary(teamId: board.teamId), picks == boardPicks, !creating, !finished
            else { return }
            move(to: board, vocabulary)
        }
    }

    private func move(to board: BoardEntity, _ vocabulary: Vocabulary) {
        let next = IssueDraftPage.pick(
            .init(
                teamId: teamId ?? "", boardId: boardId ?? "", statusId: status.rowId, labelIds: Array(labelIds),
                assigneeId: assigneeId, assigneeAgentId: assigneeAgentId
            ),
            board: (board.id, board.teamId),
            soleMemberId: vocabulary.soleMemberId
        )
        teamId = next.teamId
        boardId = next.boardId
        labelIds = Set(next.labelIds)
        assigneeId = next.assigneeId
        assigneeAgentId = next.assigneeAgentId
        apply(vocabulary)
        status = IssueStatusResolver.resolve(statusId: next.statusId, anchor: nil, team: vocabulary.statuses)
        // The `#` search and chips follow the board's team.
        issueRefAugmentor = nil
        configureEditor()
        noteChipChange()
        uploadEagerly()
    }

    /// Create a team label and pick it on this draft. The label is real at
    /// once; only its assignment waits for the create (via `labelIds`).
    func createAndSelectLabel(name: String, color: String) async {
        guard let deps, let teamId else { return }
        do {
            let labelId = try await deps.labelsApi.create(
                accountId: accountId,
                CreateLabelInput(name: name, color: color, teamId: teamId)
            )
            if !labels.contains(where: { $0.id == labelId }) {
                labels.append(
                    LabelEntity(
                        id: labelId,
                        teamId: teamId,
                        name: name,
                        color: color,
                        sortOrder: nil,
                        createdAt: "",
                        updatedAt: ""
                    )
                )
                labels.sort { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
            }
            labelIds.insert(labelId)
            noteChipChange()
        } catch {
            self.error = error.userFacingMessage
        }
    }

    // MARK: - Autosave

    /// A title/description edit: save `autosaveDebounceMs` after the LAST one.
    func noteTextEdit() {
        guard writesDraft, !finished, !blockedByCreate else { return }
        switch saveState {
        case .saving:
            saveState = .saving(dirtyAgain: true)
        case let .scheduled(task):
            task.cancel()
            scheduleSave()
        case .idle:
            scheduleSave()
        }
    }

    /// A chip/board change: save at once.
    func noteChipChange() {
        saveNow()
    }

    private func scheduleSave() {
        let task = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(Int(IssueDraftPage.autosaveDebounceMs)))
            guard !Task.isCancelled else { return }
            self?.fireScheduledSave()
        }
        saveState = .scheduled(task)
    }

    private func fireScheduledSave() {
        guard case .scheduled = saveState, !blockedByCreate else {
            if case .scheduled = saveState { saveState = .idle }
            return
        }
        startSaveLoop()
    }

    /// Save now: a debounced save is pulled forward; a running one is marked
    /// dirty so its loop writes the newest state once more.
    func saveNow() {
        guard writesDraft, !finished, !blockedByCreate else { return }
        switch saveState {
        case .saving:
            saveState = .saving(dirtyAgain: true)
        case let .scheduled(task):
            task.cancel()
            startSaveLoop()
        case .idle:
            startSaveLoop()
        }
    }

    /// Save now and wait for the write (and any re-run) to land.
    func flush() async {
        saveNow()
        await saveLoopTask?.value
    }

    /// EXP-1212 "Keep as draft": save now and report whether the draft
    /// stands saved. A failed write already toasted its error (`error`);
    /// false = the page stays. #EXP-3045: an upload still running is waited
    /// for, and a file that could not be uploaded keeps the page.
    func flushForKeep() async -> Bool {
        guard writesDraft, !finished, !creating else { return false }
        if hasPendingUploads {
            let failures = await runUploads(retry: true)
            guard failures.isEmpty else {
                showUploadFailures(failures, creating: false)
                return false
            }
            guard !finished, !creating else { return false }
        }
        lastWriteFailed = false
        await flush()
        if lastWriteFailed {
            if error == nil, !lastWriteConsumed { error = "Couldn't save the draft." }
            return false
        }
        return true
    }

    private func startSaveLoop() {
        saveState = .saving(dirtyAgain: false)
        // Strong capture: a save started by the page's exit must outlive it.
        saveLoopTask = Task {
            while true {
                await self.writeOnce()
                if case .saving(dirtyAgain: true) = self.saveState {
                    self.saveState = .saving(dirtyAgain: false)
                    continue
                }
                self.saveState = .idle
                return
            }
        }
    }

    /// ONE write of the row as it stands now: upsert when there is content
    /// (or an upload needs the row), delete an emptied row on the way out,
    /// nothing otherwise.
    private func writeOnce() async {
        guard writesDraft, !finished, !blockedByCreate, let deps else { return }
        // Only a KNOWN-empty draft is deleted (an attachment list that never
        // loaded may still hold files), and the hold never blocks that delete.
        switch IssueDraftPage.write(
            needsRow: hasContent || ensureRequested,
            leaving: leaving,
            attachmentsKnown: attachmentsLoaded,
            mayHaveRow: rowExists || mayHaveRow,
            held: holdWrites
        ) {
        case .none:
            return
        case .delete:
            await deleteRow()
            return
        case .upsert:
            break
        }
        // #EXP-2267: an unboarded draft is never written (no row without
        // a board); the pick saves it.
        guard let boardId else { return }
        // An upload's own row: its failure is the files' toast.
        let forUpload = ensureRequested
        guard let teamId = await resolveTeamId() else {
            lastWriteFailed = true
            return
        }
        let input = snapshot(teamId: teamId, boardId: boardId)
        mayHaveRow = true
        do {
            let dto = try await deps.issueDraftsApi.upsert(accountId: accountId, input)
            // This page created the row: its attachment list is the truth.
            if !rowExists { attachmentsLoaded = true }
            rowExists = true
            ensureRequested = false
            lastWriteFailed = false
            await mirrorDraft(dto)
        } catch {
            ensureRequested = false
            lastWriteFailed = true
            // EXP-1231: CONFLICT = the draft was consumed elsewhere (created
            // or discarded); the store watch carries the page out, no toast.
            lastWriteConsumed = error.trpcErrorCode == "CONFLICT"
            lastWriteReason = error.userFacingMessage
            if !leaving, !lastWriteConsumed, !forUpload { self.error = error.userFacingMessage }
        }
    }

    /// The board's team, read from the board when the load hasn't landed —
    /// a paste in the first second, or a Back before the load, must still
    /// have a draft to write.
    private func resolveTeamId() async -> String? {
        if let teamId { return teamId }
        guard let boardId, let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return nil }
        let resolved: String? = (try? await pool.read { db in
            try BoardEntity.fetchOne(db, key: boardId)?.teamId
        }) ?? nil
        if let resolved { teamId = resolved }
        return resolved
    }

    /// Mirror the server's row locally so the Drafts list renders it without
    /// waiting for the long-poll (sync re-delivers the same row).
    private func mirrorDraft(_ dto: IssueDraftDto) async {
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let entity = dto.entity()
        try? await pool.write { db in try entity.save(db) }
    }

    private func deleteRow() async {
        guard let deps else { return }
        let key = draftId
        // A failed server delete keeps the local mirror: the row is still
        // there, and the Drafts list must keep showing it.
        do {
            try await deps.issueDraftsApi.delete(accountId: accountId, id: key)
        } catch {
            return
        }
        await deleteLocalRow()
    }

    private func deleteLocalRow() async {
        rowExists = false
        mayHaveRow = false
        // EXP-1231: this page's own delete is never "discarded elsewhere".
        rowSeen = false
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let key = draftId
        _ = try? await pool.write { db in try IssueDraftEntity.deleteOne(db, key: key) }
    }

    /// The row must exist before anything can be uploaded against it — the
    /// upload route 404s without it. Goes through the same single-flight path.
    func ensureDraft() async -> Bool {
        if !writesDraft { return await writeRowForUploads() }
        if rowExists { return true }
        guard !finished, boardId != nil else { return false }
        ensureRequested = true
        await flush()
        return rowExists
    }

    /// A sub-issue draft's row, written by its Create alone: what its files
    /// hang off until the issue takes them over.
    private func writeRowForUploads() async -> Bool {
        guard let deps, let boardId, let teamId = await resolveTeamId() else { return false }
        mayHaveRow = true
        do {
            _ = try await deps.issueDraftsApi.upsert(accountId: accountId, snapshot(teamId: teamId, boardId: boardId))
            rowExists = true
            lastWriteConsumed = false
            return true
        } catch {
            lastWriteConsumed = error.trpcErrorCode == "CONFLICT"
            lastWriteReason = error.userFacingMessage
            return false
        }
    }

    /// The issue this draft became (`issues.draft_id`), once it syncs.
    private func issueFromDraft() async -> String? {
        guard let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return nil }
        let draftId = draftId
        for _ in 0..<50 {
            let id: String? = (try? await pool.read { db in
                try IssueEntity.filter(Column("draft_id") == draftId).select(Column("id"), as: String.self).fetchOne(db)
            }) ?? nil
            if let id { return id }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return nil
    }

    // MARK: - Leaving

    /// The page is being left (Back, a pop, the app backgrounding it away):
    /// the final write — save, delete an emptied row, or nothing. Idempotent.
    func leave() {
        uploadToast.dismiss()
        guard !finished else { return }
        leaving = true
        saveNow()
        // A sub-issue's row exists for its files alone.
        if !writesDraft, !creating, mayHaveRow, attachments.isEmpty, !hasContent {
            Task { await deleteRow() }
        }
    }

    /// The page is on screen again (a route pushed over it was popped):
    /// editing resumes, so the next write is a plain save again.
    func resume() {
        if let deferred = deferredConsumed {
            deferredConsumed = nil
            consumedElsewhere = deferred
            return
        }
        guard !finished else { return }
        leaving = false
        judgeFate()
    }

    /// Discard draft: drop the row (server + local) if there is one. The
    /// page asks first (EXP-1212). Waits out a save in flight, which may be
    /// creating it.
    func discard() {
        // A create in flight owns the draft until it lands or fails.
        guard !finished, !creating else { return }
        finished = true
        leaving = true
        uploadToast.dismiss()
        if case let .scheduled(task) = saveState {
            task.cancel()
            saveState = .idle
        }
        stopWatching()
        let inFlight = saveLoopTask
        let uploads = uploadTask
        Task {
            await inFlight?.value
            _ = await uploads?.value
            if self.rowExists || self.mayHaveRow { await self.deleteRow() }
        }
    }

    // MARK: - Files

    /// Read a picked file off-main inside its security scope, list it at once
    /// and upload it EAGERLY against the draft (EXP-878); a sub-issue's waits
    /// for Create. #EXP-3045: a failed upload leaves it in the list.
    func ingestFile(_ url: URL) {
        let filename = AttachmentFiles.sanitizedFilename(url.lastPathComponent)
        let contentType = AttachmentFiles.canonicalContentType(
            UTType(filenameExtension: url.pathExtension)?.preferredMIMEType
        )
        let previous = readTask
        reading = true
        let task = Task {
            await previous?.value
            guard case let .success(data) = await Task.detached(operation: { readDraftFileBytes(from: url) }).value else {
                Toaster.shared.refused(AttachmentRefusal.list(rejected: [filename], images: [], files: []))
                return
            }
            attachments.append(IssueDraftFile(
                id: UUID().uuidString.lowercased(),
                filename: filename,
                contentType: contentType,
                sizeBytes: data.count,
                heldData: data
            ))
        }
        readTask = task
        Task {
            await task.value
            guard readTask == task else { return }
            reading = false
            uploadEagerly()
        }
    }

    /// Drop one file: a real delete for an uploaded row (it would otherwise
    /// be reparented onto the issue), a list removal for a held pick.
    func removeAttachment(_ file: IssueDraftFile) async {
        if file.heldData != nil {
            attachments.removeAll { $0.id == file.id }
            failedFiles.remove(file.id)
            return
        }
        if await removeUploaded(file.id) {
            attachments.removeAll { $0.id == file.id }
            noteTextEdit()
        }
    }

    /// Delete an uploaded file from the draft; one the server no longer has
    /// is removed too. False = it is still there, the error toasts.
    private func removeUploaded(_ id: String) async -> Bool {
        guard let deps else { return false }
        do {
            try await deps.attachmentsApi.delete(accountId: accountId, attachmentId: id)
        } catch where error.trpcErrorCode == "NOT_FOUND" {
        } catch {
            self.error = error.userFacingMessage
            return false
        }
        return true
    }

    /// Something picked is not on the draft yet.
    private var hasPendingUploads: Bool {
        reading || attachments.contains { $0.heldData != nil } || editor.hasUncommittedDrafts
    }

    /// An edit may have inserted an image/media block: upload it now. Guarded
    /// so typing costs a set comparison and a failed upload never becomes a
    /// retry loop.
    private func commitDraftMediaIfNeeded() {
        let keys = Set(editor.pendingImages.keys)
        guard !defersUploads, !keys.isEmpty, keys != lastImageCommitKeys else { return }
        uploadEagerly()
    }

    /// What was just picked goes up at once (never while a Create runs: it
    /// takes everything along itself).
    private func uploadEagerly() {
        guard !defersUploads, !finished, !creating else { return }
        Task {
            let failures = await runUploads(retry: false)
            if !failures.isEmpty, !creating, !finished { showUploadFailures(failures, creating: false) }
        }
    }

    private func showUploadFailures(_ failures: [UploadFailure], creating: Bool) {
        uploadToast.show(failures) { [weak self] in
            guard let self else { return }
            if creating { onRetryCreate?() } else { retryUploads() }
        }
    }

    private func retryUploads() {
        guard !finished, !creating else { return }
        Task {
            let failures = await runUploads(retry: true)
            if !failures.isEmpty, !creating, !finished { showUploadFailures(failures, creating: false) }
        }
    }

    /// One run at a time, each after the one before it.
    private func runUploads(retry: Bool) async -> [UploadFailure] {
        let previous = uploadTask
        let task = Task { () -> [UploadFailure] in
            _ = await previous?.value
            if retry { await self.readTask?.value }
            return await self.uploadPending(retry: retry)
        }
        uploadTask = task
        return await task.value
    }

    /// Everything that is not up yet, onto the draft: the description's
    /// image/media blocks (their URLs become the real ones), then the held
    /// files, each in its place in the list. Every one is tried; answers the
    /// ones that failed. `retry` = the ones that failed before too.
    private func uploadPending(retry: Bool) async -> [UploadFailure] {
        guard !finished, boardId != nil, let deps else { return [] }
        let keys = Set(editor.pendingImages.keys)
        let media = retry ? editor.hasUncommittedDrafts : !keys.isEmpty && keys != lastImageCommitKeys
        let held = attachments.filter { $0.heldData != nil && (retry || !failedFiles.contains($0.id)) }
        guard media || !held.isEmpty else { return [] }
        guard await ensureDraft() else {
            failedFiles.formUnion(held.map(\.id))
            if media { lastImageCommitKeys = keys }
            guard !finished, !lastWriteConsumed else { return [] }
            let reason = lastWriteReason ?? "Couldn't save the draft."
            return (media ? editor.pendingImages.values.map(\.filename).sorted() : []).map { UploadFailure(name: $0, reason: reason) }
                + held.map { UploadFailure(name: $0.filename, reason: reason) }
        }
        let api = deps.attachmentsApi
        let acc = accountId
        let key = draftId
        var failures: [UploadFailure] = []
        if media {
            lastImageCommitKeys = keys
            let uploader: @Sendable (PendingImage) async throws -> String = { image in
                try await api.uploadDraft(
                    accountId: acc, draftId: key, data: image.data, filename: image.filename,
                    contentType: image.contentType, media: image.mediaUploadParts
                ).url
            }
            _ = await editor.commitPendingImages(uploader: uploader)
            failures += editor.commitFailures
            noteTextEdit()
        }
        for file in held {
            guard let data = file.heldData, attachments.contains(where: { $0.id == file.id }) else { continue }
            do {
                let uploaded = try await api.uploadDraft(
                    accountId: acc, draftId: key, data: data, filename: file.filename, contentType: file.contentType,
                    // EXP-1247: a Files pick is a file, never inlined.
                    asFile: true
                )
                failedFiles.remove(file.id)
                guard let index = attachments.firstIndex(where: { $0.id == file.id }) else {
                    // Removed while it went up: the create would adopt the row.
                    if await !removeUploaded(uploaded.id) {
                        attachments.append(IssueDraftFile(
                            id: uploaded.id, filename: uploaded.filename, contentType: uploaded.contentType,
                            sizeBytes: uploaded.sizeBytes, heldData: nil
                        ))
                    }
                    continue
                }
                attachments[index] = IssueDraftFile(
                    id: uploaded.id, filename: uploaded.filename, contentType: uploaded.contentType,
                    sizeBytes: uploaded.sizeBytes, heldData: nil
                )
            } catch {
                guard attachments.contains(where: { $0.id == file.id }) else { continue }
                failedFiles.insert(file.id)
                failures.append(UploadFailure(name: file.filename, reason: error.userFacingMessage))
            }
        }
        return failures
    }

    // MARK: - Create

    /// File the issue. Returns its id, or nil when it failed (the page stays,
    /// the error toasts). #EXP-3045: everything picked is on the draft first;
    /// one file that can't be uploaded stops it. `attachmentIds` = the New
    /// composer's files, in the board's team already.
    func create(attachmentIds: [String] = []) async -> String? {
        guard canCreate, let boardId, let deps else { return nil }
        creating = true
        uploadToast.dismiss()
        if hasPendingUploads || uploadTask != nil {
            preCreateFlush = true
            var failures = await runUploads(retry: true)
            // Picked while the others went up.
            if failures.isEmpty, hasPendingUploads { failures = await runUploads(retry: true) }
            preCreateFlush = false
            guard failures.isEmpty, !hasPendingUploads else {
                creating = false
                if !failures.isEmpty {
                    showUploadFailures(failures, creating: true)
                } else if !lastWriteConsumed {
                    error = "Some images couldn't be uploaded. Tap an image to retry."
                }
                saveNow()
                judgeFate()
                return nil
            }
        }
        // The last create's answer got lost: the row says whether it went through.
        if !writesDraft, rowExists, createUnanswered {
            let open = await writeRowForUploads()
            if !open, lastWriteConsumed, let id = await issueFromDraft() {
                finished = true
                creating = false
                return id
            }
            guard open else {
                error = lastWriteReason
                creating = false
                return nil
            }
        }
        preCreateFlush = true
        await flush()
        preCreateFlush = false
        // Nothing more may be written: an upsert landing after the create's
        // transaction deleted the row would resurrect it.
        finished = true

        let description = draftDescription
        // The server rejects the whole create on an unknown label id.
        let validLabelIds = labelIds.filter { id in labels.contains { $0.id == id } }
        let input = CreateIssueInput(
            boardId: boardId,
            title: trimmedTitle,
            // A CONSTRUCTED default has no row id: the anchor enum instead.
            status: status.rowId == nil ? status.anchor.rawValue : nil,
            statusId: status.rowId,
            priority: priority.rawValue,
            assigneeId: assigneeAgentId == nil ? assigneeId : nil,
            description: description.isEmpty ? nil : description,
            dueDate: dueDate,
            labelIds: validLabelIds.isEmpty ? nil : Array(validLabelIds),
            // The server reparents the draft's attachments and deletes the
            // row inside the create's transaction.
            draftId: rowExists ? draftId : nil,
            parentId: parentId,
            sessionId: chatId,
            assigneeAgentId: assigneeAgentId,
            attachmentIds: attachmentIds.isEmpty ? nil : attachmentIds
        )

        do {
            let created = try await deps.issuesApi.create(accountId: accountId, input)
            // #EXP-2263: a created issue = the issue surface's recent pick
            // (the New issue default, the intents').
            if let board {
                ScopeRecents.record(
                    ScopePicker.Entry(teamId: board.teamId, boardId: board.id), accountId: accountId, surface: .issue
                )
            }
            await mirrorCreatedIssue(
                created,
                description: description.isEmpty ? nil : description,
                labelIds: validLabelIds
            )
            // The server dropped the draft row; drop the local mirror too.
            stopWatching()
            await deleteLocalRow()
            creating = false
            return created.id
        } catch {
            self.error = error.userFacingMessage
            creating = false
            createUnanswered = error.transportKind != nil
            // The draft lives on: edits typed during the failed create save.
            finished = false
            saveNow()
            // EXP-1231: whatever the store saw meanwhile is judged now.
            judgeFate()
            return nil
        }
    }

    // MARK: - Concurrency (EXP-1231)

    /// Watch this draft's row and any issue made from it in the local store.
    /// A sub-issue draft writes no row: nothing to watch.
    private func startWatching() {
        guard writesDraft, let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let draftId = draftId
        let observation = ValueObservation.tracking { db -> DraftWatch in
            let present = try IssueDraftEntity.exists(db, key: draftId)
            let createdIssueId = try IssueEntity
                .filter(Column("draft_id") == draftId)
                .select(Column("id"), as: String.self)
                .fetchOne(db)
            return DraftWatch(present: present, createdIssueId: createdIssueId)
        }
        .removeDuplicates()
        watchHandle.set(Task { [weak self] in
            do {
                for try await watch in observation.values(in: pool) {
                    guard let self else { return }
                    self.observe(watch)
                }
            } catch {}
        })
    }

    private func stopWatching() {
        watchHandle.cancel()
        graceTask?.cancel()
        graceTask = nil
    }

    private func observe(_ watch: DraftWatch) {
        lastWatch = watch
        if watch.present { rowSeen = true }
        judgeFate()
    }

    private var fate: IssueDraftPage.Fate {
        guard let lastWatch else { return .open }
        return IssueDraftPage.fate(
            seen: rowSeen, present: lastWatch.present, createdIssueId: lastWatch.createdIssueId
        )
    }

    /// Apply the store's verdict. Never while the page's own Create is in
    /// flight or after its own Create/Discard. Off screen (`leaving`) a
    /// creation still stops every write but is published only once the page
    /// is back; a gone row waits for the page to be back.
    private func judgeFate() {
        guard writesDraft, !finished, !creating else { return }
        switch fate {
        case let .created(issueId):
            conclude(.created(issueId: issueId))
        case .gone:
            guard !leaving else { return }
            holdWrites = true
            guard graceTask == nil else { return }
            graceTask = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(Int(IssueDraftPage.discardedGraceMs)))
                guard !Task.isCancelled, let self else { return }
                self.graceTask = nil
                guard !self.finished, !self.creating, !self.leaving, self.fate == .gone else { return }
                self.conclude(.discarded)
            }
        case .open:
            graceTask?.cancel()
            graceTask = nil
            if holdWrites {
                // The row is back (a resync, this page's own racing write):
                // editing resumes, and edits held meanwhile save.
                holdWrites = false
                saveNow()
            }
        }
    }

    /// Consumed elsewhere: nothing is ever written again, and the page acts
    /// (now, or once it is back on screen).
    private func conclude(_ consumed: Consumed) {
        finished = true
        if case let .scheduled(task) = saveState {
            task.cancel()
            saveState = .idle
        }
        stopWatching()
        if leaving {
            deferredConsumed = consumed
        } else {
            consumedElsewhere = consumed
        }
    }

    /// Mirror the created row (and its label joins) locally so the issue the
    /// page lands on renders at once (EXP-596). Best-effort and idempotent.
    private func mirrorCreatedIssue(
        _ created: IssueCreateResult,
        description: String?,
        labelIds: Set<String>
    ) async {
        guard let deps,
              let fetched = created.issue,
              let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let entity = fetched.entity().replacingDescription(description)
        let labelRows = teamId.map { id in
            labelIds.map { IssueLabelEntity(issueId: entity.id, labelId: $0, teamId: id) }
        } ?? []
        try? await pool.write { db in
            try entity.save(db)
            for row in labelRows {
                try row.save(db)
            }
        }
    }
}

// MARK: - The shared pickers (EXP-1170)

/// The draft's side of the shared pickers: every pick stays local and
/// autosaves at once.
extension IssueDraftViewModel: IssuePropertyActions {
    var pickedStatus: ResolvedIssueStatus { status }
    var pickedPriority: IssuePriority { priority }
    var pickedAssignee: IssueAssignee {
        IssueAssignee(assigneeId: assigneeId, assigneeAgentId: assigneeAgentId)
    }
    var teamUsers: [UserEntity] { users }
    var teamAgents: [AgentDefinitionEntity] { agents }
    var teamLabels: [LabelEntity] { labels }
    var assignedLabelIds: Set<String> { labelIds }
    var pickerBoards: [BoardEntity] { boards }
    var pickedBoardId: String { boardId ?? "" }

    func pickStatus(_ status: ResolvedIssueStatus) {
        self.status = status
        noteChipChange()
    }

    func pickPriority(_ priority: IssuePriority) {
        self.priority = priority
        noteChipChange()
    }

    func pickAssignee(_ assignee: IssueAssignee) {
        assigneeId = assignee.assigneeId
        assigneeAgentId = assignee.assigneeAgentId
        noteChipChange()
    }

    func toggleLabelPick(_ labelId: String) {
        if labelIds.contains(labelId) {
            labelIds.remove(labelId)
        } else {
            labelIds.insert(labelId)
        }
        noteChipChange()
    }

    func createLabelPick(named name: String) {
        Task { await createAndSelectLabel(name: name, color: autoLabelColor(for: name)) }
    }
}
