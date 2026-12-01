import ExpCore
import ExpUI
import GRDB
import SwiftUI

/// EXP-825/EXP-1291: THE COMPOSER PAGE — the ONE launcher on every client.
/// Top to bottom: the DAWN (FEED-100: the big brand mark rising behind the
/// composer) while nothing is picked, else the subject headline (EXP-1038,
/// `AgentComposerHeadline`: the contract verb plus the issue chips, or the
/// prompt / agent chip); the composer card (`AgentComposerCard`, placeholder
/// "What do you want to build?", the starting row after Start); the `@`/`:`
/// candidate menu over it (S-3: no options line, the "+" holds the runner).
/// EXP-1316 (composer-home.json `phone`): the column is pinned to the BOTTOM
/// (riding the keyboard), the dawn standing on the card; Getting started (no
/// board yet) sits above the dawn; no Running list — the Chats tab lists
/// every chat.
///
/// Always a PUSHED detail (native back, no bar): #EXP-2109 the New popup's
/// Chat (an empty seed: no active team, so the Assistant sees every team, a
/// team agent's chat is its agent's team, and a plain chat's "+" menu picks
/// its teams, the first by default), and every play button with a
/// preselection (`AgentComposerSeed`): the issue's Start, the bulk bar, an
/// action's Run, a machine's play glyph. A send is ONE `sessions.send`; the
/// page opens the new chat at once.
struct AgentPageView: View {
    let seed: AgentComposerSeed

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(TeamState.self) private var teamState
    @Environment(SessionListsModel.self) private var lists
    /// The composer's machine pool (the Devices tab's model).
    @State private var devicesModel: AgentsViewModel?
    @State private var composer: AgentComposerModel?
    /// On screen (appear → disappear): only a visible page opens a landing.
    @State private var visible = false
    /// EXP-1270: Getting started's signals for the composer's team (the block
    /// follows the composer while the team has no board).
    @State private var gettingStarted = GettingStartedProgress()
    /// #EXP-2109: a plain chat's Teams pick (nil = the resolved default).
    @State private var plainPick: [String]?
    /// #EXP-2263: the chat surface's recents and resolved default.
    @State private var chatRecents: [ScopePicker.Entry] = []
    @State private var scopeDefault: ScopePicker.Default?
    /// #EXP-2275 (scope-picker.json LIVE CUES): what the pill shows while
    /// the draft's cues (an #IDENT or issue link, a GitHub link, the picked
    /// device's or repository's repo) change; nil = `scopeDefault`.
    @State private var liveScope = ScopePicker.LiveScope()
    @State private var scopeFlashUntil: Date?
    /// EXP-1196: the not-ready row's Sign in pill → the remote sign-in.
    @State private var loginTarget: AgentLoginTarget?
    /// EXP-1196: the not-ready row's Update while `agent_update` is out.
    @State private var updatingAgent: String?
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    /// S-3 THE AGENT ROW's pick (composer-home.json `agentRow`): nil = the
    /// default (the viewer's Assistant, else Temporary session). A play
    /// button's seed (issues, a prompt, a machine) starts on Temporary
    /// session: it is a launch.
    @State private var agentPick: String?

    /// The New chat page (no subject): it spans every team.
    private var crossTeam: Bool { seed == .empty }

    /// #EXP-2263: Home's plain chat = ONE primary team: the scope pill's
    /// pick, else the resolved default (`resolveScopeDefault`, surface
    /// `chat`); none = no team yet (never silently the first one).
    private var plainTeamIds: [String] {
        let ids = teamState.orderedTeams.map(\.id)
        if let picked = ids.first(where: { plainPick?.contains($0) == true }) { return [picked] }
        if let teamId = (liveScope.scope ?? scopeDefault)?.teamId, ids.contains(teamId) { return [teamId] }
        return []
    }

    /// A hand pick, a picked subject or a send in flight holds the pick.
    private var scopeHeld: Bool {
        guard let composer else { return true }
        return plainPick != nil || !composer.checked.isEmpty || composer.promptId != nil || composer.isStartInFlight
    }

