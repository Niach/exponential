import ExpCore
import ExpUI
import Foundation
import GRDB

/// #EXP-2696 (new-composer.json): THE New composer's state, ONE for issues
/// and chats behind the one New button. It reuses the two models that
/// already send and create:
///
/// - `chat` (`AgentComposerModel`) owns THE text field (kept across every
///   tab switch), the attachments, the `+` and the send: an agent tab =
///   `pickAgent` (`sessions.send({agentId})`), a device tab = Temporary
///   session on that device (`selectDevice`, `sessions.send` new chat). It
///   is bound to ONE team (its pools, the send's `teamId`), so a team change
///   rebuilds it with the draft carried (`carryDraft`).
/// - `issue` (`IssueDraftViewModel`, composer mode: no `issue_drafts` row)
///   owns the Issue tab's title and property picks; Create = its existing
///   `create()` with the composer's text as the description.
///
/// The draft is ONE `composer_drafts` row (`new:<userId>`, text + `state`)
/// written through `ComposerDraftWriter`; reopening restores it
/// (`ComposerDraft.restore`); a send / Create deletes it.
@MainActor @Observable
final class NewComposerModel {
    let accountId: String
    let seed: AgentComposerSeed
    @ObservationIgnored let deps: AppDependencies
    @ObservationIgnored let teamState: TeamState
    let devicesModel: AgentsViewModel

    private(set) var chat: AgentComposerModel
    /// The Issue tab's model, made the first time the tab (or a restored
    /// issue) needs it.
    private(set) var issue: IssueDraftViewModel?
    /// #EXP-2974: the tab picked (by hand, a seed or a restore), kept
    /// whatever happens to its target; `seeking` = a play button's subject
    /// with no tab of its own: its device tab once the devices are known.
    private(set) var target: NewComposer.Pick
    var pickedTab: String? { target.value }
    /// A restored device tab's model and effort until ITS device is here
    /// (its own defaults seed first).
    @ObservationIgnored private var pendingPicks: ComposerDraft.State.Picks?
    var teamFilter: NewComposer.TeamFilter = .all {
        didSet { if teamFilter != oldValue { followTeams() } }
    }
    /// The Assistant's model pick (kept in the draft; read-only for an agent
    /// that pins one).
    var agentModelPick: String?
    /// The Assistant's effort pick (beside its model).
    var agentEffortPick: String?
    /// The resolved default team (no team filter, no agent team).
    private(set) var defaultTeamId: String?
    /// New › Issue's default board (an opener's, else the resolver's).
    private(set) var defaultBoardId: String?
    /// The draft was restored (or there was none): writes may begin.
    private(set) var restored = false
    /// A send or Create went out, or the draft was discarded: leaving
    /// never toasts and nothing more is written.
    private(set) var finished = false
    /// #EXP-3045: the saved draft's files that are not in the strip yet.
    let draftFiles = ComposerDraftFiles()
    /// The person changed the draft since it was shown: only then does an
    /// emptied field delete the row, and no other device's row shows here.
    @ObservationIgnored private var edited = false
    /// The draft as the row (or nothing) showed it.
    @ObservationIgnored private var shown = ""
    @ObservationIgnored private var shownPlace = ""
    /// What shows came from the synced row (it goes when the row does).
    @ObservationIgnored private var rowShown = false
    @ObservationIgnored private var rowTask: Task<Void, Never>?
    @ObservationIgnored private var loadTask: Task<Void, Never>?
    @ObservationIgnored private var restoring: Task<Void, Never>?
    /// Picks uploading now, and the ones that failed: those wait for Retry,
    /// the send or the next close.
    @ObservationIgnored private var uploading: Set<UUID> = []
    @ObservationIgnored private var uploadFailed: Set<UUID> = []
    @ObservationIgnored private var loadingForAct = false
    /// Create is in flight.
    private(set) var creating = false
    /// #EXP-2782: the filter a move from another server's composer starts on
    /// (the restored draft's never replaces it).
    @ObservationIgnored private let startFilter: NewComposer.TeamFilter?
    /// The issue Create filed (the page opens it and consumes it).
    var createdIssueId: String?

