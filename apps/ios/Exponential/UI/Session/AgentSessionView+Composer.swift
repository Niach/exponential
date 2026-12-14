import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's composer band — account switch, alerts, menus, sending.

extension AgentSessionView {
    // MARK: - Account switch (EXP-849)

    /// EXP-849: "Switch account" — THE account picker the composer uses,
    /// narrowed to the session's agent on its host machine; a pick sends
    /// `sessions.send({sessionId, account})` and the host resumes the SAME
    /// session on that login between turns (web `SessionAccountSwitchButton`).
    /// A refused switch keeps its control and says why when tapped.
    @ViewBuilder
    func accountSwitchControl(_ model: AgentSessionModel) -> some View {
        let blocked = model.accountSwitchBlocked
        let pill = GlassPill(
            SessionAccountSwitch.wallSwitchLabel,
            icon: AppIcons.uiSwap,
            mode: .action { showAccountSwitch = true },
            primary: true,
            enabled: blocked == nil && !model.switchingAccount
        )
        .accessibilityHint(blocked ?? SessionAccountSwitch.costNote)
        .accessibilityIdentifier("session-account-switch")
        if let blocked {
            pill.overlay(
                Color.clear
                    .contentShape(Capsule())
                    .onTapGesture { toaster.error(blocked) }
            )
        } else {
            pill.background(accountPicker(model, open: $showAccountSwitch))
        }
    }

    /// THE account picker behind the switch (the usage wall's pill, the
    /// weekly Alert's `Use own account`), triggered by `open`.
    private func accountPicker(_ model: AgentSessionModel, open: Binding<Bool>) -> some View {
        let options = model.accountSwitchOptions
        return AccountPicker(
            options: options.map(\.account),
            value: options.first(where: \.current)?.account.key,
            onChange: { key in
                guard let picked = options.first(where: { $0.account.key == key }) else { return }
                if let refusal = picked.blockedReason {
                    toaster.error(refusal)
                    return
                }
                Task { await model.switchAccount(to: picked.account) }
            },
            mark: { AgentBrandMark.image($0) },
            open: open,
            hideTrigger: true,
            disabledKeys: Set(options.filter { $0.blockedReason != nil }.map(\.account.key)),
            title: SessionAccountSwitch.wallSwitchLabel,
            trigger: { EmptyView() }
        )
    }

    // MARK: - Weekly limit (#EXP-2370)

    /// THE inline Alert (weekly-usage.json): `upgrade` opens the pricing
    /// page, `ownAccount` = THE session account switch (the usage wall's
    /// picker).
    /// #EXP-2369: the cloud device's limit Alert reuses it (`testId`
    /// `cloud-device-limit`, the same two keys and handlers).
    private func weeklyAlert(
        _ alert: WeeklyAlert, model: AgentSessionModel, testId: String = WeeklyUsage.TestIds.alert
    ) -> some View {
        CiSurface(surfaceId: testId == WeeklyUsage.TestIds.alert ? "weekly-limit-\(session.id)" : "\(testId)-\(session.id)", tree: WeeklyUsage.alertTree(alert, testId: testId)) { name, context, _ in
            guard name == WeeklyUsage.alertEvent, case let .string(id)? = context?["id"] else { return }
            switch WeeklyAlertAction.Id(rawValue: id) {
            case .upgrade:
                if let url = URL(string: WeeklyUsage.upgradeUrl) { UIApplication.shared.open(url) }
            case .ownAccount:
                if let blocked = model.accountSwitchBlocked {
                    toaster.error(blocked)
                } else {
                    showWeeklyAccountSwitch = true
                }
            case nil:
                break
            }
        }
        .background(accountPicker(model, open: $showWeeklyAccountSwitch))
        .padding(.horizontal, DockMetrics.gutter)
        .frame(maxWidth: DesignTokens.Transcript.maxWidth)
        .frame(maxWidth: .infinity)
        .accessibilityIdentifier(testId)
    }

    /// #EXP-2369 (cloud-device.json AT A SESSION): THE inline Alert slot
    /// over the composer: the cloud device's limit Alert, else the weekly one.
    @ViewBuilder
    func composerAlert(_ model: AgentSessionModel) -> some View {
        switch sessionAlert(model).alert {
        case "cloud"?:
            if let alert = cloudLimitAlert(model) {
                weeklyAlert(alert.composerAlert, model: model, testId: CloudDeviceUsage.limitTestId)
            }
        case "weekly"?:
            if let alert = model.weeklyView?.alert {
                weeklyAlert(alert, model: model)
            }
        default:
            EmptyView()
        }
    }

