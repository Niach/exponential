import ExpCore
import ExpUI
import GRDB
import SwiftUI
import UIKit

/// #EXP-2696 (new-composer.json): THE New composer on iOS, ONE for issues and
/// chats behind the one New button. Phones (plan v4, `composerPresentation`):
/// the navigator lays it OVER the page it was opened on (`onClose` set): a
/// chat tab = a docked sheet, the Issue tab = full screen, switching grows
/// one into the other. The iPad's Agent entry hosts it as its detail page.
///
/// Every opener lands here with a seed (`AgentComposerSeed.tab`: New › Issue
/// = `issue`, an agent = `agent:<id>`, a device = `device:<id>`; a play
/// button's issues ride the text as `#IDENT` chips). Closing NEVER discards:
/// a draft with content stays (`new:<userId>`), toasts "Draft saved ·
/// Reopen" and dots the New button; `···` › Discard draft drops it; a send
/// or Create deletes it.
///
/// #EXP-2782 (no active account): the composer works in ONE signed-in
/// server at a time, the last one it worked in (else the home account); its
/// team filter lists every server's teams, and a team of another server
/// moves it there (`AllAccounts.teamFilterPick`), the text, the tab and the
/// issue title carried.
struct NewComposerView: View {
    let seed: AgentComposerSeed
    /// The phone's overlay: close it (the scrim, the swipe, Back). nil = the
    /// iPad's detail page.
    var onClose: (() -> Void)?
    /// Create filed an issue in `accountId`: the host replaces this page
    /// with it (nil = push it).
    var onIssueCreated: ((_ accountId: String, _ issueId: String) -> Void)?

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var homeId
    @State private var moved: NewComposerMove?

    /// The account the composer last worked in (kept across opens).
    private static let lastAccountKey = "new_composer_account_v1"

    private var accountId: String {
        if let moved { return moved.accountId }
        let last = UserDefaults.standard.string(forKey: Self.lastAccountKey)
        return deps.auth.signedInAccounts.contains { $0.id == last } ? last ?? homeId : homeId
    }

    var body: some View {
        let accountId = accountId
        NewComposerPage(
            seed: moved?.seed ?? seed,
            moved: moved,
            onClose: onClose,
            onIssueCreated: onIssueCreated.map { created in { created(accountId, $0) } },
            onMove: { move in
                UserDefaults.standard.set(move.accountId, forKey: Self.lastAccountKey)
                moved = move
            }
        )
        .id(accountId)
        .accountScope(accountId)
    }
}