    init(
        accountId: String, deps: AppDependencies, teamState: TeamState, devicesModel: AgentsViewModel,
        seed: AgentComposerSeed, moved: NewComposerMove? = nil
    ) {
        self.accountId = accountId
        startFilter = moved?.filter
        self.deps = deps
        self.teamState = teamState
        self.devicesModel = devicesModel
        self.seed = seed
        let start = seed.tab ?? seed.deviceId.map(NewComposer.deviceValue)
        target = NewComposer.Pick(start, name: moved?.tabName, seeking: seed.hasSubject)
        defaultBoardId = seed.boardId
        chat = Self.makeChat(
            teamId: seed.teamId ?? TeamGroups.ordered(teamState.teams).first?.id,
            accountId: accountId, deps: deps, devicesModel: devicesModel,
            seed: AgentComposerSeed(promptId: seed.promptId, deviceId: seed.deviceId, text: seed.text, repositoryId: seed.repositoryId)
        )
        if let filter = moved?.filter { teamFilter = filter }
        // #EXP-3045: the picked files come along; they upload on this server.
        if let moved {
            chat.takeAttachments(images: moved.images, files: moved.files)
            edited = true
        }
        if NewComposer.kind(start ?? "") == .issue { ensureIssue() }
        if let title = moved?.title, !title.isEmpty { ensureIssue(); issue?.title = title }
    }

    private static func makeChat(
        teamId: String?, accountId: String, deps: AppDependencies, devicesModel: AgentsViewModel, seed: AgentComposerSeed
    ) -> AgentComposerModel {
        let model = AgentComposerModel(teamId: teamId, accountId: accountId, deps: deps, devicesModel: devicesModel, seed: seed)
        model.crossTeam = true
        model.inlineRefs = true
        model.reconcileDevice()
        Task { await model.load() }
        return model
    }

    var me: String? { deps.auth.userId(forAccountId: accountId) }

    /// #EXP-2782 (`teamFilterShown`): the team filter shows only on the issue
    /// and device tabs, with more than one team.
    var teamFilterShown: Bool { NewComposer.teamFilterShown(kind: kind, teamCount: teams.count) }

    /// THE row of this composer (`new:<userId>`).
    var draftKey: String? { me.map { ComposerDraft.Target.new($0).key } }

    // MARK: - Tabs

    /// Every listed device; the startable ones (`candidateDevices`) are targets.
    private var devices: [NewComposer.Device] {
        (devicesModel.devices ?? []).map {
            NewComposer.Device(
                id: $0.deviceId, name: LaunchVocabulary.deviceName($0),
                online: devicesModel.presence($0).pickable, coding: $0.hasRunnableAgent
            )
        }
    }

    private var devicesLoaded: Bool { devicesModel.devices != nil }

    /// Every target, the selected one and whether it can be sent to.
    var tabs: NewComposer.Tabs {
        target.tabs(
            agents: chat.agents, me: me, devices: devices, seekedDevice: chat.device?.deviceId,
            agentsLoaded: chat.agentsLoaded, devicesLoaded: devicesLoaded
        )
    }

    /// The selected tab's value.
    var selected: String { tabs.selected }

    var kind: NewComposer.TabKind { NewComposer.kind(selected) ?? .issue }

    /// The selected agent tab's definition.
    var selectedAgent: AgentDefinitionEntity? {
        guard kind == .agent, let id = NewComposer.targetId(selected) else { return nil }
        return chat.agents.first { $0.id == id }
    }

    var selectedDevice: SteerDevice? {
        guard kind == .device, let id = NewComposer.targetId(selected) else { return nil }
        return chat.candidateDevices.first { $0.deviceId == id }
    }

    /// #EXP-2746 (phone-runner.json): the device tab is a phone running its
    /// on-device `local` agent: no account, repository or effort.
    var isLocal: Bool { kind == .device && (selectedDevice?.isPhone == true || chat.launch.isLocal) }

    var bottomRow: NewComposer.BottomRow {
        NewComposer.composerBottomRow(
            kind: kind,
            assistant: selectedAgent?.isAssistant == true,
            pinsModel: selectedAgent.map { !$0.isAssistant && $0.defaults.model != nil } ?? false,
            local: isLocal
        )
    }

    var placeholder: String {
        switch kind {
        case .issue: NewComposer.Copy.descriptionPlaceholder
        // The tab's own label: a target that is gone keeps its name.
        case .agent: NewComposer.Copy.agentPlaceholder(tabs.current?.label ?? "")
        case .device: NewComposer.Copy.devicePlaceholder(tabs.current?.label ?? "")
        }
    }

    func pick(_ tab: String) {
        guard tab != pickedTab else { return }
        // Its Retry was the other tab's send.
        chat.dismissErrorToast()
        target.pick(tab)
        pendingPicks = nil
        if NewComposer.kind(tab) == .issue { ensureIssue() }
        followTab()
    }

