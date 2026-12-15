import ExpCore
import ExpUI
import SwiftUI

/// EXP-1249 / S-3: the launch composer's ONE "+" menu on a phone — a bottom
/// sheet of the same rows web's dropdown draws
/// (`ComposerMenu.composerMenuLayout(_, surface: .launch)`, fixture-locked
/// ×4): Photo or file · Issue › | Device › · Account › · Model › ·
/// Repository › | Effort › | MCP servers › · Computer use. The "+" is the
/// composer's ONLY tool (no options line under the card). The runner submenus (Device, Account, Model, Repository) and
/// Issue PUSH their page inside this sheet over THE existing pickers' rows,
/// a back row on top; the value column names the pick. While the agent row
/// (composer-home.json) picks an agent instead of Temporary session, the
/// runner and work rows hide (`temporary` false): a message to an agent runs
/// on that agent's definition (#FEED-316: but Computer use, that turn's
/// pick off the agent's device), and Issue inserts `#IDENT` at the caret
/// (there is no implement subject on a message). Effort and MCP servers hand
/// off to their picker (a sheet cannot present while its sibling is still
/// animating away, so the host opens it on this sheet's dismiss); a toggle
/// flips in place.
struct ComposerPlusMenu: View {
    let model: AgentComposerModel
    /// The team's MCP servers (empty = the row hides).
    let mcpServers: [McpServerRow]
    /// #EXP-1661: the team's skills (empty = the row hides).
    let skills: [SkillEntity]
    /// #EXP-2696: the New composer's + (its bottom row holds Device,
    /// Account, Model, Effort and Repository; Issue = the Context pick).
    var newComposer = false
    /// #EXP-2763 (`teamsPick.phoneRow`): the phone New composer's Team row
    /// (its value = the team filter's label), nil = no row.
    var teamRow: TeamRow? = nil
    /// A hand-off row was picked: the host closes the sheet and opens what
    /// the row names.
    let onPick: (ComposerMenu.RowId) -> Void
    /// A page finished (Implement N issues, an `#IDENT` inserted): the host
    /// closes the sheet.
    let onClose: () -> Void

    /// The pushed page, nil = the rows.
    @State private var page: ComposerMenu.RowId?
    /// #EXP-2696: the Context page's picks this time (they stay checked).
    @State private var contextPicks: Set<String> = []
    @Environment(\.motion) private var motion

    private var launch: LaunchOptionsState { model.launch }

    private var conditions: ComposerMenu.Conditions {
        let temporary = model.agentId == nil
        // #EXP-2746 (phone-runner.json): a phone's local agent has no login,
        // repository, MCP servers, skills or computer use.
        let local = temporary && launch.isLocal
        return ComposerMenu.Conditions(
            temporary: temporary,
            device: temporary && !model.candidateDevices.isEmpty,
            account: temporary && model.device != nil && !local,
            model: temporary,
            repositories: model.repos.count > 1 && !local,
            mcp: !mcpServers.isEmpty,
            mcpPick: temporary && !local,
            skills: !skills.isEmpty && !local,
            // #FEED-316: a message to an agent picks its turn's Computer
            // use, offered off the agent's own device.
            computerUse: temporary
                ? model.device?.canToggleComputerUse == true && !local
                : model.agentComputerUseOffered,
            computerUsePick: temporary || model.agentComputerUse != nil,
            prompts: !model.prompts.isEmpty,
            // #EXP-1715: the agent row picks the viewer's own Assistant.
            assistant: model.teamsPick != nil,
            // #EXP-2263: the Teams pick left the "+" for the scope pill.
            teams: false,
            // #EXP-2772: a published design system, never a phone's local.
            designSystems: model.designPick.visible && !local
        )
    }

    struct TeamRow {
        let value: String
        /// The host closes the sheet and opens the team filter's Select.
        let onOpen: () -> Void
    }

    var body: some View {
        Group {
            if let page {
                ComposerMenuPage(id: page, onBack: { self.page = nil }) {
                    pageContent(page)
                }
                .transition(.move(edge: .trailing))
            } else {
                rows
                    .transition(.move(edge: .leading))
            }
        }
        .animation(motion.standard, value: page)
    }

    /// The rows to draw: the New composer's leave out what its bottom row
    /// holds, then the separators are tidied again.
    private var layout: [ComposerMenu.Entry] {
        let entries = ComposerMenu.composerMenuLayout(conditions, surface: .launch, hidden: hiddenRows)
        return newComposer ? Self.newComposerLayout(entries) : entries
    }

