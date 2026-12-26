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
    /// The tab picked (by hand, a seed or a restore); nil = the default.
    private(set) var pickedTab: String?
    /// A play button's subject with no tab of its own: its device tab once
    /// the devices are known (a launch, like the old Temporary session).
    @ObservationIgnored private var wantsDeviceTab: Bool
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
        pickedTab = start
        wantsDeviceTab = start == nil && seed.hasSubject
        defaultBoardId = seed.boardId
        chat = Self.makeChat(
            teamId: seed.teamId ?? TeamGroups.ordered(teamState.teams).first?.id,
            accountId: accountId, deps: deps, devicesModel: devicesModel,
            seed: AgentComposerSeed(promptId: seed.promptId, deviceId: seed.deviceId, text: seed.text, repositoryId: seed.repositoryId)
        )
        if let filter = moved?.filter { teamFilter = filter }
        if NewComposer.kind(pickedTab ?? "") == .issue { ensureIssue() }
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

    /// The online coding devices (the composer's machine pool).
    private var devices: [NewComposer.Device] {
        chat.candidateDevices.map {
            NewComposer.Device(id: $0.deviceId, name: LaunchVocabulary.deviceName($0), online: true, coding: true)
        }
    }

    func tabs(_ formFactor: NewComposer.FormFactor) -> NewComposer.Tabs {
        var picked = pickedTab
        if picked == nil, wantsDeviceTab, let device = chat.device {
            picked = NewComposer.deviceValue(device.deviceId)
        }
        return NewComposer.composerTabs(agents: chat.agents, me: me, devices: devices, picked: picked, formFactor: formFactor)
    }

    /// The selected tab's value (the phone's row decides; the kind does not
    /// depend on the form factor).
    var selected: String { tabs(.wide).selected }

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
        case .agent: NewComposer.Copy.agentPlaceholder(selectedAgent?.name ?? "")
        case .device: NewComposer.Copy.devicePlaceholder(selectedDevice.map(LaunchVocabulary.deviceName) ?? "")
        }
    }

    func pick(_ tab: String) {
        guard tab != selected else { return }
        pickedTab = tab
        wantsDeviceTab = false
        if NewComposer.kind(tab) == .issue { ensureIssue() }
        followTab()
    }

    /// The chat model follows the tab: an agent = its recipient, a device =
    /// Temporary session there; the Issue tab leaves it as it is.
    func followTab() {
        guard !chat.sending else { return }
        rebindIfNeeded()
        switch kind {
        case .agent:
            if let id = NewComposer.targetId(selected), chat.agentId != id { chat.pickAgent(id) }
        case .device:
            if chat.agentId != nil { chat.clearAgent() }
            if let id = NewComposer.targetId(selected), chat.device?.deviceId != id { chat.selectDevice(id) }
        case .issue:
            break
        }
    }

    // MARK: - Teams

    /// The team the chat model is bound to: a play button's subject team, a
    /// team agent's own, the filter's first team, else the default.
    var composerTeamId: String? {
        let synced = Set(teamState.teams.map(\.id))
        if let teamId = seed.teamId, synced.contains(teamId) { return teamId }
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
        guard chat.teamId != teamId, !chat.isStartInFlight else { return }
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
            attachmentIds: (chat.pendingImages.map(\.id.uuidString) + chat.pendingFiles.map(\.id.uuidString))
        )
    }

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
            tab: pickedTab == nil ? nil : selected,
            teams: teamFilter.teamIds,
            issue: issueState,
            picks: ComposerDraft.State.Picks(
                deviceId: kind == .device ? NewComposer.targetId(selected) : nil,
                // #EXP-2746: a phone's local agent has no login, effort or repository.
                account: launch.account.isEmpty || isLocal ? nil : launch.account,
                model: kind == .agent ? agentModelPick : launch.model,
                effort: kind == .agent ? agentEffortPick
                    : launch.effort == LaunchVocabulary.cliDefault || isLocal ? nil : launch.effort,
                repositoryId: isLocal ? nil : chat.repoPick
            ),
            // Picked files stay only while the composer is open (they upload
            // at the send).
            attachmentIds: [],
            expanded: false
        )
    }

    /// The row's team: the first team the draft names, else the person's first.
    private var draftTeamId: String? {
        issue?.board?.teamId ?? teamFilter.teamIds?.first ?? teamState.orderedTeams.first?.id
    }

    /// What a write compares (text + state).
    var draftStamp: String { "\(chat.draftText)\u{1}\(title)\u{1}\(draftState.jsonText)" }

    /// Write the row (debounced, or `now`); an emptied draft deletes it.
    func persist(now: Bool = false) {
        guard restored, !finished, let key = draftKey, let teamId = draftTeamId else { return }
        let content = NewComposer.composerHasContent(text: chat.draftText, title: title)
        deps.composerDrafts.writer(accountId: accountId).write(
            key: key, teamId: teamId, text: chat.draftText, state: draftState.jsonText, hasContent: content, now: now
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
        guard !restored else { return }
        defer { restored = true }
        guard let key = draftKey else { return }
        // The pools first: a restored tab, team, device or repository is
        // clamped to what the viewer has NOW.
        for _ in 0..<20 where chat.agents.isEmpty {
            try? await Task.sleep(for: .milliseconds(100))
        }
        let writer = deps.composerDrafts.writer(accountId: accountId)
        await writer.restored()
        let row = await deps.composerDrafts.row(accountId: accountId, key: key)
        let text = writer.local(key) ?? row?.text
        let stateJSON = writer.localState(key) ?? row?.state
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
            tabs: tabs(.wide).visible.map(\.value) + tabs(.wide).overflow.map(\.value),
            teamIds: teams.map(\.id),
            deviceIds: chat.candidateDevices.map(\.deviceId),
            repositoryIds: chat.repos.map(\.id)
        )
        let state = ComposerDraft.restore(json: stateJSON, available: available)
        if seed.tab == nil, seed.deviceId == nil, !seed.hasSubject, let tab = state.tab {
            pickedTab = tab
            wantsDeviceTab = false
        }
        teamFilter = startFilter ?? state.teams.map(NewComposer.TeamFilter.teams) ?? .all
        if let issueState = state.issue {
            if issue == nil {
                ensureIssue(issueState)
            } else if let issue, issue.title.isEmpty {
                issue.title = issueState.title
            }
        }
        if let model = state.picks.model {
            if kind == .agent { agentModelPick = model } else { chat.launch.model = model }
        }
        if let effort = state.picks.effort {
            if kind == .agent { agentEffortPick = effort } else { chat.launch.effort = effort }
        }
        if let repositoryId = state.picks.repositoryId { chat.repoPick = repositoryId }
        if NewComposer.kind(selected) == .issue { ensureIssue() }
        followTab()
    }

    // MARK: - Leaving

    /// The page is leaving (Back): a draft with content stays (the toast
    /// says so), an empty one is dropped.
    func leave() -> NewComposer.DismissResult {
        let result = NewComposer.composerDismiss(how: .close, hasContent: !finished && hasContent)
        guard !finished else { return result }
        if result.keep { persist(now: true) } else if restored { dropDraft() }
        return result
    }

    /// `···` › Discard draft: drop it all.
    func discard() {
        _ = NewComposer.composerDismiss(how: .discard, hasContent: hasContent)
        dropDraft()
        finished = true
        chat.draftText = ""
        for image in chat.pendingImages { chat.removeAttachment(id: image.id) }
        for file in chat.pendingFiles { chat.removeAttachment(id: file.id) }
        issue?.title = ""
    }

    /// The page is back on screen after a send or Create: what is typed now
    /// is a new draft.
    func reopened() {
        if finished, !hasContent { finished = false }
    }

    /// A send went out (the chat model's landing): the draft goes.
    func sent() {
        _ = NewComposer.composerDismiss(how: .sent, hasContent: hasContent)
        dropDraft()
        finished = true
    }

    // MARK: - The action

    var canAct: Bool {
        switch kind {
        case .issue: issue?.canCreate == true && !creating
        case .agent, .device: chat.canSubmit
        }
    }

    var actionPending: Bool { kind == .issue ? creating : chat.sending }

    /// Send (an agent or a device tab) or Create (the Issue tab).
    func act() {
        switch kind {
        case .agent, .device:
            followTab()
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
    /// the description, its picked files ride along (uploaded onto the new
    /// issue).
    private func create() {
        guard let issue, issue.canCreate, !creating else { return }
        creating = true
        issue.setDescription(chat.draftText)
        issue.holdFiles(
            chat.pendingImages.map {
                IssueDraftFile(id: $0.id.uuidString, filename: $0.filename, contentType: $0.contentType, sizeBytes: $0.data.count, heldData: $0.data)
            } + chat.pendingFiles.map {
                IssueDraftFile(id: $0.id.uuidString, filename: $0.filename, contentType: $0.contentType, sizeBytes: $0.data.count, heldData: $0.data)
            }
        )
        Task {
            let id = await issue.create()
            creating = false
            if let id {
                sent()
                createdIssueId = id
            } else if let message = issue.error {
                Toaster.shared.error(message)
                issue.error = nil
            }
        }
    }
}

/// #EXP-2782: the New composer moving to another signed-in server (a team
/// of that server picked in its team filter): what the new composer starts
/// with besides the seed (the text and tab ride it).
struct NewComposerMove: Equatable {
    let accountId: String
    let filter: NewComposer.TeamFilter
    let seed: AgentComposerSeed
    let title: String
}