    /// The chat model follows the tab: an agent = its recipient, a device =
    /// Temporary session there; the Issue tab leaves it as it is.
    func followTab() {
        guard !chat.sending else { return }
        settleTarget()
        rebindIfNeeded()
        switch kind {
        case .agent:
            if let id = NewComposer.targetId(selected), chat.agentId != id { chat.pickAgent(id) }
        case .device:
            if chat.agentId != nil { chat.clearAgent() }
            if let id = NewComposer.targetId(selected), chat.deviceId != id { chat.selectDevice(id) }
        case .issue:
            break
        }
    }

    /// #EXP-2974 (`NewComposer.Pick.follow`): the shown default becomes the
    /// pick once the draft has content, a play button's device once it
    /// resolves. Never before the restore: the draft's own tab goes first.
    private func settleTarget() {
        guard restored || target.seeking || target.value != nil else { return }
        var next = target
        next.follow(tabs, agentsLoaded: chat.agentsLoaded, hasContent: hasContent)
        guard next != target else { return }
        target = next
        if kind == .issue { ensureIssue() }
    }

    /// The resolved device moved: its options, then a restored draft's picks.
    func deviceChanged() {
        chat.reconcileDevice()
        applyPendingPicks()
    }

    private func applyPendingPicks() {
        guard let picks = pendingPicks, kind == .device, let id = NewComposer.targetId(selected),
              chat.deviceId == id, chat.device != nil else { return }
        pendingPicks = nil
        if let model = picks.model { chat.launch.model = model }
        if let effort = picks.effort { chat.launch.effort = effort }
    }

    // MARK: - Teams

    /// The team the chat model is bound to: a play button's subject team, a
    /// team agent's own, the filter's first team, else the default.
    var composerTeamId: String? {
        let synced = Set(teamState.teams.map(\.id))
        if let teamId = seed.teamId, synced.contains(teamId) { return teamId }
        // An agent that is gone or still loading moves nothing (#EXP-2974).
        if kind == .agent, tabs.state != .ready, let teamId = chat.teamId, synced.contains(teamId) { return teamId }
        if let agent = selectedAgent, !agent.isAssistant, synced.contains(agent.teamId) { return agent.teamId }
        if let first = teamFilter.teamIds?.first { return first }
        if let defaultTeamId, synced.contains(defaultTeamId) { return defaultTeamId }
        return teamState.orderedTeams.first?.id
    }

    /// The teams the filter offers (the viewer's synced teams).
    var teams: [TeamEntity] { teamState.orderedTeams }

    var teamFilterLabel: String {
        NewComposer.teamFilterLabel(teamFilter, teams: teams.map { (id: $0.id, name: $0.name) })
    }

    /// The filter scopes a device tab's chat (a launch's other teams) and the
    /// issue's team options; #EXP-2782: never an agent tab's (the Assistant
    /// and a team agent have no team scope).
    private func followTeams() {
        rebindIfNeeded()
        applyTeams(to: chat)
    }

    private func applyTeams(to model: AgentComposerModel) {
        model.plainPicked = teamFilter.teamIds ?? composerTeamId.map { [$0] } ?? []
    }