/// THE New composer in one account (`NewComposerView` picks it).
private struct NewComposerPage: View {
    let seed: AgentComposerSeed
    let moved: NewComposerMove?
    var onClose: (() -> Void)?
    var onIssueCreated: ((String) -> Void)?
    /// #EXP-2782: a team of another server was picked.
    let onMove: (NewComposerMove) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.accountScopes) private var scopes
    @Environment(TeamState.self) private var teamState
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.toaster) private var toaster
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var devicesModel: AgentsViewModel?
    @State private var model: NewComposerModel?
    /// On screen (appear → disappear): only a visible page opens a landing.
    @State private var visible = false
    @State private var teamsOpen = false
    /// EXP-1196: the not-ready row's Sign in pill → the remote sign-in.
    @State private var loginTarget: AgentLoginTarget?
    @State private var updatingAgent: String?

    private var formFactor: NewComposer.FormFactor { sizeClass == .regular ? .wide : .phone }

    private var headerTitle: String {
        model?.kind == .issue ? IssueDraftPage.header : Chats.Copy.Headers.agent
    }

    @ViewBuilder
    private var chromed: some View {
        if onClose != nil {
            // Something on screen from the first frame: `onAppear` builds the model.
            if let model { page(model) } else { Color.clear }
        } else {
            ZStack {
                AppBackground()
                if let model {
                    page(model)
                } else {
                    // EXP-1275: the first load is a placeholder, not a spinner.
                    SkeletonRows()
                        .padding()
                        .frame(maxHeight: .infinity, alignment: .top)
                }
            }
            .pageHeader(headerTitle, pushed: true)
            .background(PopProbe { popped in if popped { left() } }.frame(width: 0, height: 0))
        }
    }

    var body: some View {
        chromed
        .sheet(item: $loginTarget) { target in
            if let devicesModel {
                AgentLoginSheet(viewModel: devicesModel, target: target)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-page")
        .onAppear {
            visible = true
            ensureModels()
            model?.reopened()
            devicesModel?.startObserving()
            if let rootId = model?.chat.landedRootId {
                model?.chat.landedRootId = nil
                Task { @MainActor in open(rootId) }
            }
            if let agentId = model?.chat.landedAgentId {
                model?.chat.landedAgentId = nil
                Task { @MainActor in openAgent(agentId) }
            }
        }
        .onDisappear {
            visible = false
            devicesModel?.stopObserving()
            model?.persist(now: true)
            // The overlay closed (the scrim, Back, a page pushed over it).
            if onClose != nil { left() }
        }
        .task(id: model.map(ObjectIdentifier.init)) {
            guard let model else { return }
            await model.resolveDefaults()
            await model.restore()
        }
        // S-3: the viewer's Assistant exists once the page mounts.
        .task(id: accountId) { await AssistantEnsure.run(deps, accountId: accountId, teamId: nil) }
        .onChange(of: model?.composerTeamId) { _, teamId in
            devicesModel?.teamId = teamId
            model?.followTab()
        }
        // The agents, the devices, the selected target's state.
        .onChange(of: model?.tabs) { _, _ in model?.followTab() }
        .onChange(of: model?.chat.device?.deviceId) { _, _ in model?.deviceChanged() }
        // #EXP-2974: the first content makes the shown default the pick.
        .onChange(of: model?.hasContent) { _, _ in model?.followTab() }
        .onChange(of: model?.draftStamp) { _, _ in model?.persist() }
        // #EXP-3045: picked files upload as they are picked.
        .onChange(of: model?.uploadStamp) { _, _ in model?.uploadEagerly() }
        .onChange(of: model?.chat.landedRootId) { _, rootId in
            guard let rootId else { return }
            model?.sent()
            if visible {
                model?.chat.landedRootId = nil
                open(rootId)
            }
        }
        .onChange(of: model?.chat.landedAgentId) { _, agentId in
            guard let agentId else { return }
            model?.sent()
            if visible {
                model?.chat.landedAgentId = nil
                openAgent(agentId)
            }
        }
        .onChange(of: model?.createdIssueId) { _, issueId in
            guard let issueId else { return }
            model?.createdIssueId = nil
            if let onIssueCreated { onIssueCreated(issueId) } else { pushRoute(.issue(accountId: accountId, id: issueId)) }
        }
        // #EXP-1638: the `new-chat` app shortcut lands here, composer focused.
        .onChange(of: deps.deepLinkBus.pendingComposerFocus, initial: true) { _, pending in
            guard pending, let model else { return }
            deps.deepLinkBus.pendingComposerFocus = false
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(350))
                model.chat.draftEditor.focusEnd()
            }
        }
    }

    // MARK: - The page

    @ViewBuilder
    private func page(_ model: NewComposerModel) -> some View {
        let chat = model.chat
        let tabs = model.tabs
        NewComposerLayout(
            tabs: tabs,
            formFactor: formFactor,
            icons: tabIcons(model),
            iconColors: tabIconColors(model),
            showsTitle: model.kind == .issue,
            title: Binding(get: { model.issue?.title ?? "" }, set: { model.issue?.setTitle($0) }),
            action: NewComposerLayout.Action(
                kind: model.bottomRow.action,
                label: model.kind == .issue ? NewComposer.Copy.create : chat.submitTitle,
                enabled: model.canAct,
                pending: model.actionPending
            ),
            teamFilterLabel: model.teamFilterLabel,
            presentation: NewComposer.composerPresentation(formFactor, expanded: false, host: .dialog, kind: model.kind),
            chrome: onClose.map { NewComposerChrome.overlay(onClose: $0) } ?? .page,
            headerTitle: headerTitle,
            onPickTab: { model.pick($0) },
            // #EXP-2782 (`teamFilterShown`): the issue and device tabs only,
            // with more than one team.
            onTeams: formFactor == .phone || !model.teamFilterShown ? nil : {
                // The `···` menu's cover goes first: two presentations at once drop one.
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    teamsOpen = true
                }
            },
            onDiscard: {
                model.discard()
                dismissPage()
            },
            onAction: {
                UIApplication.endEditing()
                model.act()
            },
            onTapBlank: { chat.draftEditor.focusEnd() }
        ) { minHeight, maxHeight in
            MarkdownComposerField(
                model: chat.draftEditor,
                placeholder: model.placeholder,
                onReturn: { handleReturn(model) },
                onPasteImage: { image in chat.ingestPastedImage(image) },
                onIssueRefTap: { issueId in deps.deepLinkBus.navigateToIssue(issueId, accountId: accountId) },
                minHeight: minHeight,
                maxHeight: maxHeight,
                showsDismissAccessory: true
            )
            // A rebuilt chat model (a team change) brings its own editor.
            .id(ObjectIdentifier(chat.draftEditor))
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(NewComposer.TestIds.field)
        } above: {
            above(model)
        } fields: {
            fields(model)
        } plus: {
            AgentComposerPlusButton(
                model: chat, newComposer: true, identifier: NewComposer.TestIds.plus,
                // #EXP-2763: a phone picks the team filter from the + menu's first row.
                // #EXP-2782: shown by `teamFilterShown` (never an agent tab).
                teamRow: formFactor == .phone && model.teamFilterShown
                    ? ComposerPlusMenu.TeamRow(value: model.teamFilterLabel) { teamsOpen = true } : nil
            )
        }
        .composerFileDrop { urls in await chat.ingestFiles(urls) }
        .background {
            ComposerTeamFilterSelect(
                teams: filterTeams(model),
                filter: model.teamFilter, open: $teamsOpen, hideTrigger: true,
                onPick: { pick in pickTeam(pick, model: model) }
            ) { model.teamFilter = $0 }
            .frame(width: 0, height: 0)
        }
        .background {
            if let issue = model.issue { NewComposerIssueSync(issue: issue) }
        }
    }

    /// What stands over the bottom row: the `@`/`#`/`:` and `/` menus, the
    /// picked files, the device's not-ready row or the blocker.
    @ViewBuilder
    private func above(_ model: NewComposerModel) -> some View {
        let chat = model.chat
        VStack(alignment: .leading, spacing: 6) {
            if chat.draftEditor.showsAutocompleteMenu {
                EditorAutocompleteMenu(model: chat.draftEditor)
            } else if !chat.slashPrompts.isEmpty {
                SlashCommandMenu(candidates: chat.slashPrompts.map(SlashCandidate.prompt), highlighted: 0) { candidate in
                    if case let .prompt(prompt) = candidate {
                        chat.pickPrompt(prompt.id)
                        chat.draftText = ""
                    }
                }
                .accessibilityIdentifier("agent-composer-slash-menu")
            }
            if !chat.pendingImages.isEmpty || !chat.pendingFiles.isEmpty {
                PendingAttachmentStrip(items: PendingStripItem.steer(images: chat.pendingImages, files: chat.pendingFiles)) { id in
                    chat.removeAttachment(id: id)
                }
            }
            if model.tabs.state != .ready {
                // #EXP-2974: the target is gone (its list may still load).
                if let notice = model.tabs.notice {
                    caption(notice).accessibilityIdentifier("new-composer-notice")
                }
            } else if model.kind == .device {
                if let row = chat.notReadyRow, let device = chat.device {
                    DeviceReadinessView(row: row, busy: updatingAgent == row.key) { row in
                        runNotReadyAction(row, device: device)
                    }
                    .accessibilityIdentifier("launch-not-ready-row")
                } else if let blocker = chat.blocker {
                    caption(blocker)
                }
            } else if model.kind == .agent, chat.agentId != nil, let blocker = chat.blocker {
                caption(blocker)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func caption(_ text: String) -> some View {
        Text(text)
            .font(.expCaption2)
            .foregroundStyle(.ink(TextOpacity.tertiary))
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("launch-not-ready-note")
    }

    // MARK: - The bottom row

    @ViewBuilder
    private func fields(_ model: NewComposerModel) -> some View {
        ForEach(model.bottomRow.fields, id: \.id) { field in
            NewComposerField(model: model, field: field)
        }
    }

    // MARK: - Tabs

    /// Each tab's glyph: Issue's concept, an agent's own icon, a device's.
    private func tabIcons(_ model: NewComposerModel) -> [String: String] {
        var icons: [String: String] = [NewComposer.issueValue: "nav-create-issue"]
        for agent in model.chat.agents {
            icons[NewComposer.agentValue(agent.id)] = agent.isAssistant
                ? "coding-assistant"
                : BoardTypeDisplay.iconName(for: agent.icon) ?? SessionTree.ListCopy.agentDefaultIcon
        }
        for device in model.chat.candidateDevices {
            // #EXP-2746: a phone wears `smartphone` (the device icon rule).
            icons[NewComposer.deviceValue(device.deviceId)] = device.kind == "phone" ? CloudDevice.kindIcon("phone") : "ui-device"
        }
        return icons
    }

    /// #EXP-2696: an agent tab's icon colour, as the old agent row drew it
    /// (its own, else the contract default; the Assistant's mark keeps its own).
    private func tabIconColors(_ model: NewComposerModel) -> [String: String] {
        var colors: [String: String] = [:]
        for agent in model.chat.agents where !agent.isAssistant {
            colors[NewComposer.agentValue(agent.id)] = agent.color ?? SessionTree.ListCopy.agentDefaultColor
        }
        return colors
    }

    // MARK: - Return

    /// The return key accepts an open menu's top row; on a chat tab it sends.
    private func handleReturn(_ model: NewComposerModel) {
        let chat = model.chat
        if let prompt = chat.slashPrompts.first, chat.draftEditor.isEditing {
            chat.pickPrompt(prompt.id)
            chat.draftText = ""
            return
        }
        let editor = chat.draftEditor
        if editor.showsAutocompleteMenu {
            if let member = editor.mentionCandidates.first {
                editor.applyMention(member)
            } else if let candidate = editor.issueRefCandidates.first {
                editor.applyIssueRef(candidate)
            } else if let record = editor.emojiCandidates.first {
                editor.applyEmoji(record)
            }
            return
        }
        if model.kind != .issue { model.act() }
    }

    // MARK: - Lifecycle

    private func ensureModels() {
        if devicesModel == nil {
            devicesModel = AgentsViewModel(accountId: accountId, userId: deps.auth.userId(forAccountId: accountId), db: deps.db)
        }
        guard model == nil, let devicesModel else { return }
        let next = NewComposerModel(
            accountId: accountId, deps: deps, teamState: teamState, devicesModel: devicesModel, seed: seed, moved: moved
        )
        devicesModel.teamId = next.composerTeamId
        model = next
        seedIssueRefs(next)
    }

    /// A play button's issues ride the text as `#IDENT` chips.
    private func seedIssueRefs(_ model: NewComposerModel) {
        let ids = seed.effectiveIssueIds
        guard !ids.isEmpty else { return }
        Task {
            let identifiers = (try? await deps.db.pool(forAccountId: accountId).read { db in
                try IssueEntity.filter(ids.contains(Column("id"))).fetchAll(db)
            }) ?? []
            let byId = Dictionary(identifiers.map { ($0.id, $0.identifier) }, uniquingKeysWith: { first, _ in first })
            let refs = ids.compactMap { byId[$0] ?? nil }.map { "#\($0)" }
            guard !refs.isEmpty, model.chat.draftText.isEmpty else { return }
            model.chat.draftText = refs.joined(separator: " ") + " "
        }
    }

    /// #EXP-2782: the filter's teams: this server's, then every other signed-in
    /// server's under its name.
    private func filterTeams(_ model: NewComposerModel) -> [ComposerTeamFilterSelect.Team] {
        model.teams.map { .init(id: $0.id, name: $0.name, image: $0.iconUrl) }
            + otherTeams.map { .init(id: $0.value.id, name: $0.value.name, image: $0.value.iconUrl, section: serverName($0.accountId)) }
    }

    private var otherTeams: [AllAccounts.Tagged<TeamEntity>] {
        (scopes?.others ?? []).filter { $0.accountId != accountId }.flatMap { models in
            models.teamState.orderedTeams.map { AllAccounts.Tagged(accountId: models.accountId, value: $0) }
        }
    }

    private func serverName(_ accountId: String) -> String {
        deps.auth.accounts.first { $0.id == accountId }?.displayName ?? ""
    }

    /// A pick in the team filter: this server's = the filter's own rule;
    /// another server's moves the composer there.
    private func pickTeam(_ pick: String, model: NewComposerModel) {
        let teams = model.teams.map { AllAccounts.Tagged(accountId: accountId, value: $0.id) }
            + otherTeams.map { AllAccounts.Tagged(accountId: $0.accountId, value: $0.value.id) }
        let next = AllAccounts.teamFilterPick(model.teamFilter, pick: pick, teams: teams, accountId: accountId)
        guard next.accountId != accountId else {
            if next.filter != model.teamFilter { model.teamFilter = next.filter }
            return
        }
        guard !model.creating, !model.chat.sending else { return }
        // A file only this server has comes along too, or the draft stays here.
        model.withFiles { move(pick, next: next, model: model) }
    }

    private func move(_ pick: String, next: (accountId: String, filter: NewComposer.TeamFilter), model: NewComposerModel) {
        guard !model.creating, !model.chat.sending else { return }
        let text = model.chat.draftText
        let title = model.title
        let images = model.chat.pendingImages
        let files = model.chat.pendingFiles
        let tab = model.selected
        let tabName = model.tabs.current?.label
        // The draft moves with it: this server's row goes.
        model.discard()
        onMove(NewComposerMove(
            accountId: next.accountId, filter: next.filter,
            seed: AgentComposerSeed(text: text.isEmpty ? nil : text, teamId: pick, tab: tab), title: title, tabName: tabName,
            images: images, files: files
        ))
    }

    /// Back (or the swipe): a draft with content stays and says so.
    private func left() {
        guard let model else { return }
        let bus = deps.deepLinkBus
        let reopen = AgentComposerSeed(tab: model.pickedTab)
        model.leave {
            Toaster.shared.info(
                NewComposer.Copy.draftSaved,
                action: ToastAction(label: NewComposer.Copy.reopen) {
                    Task { @MainActor in bus.navigateToLaunch(.composer(reopen)) }
                }
            )
        }
    }

    @Environment(\.dismiss) private var dismiss

    private func dismissPage() {
        if let onClose { onClose() } else { dismiss() }
    }

    private func open(_ rootId: String) {
        pushRoute(.chat(accountId: accountId, chatId: rootId))
    }

    private func openAgent(_ agentId: String) {
        pushRoute(.agentChannel(accountId: accountId, agentId: agentId))
    }

    /// A phone is always ANOTHER device: only the remote actions reach here.
    private func runNotReadyAction(_ row: DeviceReadiness.Row, device: SteerDevice) {
        switch row.action {
        case "update":
            guard updatingAgent == nil else { return }
            updatingAgent = row.key
            let api = deps.devicesApi
            let account = accountId
            Task {
                do {
                    try await api.requestAgentUpdate(accountId: account, deviceId: device.deviceId, agent: row.key)
                } catch {
                    toaster.error(
                        FeedbackStates.Errors.title(verb: "update", thing: "the agent"),
                        description: error.userFacingMessage
                    )
                }
                updatingAgent = nil
            }
        case "sign_in":
            loginTarget = AgentLoginTarget(
                deviceId: device.deviceId,
                deviceLabel: LaunchVocabulary.deviceName(device),
                agent: row.key
            )
        default:
            break
        }
    }
}

/// The Issue tab's model has to observe its own errors and lifecycle like
/// the old page did (its pickers write through it).
private struct NewComposerIssueSync: View {
    let issue: IssueDraftViewModel

    var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .task(id: ObjectIdentifier(issue)) {
                // The scope pill's cues: what is typed may move a fresh draft's board.
                await issue.followCues(ScopePicker.textCues(issue.title))
            }
    }
}

// MARK: - One bottom-row value

/// One field of `composerBottomRow`, THE genUI Select (subtle; read-only =
/// muted text). Live: off the New composer's models.
private struct NewComposerField: View {
    let model: NewComposerModel
    let field: NewComposer.Field

    @Environment(\.composerFieldRoom) private var room
    private var width: CGFloat { room }
    private static let readReason = "Set in the agent's settings"

    var body: some View {
        switch field.id {
        case .teamBoard: teamBoard
        case .status: status
        case .priority: priority
        case .assignee: assignee
        case .labels: labels
        case .device: device
        case .account: account
        case .model: modelValue
        case .repository: repository
        }
    }

    // MARK: Issue

    @ViewBuilder private var teamBoard: some View {
        if let issue = model.issue {
            // The team filter scopes the issue's team options.
            let teamIds = model.teamFilter.teamIds.map(Set.init)
            let teams = issue.teams.filter { teamIds?.contains($0.id) ?? true }
            let boards = issue.boards.filter { teamIds?.contains($0.teamId) ?? true }
            ScopePickerControl(
                world: ScopeWorld.world(teams: teams.isEmpty ? issue.teams : teams, boards: boards.isEmpty ? issue.boards : boards),
                mode: .teamBoard,
                value: ScopePicker.Value(teamId: issue.board?.teamId, boardId: issue.board?.id),
                reason: issue.scopeReason,
                teamIcons: Dictionary(
                    issue.teams.compactMap { team in team.iconUrl.map { (team.id, $0) } },
                    uniquingKeysWith: { first, _ in first }
                ),
                disabled: issue.creating,
                flash: issue.liveScope.flash,
                title: ScopePicker.SelectCopy.createTitle,
                triggerVariant: "subtle",
                layoutWidth: width
            ) { picked in
                if let boardId = picked.boardId { issue.setBoard(boardId) }
            }
        }
    }

    @ViewBuilder private var status: some View {
        if let issue = model.issue {
            let statuses = issue.teamStatuses.filter { $0.category != .duplicate }
            PropertySelectControl(
                props: IssuePropertySelect.statusProps(statuses: statuses.map(IssuePropertySelect.Status.init), value: issue.status.id),
                triggerVariant: "subtle",
                layoutWidth: width
            ) { picked in
                if let selected = statuses.first(where: { $0.id == picked }), selected.id != issue.status.id {
                    issue.pickStatus(selected)
                }
            }
        }
    }

    @ViewBuilder private var priority: some View {
        if let issue = model.issue {
            PropertySelectControl(
                props: IssuePropertySelect.priorityProps(value: issue.priority.rawValue),
                triggerVariant: "subtle",
                layoutWidth: width
            ) { picked in
                if let selected = IssuePriority(rawValue: picked), selected != issue.priority { issue.pickPriority(selected) }
            }
        }
    }

    @ViewBuilder private var assignee: some View {
        if let issue = model.issue, !issue.hidesAssignee {
            let me = model.me
            ComposerFieldSelect(
                surfaceId: "composer-assignee",
                title: NewComposerFieldCopy.assignee,
                options: [ComposerFieldSelect.Option(label: AgentSettings.AssigneeCopy.unassigned, value: "")]
                    + issue.teamUsers.map { ComposerFieldSelect.Option(label: $0.name ?? $0.email, value: $0.id, image: $0.image) }
                    + issue.teamAgents.filter { AgentSettings.visibleAgent($0, me: me) }.map {
                        ComposerFieldSelect.Option(
                            label: $0.name, value: AgentSettings.assigneeAgentPrefix + $0.id,
                            icon: BoardTypeDisplay.iconName(for: $0.icon) ?? SessionTree.ListCopy.agentDefaultIcon
                        )
                    },
                value: issue.pickedAssignee.pickerValue,
                placeholder: NewComposerFieldCopy.assignee,
                maxWidth: width
            ) { picked in
                issue.pickAssignee(IssueAssignee(pickerValue: picked))
            }
        }
    }

    @ViewBuilder private var labels: some View {
        if let issue = model.issue {
            ComposerFieldSelect(
                surfaceId: "composer-labels",
                title: NewComposerFieldCopy.labels,
                options: issue.teamLabels.map {
                    ComposerFieldSelect.Option(label: $0.name, value: $0.id, icon: "settings-labels", iconColor: $0.color)
                },
                value: issue.labelIds.sorted().joined(separator: ","),
                placeholder: NewComposerFieldCopy.labels,
                multiple: true,
                countLabel: NewComposerFieldCopy.labelsCount,
                maxWidth: width
            ) { raw in
                let next = Set(raw.split(separator: ",").map(String.init))
                for id in next.symmetricDifference(issue.labelIds) { issue.toggleLabelPick(id) }
            }
        }
    }

    // MARK: Chat

    @ViewBuilder private var device: some View {
        // An agent's own device: read-only.
        let device = model.chat.agentDevice
        readOnly(
            "composer-device", title: NewComposerFieldCopy.device,
            label: device.map(LaunchVocabulary.deviceName) ?? NewComposerFieldCopy.noDevice, icon: "ui-device"
        )
    }

    @ViewBuilder private var account: some View {
        let chat = model.chat
        if model.kind == .agent {
            let account = chat.agentAccount
            readOnly(
                "composer-account", title: NewComposerFieldCopy.account,
                label: account?.email ?? NewComposerFieldCopy.lastUsed, icon: account.map { "agent-\($0.agent)" }
            )
        } else {
            let launch = chat.launch
            let options = launch.accountOptions(on: chat.device)
            if options.isEmpty {
                readOnly("composer-account", title: NewComposerFieldCopy.account, label: NewComposerFieldCopy.lastUsed, icon: nil)
            } else {
                // #EXP-2782: THE account picker (its rows carry the usage bars).
                ComposerAccountPicker(
                    options: options,
                    current: launch.selectedAccount(in: options) ?? options.first,
                    maxWidth: width
                ) { chat.selectAccount($0) }
                .accessibilityIdentifier("composer-account")
            }
        }
    }

    @ViewBuilder private var modelValue: some View {
        let chat = model.chat
        if model.kind == .agent, let agent = model.selectedAgent {
            let cli = agent.defaults.cli ?? "claude"
            let current = model.agentModelPick ?? agent.defaults.model ?? LaunchVocabulary.defaultModel(for: cli)
            if field.mode == .read {
                readOnly("composer-model", title: NewComposerFieldCopy.model, label: LaunchVocabulary.modelLabel(current), icon: "coding-assistant")
            } else {
                modelEffortSelect(cli: cli, model: current, effort: model.agentEffortPick ?? LaunchVocabulary.cliDefault) { picked, effort in
                    model.agentModelPick = picked
                    model.agentEffortPick = effort == LaunchVocabulary.cliDefault ? nil : effort
                }
            }
        } else {
            let launch = chat.launch
            // #EXP-2746: a phone's local models, each disabled until the
            // phone holds it (no effort: `effortValues` is empty).
            modelEffortSelect(
                cli: launch.agent, model: launch.model, effort: launch.effort, device: chat.device
            ) { picked, effort in
                launch.model = picked
                launch.effort = effort
            }
        }
    }

    /// Model + effort as ONE Select: a row per model and effort
    /// ("Opus · High"; the CLI default effort = the model alone).
    private func modelEffortSelect(
        cli: String, model current: String, effort: String, device: SteerDevice? = nil,
        onPick: @escaping (String, String) -> Void
    ) -> some View {
        let efforts = [LaunchVocabulary.cliDefault] + LaunchVocabulary.effortValues(for: cli)
        let options = LaunchVocabulary.modelChoices(agent: cli, device: device).flatMap { choice in
            efforts.map { effort in
                ComposerFieldSelect.Option(
                    label: Self.modelEffortLabel(model: choice.value, effort: effort),
                    value: "\(choice.value)|\(effort)",
                    section: choice.label,
                    disabled: choice.disabled
                )
            }
        }
        return ComposerFieldSelect(
            surfaceId: "composer-model",
            title: NewComposerFieldCopy.model,
            options: options,
            value: "\(current)|\(effort)",
            placeholder: Self.modelEffortLabel(model: current, effort: effort),
            maxWidth: width
        ) { raw in
            let parts = raw.split(separator: "|", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { return }
            onPick(parts[0], parts[1])
        }
    }

    static func modelEffortLabel(model: String, effort: String) -> String {
        effort == LaunchVocabulary.cliDefault
            ? LaunchVocabulary.modelLabel(model)
            : "\(LaunchVocabulary.modelLabel(model)) · \(LaunchVocabulary.effortLabel(effort))"
    }

    @ViewBuilder private var repository: some View {
        let chat = model.chat
        ComposerFieldSelect(
            surfaceId: "composer-repository",
            title: NewComposerFieldCopy.repository,
            options: chat.repos.map { ComposerFieldSelect.Option(label: $0.fullName, value: $0.id, icon: "settings-repositories") },
            value: chat.chatRepoId,
            placeholder: NewComposerFieldCopy.repository,
            readOnly: chat.repos.isEmpty,
            maxWidth: width
        ) { chat.chatRepoId = $0 }
    }

    private func readOnly(_ id: String, title: String, label: String, icon: String?) -> some View {
        ComposerFieldSelect(
            surfaceId: id,
            title: title,
            options: [ComposerFieldSelect.Option(label: label, value: "read", icon: icon)],
            value: "read",
            placeholder: label,
            readOnly: true,
            reason: Self.readReason,
            maxWidth: width
        )
    }
}

/// The bottom row's field names (the Selects' titles and placeholders).
enum NewComposerFieldCopy {
    static let assignee = "Assignee"
    static let labels = "Labels"
    static let labelsCount = "{count} labels"
    static let device = "Device"
    static let noDevice = "No device"
    static let account = "Account"
    static let lastUsed = "Last used"
    static let model = "Model"
    static let repository = "Repository"
    static let cliDefault = "CLI default"
}

// MARK: - The layout

/// How the New composer stands: the iPad's detail page or the phone's overlay.
enum NewComposerChrome {
    case page
    /// The phone: `onClose` = the scrim, the grabber's swipe and the
    /// full-screen page's Back (a draft with content stays).
    case overlay(onClose: () -> Void)
}

/// THE New composer's layout, shared by the live composer and the styleguide
/// specimens (plan v4): the tabs row (THE genUI Tabs, #EXP-2974 the three
/// fixed places once they do not fit; the `···` menu after it), then THE BOX (the Issue tab's title, THE one text field, `+` and the
/// primary action pinned bottom right; they never shrink), then the quiet
/// row UNDER the box with the Selects the tab needs (each THE genUI Select;
/// each ellipsizes, then the row scrolls behind a fade; a tab switch
/// cross-fades it).
///
/// `chrome`: `.page` = the iPad's detail page (the navigation bar is the
/// page's); `.overlay` = the phone (`composerPresentation`): a chat tab is a
/// DOCKED SHEET over the page it was opened on (rounded top, the page dimmed
/// behind it, standing on the keyboard), the Issue tab FULL SCREEN with its
/// own Back; switching grows the sheet into the page and back
/// (`motion.presentMs`, one spring; reduced motion = instant).
struct NewComposerLayout<Field: View, Above: View, Fields: View, Plus: View>: View {
    struct Action {
        let kind: NewComposer.Action
        /// Create's word, or the send glyph's accessibility name.
        let label: String
        let enabled: Bool
        let pending: Bool
    }

    let tabs: NewComposer.Tabs
    let formFactor: NewComposer.FormFactor
    let icons: [String: String]
    /// An agent tab's icon colour (its own, else the contract default) by value.
    let iconColors: [String: String]
    /// The styleguide: the grouped row's picker that opens on mount.
    let opensPlace: NewComposer.TabKind?
    let showsTitle: Bool
    @Binding var title: String
    let action: Action
    let teamFilterLabel: String
    let presentation: NewComposer.PresentationKind
    let chrome: NewComposerChrome
    /// The full-screen page's header title.
    let headerTitle: String
    let onPickTab: (String) -> Void
    /// The `···` team filter row; nil on a phone (#EXP-2763: its + menu's first row).
    let onTeams: (() -> Void)?
    let onDiscard: () -> Void
    let onAction: () -> Void
    /// A tap on the box's blank space under the text: the caret to its end.
    let onTapBlank: () -> Void
    /// THE text field at the height range the presentation gives it.
    let field: (_ minHeight: CGFloat, _ maxHeight: CGFloat) -> Field
    let above: () -> Above
    let fields: () -> Fields
    let plus: () -> Plus

    @FocusState private var titleFocused: Bool
    @State private var fieldsWidth: CGFloat = 0
    /// The room the tabs row leaves the Tabs (the row less `···`).
    @State private var tabsWidth: CGFloat = 0
    /// Every tab at its natural width (0 = unmeasured).
    @State private var tabsNatural: CGFloat = 0
    /// The full-screen box's room for the text.
    @State private var fieldRoomHeight: CGFloat = 0
    /// The sheet following the grabber's swipe down.
    @State private var dragOffset: CGFloat = 0
    @Environment(\.motion) private var motion

    /// The sheet's text: one line and a half to start, growing to a few
    /// lines before it scrolls inside itself.
    static var sheetFieldMin: CGFloat { 72 }
    static var sheetFieldMax: CGFloat { 200 }

    /// One value's share of the row (the Issue tab has five fields, a
    /// chat tab three; the device's model + effort is one).
    private var fieldRoom: CGFloat {
        guard fieldsWidth > 0 else { return 150 }
        let count: CGFloat = showsTitle ? 5 : 3
        return max((fieldsWidth - 16) / count - 2, 150)
    }

    private var isSheet: Bool { presentation == .sheet }

    /// `motion.presentMs`: ONE spring for the sheet growing into the page.
    private var presentAnimation: Animation? {
        motion.reduceMotion ? nil : .spring(duration: Double(NewComposer.presentMs) / 1000, bounce: 0)
    }

    /// `motion.switchMs`: the row under the box cross-fades.
    private var switchAnimation: Animation? {
        motion.reduceMotion ? nil : .easeInOut(duration: Double(NewComposer.switchMs) / 1000)
    }

    init(
        tabs: NewComposer.Tabs,
        formFactor: NewComposer.FormFactor,
        icons: [String: String],
        iconColors: [String: String] = [:],
        opensPlace: NewComposer.TabKind? = nil,
        showsTitle: Bool,
        title: Binding<String>,
        action: Action,
        teamFilterLabel: String,
        presentation: NewComposer.PresentationKind = .fullscreen,
        chrome: NewComposerChrome = .page,
        headerTitle: String = "",
        onPickTab: @escaping (String) -> Void,
        onTeams: (() -> Void)?,
        onDiscard: @escaping () -> Void,
        onAction: @escaping () -> Void,
        onTapBlank: @escaping () -> Void = {},
        @ViewBuilder field: @escaping (_ minHeight: CGFloat, _ maxHeight: CGFloat) -> Field,
        @ViewBuilder above: @escaping () -> Above,
        @ViewBuilder fields: @escaping () -> Fields,
        @ViewBuilder plus: @escaping () -> Plus
    ) {
        self.tabs = tabs
        self.formFactor = formFactor
        self.icons = icons
        self.iconColors = iconColors
        self.opensPlace = opensPlace
        self.showsTitle = showsTitle
        self._title = title
        self.action = action
        self.teamFilterLabel = teamFilterLabel
        self.presentation = presentation
        self.chrome = chrome
        self.headerTitle = headerTitle
        self.onPickTab = onPickTab
        self.onTeams = onTeams
        self.onDiscard = onDiscard
        self.onAction = onAction
        self.onTapBlank = onTapBlank
        self.field = field
        self.above = above
        self.fields = fields
        self.plus = plus
    }

    var body: some View {
        Group {
            switch chrome {
            case .page:
                panel(full: true, onClose: nil)
            case let .overlay(onClose):
                overlay(onClose)
            }
        }
        .animation(motion.standard, value: showsTitle)
        .animation(switchAnimation, value: tabs.selected)
    }

    // MARK: Overlay (phones)

    private func overlay(_ onClose: @escaping () -> Void) -> some View {
        ZStack(alignment: .bottom) {
            // The page it was opened on, dimmed; a tap closes (never discards).
            Color.black.opacity(0.5)
                .darkStatusBarGround(isSheet)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture { onClose() }
                .accessibilityElement()
                .accessibilityLabel(NewComposer.Copy.close)
                .accessibilityAddTraits(.isButton)
                .accessibilityIdentifier(NewComposer.TestIds.close)
                .accessibilityAction { onClose() }
            panel(full: !isSheet, onClose: onClose)
                .frame(maxHeight: isSheet ? nil : .infinity, alignment: .bottom)
                .background { surface }
                .offset(y: dragOffset)
        }
        .animation(presentAnimation, value: presentation)
    }

    /// The sheet's surface (rounded top) grows into the page's background.
    private var surface: some View {
        let radius = isSheet ? GlassSheetTokens.cornerRadius : 0
        return ZStack {
            AppBackground().opacity(isSheet ? 0 : 1)
            GlassSheetTokens.background.opacity(isSheet ? 1 : 0)
        }
        .clipShape(UnevenRoundedRectangle(topLeadingRadius: radius, topTrailingRadius: radius, style: .continuous))
        .ignoresSafeArea(.container, edges: isSheet ? .bottom : .all)
        .ignoresSafeArea(.keyboard)
    }

    /// The sheet's grabber; a swipe down past it closes.
    private func grabber(_ onClose: @escaping () -> Void) -> some View {
        Capsule()
            .fill(.ink(0.2))
            .frame(width: 36, height: 5)
            .frame(maxWidth: .infinity)
            .padding(.top, 8)
            .padding(.bottom, 4)
            .contentShape(Rectangle())
            .gesture(
                DragGesture()
                    .onChanged { dragOffset = max($0.translation.height, 0) }
                    .onEnded { value in
                        if value.translation.height > 80 {
                            onClose()
                        } else {
                            withAnimation(presentAnimation) { dragOffset = 0 }
                        }
                    }
            )
            .accessibilityHidden(true)
    }

    /// The full-screen page's header: THE round Back and the title.
    private func header(_ onClose: @escaping () -> Void) -> some View {
        HStack(spacing: CGFloat(HeaderActions.gap)) {
            // The system control's id: UI tests find Back by it.
            HeaderCircleButton(icon: AppIcons.uiBack, label: "Back", identifier: "BackButton") { onClose() }
            PageHeaderDetailTitle(title: PushedTitleKey.Title(text: headerTitle))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .padding(.top, 4)
        .padding(.bottom, 2)
    }

    // MARK: The panel

    private func panel(full: Bool, onClose: (() -> Void)?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let onClose {
                if full {
                    header(onClose).transition(.opacity)
                } else {
                    grabber(onClose).transition(.opacity)
                }
            }
            tabsRow
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
            box(full: full)
                .padding(.horizontal, 12)
            selectsRow
                .padding(.horizontal, 12)
                .padding(.top, 4)
                .padding(.bottom, 6)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(NewComposer.TestIds.root)
    }

    // MARK: Tabs

    /// `composerRow`: one tab per target, or the three fixed places.
    private var topRow: NewComposer.Row {
        NewComposer.composerRow(
            tabs: tabs.tabs, selected: tabs.selected, state: tabs.state, formFactor: formFactor,
            fits: tabsWidth <= 0 || tabsNatural <= tabsWidth + 0.5
        )
    }

    private var tabsRow: some View {
        // Flat: ONE Tabs (`quiet`); the devices' divider is the first device
        // tab's `separatorBefore`. Grouped (#EXP-2974): the three places.
        let row = topRow
        return HStack(alignment: .top, spacing: 6) {
            // Mounted once the row's width is known: a first layout in too
            // little room would leave the row scrolled.
            ZStack(alignment: .topLeading) {
                Color.clear.frame(height: 32)
                if tabsWidth > 0, row.grouped {
                    ComposerPlaces(
                        places: row.places, tabs: tabs.tabs, icons: icons, iconColors: iconColors,
                        openOnMount: opensPlace, onPick: onPickTab
                    )
                    .frame(maxWidth: tabsWidth, alignment: .leading)
                } else if tabsWidth > 0 {
                    ComposerTabsSurface(
                        surfaceId: "composer-tabs", tabs: tabs.tabs, icons: icons, iconColors: iconColors,
                        selected: tabs.selected, maxWidth: tabsWidth, onPick: onPickTab
                    )
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                Color.clear.onGeometryChange(for: CGFloat.self) { $0.size.width } action: { tabsWidth = $0 }
            }
            .background(alignment: .topLeading) {
                ComposerTabsProbe(tabs: tabs.tabs, icons: icons) { tabsNatural = $0 }
            }
            moreMenu
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(NewComposer.TestIds.tabs)
    }

    /// `···`: draft actions only (#EXP-2974): the iPad's team filter and
    /// Discard draft, never a target.
    private var moreMenu: some View {
        GlassMenu {
            // #EXP-2763: a phone's team filter is the + menu's first row.
            if let onTeams {
                GlassMenuItem(NewComposer.Copy.teams, icon: AppIcons.conceptOrName("ui-team"), value: teamFilterLabel) { onTeams() }
            }
            GlassMenuItem(NewComposer.Copy.discard, icon: AppIcons.conceptOrName("ui-delete"), destructive: true) { onDiscard() }
        } label: {
            AppIcon(AppIcons.uiMore, size: AppIcon.Size.medium, weight: .medium)
                .foregroundStyle(.ink(TextOpacity.secondary))
                .frame(width: 32, height: 32)
        }
        .accessibilityLabel(NewComposer.Copy.more)
        .accessibilityIdentifier(NewComposer.TestIds.more)
    }

    // MARK: The box

    /// The text (and the Issue title), then `+` and the primary action
    /// pinned bottom right. Full screen it fills the page.
    private func box(full: Bool) -> some View {
        GlassComposer(isOpaque: true) {
            if showsTitle {
                IssueTitleField(
                    text: $title,
                    placeholder: NewComposer.Copy.titlePlaceholder,
                    focused: $titleFocused,
                    accessibilityIdentifier: NewComposer.TestIds.title
                )
                .padding(.horizontal, 14)
                .padding(.top, 10)
                .transition(.opacity)
            }
        } field: {
            // ONE structure in both presentations: the editor keeps its
            // focus and caret while the sheet grows into the page.
            field(
                full ? 120 : Self.sheetFieldMin,
                full ? max(fieldRoomHeight, 120) : Self.sheetFieldMax
            )
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity, maxHeight: full ? .infinity : nil, alignment: .topLeading)
            // The text view takes its own taps; the blank space under it focuses.
            .contentShape(Rectangle())
            .onTapGesture { onTapBlank() }
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { fieldRoomHeight = $0 }
        } strip: {
            above()
                .padding(.horizontal, 12)
                .padding(.bottom, 4)
        } tools: {
            EmptyView()
        } submit: {
            HStack(spacing: 4) {
                plus()
                actionButton
            }
            .fixedSize()
        }
        .frame(maxHeight: full ? .infinity : nil, alignment: .top)
    }

    @ViewBuilder
    private var actionButton: some View {
        switch action.kind {
        case .create:
            GlassSubmitButton(action.label, enabled: action.enabled, loading: action.pending, small: true, action: onAction)
                .accessibilityIdentifier(NewComposer.TestIds.action)
        case .send:
            GlassComposerSubmitButton(
                AppIcons.uiSubmit, accessibilityLabel: action.label, enabled: action.enabled, pending: action.pending, action: onAction
            )
            .accessibilityIdentifier(NewComposer.TestIds.action)
        }
    }

    // MARK: The row under the box

    private var selectsRow: some View {
        ZStack(alignment: .leading) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) { fields() }
                    .padding(.trailing, 16)
                    // Each value takes its natural width up to its share of
                    // the row; only past it does it ellipsize.
                    .environment(\.composerFieldRoom, fieldRoom)
            }
            // A tab switch cross-fades the row.
            .id(tabs.selected)
            .transition(.opacity)
        }
        .frame(minHeight: 36)
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { fieldsWidth = $0 }
        // The row scrolls behind a fade.
        .mask {
            HStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .leading, endPoint: .trailing)
                    .frame(width: 16)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(NewComposer.TestIds.bottomRow)
    }
}

// MARK: - Leaving

/// Tells a pop (Back, the swipe) from a push over the page: after the page
/// disappears, is its view controller still on the navigation stack?
private struct PopProbe: UIViewControllerRepresentable {
    let onDisappear: (Bool) -> Void

    func makeUIViewController(context: Context) -> Probe { Probe(onDisappear: onDisappear) }
    func updateUIViewController(_ controller: Probe, context: Context) { controller.onDisappear = onDisappear }

    final class Probe: UIViewController {
        var onDisappear: (Bool) -> Void
        private weak var nav: UINavigationController?
        private weak var page: UIViewController?

        init(onDisappear: @escaping (Bool) -> Void) {
            self.onDisappear = onDisappear
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            // The page = the ancestor the navigation controller holds.
            var vc: UIViewController = self
            while let parent = vc.parent, !(parent is UINavigationController) { vc = parent }
            page = vc
            nav = vc.parent as? UINavigationController
        }

        override func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            guard let nav, let page else { return }
            onDisappear(!nav.viewControllers.contains(page))
        }
    }
}

/// #EXP-2696: the room one bottom-row value may take before it ellipsizes.
private struct ComposerFieldRoomKey: EnvironmentKey {
    static let defaultValue: CGFloat = 150
}

extension EnvironmentValues {
    var composerFieldRoom: CGFloat {
        get { self[ComposerFieldRoomKey.self] }
        set { self[ComposerFieldRoomKey.self] = newValue }
    }
}

/// Reads the bottom row's room for a value built outside a field view.
struct ComposerFieldRoomReader<Content: View>: View {
    @Environment(\.composerFieldRoom) private var room
    @ViewBuilder let content: (CGFloat) -> Content

    var body: some View { content(room) }
}