    static func newComposerLayout(_ entries: [ComposerMenu.Entry]) -> [ComposerMenu.Entry] {
        let bottomRow: Set<ComposerMenu.RowId> = [.teams, .device, .account, .model, .repository, .effort]
        var tidy: [ComposerMenu.Entry] = []
        for entry in entries {
            switch entry {
            case let .row(row) where bottomRow.contains(row.id): continue
            case .separator:
                if tidy.isEmpty || tidy.last == .separator { continue }
                tidy.append(entry)
            default: tidy.append(entry)
            }
        }
        while tidy.last == .separator { tidy.removeLast() }
        return tidy
    }

    private var rows: some View {
        ComposerPlusMenuRows(layout: layout, teamRow: teamRow) { row in menuRow(row) }
    }

    /// #EXP-2746: Effort binds to nothing for an agent without efforts (a
    /// phone's `local`), so its row drops with its separators.
    private var hiddenRows: Set<ComposerMenu.RowId> {
        LaunchVocabulary.effortValues(for: launch.agent).isEmpty ? [.effort] : []
    }

    @ViewBuilder
    private func menuRow(_ row: ComposerMenu.Row) -> some View {
        let label = row.label(codex: launch.agent == "codex")
        switch row.kind {
        case .toggle:
            GlassToggleRow(label, isOn: toggleBinding(row.id)) {
                ComposerMenuRowIcon(concept: row.icon)
            }
            .font(.expBody)
            .padding(.horizontal, 12)
            .frame(minHeight: 48)
            .accessibilityIdentifier(ComposerMenu.rowTestId(row.id))
        case .submenu, .item:
            let disabled = row.id == .addFile && (model.attachFull || model.sending)
            Button {
                if Self.pushes(row.id) {
                    page = row.id
                } else {
                    onPick(row.id)
                }
            } label: {
                ComposerMenuRowLabel(row: row, label: label, value: value(row.id))
            }
            .buttonStyle(.plain)
            .disabled(disabled)
            .opacity(disabled ? 0.45 : 1)
            .accessibilityIdentifier(ComposerMenu.rowTestId(row.id))
        }
    }

    /// The rows whose submenu is a page of this sheet (the rest hand off).
    static func pushes(_ id: ComposerMenu.RowId) -> Bool {
        switch id {
        case .implementIssue, .prompts, .teams, .device, .account, .model, .repository: true
        default: false
        }
    }

    // MARK: - Pages

    @ViewBuilder
    private func pageContent(_ id: ComposerMenu.RowId) -> some View {
        switch id {
        case .device:
            // THE device picker's rows (`DevicePicker.items`).
            GlassPickerContent(
                items: DevicePicker<EmptyView>.items(model.candidatePickerRows),
                mode: .single,
                value: model.device.map { [$0.deviceId] } ?? [],
                onChange: { picked in picked.first.map { model.selectDevice($0) } }
            )
            .accessibilityIdentifier("agent-device-pill")
        case .account:
            // EXP-872: THE account picker's rows (brand mark, email, the
            // EXP-992 limit bars); picking a login picks its agent too.
            let options = launch.accountOptions(on: model.device)
            AccountPickerContent(
                options: options,
                value: (launch.selectedAccount(in: options) ?? options.first)?.key,
                onChange: { key in
                    guard let picked = options.first(where: { $0.key == key }) else { return }
                    model.selectAccount(picked)
                },
                mark: { AgentBrandMark.image($0) }
            )
            .accessibilityIdentifier("start-coding-agent-picker")
        case .model:
            GlassPickerContent(
                // #EXP-2746: a phone's models, each disabled until it holds it.
                items: ModelPicker<EmptyView>.items(agent: launch.agent, device: model.device),
                mode: .single,
                value: [launch.model],
                onChange: { picked in picked.first.map { launch.model = $0 } }
            )
        case .repository:
            let rows = model.repos.map { RepositoryPickerRow(id: $0.id, fullName: $0.fullName, isPrivate: $0.isPrivate) }
            let byId = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            GlassPickerContent(
                items: RepositoryPickerRules.items(rows, noneLabel: nil),
                mode: .single,
                value: [model.chatRepoId],
                onChange: { picked in picked.first.map { model.chatRepoId = $0 } },
                search: RepositoryPickerRules.showsSearch(count: rows.count),
                searchPlaceholder: "Search repositories…",
                renderItem: { item in byId[item.value].map { AnyView(RepositoryPickerRowBody(row: $0)) } }
            )
        case .teams:
            // #EXP-2263: the scope pill's (never a row here).
            EmptyView()
        case .prompts:
            // #EXP-1434: the `/` menu's pick — the prompt becomes the new
            // session's subject.
            ComposerPromptsList(
                prompts: model.prompts.map { SlashPrompt(id: $0.id, name: $0.name, icon: $0.icon) }
            ) { prompt in
                model.pickPrompt(prompt.id)
                onClose()
            }
        default:
            if newComposer {
                // #EXP-2696 (new-composer.json): + › Context = a multi-pick
                // that stays open; each pick lands as an inline `#IDENT`
                // chip at the caret.
                ChatIssueSearchList(teamIds: model.chatTeamIds, picked: contextPicks) { issue in
                    guard !contextPicks.contains(issue.id) else { return }
                    contextPicks.insert(issue.id)
                    if let identifier = issue.identifier {
                        model.draftEditor.insertTextAtCaret("#\(identifier) ")
                        // Re-set so the ref renders as its inline chip (an
                        // unchanged text is a no-op for the editor).
                        let text = model.draftText
                        model.draftEditor.setPlainText("")
                        model.draftEditor.setPlainText(text)
                    }
                }
                .accessibilityIdentifier("new-composer-context-picker")
            } else if model.agentId != nil, model.teamId != nil {
                // A message to an agent has no implement subject: THE issue
                // search list, a pick inserts `#IDENT` at the caret
                // (#EXP-2094: my Assistant's = the chat teams').
                ChatIssueSearchList(teamIds: model.chatTeamIds) { issue in
                    if let identifier = issue.identifier {
                        model.draftEditor.insertTextAtCaret("#\(identifier) ")
                    }
                    onClose()
                }
            } else {
                AgentIssuePickerPage(model: model, onClose: onClose)
            }
        }
    }