    /// What the cues read: the draft's, the hand-picked device and repo.
    private var chatCueKey: String {
        // Only a plain chat's: an agent picked on the agent row has no cues.
        guard crossTeam, let composer, composer.agentId == nil else { return "" }
        let cues = ScopePicker.textCues(composer.draftText)
        return [
            cues.issueRefs.joined(separator: ","), cues.url ?? "", composer.repoPick ?? "", composer.deviceId ?? "",
            "\(scopeHeld)", scopeDefault.map { "\($0.teamId ?? ""):\($0.reason ?? "")" } ?? "",
        ].joined(separator: "|")
    }

    /// #EXP-2275: resolve again over the cues of right now; `follow` says
    /// what the pill shows and whether it flashes.
    private func followChatCues() async {
        guard crossTeam, let composer else { return }
        let opened = scopeDefault
        let cues = ScopePicker.textCues(composer.draftText)
        let repoPick = composer.repoPick
        let deviceId = composer.deviceId
        var fresh = opened
        if composer.agentId == nil, !cues.issueRefs.isEmpty || cues.url != nil || repoPick != nil || deviceId != nil {
            let me = deps.auth.userId
            let read = try? await deps.db.pool(forAccountId: accountId).read { db in
                (
                    try ScopeWorld.activity(db, userId: me),
                    try RepositoryEntity.fetchAll(db),
                    try ScopeWorld.issues(db, identifiers: cues.issueRefs),
                    try deviceId.map { try ScopeWorld.deviceRepositories(db, deviceId: $0) } ?? []
                )
            }
            if let (activity, repositories, issues, deviceRepositories) = read {
                let world = ScopeWorld.world(
                    teams: teamState.teams, boards: teamState.boards, repositories: repositories,
                    activity: activity, issues: issues
                )
                let repository = ScopePicker.repositoryCue(
                    picked: repoPick, deviceRepositories: deviceRepositories, repositories: world.repositories
                )
                fresh = ScopePicker.resolveDefault(
                    world: world, mode: .team,
                    cues: ScopePicker.Cues(issueRefs: cues.issueRefs, repositoryId: repository, url: cues.url),
                    recents: chatRecents
                )
            }
        }
        guard !Task.isCancelled else { return }
        if liveScope.update(opened: opened, fresh: fresh, picked: scopeHeld) {
            scopeFlashUntil = Date().addingTimeInterval(Double(ScopePicker.flashMs) / 1000)
        }
        self.composer?.scopeDefault = liveScope.scope ?? opened
        self.composer?.scopeFlash = liveScope.flash
        self.composer?.scopeFlashUntil = scopeFlashUntil
    }

    /// The chat surface's recents and the default resolved from them, the
    /// viewer's activity and their teams, once per account + teams.
    private func resolveScope() async {
        let recents = ScopeRecents.read(accountId: accountId, surface: .chat)
        let me = deps.auth.userId
        let activity = (try? await deps.db.pool(forAccountId: accountId).read { db in
            try ScopeWorld.activity(db, userId: me)
        }) ?? [:]
        let world = ScopeWorld.world(teams: teamState.teams, boards: [], activity: activity)
        chatRecents = recents
        scopeDefault = ScopePicker.resolveDefault(world: world, mode: .team, recents: recents)
        composer?.chatRecents = recents
        composer?.scopeDefault = scopeDefault
    }

    /// The team the composer starts in: a play button's subject team, a
    /// picked team agent's own, else a plain chat's first picked one (the
    /// Assistant's pools read it too).
    private var composerTeamId: String? {
        if let teamId = seed.teamId { return teamId }
        if crossTeam, let agentPick,
           let agent = lists.agents.first(where: { $0.agentId == agentPick && !$0.assistant }),
           teamState.team(agent.teamId) != nil {
            return agent.teamId
        }
        return plainTeamIds.first
    }

    /// The New chat draft's key: stable whichever agent or teams are picked.
    private var draftTeamId: String? { crossTeam ? teamState.orderedTeams.first?.id : composer?.teamId }