    /// #EXP-2369: the session's device as a cloud device (its
    /// `cloud_devices` row names the session's host `devices` row); nil =
    /// not one (or its row is not synced).
    private func sessionCloudDevice(_ model: AgentSessionModel) -> CloudDevice.View? {
        model.hostSteerDevice?.rowId.flatMap(cloudSource.view)
    }

    private func cloudLimitAlert(_ model: AgentSessionModel) -> CloudDevice.LimitAlert? {
        sessionCloudDevice(model).flatMap {
            CloudDevice.limitAlert(tier: $0.tier, activeSeconds: $0.activeSeconds, periodEnd: $0.periodEnd)
        }
    }

    /// cloud-device.json `sessionAlert`: which Alert the slot draws (the
    /// cloud one wins) and whether Send is disabled (Stop still stops).
    private func sessionAlert(_ model: AgentSessionModel) -> CloudDevice.SessionAlert {
        CloudDevice.sessionAlert(
            cloud: sessionCloudDevice(model).map { (tier: $0.tier, activeSeconds: $0.activeSeconds, periodEnd: $0.periodEnd) },
            weeklyAlert: model.weeklyView?.alert != nil
        )
    }

    // MARK: - Device move (#EXP-1703)

    /// #EXP-1703: the offline banner's "Move" (session-card.json
    /// `bannerActions`): THE device picker behind a pill, the rows and
    /// refusals of `SessionDeviceMove` (the composer's Device pin), a pick =
    /// `sessions.send({sessionId, deviceId})`; a failure is the move toast
    /// (`moveError`). Hidden when the viewer may not move it (web
    /// `SessionDeviceMoveButton`).
    func deviceMoveControl(_ model: AgentSessionModel, label: String) -> AnyView? {
        guard let pin = model.devicePin, pin.blockedReason == nil else { return nil }
        return AnyView(
            GlassPill(
                label,
                icon: AppIcons.uiSwap,
                mode: .action { showDeviceMove = true },
                enabled: !pin.sending
            )
            .accessibilityIdentifier("session-device-move")
            .background(
                DevicePicker(
                    devices: pin.rows,
                    value: pin.currentDeviceId,
                    onChange: pin.onPick,
                    title: SessionDeviceMove.pickerTitle,
                    open: $showDeviceMove,
                    hideTrigger: true,
                    trigger: { EmptyView() }
                )
            )
        )
    }

    // MARK: - Bottom bar (steering input)

    /// N-12: the composer never yields to a waiting card (session-chat.json
    /// retires `composerYieldsToCard`). EXP-621: it is tied to the SESSION,
    /// not the socket — it stays up through a reconnect and only goes away
    /// once the session is over. EXP-1295: a viewer who may not post (a
    /// private session) never gets one.
    func bandRetired(_ model: AgentSessionModel) -> Bool {
        AgentSessionGates.bandRetired(isOver: model.isOver, mayPost: model.mayPost)
    }

    @ViewBuilder
    func bottomBar(_ model: AgentSessionModel) -> some View {
        if bandRetired(model) {
            EmptyView()
        } else {
            // Steering is fully seamless (EXP-312) — no captions, no
            // operator state; input just sends.
            VStack(spacing: 8) {
                // EXP-724: the composer's menu rides ABOVE it, inside the
                // same bottom band, so it sits over the feed and above the
                // keyboard instead of being clipped by the field. EXP-802:
                // the `@`/`#`/`:` one is mounted here for the same reason,
                // and `composerMenu` is what keeps them to one at a time.
                composerMenuView(model)
                // EXP-1316: THE floating composer (ExpUI), shared with a
                // chat's Conversation.
                FloatingComposer(
                    placeholder: model.composerPlaceholder,
                    open: composerOpen(model),
                    collapsedLabel: "Message the agent",
                    collapsedIdentifier: "agent-composer-collapsed",
                    onExpand: expandComposer
                ) {
                    composerCard(model)
                }
                // #FEED-219: the session's synced draft.
                .composerDraft(
                    .session(session.id),
                    teamId: session.teamId,
                    revision: model.draftText,
                    read: { model.draftText },
                    apply: { model.draftText = $0 }
                )
            }
            .animation(motion.standard, value: composerExpanded)
        }
    }