    /// A submenu row's current value: the picked label.
    private func value(_ id: ComposerMenu.RowId) -> String? {
        switch id {
        case .device:
            model.device.map(LaunchVocabulary.deviceName)
        case .account:
            {
                let options = launch.accountOptions(on: model.device)
                return (launch.selectedAccount(in: options) ?? options.first)?.email
            }()
        case .model:
            LaunchVocabulary.modelLabel(launch.model)
        case .repository:
            model.repos.first { $0.id == model.chatRepoId }?.fullName
        case .effort:
            launch.effort == LaunchVocabulary.cliDefault ? "CLI default" : LaunchVocabulary.effortLabel(launch.effort)
        case .mcpServers:
            McpServers.pickedValue(launch.mcpServerIds)
        case .skills:
            Skills.skillMenuValue(launch.skillIds.count)
        case .designSystem:
            model.designPick.label
        default:
            nil
        }
    }

    private func toggleBinding(_ id: ComposerMenu.RowId) -> Binding<Bool> {
        let launch = launch
        // The one toggle row is Computer use. #FEED-316: a message to an
        // agent = the conversation's pick.
        if model.agentId != nil {
            let model = model
            return Binding(
                get: { model.agentComputerUse?.on ?? false },
                set: { model.setAgentComputerUse($0) }
            )
        }
        // #EXP-1899: on until the person opts out (the row shows only where
        // the device's switch is on); only an opt-out rides out.
        return Binding(
            get: { launch.computerUse ?? true },
            set: { launch.computerUse = $0 }
        )
    }

    /// The fixture's concept ids → this client's generated icon names.
    static func icon(_ concept: String) -> String {
        AppIcons.conceptOrName(concept) ?? AppIcons.uiAdd
    }
}

/// #EXP-1434: the "+" Prompts page — THE search list over the team's
/// prompts in the `/` menu's order (a row = the prompt's glyph + its name);
/// the input filters by name like the `/` filter (`promptSlashName` prefix).
struct ComposerPromptsList: View {
    let prompts: [SlashPrompt]
    let onPick: (SlashPrompt) -> Void

    @State private var query = ""

    private var visible: [SlashPrompt] {
        let needle = SlashCommands.promptSlashName(query)
        guard !needle.isEmpty else { return prompts }
        return prompts.filter { $0.slashName.hasPrefix(needle) }
    }