    var body: some View {
        ZStack {
            AppBackground()

            if devicesModel != nil, let composer {
                GeometryReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        homeGettingStarted
                        Spacer(minLength: 0)
                        // EXP-1038: a picked SUBJECT heads the column — the
                        // contract verb ("Run" · "Implement") with the
                        // action or issue chips beside it. Nothing picked
                        // = the dawn stands on the composer (FEED-100).
                        // The pair's own spacing: the headline keeps the
                        // column's 12pt, the dawn stands on the card
                        // (`HomeDawn.gap`).
                        // S-3: an agent pick is the agent row's, never a
                        // headline: the dawn stands on the row + card.
                        // EXP-1450: issue chips stay headlined with an
                        // agent picked (`subject` stays `.issues`).
                        let headlined = composer.subject != AgentComposerPrompt.Subject.none
                            && composer.subject != AgentComposerPrompt.Subject.agent
                        VStack(alignment: .leading, spacing: headlined ? 12 : HomeDawn.gap) {
                            if headlined {
                                AgentComposerHeadline(model: composer)
                            } else {
                                HomeDawn()
                            }
                            VStack(alignment: .leading, spacing: CGFloat(ComposerAgentRow.rowToCard)) {
                                agentRow(composer)
                                // EXP-1649: the `/` menu floats ABOVE the card
                                // as its own surface (web's TypeaheadMenu
                                // `w-full`, its bottom 4pt over the card's
                                // top), over the agent row; nothing moves.
                                AgentComposerCard(model: composer) { issueId in
                                    deps.deepLinkBus.navigateToIssue(issueId, accountId: accountId)
                                }
                                // #FEED-219: the team's New chat draft.
                                .composerDraft(
                                    draftTeamId.map { .newChat($0) },
                                    teamId: draftTeamId,
                                    revision: composer.draftText,
                                    read: { composer.draftText },
                                    apply: { composer.draftText = $0 }
                                )
                                .overlay(alignment: .top) {
                                    Color.clear.frame(height: 0).overlay(alignment: .bottom) {
                                        Group {
                                            if composer.draftEditor.showsAutocompleteMenu {
                                                // EXP-802: the `@`/`#`/`:` menu; its
                                                // picks keep first responder. Over the
                                                // card too: under it, it sat behind
                                                // the keyboard.
                                                EditorAutocompleteMenu(model: composer.draftEditor)
                                            } else if slashMenuVisible(composer) {
                                                slashMenu(composer)
                                            }
                                        }
                                        .fixedSize(horizontal: false, vertical: true)
                                        .padding(.bottom, 4)
                                    }
                                }
                            }
                        }
                        captions(composer)
                    }
                    .padding()
                    .frame(
                        // EXP-1316: pinned to the bottom; the keyboard
                        // shrinks the scroller and the column rides up.
                        minHeight: proxy.size.height,
                        alignment: .bottom
                    )
                    // EXP-1276: tap-outside keyboard dismissal — BEHIND the
                    // content, so only dead space takes the tap.
                    .background {
                        Color.clear
                            .contentShape(Rectangle())
                            .onTapGesture { UIApplication.endEditing() }
                    }
                }
                .scrollDismissesKeyboard(.interactively)
                .modifier(HomeScrollAnchor())
                }
            } else {
                // EXP-1275: the first load is a placeholder, not a spinner.
                SkeletonRows()
                    .padding()
                    .frame(maxHeight: .infinity, alignment: .top)
            }
        }
        // #EXP-1384: the page header (`copy.headers.agent`).
        .pageHeader(Chats.Copy.Headers.agent, pushed: true)
        .sheet(item: $loginTarget) { target in
            if let devicesModel {
                AgentLoginSheet(viewModel: devicesModel, target: target)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-page")
        .onAppear {
            visible = true
            // A chat a send started while the page was off-screen opens on
            // the way back; pushed a beat later so it never races the pop.
            if let rootId = composer?.landedRootId {
                composer?.landedRootId = nil
                Task { @MainActor in open(rootId) }
            }
            if let agentId = composer?.landedAgentId {
                composer?.landedAgentId = nil
                Task { @MainActor in openAgent(agentId) }
            }
            ensureModels()
            // A composer kept through a team change (its draft or send)
            // follows the team once there is nothing left to lose.
            rebindComposer(to: composerTeamId)
            devicesModel?.teamId = composerTeamId
            // Re-arm on every appear: a push stops the observation
            // (onDisappear), popping back must resume it.
            devicesModel?.startObserving()
        }
        // EXP-1270: Getting started's signals follow the composer's team.
        .task(id: "\(accountId)/\(composerTeamId ?? "")") {
            if let teamId = composerTeamId {
                gettingStarted.bind(accountId: accountId, teamId: teamId, deps: deps)
            } else {
                gettingStarted.stop()
            }
        }
        .onChange(of: plainTeamIds) { _, ids in composer?.plainPicked = ids }
        .task(id: "\(accountId)/\(teamState.teams.map(\.id))") {
            if crossTeam { await resolveScope() }
        }
        .task(id: chatCueKey) { await followChatCues() }
        .onChange(of: composerTeamId) { _, teamId in
            devicesModel?.teamId = teamId
            rebindComposer(to: teamId)
        }
        // A send that was in flight through a team change no longer holds
        // the composer once it answers: it follows the team now.
        .onChange(of: composer?.isStartInFlight) { _, inFlight in
            if inFlight == false {
                rebindComposer(to: composerTeamId)
                // The send cleared the model's agent; the row keeps its pick.
                syncAgentPick()
            }
        }
        .onDisappear {
            visible = false
            devicesModel?.stopObserving()
        }
        // #EXP-1638: the `new-chat` app shortcut lands here, composer focused.
        .onChange(of: deps.deepLinkBus.pendingComposerFocus, initial: true) { _, _ in focusComposerIfAsked() }
        .onChange(of: composer.map(ObjectIdentifier.init)) { _, _ in focusComposerIfAsked() }
        .onChange(of: composerTeamId) { _, _ in focusComposerIfAsked() }
        // S-3: the viewer's Assistant exists once the page mounts (once per
        // account + team per app run).
        .task(id: "\(accountId)/\(composerTeamId ?? "")") {
            await AssistantEnsure.run(deps, accountId: accountId, teamId: crossTeam ? nil : composerTeamId)
        }
        // S-3: the agent row's pick drives the composer's agent; the agents
        // pool arriving (the Assistant created) re-resolves the default.
        .onChange(of: agentPick) { _, _ in syncAgentPick() }
        .onChange(of: composer?.agents.map(\.id)) { _, _ in syncAgentPick() }
        .onChange(of: composer.map(ObjectIdentifier.init)) { _, _ in syncAgentPick() }
        // A send (or a rebuilt composer) clears the model's agent: the row
        // keeps its pick, so put it back; an issue or prompt subject picked
        // in the + menu is a launch: the row follows to Temporary session.
        // EXP-1450: the RAW subject (the picked ids, like web's), so the
        // issue pool syncing in late never reads as a fresh issue pick.
        .onChange(of: composer?.subjectState.value) { _, value in
            let subject: AgentComposerPrompt.Subject? = switch value {
            case let .issues(ids)?: .issues(count: ids.count)
            case .prompt?: .prompt
            default: nil
            }
            let next = ComposerAgentRow.pickForSubject(subject, current: agentPick)
            if next != agentPick { agentPick = next } else { syncAgentPick() }
        }
        // The resolved machine can change underneath the options (a
        // heartbeat dropping it, the pool arriving): reseed off the new one.
        .onChange(of: composer?.device?.deviceId) { _, _ in
            composer?.reconcileDevice()
        }
        // `sessions.send` answered with the new root: open its chat ONCE.
        // Off screen it waits for the page to come back (`onAppear`).
        .onChange(of: composer?.landedRootId) { _, rootId in
            if let rootId, visible {
                composer?.landedRootId = nil
                open(rootId)
            }
        }
        // NEW-3: a message into an agent's DM opens that DM.
        .onChange(of: composer?.landedAgentId) { _, agentId in
            if let agentId, visible {
                composer?.landedAgentId = nil
                openAgent(agentId)
            }
        }
    }

    // MARK: - Agent row (S-3)

    private func agentRowState(_ composer: AgentComposerModel) -> ComposerAgentRow.State<AgentDefinitionEntity> {
        ComposerAgentRow.composerAgentRow(agents: composer.agents, me: deps.auth.userId, picked: agentPick)
    }

    /// THE agent row over the card: the Assistant (brand mark) first, the
    /// team agents (icon in colour), the dotted Temporary session circle.
    private func agentRow(_ composer: AgentComposerModel) -> some View {
        let state = agentRowState(composer)
        let marked = ComposerAgentRow.teamMarks(state.agents)
        let items = state.agents.map { agent in
            ComposerAgentRowView.Item(
                id: agent.id,
                name: agent.name,
                glyph: agent.isAssistant ? .brand : .icon(
                    BoardTypeDisplay.iconName(for: agent.icon) ?? SessionTree.ListCopy.agentDefaultIcon,
                    Color(hex: agent.color) ?? Color(hex: SessionTree.ListCopy.agentDefaultColor) ?? .white
                ),
                team: marked.contains(agent.id)
                    ? teamState.team(agent.teamId).map { .init(name: $0.name, iconUrl: $0.iconUrl) } : nil
            )
        } + [.temporary]
        return ComposerAgentRowView(label: state.label, items: items, selected: state.selected) { id in
            agentPick = id
        }
    }

    /// The picked agent = the composer's agent subject (the + menu hides its
    /// runner and work rows, the send goes into that agent's conversation);
    /// Temporary session = today's launch.
    private func syncAgentPick() {
        guard let composer, !composer.isStartInFlight else { return }
        let want = agentRowState(composer).agent?.id
        guard composer.agentId != want else { return }
        // EXP-1450: neither touches the issue chips (`agentRow.pickCases`),
        // so the subject onChange below never bounces the pick back.
        if let want {
            composer.pickAgent(want)
        } else {
            composer.clearAgent()
        }
    }

    /// A started chat opens on its Conversation.
    private func open(_ rootId: String) {
        pushRoute(.chat(accountId: accountId, chatId: rootId))
    }

    /// NEW-3: the caller's DM with an agent.
    private func openAgent(_ agentId: String) {
        pushRoute(.agentChannel(accountId: accountId, agentId: agentId))
    }

    /// NEW-2: the `/` menu is up while the field has focus and the draft is a
    /// `/name` token matching a prompt.
    /// NEW-2: the `/` menu = the team's prompts (no session yet, so no
    /// builtins); a pick becomes the subject chip and clears the `/name`
    /// typed.
    private func slashMenu(_ composer: AgentComposerModel) -> some View {
        SlashCommandMenu(
            candidates: composer.slashPrompts.map(SlashCandidate.prompt),
            highlighted: 0
        ) { candidate in
            if case let .prompt(prompt) = candidate {
                composer.pickPrompt(prompt.id)
                composer.draftText = ""
            }
        }
        .accessibilityIdentifier("agent-composer-slash-menu")
    }

    /// EXP-1676: the menu follows the DRAFT, not the keyboard (web's
    /// `useSlashCommandMenu`, Android): putting the keyboard away keeps it.
    private func slashMenuVisible(_ composer: AgentComposerModel) -> Bool {
        !composer.slashPrompts.isEmpty
    }

    private func ensureModels() {
        if devicesModel == nil {
            devicesModel = AgentsViewModel(
                accountId: accountId, userId: deps.auth.userId, db: deps.db
            )
        }
        if composer == nil, let devicesModel {
            composer = makeComposer(devicesModel: devicesModel, seed: seed)
            // A play button's subject is a launch: Temporary session.
            if agentPick == nil {
                agentPick = ComposerAgentRow.seedPick(
                    issueIds: seed.effectiveIssueIds, promptId: seed.promptId, deviceId: seed.deviceId
                )
            }
        }
    }

    /// The composer is bound to ONE team (its pools, the send's `teamId`),
    /// so a team change ALWAYS rebinds it: a PRISTINE composer keeps the
    /// play button's seed (the team resolving AFTER onAppear on a cold
    /// launch must not drop the preselection), any other one is rebuilt for
    /// the new team with its text and attachments carried over (the subject
    /// was the old team's). The ONE exception is a send in flight: it
    /// finishes on its team and the rebind follows as it ends.
    private func rebindComposer(to teamId: String?) {
        guard let devicesModel, let composer, composer.teamId != teamId,
              !composer.isStartInFlight else { return }
        composer.release()
        // #EXP-2275: a cue moved the team: the device and repo picks that
        // may have said so stay with the draft (and its caret).
        let cue = plainPick == nil && liveScope.scope?.reason?.hasPrefix("cue:") == true
        if composer.isPristine && !cue {
            self.composer = makeComposer(devicesModel: devicesModel, seed: seed)
        } else {
            let next = makeComposer(devicesModel: devicesModel, seed: .empty)
            next.carryDraft(from: composer, keepPicks: cue)
            self.composer = next
            // The new field takes over the keyboard the old one had.
            if cue, composer.draftEditor.isEditing {
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(150))
                    next.draftEditor.focusEnd()
                }
            }
        }
    }

    private func makeComposer(devicesModel: AgentsViewModel, seed: AgentComposerSeed) -> AgentComposerModel {
        let model = AgentComposerModel(
            teamId: composerTeamId,
            accountId: accountId,
            deps: deps,
            devicesModel: devicesModel,
            seed: seed
        )
        // EXP-1277: seed the options off the machine the pool has ALREADY
        // resolved — a composer rebuilt for the same machine would otherwise
        // never seed (`onChange(of: deviceId)` only fires on a change).
        model.crossTeam = crossTeam
        model.plainPicked = plainTeamIds
        model.chatRecents = chatRecents
        model.scopeDefault = liveScope.scope ?? scopeDefault
        model.scopeFlash = liveScope.flash
        model.scopeFlashUntil = scopeFlashUntil
        model.onPlainPick = { plainPick = $0 }
        model.reconcileDevice()
        Task { await model.load() }
        return model
    }

    /// #EXP-1638: the New chat page focuses its composer when a shortcut asked.
    /// #EXP-2004: only a composer bound to the page's team spends it (a cold
    /// start rebuilds the first one once the team resolves).
    private func focusComposerIfAsked() {
        guard let composer, ComposerFocusRequest.shouldSpend(
            pending: deps.deepLinkBus.pendingComposerFocus,
            newChat: crossTeam,
            composerTeamId: composer.teamId,
            pageTeamId: composerTeamId
        ) else { return }
        deps.deepLinkBus.pendingComposerFocus = false
        // A beat later: the page is still landing (a root swap, a cold start).
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            self.composer?.draftEditor.focusEnd()
        }
    }

    /// EXP-1270/1316: while the team has NO board, Getting started sits
    /// ABOVE the dawn ("Start a run" focuses this page's composer).
    @ViewBuilder
    private var homeGettingStarted: some View {
        if let teamId = composerTeamId,
           gettingStarted.entries.contains(where: { $0.key == .board && !$0.done }) {
            GettingStartedList(
                progress: gettingStarted,
                accountId: accountId,
                teamId: teamId,
                onStartRun: { composer?.draftEditor.focusEnd() }
            )
        }
    }

    // MARK: - Captions

    /// What keeps the composer from starting (no machine, an agent the
    /// machine cannot drive, issues from several repositories…). EXP-1271:
    /// the wait is the card's starting row, a refused start a toast
    /// (FEED-79).
    @ViewBuilder
    private func captions(_ composer: AgentComposerModel) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if let row = composer.notReadyRow, let device = composer.device {
                // EXP-1196/1219: the machine's failing doctor row, same row
                // and action as its readiness block.
                DeviceReadinessView(
                    row: row,
                    busy: updatingAgent == row.key,
                    onAction: { row in runNotReadyAction(row, device: device) }
                )
                .accessibilityIdentifier("launch-not-ready-row")
            } else if let blocker = composer.blocker {
                Text(blocker)
                    .font(.expCaption2)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .accessibilityIdentifier("launch-not-ready-note")
            }
            // EXP-836: a play button named a machine this composer cannot
            // start on — say which and why (web parity), instead of quietly
            // running on the default one. Independent of `blocker`: the run
            // CAN go, just not where it was asked to.
            if let requestNote = composer.deviceRequestNote {
                Text(requestNote)
                    .font(.expCaption2)
                    .foregroundStyle(DesignTokens.Semantic.yellow)
                    .accessibilityIdentifier("launch-device-request-note")
            }
        }
        .padding(.horizontal, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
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
                    try await api.requestAgentUpdate(
                        accountId: account, deviceId: device.deviceId, agent: row.key
                    )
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

/// EXP-1649: a column taller than the room (the `/` menu over the card, the
/// keyboard up) keeps its BOTTOM in view — the card, never the dawn above it.
/// #EXP-1688: but the scroller OPENS at its top: one that opens anchored off
/// it reads as scrolled to the page header, whose large title then collapses
/// into the small centred one on the material bar.
private struct HomeScrollAnchor: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .defaultScrollAnchor(.top, for: .initialOffset)
                .defaultScrollAnchor(.bottom, for: .sizeChanges)
                .defaultScrollAnchor(.bottom, for: .alignment)
        } else {
            content.defaultScrollAnchor(.bottom)
        }
    }
}