    @ViewBuilder
    private func composerMenuView(_ model: AgentSessionModel) -> some View {
        switch composerMenu(model) {
        case .slash:
            SlashCommandMenu(
                candidates: slashCandidates(model),
                highlighted: slashHighlight
            ) { candidate in
                applySlashCandidate(candidate, model)
            }
            .padding(.horizontal, 16)
        case .autocomplete:
            // EXP-802: the same `@`/`#`/`:` menu the comment composer
            // mounts, over the same rows — picks route through the
            // draft editor, which keeps first responder, so the
            // keyboard never drops mid-message.
            EditorAutocompleteMenu(
                mentions: model.draftEditor.mentionCandidates,
                issueRefs: model.draftEditor.issueRefCandidates,
                emoji: model.draftEditor.emojiCandidates,
                selection: model.draftEditor.autocompleteSelection,
                onPickMention: { model.draftEditor.applyMention($0) },
                onPickIssueRef: { model.draftEditor.applyIssueRef($0) },
                onPickEmoji: { model.draftEditor.applyEmoji($0) }
            )
            .padding(.horizontal, 16)
        case .none:
            EmptyView()
        }
    }

    /// EXP-790: open while tapped open, and whenever folding would hide a
    /// draft or a pending image (the model outlives this screen, so a draft
    /// typed before navigating away reopens the field on return).
    private func composerOpen(_ model: AgentSessionModel) -> Bool {
        AgentSessionGates.composerOpen(
            expanded: composerExpanded, trimmedDraft: model.trimmedDraft,
            pendingImages: model.pendingImages.count, pendingFiles: model.pendingFiles.count
        )
    }

    /// 0…1 of the context window, off the engine's latest `usage` slot.
    private func usageFraction(_ model: AgentSessionModel) -> Double? {
        model.sessionUsage?.percent.map { Double($0) / 100 }
    }

    private func usageSeverity(_ model: AgentSessionModel) -> AgentUsageSeverity {
        AgentUsagePresentation.severity(model.sessionUsage?.percent.map(Double.init))
    }

    private func expandComposer() {
        withAnimation(motion.standard) { composerExpanded = true }
        // Holds the idle fold off until the focus below lands (or the retry
        // window has passed — a field that never takes focus must not pin
        // the composer open forever).
        composerFocusPending = true
        // Programmatic focus needs the field mounted — one runloop hop, with
        // a 150ms retry in case the first lands before layout. EXP-802: the
        // same shape as IssueDetailBottomBar's, driven off the editor model.
        DispatchQueue.main.async { focusComposer() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            if composerExpanded, model?.draftEditor.isEditing == false { focusComposer() }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            composerFocusPending = false
        }
    }

    /// Hand first responder to the composer's one text block.
    private func focusComposer() {
        guard let editor = model?.draftEditor else { return }
        editor.setFocused(editor.blocks.first?.id)
    }

    // MARK: - Composer menus (EXP-724, EXP-802)

    /// What rides ABOVE the composer in the bottom band. ONE value, because
    /// the band has room for ONE menu.
    ///
    /// The two can never both have content — `SlashCommands.partialName`
    /// rejects whitespace, so a `/` menu needs a draft that is one bare word
    /// starting with `/`, while every `@`/`#`/`:` trigger has to follow
    /// start-of-text or whitespace and carry its own sigil. So this is DEFENCE
    /// against two menus stacking (and against the ↑/↓/Return keys being
    /// claimed twice), not arbitration logic: there is nothing to arbitrate.
    func composerMenu(_ model: AgentSessionModel) -> AgentSessionGates.ComposerMenu {
        // A folded composer has no field to complete into. Both menus need
        // focus already, but the editor's focus outlives the text view it was
        // handed to, so say it here rather than trust that.
        let open = composerOpen(model)
        return AgentSessionGates.composerMenu(
            open: open,
            slashVisible: open && slashMenuVisible(model),
            autocompleteVisible: open && model.draftEditor.showsAutocompleteMenu
        )
    }

    /// `sessions.markRead` on this session; a background failure stays silent.
    func markRead() {
        let api = deps.sessionsApi
        let accountId = accountId
        let sessionId = session.id
        Task { try? await api.markRead(accountId: accountId, sessionId: sessionId) }
    }

    // MARK: - Slash commands (EXP-724)