    var body: some View {
        SearchListView(
            items: visible.map { prompt in
                PickerItem(value: prompt.id, label: prompt.name, icon: ActionIconDisplay.iconName(for: prompt.icon))
            },
            query: $query,
            placeholder: "Search prompts…",
            inputIdentifier: ComposerMenu.submenuSearchTestId,
            autofocus: true,
            emptyText: "No matches",
            onPick: { id in
                if let prompt = prompts.first(where: { $0.id == id }) { onPick(prompt) }
            }
        )
        .accessibilityIdentifier("agent-composer-prompts-picker")
    }
}

/// One "+" row's glyph: the fixture concept, muted, in a 22pt column.
struct ComposerMenuRowIcon: View {
    let concept: String

    var body: some View {
        AppIcon(ComposerPlusMenu.icon(concept), size: 18, weight: .medium)
            .foregroundStyle(.white.opacity(TextOpacity.secondary))
            .frame(width: 22)
    }
}

/// One "+" item / submenu row: glyph · label · the value column (the picked
/// label) · a chevron on a submenu.
/// The "+" sheet's root page: #EXP-2763 the phone New composer's Team row
/// first (then a separator), then `layout`'s rows and separators.
struct ComposerPlusMenuRows<Row: View>: View {
    let layout: [ComposerMenu.Entry]
    var teamRow: ComposerPlusMenu.TeamRow?
    @ViewBuilder let row: (ComposerMenu.Row) -> Row

    /// A separator's space above its hairline, and its whole-point slot.
    private static var separatorInset: CGFloat { 4 }
    private static var separatorSlot: CGFloat { 9 }

    var body: some View {
        GlassSheetChrome(title: nil) {
            VStack(spacing: 0) {
                if let teamRow {
                    Button(action: teamRow.onOpen) {
                        ComposerMenuRowLabel(
                            row: ComposerMenu.teamsPhoneRow, label: ComposerMenu.teamsPhoneRow.label, value: teamRow.value
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier(ComposerMenu.teamsPhoneRowTestId)
                    if !layout.isEmpty { separator }
                }
                ForEach(Array(layout.enumerated()), id: \.offset) { _, entry in
                    switch entry {
                    case .separator: separator
                    case let .row(menuRow): row(menuRow)
                    }
                }
            }
            .padding(.horizontal, GlassSheetTokens.headerHPadding)
            // No title: the rows clear the system drag indicator the way a
            // titled sheet's header does (Android's gap under its handle).
            .padding(.top, GlassSheetTokens.headerTopPadding)
            .padding(.bottom, 16)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(ComposerMenu.menuTestId)
    }

    /// A WHOLE-point slot (4 + hairline + rest = 9pt): 4 + 0.5 + 4 left
    /// every second divider on a half point, where the 0.5pt line rasterised
    /// away.
    private var separator: some View {
        GlassDivider()
            .padding(.top, Self.separatorInset)
            .frame(height: Self.separatorSlot, alignment: .top)
    }
}

struct ComposerMenuRowLabel: View {
    let row: ComposerMenu.Row
    let label: String
    var value: String?

    var body: some View {
        HStack(spacing: 12) {
            ComposerMenuRowIcon(concept: row.icon)
            Text(label)
                .font(.expBody)
                .foregroundStyle(.white)
            Spacer(minLength: 8)
            if let value, !value.isEmpty {
                Text(value)
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            if row.kind == .submenu {
                AppIcon(AppIcons.uiChevronRight, size: 12)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 48)
        .contentShape(Rectangle())
    }
}

/// A "+" submenu PUSHED as a page of the sheet (composer-menu.json: phones
/// push submenus): a back row naming the submenu over its rows, at the large
/// detent (a list scrolls under its input).
struct ComposerMenuPage<Content: View>: View {
    let id: ComposerMenu.RowId
    let onBack: () -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(spacing: 0) {
            Button(action: onBack) {
                HStack(spacing: 8) {
                    AppIcon(AppIcons.uiChevronLeft, size: 14)
                    Text(ComposerMenu.row(id).label)
                        .font(.expHeadline)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(.white)
                .padding(.horizontal, GlassSheetTokens.headerHPadding)
                .padding(.top, GlassSheetTokens.headerTopPadding)
                .padding(.bottom, GlassSheetTokens.headerBottomPadding)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Back")
            .accessibilityIdentifier("agent-composer-submenu-back")
            content()
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .presentationDetents([.large])
        .presentationBackground(GlassSheetTokens.background)
        .presentationCornerRadius(GlassSheetTokens.cornerRadius)
        .presentationDragIndicator(.visible)
        .presentationContentInteraction(.scrolls)
    }
}