    /// A team change rebuilds the chat model (its pools are one team's),
    /// carrying the text, the attachments and the device / repository picks.
    private func rebindIfNeeded() {
        let teamId = composerTeamId
        guard chat.teamId != teamId, !chat.isStartInFlight, !creating else { return }
        let previous = chat
        previous.release()
        let next = Self.makeChat(teamId: teamId, accountId: accountId, deps: deps, devicesModel: devicesModel, seed: .empty)
        next.carryDraft(from: previous, keepPicks: true)
        next.launch.model = previous.launch.model
        next.launch.effort = previous.launch.effort
        chat = next
        applyTeams(to: next)
        if let agentId = previous.agentId { next.pickAgent(agentId) }
        if next.draftEditor !== previous.draftEditor, previous.draftEditor.isEditing {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(150))
                next.draftEditor.focusEnd()
            }
        }
    }

    /// The resolver's default team and board (the issue surface's recents,
    /// the viewer's activity), once per open.
    func resolveDefaults() async {
        let boards = teamState.boards
        let recents = ScopeRecents.read(accountId: accountId, surface: .issue)
        let me = me
        let activity = (try? await deps.db.pool(forAccountId: accountId).read { db in
            try ScopeWorld.activity(db, userId: me)
        }) ?? [:]
        let world = ScopeWorld.world(teams: teamState.teams, boards: boards, activity: activity)
        let resolved = ScopePicker.resolveDefault(world: world, mode: .teamBoard, recents: recents)
        defaultTeamId = resolved.teamId
        if defaultBoardId == nil { defaultBoardId = resolved.boardId }
        if let boardId = defaultBoardId { issue?.adoptDefaultBoard(boardId) }
        followTeams()
    }

    // MARK: - Issue

    /// The Issue tab's model, bound to the default board (the team filter's
    /// teams first).
    func ensureIssue(_ restoring: ComposerDraft.State.Issue? = nil) {
        guard issue == nil else { return }
        let boardId = restoring?.boardId ?? defaultBoardId
        let model = IssueDraftViewModel(
            draftId: UUID().uuidString.lowercased(),
            boardId: boardId,
            statusId: restoring?.status,
            parentId: nil,
            resolved: restoring?.boardId == nil && seed.boardId == nil,
            composer: true
        )
        if let restoring {
            model.title = restoring.title
            model.priority = Self.priority(restoring.priority)
            model.assigneeId = restoring.assigneeId
            model.labelIds = Set(restoring.labelIds)
        }
        model.start(deps: deps, accountId: accountId)
        issue = model
    }

    /// Fixture state's `priority` is a number: the contract order with none
    /// first (0 none, 1 urgent … 4 low).
    static func priorityNumber(_ priority: IssuePriority) -> Int {
        IssuePriority.allCases.firstIndex(of: priority) ?? 0
    }

    static func priority(_ number: Int?) -> IssuePriority {
        guard let number, IssuePriority.allCases.indices.contains(number) else { return .none }
        return IssuePriority.allCases[number]
    }

    // MARK: - The draft

    var title: String { issue?.title ?? "" }

    /// `composerHasContent`: text, a title (kept while another tab shows)
    /// or a file; picks alone never.
    var hasContent: Bool {
        NewComposer.composerHasContent(
            text: chat.draftText,
            title: title,
            attachmentIds: chat.stripIds.map(\.uuidString) + draftFiles.missing
        )
    }

    /// The files a saved draft names: what landed, and what is still missing.
    private var savedFiles: [String] { draftFiles.saved(landed: chat.landedIds) }

    /// What reopening restores besides the text.
    var draftState: ComposerDraft.State {
        let launch = chat.launch
        let issueState = issue.map { vm in
            ComposerDraft.State.Issue(
                title: vm.title,
                teamId: vm.board?.teamId,
                boardId: vm.boardId,
                status: vm.status.rowId,
                priority: Self.priorityNumber(vm.priority),
                assigneeId: vm.assigneeId,
                labelIds: vm.labelIds.sorted()
            )
        }
        return ComposerDraft.State(
            tab: target.value,
            tabName: target.name,
            teams: teamFilter.teamIds,
            issue: issueState,
            picks: ComposerDraft.State.Picks(
                deviceId: kind == .device ? NewComposer.targetId(selected) : nil,
                // #EXP-2746: a phone's local agent has no login, effort or repository.
                account: launch.account.isEmpty || isLocal ? nil : launch.account,
                model: kind == .agent ? agentModelPick : pendingPicks?.model ?? launch.model,
                effort: kind == .agent ? agentEffortPick : pendingPicks?.effort != nil ? pendingPicks?.effort
                    : launch.effort == LaunchVocabulary.cliDefault || isLocal ? nil : launch.effort,
                repositoryId: isLocal ? nil : chat.repoPick
            ),
            attachmentIds: savedFiles,
            expanded: false
        )
    }

    /// The row's team: the first team the draft names, else the person's first.
    private var draftTeamId: String? {
        issue?.board?.teamId ?? teamFilter.teamIds?.first ?? teamState.orderedTeams.first?.id
    }

    /// What a write compares (text + state).
    var draftStamp: String { "\(chat.draftText)\u{1}\(title)\u{1}\(draftState.jsonText)" }

    /// What the person writes: the text, the title and the picked files.
    private var content: String {
        "\(chat.draftText)\u{1}\(title)\u{1}\(chat.stripIds.map(\.uuidString).joined(separator: ","))"
    }

    /// Where it goes, as far as the person picks it.
    private var place: String {
        var state = draftState
        state.picks = .init()
        state.attachmentIds = []
        state.issue?.title = ""
        return state.jsonText
    }

    private func noticeEdit() {
        if content != shown { edited = true }
    }

    /// Write the row (debounced, or `now`); an emptied draft deletes it. A
    /// draft only opened is not written back: a newer row may be on its way.
    func persist(now: Bool = false) {
        guard restored, !finished else { return }
        noticeEdit()
        draftFiles.know(chat.landedIds)
        guard let key = draftKey else { return }
        let content = NewComposer.composerHasContent(text: chat.draftText, title: title, attachmentIds: savedFiles)
        guard edited || (content && (now || place != shownPlace)) else { return }
        // No team known yet: it stays on this device until one is.
        deps.composerDrafts.writer(accountId: accountId).write(
            key: key, teamId: draftTeamId ?? "", text: chat.draftText, state: draftState.jsonText, hasContent: content, now: now
        )
    }

    /// Drop the row now (a send, Create, Discard).
    private func dropDraft() {
        guard let key = draftKey, let teamId = draftTeamId ?? teamState.orderedTeams.first?.id else { return }
        deps.composerDrafts.writer(accountId: accountId).write(
            key: key, teamId: teamId, text: "", state: nil, hasContent: false, now: true
        )
    }

    /// Restore the synced row once (its text only into an empty field; an
    /// opener's seed tab wins over the restored one). Old `newChat:` rows are
    /// read once as the text, then dropped.
    func restore() async {
        // Its own task: a page that closes meanwhile never cuts the read
        // short, which would pass for "there is no draft".
        let task = restoring ?? Task { await readDraft() }
        restoring = task
        await task.value
    }

    private func readDraft() async {
        guard !restored else { return }
        edited = edited || !chat.stripIds.isEmpty || !title.isEmpty
            || (!chat.draftText.isEmpty && chat.draftText != seed.text)
        defer {
            shown = content
            restored = true
            followTab()
            shownPlace = place
            persist()
            uploadEagerly()
            loadDraftFiles()
            followRow()
        }
        guard let key = draftKey else { return }
        // The pools first: a restored team, device or repository is clamped
        // to what the viewer has NOW (the tab never is, #EXP-2974).
        for _ in 0..<20 where chat.agents.isEmpty {
            try? await Task.sleep(for: .milliseconds(100))
        }
        let writer = deps.composerDrafts.writer(accountId: accountId)
        await writer.restored()
        let row = await deps.composerDrafts.row(accountId: accountId, key: key)
        let text = writer.local(key) ?? row?.text
        let pending = writer.local(key) != nil
        let stateJSON = pending ? writer.localState(key) : row?.state
        // The delete of a draft that went out is still on its way: its row
        // brings no files back.
        if pending, stateJSON == nil { draftFiles.know(Self.fileIds(row?.state)) }
        rowShown = row != nil && !pending
        // Not on the server yet: it goes out again from here.
        if pending { edited = true }
        // The files the last composer could not upload before it closed.
        if let unsaved = deps.composerDrafts.takeUnsaved(accountId: accountId) {
            chat.takeAttachments(images: unsaved.images, files: unsaved.files, uploads: unsaved.uploads)
            draftFiles.know(chat.landedIds)
            edited = true
        }
        if row == nil, writer.local(key) == nil {
            // #EXP-2696: an old New chat draft becomes this one's text.
            let legacy = await deps.composerDrafts.legacyNewChatRows(accountId: accountId)
            if let first = legacy.first(where: { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }),
               chat.draftText.isEmpty {
                chat.draftText = first.text
            }
            for old in legacy {
                writer.write(key: old.key, teamId: old.teamId, text: "", now: true)
            }
            return
        }
        if let text, chat.draftText.isEmpty { chat.draftText = text }
        let available = ComposerDraft.Available(
            teamIds: teams.map(\.id),
            deviceIds: chat.candidateDevices.map(\.deviceId),
            repositoryIds: chat.repos.map(\.id)
        )
        let state = ComposerDraft.restore(json: stateJSON, available: available)
        if let tab = state.tab {
            if target.value == nil, !seed.hasSubject {
                target.pick(tab, name: state.tabName)
            } else if target.value == tab, target.name == nil {
                // Reopen names the tab alone: its last known name is the draft's.
                target.pick(tab, name: state.tabName)
            }
        }
        teamFilter = startFilter ?? state.teams.map(NewComposer.TeamFilter.teams) ?? .all
        if let issueState = state.issue {
            if issue == nil {
                ensureIssue(issueState)
            } else if let issue, issue.title.isEmpty {
                issue.title = issueState.title
            }
        }
        if kind == .issue { ensureIssue() }
        // The tab first: a device's own defaults go under the draft's picks.
        followTab()
        if kind == .agent {
            if let model = state.picks.model { agentModelPick = model }
            if let effort = state.picks.effort { agentEffortPick = effort }
        } else if kind == .device {
            pendingPicks = state.picks
            applyPendingPicks()
        } else {
            if let model = state.picks.model { chat.launch.model = model }
            if let effort = state.picks.effort { chat.launch.effort = effort }
        }
        if let repositoryId = state.picks.repositoryId { chat.repoPick = repositoryId }
        draftFiles.expect(state.attachmentIds)
    }

    // MARK: - The draft's files (#EXP-3045)

    /// The team the act would upload into.
    private var uploadTeamId: String? {
        switch kind {
        case .issue: issue?.board?.teamId ?? chat.teamId
        case .agent: selectedAgent?.teamId ?? chat.teamId
        case .device: chat.teamId
        }
    }

    /// Changes with the strip's picks to upload and the team they go into.
    var uploadStamp: String {
        "\(uploadTeamId ?? "")|\(chat.unsavedIds.map(\.uuidString).joined(separator: ","))"
    }

    /// Picked files upload as they are picked, so the saved draft names them.
    func uploadEagerly(retrying: Bool = false) {
        guard restored, !finished, let teamId = uploadTeamId else { return }
        if retrying { uploadFailed = [] }
        let ids = chat.unsavedIds.filter { !uploading.contains($0) && !uploadFailed.contains($0) }
        guard !ids.isEmpty else { return }
        uploading.formUnion(ids)
        let chat = chat
        Task {
            let failed = await chat.uploadEarly(ids, teamId: teamId)
            uploading.subtract(ids)
            uploadFailed.formUnion(failed.map(\.id))
            // A send (or the closing page) says it itself.
            let kept = failed.filter { self.chat.stripIds.contains($0.id) }.map(\.failure)
            guard !kept.isEmpty, !finished, !closing, !actionPending else { return }
            self.chat.showUploadFailures(kept) { [weak self] in self?.uploadEagerly(retrying: true) }
        }
    }

    /// Asks for the missing files once; true = the strip has them all. One
    /// the server no longer has is named and leaves the draft.
    private func loadOnce() async -> Bool {
        guard !draftFiles.missing.isEmpty else { return true }
        let api = deps.attachmentsApi
        let accountId = accountId
        let gone = await draftFiles.load({ id -> ComposerDraftFiles.Answer<DownloadedAttachment> in
            do {
                return .file(try await api.downloadFile(accountId: accountId, attachmentId: id))
            } catch {
                return ComposerDraftFiles.isGone(error) ? .gone : .later(error)
            }
        }, take: { files in
            noticeEdit()
            for (id, file) in files { chat.restoreAttachment(id: id, file) }
            shown = content
        })
        if gone > 0 {
            edited = true
            persist()
            Toaster.shared.error(Self.loadTitle(gone))
        }
        return gone == 0 && draftFiles.missing.isEmpty
    }

    private static func loadTitle(_ count: Int) -> String {
        FeedbackStates.Errors.title(verb: "load", thing: count == 1 ? "the file" : "\(count) files")
    }

    /// Loads the draft's files while the composer is open, again and again
    /// while there is no answer.
    private func loadDraftFiles() {
        guard loadTask == nil, !draftFiles.missing.isEmpty else { return }
        loadTask = Task { [weak self] in
            var pause = 2
            while let self, !self.finished, !self.closing, !self.draftFiles.missing.isEmpty, !Task.isCancelled {
                _ = await self.loadOnce()
                if self.draftFiles.missing.isEmpty { break }
                try? await Task.sleep(for: .seconds(pause))
                pause = min(pause * 2, 30)
            }
            self?.loadTask = nil
        }
    }

    /// Nothing goes out without the draft's files: runs `then` once they are
    /// all here, else says so.
    func withFiles(_ then: @escaping @MainActor @Sendable () -> Void) {
        guard !draftFiles.missing.isEmpty else { return then() }
        guard !loadingForAct else { return }
        loadingForAct = true
        Task {
            let all = await loadOnce()
            loadingForAct = false
            guard !finished, !closing else { return }
            if all { return then() }
            let left = draftFiles.missing.count
            guard left > 0 else { return }
            Toaster.shared.show(ToastItem(
                kind: .error,
                title: Self.loadTitle(left),
                description: draftFiles.lastError?.userFacingMessage,
                action: ToastAction(label: FeedbackStates.Errors.retry) { [weak self] in
                    Task { @MainActor in self?.withFiles(then) }
                }
            ))
        }
    }

    /// composer-draft.json `fields`: a row that arrives late, or changes
    /// elsewhere, shows while the draft here was not edited.
    private func followRow() {
        rowTask?.cancel()
        guard restored, !finished, let key = draftKey, let rows = deps.composerDrafts.rows(accountId: accountId, key: key) else { return }
        rowTask = Task { [weak self] in
            do {
                for try await row in rows {
                    guard let self, !self.finished else { return }
                    self.rowArrived(row, key: key)
                }
            } catch {}
        }
    }

    private func rowArrived(_ row: ComposerDrafts.SyncedRow?, key: String) {
        guard !actionPending, !closing, row != nil || rowShown else { return }
        noticeEdit()
        let pending = deps.composerDrafts.writer(accountId: accountId).local(key) != nil
        let ids = Self.fileIds(row?.state)
        switch ComposerDraftFiles.arrival(edited: edited, writePending: pending) {
        case .ignore:
            return
        case .adopt:
            guard draftFiles.expect(ids) else { return }
            edited = true
            persist()
        case .show:
            rowShown = row != nil
            for id in chat.stripIds {
                guard let file = chat.uploads.uploaded(id.uuidString)?.id, !ids.contains(file) else { continue }
                chat.removeStaged(id: id)
            }
            // A play button's text stays.
            let seeded = seed.text?.isEmpty == false && chat.draftText == seed.text
            let text = row?.text ?? ""
            if !seeded, chat.draftText != text { chat.draftText = text }
            let state = Self.fields(row?.state)
            let title = state.issue?.title ?? ""
            if title != self.title {
                ensureIssue(state.issue)
                issue?.title = title
            }
            draftFiles.show(ids, landed: chat.landedIds)
            shown = content
        }
        loadDraftFiles()
    }

    /// A row's state without the picks a restore clamps.
    private static func fields(_ json: String?) -> ComposerDraft.State {
        ComposerDraft.restore(json: json, available: .init(teamIds: [], deviceIds: [], repositoryIds: []))
    }

    private static func fileIds(_ json: String?) -> [String] { fields(json).attachmentIds }

    // MARK: - Leaving

    /// The page is closing: what still uploads is the closing's to name.
    @ObservationIgnored private var closing = false

    /// The page is leaving (Back): a draft with content stays, an empty one is
    /// dropped. `saved` = it stays WITH its files: at once, or when the last
    /// one landed (#EXP-3045).
    func leave(saved: @escaping @MainActor @Sendable () -> Void) {
        chat.dismissErrorToast()
        guard !finished else { return }
        guard restored else {
            // Closed within the first moment: the draft is read first.
            Task {
                await restore()
                leave(saved: saved)
            }
            return
        }
        noticeEdit()
        let result = NewComposer.composerDismiss(how: .close, hasContent: hasContent)
        rowTask?.cancel()
        guard result.keep else {
            if edited { dropDraft() }
            return
        }
        persist(now: true)
        guard !chat.unsavedIds.isEmpty || actionPending else {
            if result.toast { saved() }
            return
        }
        let files = ComposerDrafts.UnsavedFiles(images: chat.pendingImages, files: chat.pendingFiles, uploads: chat.uploads)
        deps.composerDrafts.keep(files, accountId: accountId)
        finishSaving(files, saved: saved)
    }

    /// The closed page's files: the draft names them once they landed. The
    /// next composer may take them over; then they are its own.
    private func finishSaving(_ files: ComposerDrafts.UnsavedFiles, saved: @escaping @MainActor @Sendable () -> Void) {
        closing = true
        let drafts = deps.composerDrafts
        Task {
            let failed: [UploadFailure] = if let teamId = uploadTeamId ?? draftTeamId {
                await chat.uploadEarly(chat.unsavedIds, teamId: teamId).map(\.failure)
            } else {
                // No team is known: the server was never heard from.
                chat.unsaved(reason: TransportErrors.kind(.refused, online: NetworkReachability.isOnline).copy)
            }
            // A send that was under way goes first: it may take them along.
            while actionPending { try? await Task.sleep(for: .milliseconds(200)) }
            guard drafts.unsaved[accountId] === files else { return }
            let went = chat.landedRootId != nil || chat.landedAgentId != nil
            guard !finished, !went, hasContent else {
                drafts.keep(nil, accountId: accountId)
                if !finished { dropDraft() }
                return
            }
            persist(now: true)
            if chat.unsavedIds.isEmpty {
                drafts.keep(nil, accountId: accountId)
                saved()
            } else {
                chat.showUploadFailures(failed) { self.finishSaving(files, saved: saved) }
            }
        }
    }

    /// `···` › Discard draft: drop it all.
    func discard() {
        _ = NewComposer.composerDismiss(how: .discard, hasContent: hasContent)
        dropDraft()
        finished = true
        rowTask?.cancel()
        draftFiles.drop()
        chat.dismissErrorToast()
        chat.draftText = ""
        for image in chat.pendingImages { chat.removeAttachment(id: image.id) }
        for file in chat.pendingFiles { chat.removeAttachment(id: file.id) }
        issue?.title = ""
    }

    /// The page is back on screen: after a send or Create, what is typed now
    /// is a new draft; one that closed takes its files back.
    func reopened() {
        if finished, !hasContent {
            finished = false
            shown = content
            edited = false
        }
        guard closing else { return }
        closing = false
        _ = deps.composerDrafts.takeUnsaved(accountId: accountId)
        uploadFailed = []
        uploadEagerly()
        loadDraftFiles()
        followRow()
    }

    /// A message went out (the chat model's landing): the draft goes. What was
    /// typed or picked meanwhile is a new one.
    func sent() {
        issue?.title = ""
        filed()
        guard hasContent else { return }
        finished = false
        edited = true
        persist(now: true)
        uploadEagerly()
    }

    /// The draft became a message or an issue.
    private func filed() {
        dropDraft()
        draftFiles.drop()
        rowTask?.cancel()
        finished = true
    }

    // MARK: - The action

    var canAct: Bool {
        switch kind {
        case .issue: issue?.canCreate == true && !creating
        case .agent, .device: tabs.state == .ready && chat.canSubmit && !creating
        }
    }

    var actionPending: Bool { kind == .issue ? creating : chat.sending }

    /// Send (an agent or a device tab) or Create (the Issue tab).
    func act() {
        withFiles { [weak self] in self?.goOut() }
    }

    private func goOut() {
        switch kind {
        case .agent, .device:
            followTab()
            // What is lit is what Send uses: there or nowhere (#EXP-2974).
            guard tabs.state == .ready else { return }
            // #EXP-2696: only a pickable model rides (a pinned agent's is read-only).
            let pickable = kind == .agent && bottomRow.fields.contains { $0.id == .model && $0.mode == .pick }
            chat.agentModel = pickable ? agentModelPick : nil
            chat.agentEffort = pickable ? agentEffortPick : nil
            chat.submit()
        case .issue:
            create()
        }
    }

    /// Create issue through the EXISTING create path: the composer's text is
    /// the description. #EXP-3045: its files upload into the board's team
    /// FIRST and go along with the create; one that fails stops it, with
    /// everything still here, and Retry uploads only the rest.
    private func create() {
        guard kind == .issue, let issue, issue.canCreate, let teamId = issue.board?.teamId, !creating else { return }
        creating = true
        let chat = chat
        Task {
            let uploaded = await chat.uploadPending(teamId: teamId) { [weak self] in self?.create() }
            guard let uploaded else {
                creating = false
                followTab()
                return
            }
            // A file or a board of another team picked meanwhile: once more,
            // with the strip as it is now.
            let strip = chat.pendingImages.map(\.id.uuidString) + chat.pendingFiles.map(\.id.uuidString)
            guard strip == uploaded.picks, issue.board?.teamId == teamId else {
                creating = false
                create()
                return
            }
            // The files ride as the issue's Files: their markers leave its text,
            // never the composer's.
            issue.setDescription(ComposerAttachments.issueDescription(chat.draftText))
            let id = await issue.create(attachmentIds: uploaded.attachmentIds)
            creating = false
            if let id {
                filed()
                createdIssueId = id
            } else {
                if let message = issue.error {
                    Toaster.shared.error(message)
                    issue.error = nil
                }
                followTab()
            }
        }
    }
}

/// #EXP-2782: the New composer moving to another signed-in server (a team
/// of that server picked in its team filter): what the new composer starts
/// with besides the seed (the text and tab ride it).
struct NewComposerMove {
    let accountId: String
    let filter: NewComposer.TeamFilter
    let seed: AgentComposerSeed
    let title: String
    /// The tab's target's name (its device may not be on that server).
    var tabName: String?
    var images: [PendingSteerImage] = []
    var files: [PendingSteerFile] = []
}