    /// The menu is up while the draft matches something and it hasn't been
    /// dismissed at exactly this draft; the keyboard going away keeps it
    /// (EXP-1676: web's `useSlashCommandMenu`, Android).
    private func slashMenuVisible(_ model: AgentSessionModel) -> Bool {
        !slashCandidates(model).isEmpty
            && slashDismissedFor != model.draftText
    }

    /// NEW-2: THE `/` menu's rows — the builtins this agent runs, then the
    /// team's prompts (`SlashCommands.candidates`).
    private func slashCandidates(_ model: AgentSessionModel) -> [SlashCandidate] {
        SlashCommands.candidates(draft: model.draftText, agent: model.catalogAgent, prompts: slashPrompts.prompts)
    }

    /// A command rewrites the draft; a prompt's body (`prompts.get`) REPLACES
    /// the `/name` draft the menu was open on, to be edited and sent (web
    /// `session-composer.tsx`). Never sends.
    private func applySlashCandidate(_ candidate: SlashCandidate, _ model: AgentSessionModel) {
        switch candidate {
        case let .command(command):
            applySlashCommand(command, model)
        case let .prompt(prompt):
            slashDismissedFor = model.draftText
            slashHighlight = 0
            Task {
                guard let body = await TeamSlashPrompts.loadBody(prompt, accountId: accountId, deps: deps),
                      SlashCommands.isSlashDraft(model.draftText)
                else { return }
                model.draftText = body
                focusComposer()
            }
        }
    }

    /// Accepting a row REWRITES the draft and never sends — `/name ` when the
    /// command takes an argument, `/name` when it does not. The menu closes on
    /// the accepted draft; typing anything reopens it.
    private func applySlashCommand(_ command: SlashCommand, _ model: AgentSessionModel) {
        model.draftText = command.insertion
        slashDismissedFor = command.insertion
        slashHighlight = 0
        focusComposer()
    }

    /// The row a hardware Return would accept.
    private func highlightedSlashCandidate(_ model: AgentSessionModel) -> SlashCandidate? {
        let matches = slashCandidates(model)
        guard matches.indices.contains(slashHighlight) else { return matches.first }
        return matches[slashHighlight]
    }

    /// ↑/↓ wrap around the list (web/Android/desktop parity).
    private func moveSlashHighlight(_ delta: Int, _ model: AgentSessionModel) {
        let count = slashCandidates(model).count
        guard count > 0 else { return }
        slashHighlight = ((slashHighlight + delta) % count + count) % count
    }

    // MARK: - Composer card

    /// EXP-1295: THE session composer box (`SessionComposerCard`) with the
    /// session's own controls: the "+" Model row (S-3), the usage ring
    /// (EXP-893), the `/` keys (EXP-724) and Stop in the send slot.
    private func composerCard(_ model: AgentSessionModel) -> some View {
        // EXP-790: an EMPTY field while the agent works offers Stop (the
        // interrupt) in the send slot; the first typed character brings Send
        // back.
        let showsStop = model.agentWorking && !model.hasContent
        // #EXP-1729: an ended editor root's Account and Model = the launch
        // picks riding its next send.
        let launchPicks = model.session?.isLive == false ? editorPicks : nil
        return SessionComposerCard(
            draft: model,
            // EXP-820: the generic prompt — a pending card's free answer is
            // the card's own inline field.
            placeholder: model.composerPlaceholder,
            controls: SessionComposerFooter.Controls(
                modelValue: launchPicks?.model ?? model.composerModelValue(),
                agent: launchPicks?.agent ?? model.catalogAgent,
                onPickModel: { alias in
                    if let launchPicks {
                        launchPicks.onPickModel(alias)
                        return
                    }
                    sendModelSwitch(model, alias)
                },
                usageFraction: usageFraction(model),
                usageSeverity: usageSeverity(model),
                onUsage: { showUsageSheet = true },
                // An ended row takes no `/model` (no Model row in the "+").
                ended: model.session?.isLive == false,
                // S-3: an agent's conversation root is an agent chat's "+".
                surface: session.parentId == nil && !(session.agentId ?? "").isEmpty ? .agent : .session,
                // S-3: the "+" Issue page searches the chat's teams (#EXP-2079).
                teamIds: chatTeamIds,
                // #EXP-1434: the "+" Prompts page = the `/` menu's prompts; a
                // pick inserts the body at the caret.
                prompts: slashPrompts.prompts,
                onPickPrompt: { prompt in
                    Task {
                        guard let body = await TeamSlashPrompts.loadBody(prompt, accountId: accountId, deps: deps)
                        else { return }
                        model.draftEditor.insertTextAtCaret(body)
                        focusComposer()
                    }
                },
                // #EXP-1535: the "+" Account page = the usage wall's switch.
                account: launchPicks?.account ?? model.composerAccountMenu ?? editorPicks?.liveAccount,
                // #EXP-1715: the viewer's Assistant root's Teams pick.
                teams: teamsPick,
                device: editorDevice.map { menu in
                    SessionComposerFooter.DeviceMenu(devices: menu.devices, current: menu.current) { picked in
                        menu.onPick(picked)
                        guard model.session?.isLive == true else { return }
                        Task { await model.moveDevice(to: picked) }
                    }
                },
                mcp: mcpMenu(model),
                computerUse: computerUseMenu(model),
                editor: editorPicks != nil,
                // #EXP-2772: a session's (not an agent chat's, not an app
                // editor's) design system leads the context row.
                designSystem: session.parentId == nil && !(session.agentId ?? "").isEmpty || editorPicks != nil
                    ? nil : model.designSystem
            ),
            attach: $attach,
            // EXP-1295: a message is a `messages` row, so sending never waits
            // for the socket — only for a send already in flight.
            // #EXP-2370: the week used up on the Exponential AI account;
            // #EXP-2369: or the cloud device's hours (`sessionAlert`).
            sendEnabled: model.canSend && !sessionAlert(model).sendDisabled,
            showsStop: showsStop,
            canStop: model.canStop,
            onStop: { model.stop() },
            onReturn: { handleComposerReturn(model) },
            onSend: { sendMessage(model) },
            onIssueRefTap: { issueId in
                openIssueInnermost(issueId, outlet: chatIssueOutlet, deps: deps, accountId: accountId)
            },
            onArrow: { delta in
                guard composerMenu(model) == .slash else { return false }
                moveSlashHighlight(delta, model)
                return true
            },
            onEscape: {
                guard composerMenu(model) == .slash else { return false }
                slashDismissedFor = model.draftText
                return true
            },
            // #EXP-1625: the field beside `agent-composer-collapsed` (the
            // chat's pair is `chat-composer-*`).
            fieldIdentifier: "agent-composer-field"
        )
        .onChange(of: model.draftText) { _, _ in
            slashHighlight = 0
        }
    }

    /// EXP-877: a model switch is a PLAIN MESSAGE — `/model <alias>` — the
    /// agent answers with the next `config_state`, which repaints the pill.
    private func sendModelSwitch(_ model: AgentSessionModel, _ alias: String) {
        guard model.session?.isLive != false else { return }
        Task { await model.sendMessage("/model \(alias)") }
    }

    /// The return key. With a menu open it ACCEPTS the top row and never
    /// sends — the `/` menu's highlighted command (↑/↓ move it), or the
    /// candidate the `@`/`#`/`:` list is showing first, which is the row every
    /// other client's Enter takes.
    private func handleComposerReturn(_ model: AgentSessionModel) {
        switch composerMenu(model) {
        case .slash:
            guard let candidate = highlightedSlashCandidate(model) else { return }
            applySlashCandidate(candidate, model)
        case .autocomplete:
            let editor = model.draftEditor
            if let member = editor.mentionCandidates.first {
                editor.applyMention(member)
            } else if let candidate = editor.issueRefCandidates.first {
                editor.applyIssueRef(candidate)
            } else if let record = editor.emojiCandidates.first {
                editor.applyEmoji(record)
            }
        case .none:
            sendMessage(model)
        }
    }

    private func sendMessage(_ model: AgentSessionModel) {
        guard !sessionAlert(model).sendDisabled else { return }
        // A slash command is the WHOLE message: no attachments around it
        // (the toast refuses, web parity; `/btw` included), and EXP-724:
        // `/clear` discards the whole conversation — ask first, then send
        // exactly what was typed.
        if let command = SlashCommands.command(
            for: model.draftText, agent: model.catalogAgent
        ) {
            if model.hasPendingAttachments {
                toaster.error(SlashCommands.attachmentsRefusal)
                return
            }
            if command.confirm {
                slashConfirm = command
                return
            }
        }
        prepareSend(model)
        Task { await model.sendDraft() }
    }

    /// #EXP-1715 / #FEED-204: what the next send carries: the Assistant
    /// root's Teams pick, an app editor's move to another device.
    func prepareSend(_ model: AgentSessionModel) {
        model.sendScope = teamsPick?.scope
        model.sendAppMove = editorMove
    }

    /// #EXP-1793 (composer-menu.json `mcpPick`): the agent whose conversation
    /// ROOT this is, while the viewer steers it (their own, or #EXP-1990 a
    /// shared one: a team agent's group chat, whose pick is the chat's); nil
    /// anywhere else (a child, another member's private conversation, any
    /// other session).
    private var mcpPickAgentId: String? {
        guard session.parentId == nil, session.userId == deps.auth.userId || session.shared,
              let agentId = session.agentId, !agentId.isEmpty
        else { return nil }
        return agentId
    }

    /// The "+" MCP servers page of the viewer's agent conversation root.
    private func mcpMenu(_ model: AgentSessionModel) -> SessionComposerFooter.McpMenu? {
        guard mcpPickAgentId != nil, let pick = model.mcpPick else { return nil }
        return SessionComposerFooter.McpMenu(
            servers: mcpServers.servers,
            teamNames: mcpServers.teamNames,
            picked: pick.picked,
            onChange: { model.mcpPick?.picked = $0 }
        )
    }

    /// #FEED-316 (composer-menu.json `conditions.computerUsePick`): the "+"
    /// Computer use toggle of the viewer's agent conversation root, offered
    /// off the device it runs on; a changed pick rides the next send.
    private func computerUseMenu(_ model: AgentSessionModel) -> SessionComposerFooter.ComputerUseMenu? {
        guard mcpPickAgentId != nil, let pick = model.computerUsePick else { return nil }
        return SessionComposerFooter.ComputerUseMenu(
            offered: model.computerUseOffered,
            on: pick.on,
            onChange: { model.computerUsePick?.picked = $0 }
        )
    }

    /// The conversation's `computer_use` seeds the pick (a sent one it now
    /// holds is the seed again).
    func seedComputerUsePick() {
        guard let agentId = mcpPickAgentId, let model else { return }
        let seed = model.session?.computerUse ?? session.computerUse
        if model.computerUsePick?.agentId == agentId {
            model.computerUsePick?.reseed(seed)
        } else {
            model.computerUsePick = AgentChatComputerUsePick(agentId: agentId, seed: seed)
        }
    }

    /// The servers of the chat's teams (#EXP-2079, `McpServers.chatPick`:
    /// team by team in order, each team's in its list order) and the
    /// conversation's pick (`sessions.mcpPicks`; unreadable = the agent's
    /// `mcpServerIds`) seed the "+" pick.
    func loadMcpPick() async {
        guard let agentId = mcpPickAgentId, let model else { return }
        let api = McpServersApi(trpc: deps.trpc)
        let teamIds = chatTeamIds
        let teamNames = Dictionary(
            (teamState?.teams ?? []).map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first }
        )
        async let servers = api.list(accountId: accountId, teamIds: teamIds)
        async let picks = try? deps.sessionsApi.mcpPicks(accountId: accountId, sessionId: session.id)
        let (lists, picked) = await (servers, picks)
        mcpServers = McpServers.chatPick(lists, teamNames: teamNames)
        let seed = picked ?? transcriptRows?.agent?.mcpServerIds ?? []
        if model.mcpPick?.agentId == agentId {
            model.mcpPick?.reseed(seed)
        } else {
            model.mcpPick = AgentChatMcpPick(agentId: agentId, seed: seed)
        }
    }

    /// #EXP-1715 (composer-menu.json `teamsPick`): the Teams pick while this
    /// view is the viewer's OWN Assistant conversation ROOT; nil anywhere
    /// else (a child included: the server refuses a scope there).
    var teamsPick: ComposerTeamsBinding? {
        let teams = ComposerTeamsBinding.teams(teamState?.teams ?? [])
        if let plain = ComposerTeamsBinding(
            root: model?.session ?? session, me: deps.auth.userId, draft: teamsDraft, teams: teams,
            onPick: { teamsDraft.pick($0) }
        ) { return plain }
        guard session.parentId == nil,
              AgentSettings.isMyAssistant(transcriptRows?.agent, me: deps.auth.userId)
        else { return nil }
        return ComposerTeamsBinding(
            owner: .assistant,
            teams: teams,
            picked: teamsPicked,
            // #EXP-2321: `Only this team` = the screen's (the conversation's) team.
            current: session.teamId,
            onChange: { teamsDraft.pick($0) }
        )
    }
}
