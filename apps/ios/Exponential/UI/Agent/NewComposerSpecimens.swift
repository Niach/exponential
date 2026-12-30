import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2696: the styleguide's New composer (`sg_new-composer-*`, capture
/// only, `-uiTestingStyleguide new-composer-<issue|assistant|agent|device|
/// teams|context>`): THE layout (`NewComposerLayout`, plan v4: a chat tab
/// docked as a sheet over a dimmed page, the Issue tab full screen) over the
/// fixture's viewer (the Assistant, three team agents, one online coding
/// device), every value THE genUI Select. `agent` = a team agent pinning its
/// model (all read-only), `teams` = the team filter open, `context` = the +
/// menu's Context page (a multi-pick that stays open), `plus` = the + menu
/// at its root on the DEVICE tab (#EXP-2782: an agent tab has no team
/// filter), #EXP-2763 the Team row first (the viewer in three teams),
/// `design` = #EXP-2772 the + on the device tab with its Design row,
/// `account` = #EXP-2782 the device tab's Account pick open: THE account
/// picker, each login over its usage (one with a 5h window, one week-only),
/// `model` = the Assistant tab's Model pick open (owner 2026-12-21): Fable,
/// Opus (= Opus 5.6, checked) and Haiku, the contract's `codingModel`,
/// `agents` = #EXP-2974 the grouped top row (four agents, a long device name)
/// with its agent picker's menu open, the recipient ticked.
struct NewComposerSpecimens: View {
    let kind: String

    static let kinds: Set<String> = [
        "new-composer-issue", "new-composer-assistant", "new-composer-agent",
        "new-composer-device", "new-composer-teams", "new-composer-context", "new-composer-plus",
        "new-composer-design", "new-composer-account", "new-composer-model",
        "new-composer-agents",
    ]

    private struct Agent: AgentRoleOrdered {
        let agentId: String
        let agentName: String
        let agentRole: String?
        let agentOwnerId: String?
        let agentSortOrder: Double
    }

    private static let agents = [
        Agent(agentId: "a0", agentName: "Assistant", agentRole: DomainContract.agentRoleAssistant, agentOwnerId: "u1", agentSortOrder: 0),
        Agent(agentId: "a1", agentName: "Triage", agentRole: nil, agentOwnerId: "u2", agentSortOrder: 1),
        Agent(agentId: "a2", agentName: "Bug hunter", agentRole: nil, agentOwnerId: "u2", agentSortOrder: 2),
        Agent(agentId: "a3", agentName: "Release", agentRole: nil, agentOwnerId: "u2", agentSortOrder: 3),
    ]

    private static let device = NewComposer.Device(id: "d1", name: "Alex's MacBook Pro", online: true, coding: true)

    private static let icons: [String: String] = [
        NewComposer.issueValue: "nav-create-issue",
        "agent:a0": "coding-assistant",
        "agent:a1": SessionTree.ListCopy.agentDefaultIcon,
        "agent:a2": SessionTree.ListCopy.agentDefaultIcon,
        "agent:a3": SessionTree.ListCopy.agentDefaultIcon,
        "device:d1": "ui-device",
    ]

    /// The agents' colours (the contract default, the Assistant's mark its own).
    private static let iconColors: [String: String] = [
        "agent:a1": "#f59e0b",
        "agent:a2": "#ef4444",
        "agent:a3": SessionTree.ListCopy.agentDefaultColor,
    ]

    private static let teams: [ComposerTeamFilterSelect.Team] = [
        .init(id: "t1", name: "Acme"), .init(id: "t2", name: "Nova"), .init(id: "t3", name: "Erechnung"),
    ]

    @State private var editor = IssueEditorModel()
    @State private var title = "Reduce cold start below 800 ms"
    @State private var teamsOpen = true
    @State private var contextOpen = true
    @State private var accountOpen = true
    @State private var modelOpen = true

    /// The device's logins (#EXP-2782), last used first: a Claude login with
    /// its 5h window and model bar, a Codex login reporting the week only.
    private static let logins = [
        AccountOption(
            id: "p1", agent: "claude", email: "alex@acme.dev", isLastUsed: true,
            limits: AccountLimits(fiveHour: 0.42, week: 0.68, model: .init(label: "Opus", used: 0.31))
        ),
        AccountOption(id: "p2", agent: "codex", email: "alex@acme.dev", isLastUsed: false, limits: AccountLimits(fiveHour: nil, week: 0.87)),
        AccountOption(
            id: "p3", agent: "claude", email: "ops@acme.dev", isLastUsed: false,
            limits: AccountLimits(fiveHour: 0.12, week: 0.24)
        ),
    ]

    /// The specimens whose + sheet stands open over the composer.
    private static let sheetKinds: Set<String> = ["new-composer-context", "new-composer-plus", "new-composer-design"]

    private var picked: String {
        switch kind {
        case "new-composer-issue": NewComposer.issueValue
        case "new-composer-agent": "agent:a1"
        case "new-composer-agents": "agent:a3"
        // #EXP-2782 (`teamFilterShown`): the team filter is a device (or
        // issue) tab's, never an agent's.
        case "new-composer-device", "new-composer-design", "new-composer-account", "new-composer-teams",
             "new-composer-plus":
            NewComposer.deviceValue(Self.device.id)
        default: "agent:a0"
        }
    }

    private var tabs: NewComposer.Tabs {
        NewComposer.composerTabs(agents: Self.agents, me: "u1", devices: [Self.device], picked: picked)
    }

    private var tabKind: NewComposer.TabKind { NewComposer.kind(tabs.selected) ?? .issue }

    private var row: NewComposer.BottomRow {
        NewComposer.composerBottomRow(kind: tabKind, assistant: tabs.selected == "agent:a0", pinsModel: tabs.selected == "agent:a1" || tabs.selected == "agent:a3")
    }

    private var placeholder: String {
        switch tabKind {
        case .issue: NewComposer.Copy.descriptionPlaceholder
        case .agent: NewComposer.Copy.agentPlaceholder(Self.agents.first { NewComposer.agentValue($0.agentId) == tabs.selected }?.agentName ?? "")
        case .device: NewComposer.Copy.devicePlaceholder(Self.device.name)
        }
    }

    private var sampleText: String {
        switch kind {
        case "new-composer-issue": "Profiled on a mid-range device: most of the time goes to the font load before the first frame."
        case "new-composer-device", "new-composer-design", "new-composer-account", "new-composer-plus": "Profile the launch path and move the font load off the main thread."
        case "new-composer-context": "Look at #APP-5 and #APP-10 together "
        case "new-composer-teams": ""
        default: "What blocks the iOS release this week?"
        }
    }

    var body: some View {
        ZStack {
            // The page it was opened on (Chats), dimmed behind the sheet.
            NavigationStack {
                AppBackground()
                    .pageHeader(Chats.Copy.Headers.chats)
            }
            NewComposerLayout(
                tabs: tabs,
                formFactor: .phone,
                icons: Self.icons,
                iconColors: Self.iconColors,
                opensPlace: kind == "new-composer-agents" ? .agent : nil,
                showsTitle: tabKind == .issue,
                title: $title,
                action: NewComposerLayout.Action(
                    kind: row.action,
                    label: row.action == .create ? NewComposer.Copy.create : "Send",
                    enabled: true,
                    pending: false
                ),
                teamFilterLabel: NewComposer.Copy.allTeams,
                presentation: NewComposer.composerPresentation(.phone, expanded: false, host: .dialog, kind: tabKind),
                chrome: .overlay(onClose: {}),
                headerTitle: IssueDraftPage.header,
                onPickTab: { _ in },
                onTeams: nil,
                onDiscard: {},
                onAction: {}
            ) { minHeight, maxHeight in
                MarkdownComposerField(model: editor, placeholder: placeholder, minHeight: minHeight, maxHeight: maxHeight)
                    .accessibilityIdentifier(NewComposer.TestIds.field)
            } above: {
                EmptyView()
            } fields: {
                ForEach(row.fields, id: \.id) { field in fieldView(field) }
            } plus: {
                GlassComposerToolButton(AppIcons.uiAdd, accessibilityLabel: ComposerMenu.plusLabel) {}
                    .accessibilityIdentifier(NewComposer.TestIds.plus)
            }
            if kind == "new-composer-teams" {
                ComposerTeamFilterSelect(teams: Self.teams, filter: .all, open: $teamsOpen, hideTrigger: true) { _ in }
                    .frame(width: 0, height: 0)
            }
        }
        .preferredColorScheme(.dark)
        .onAppear { if editor.plainText.isEmpty { editor.setPlainText(sampleText) } }
        .sheet(isPresented: Binding(get: { Self.sheetKinds.contains(kind) && contextOpen }, set: { contextOpen = $0 })) {
            if kind == "new-composer-plus" {
                ComposerPlusMenuRows(
                    layout: ComposerPlusMenu.newComposerLayout(
                        ComposerMenu.composerMenuLayout(
                            // The device tab's + (a Temporary session on it).
                            ComposerMenu.Conditions(
                                temporary: true, device: true, account: true, model: true, repositories: true,
                                mcp: true, mcpPick: true, skills: true, prompts: true
                            ),
                            surface: .launch
                        )
                    ),
                    // #EXP-2782: the Team row follows `teamFilterShown` (the device
                    // tab, three teams: `Team` · All teams ›).
                    teamRow: NewComposer.teamFilterShown(kind: tabKind, teamCount: Self.teams.count)
                        ? ComposerPlusMenu.TeamRow(value: NewComposer.Copy.allTeams) {} : nil
                ) { row in
                    ComposerMenuRowLabel(row: row, label: row.label, value: nil)
                        .accessibilityIdentifier(ComposerMenu.rowTestId(row.id))
                }
            } else if kind == "new-composer-design" {
                // #EXP-2772: a Temporary session's + with the team's
                // published systems: `Design` · the default's name ›.
                let pick = DesignSystemPick.composerPick(
                    systems: [.init(id: "ds-a", name: "Acme", publishedVersion: 3), .init(id: "ds-b", name: "Nova", publishedVersion: 1)],
                    teamDefault: "ds-a", repository: nil, picked: nil
                )
                ComposerPlusMenuRows(
                    layout: ComposerPlusMenu.newComposerLayout(
                        ComposerMenu.composerMenuLayout(
                            ComposerMenu.Conditions(
                                temporary: true, device: true, account: true, model: true, repositories: true,
                                mcp: true, mcpPick: true, skills: true, prompts: true, designSystems: pick.visible
                            ),
                            surface: .launch
                        )
                    ),
                    teamRow: nil
                ) { row in
                    ComposerMenuRowLabel(
                        row: row, label: row.label,
                        value: row.id == .designSystem ? pick.label : row.id == .mcpServers ? "2" : row.id == .skills ? "1" : nil
                    )
                    .accessibilityIdentifier(ComposerMenu.rowTestId(row.id))
                }
            } else {
                ComposerMenuPage(id: .implementIssue, onBack: {}) {
                    SpecimenContextList()
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-cards-screen")
    }

    // MARK: - Fields

    private func fieldView(_ field: NewComposer.Field) -> some View {
        ComposerFieldRoomReader { width in fieldBody(field, width: width) }
    }

    @ViewBuilder
    private func fieldBody(_ field: NewComposer.Field, width: CGFloat) -> some View {
        switch field.id {
        case .teamBoard:
            value("composer-team-board", "Board", "Acme › Mobile App", icon: "ui-team", width: width)
        case .status:
            let statuses = IssueStatusResolver.builtinFallbackTeam.filter { $0.category != .duplicate }
            PropertySelectControl(
                props: IssuePropertySelect.statusProps(statuses: statuses.map(IssuePropertySelect.Status.init), value: statuses.first?.id),
                triggerVariant: "subtle", layoutWidth: width
            ) { _ in }
        case .priority:
            PropertySelectControl(
                props: IssuePropertySelect.priorityProps(value: IssuePriority.high.rawValue),
                triggerVariant: "subtle", layoutWidth: width
            ) { _ in }
        case .assignee:
            value("composer-assignee", NewComposerFieldCopy.assignee, "Alex Carter", icon: nil, width: width)
        case .labels:
            ComposerFieldSelect(
                surfaceId: "composer-labels", title: NewComposerFieldCopy.labels,
                options: [], value: "", placeholder: NewComposerFieldCopy.labels, maxWidth: width
            )
        case .device:
            value("composer-device", NewComposerFieldCopy.device, Self.device.name, icon: "ui-device", width: width, read: field.mode == .read)
        case .account where kind == "new-composer-account":
            ComposerAccountPicker(options: Self.logins, current: Self.logins.first, maxWidth: width, open: $accountOpen) { _ in }
                .accessibilityIdentifier("composer-account")
        case .account:
            value("composer-account", NewComposerFieldCopy.account, "demo@exponential.at", icon: "agent-claude", width: width, read: field.mode == .read)
        case .model where kind == "new-composer-model":
            ComposerFieldSelect(
                surfaceId: "composer-model", title: NewComposerFieldCopy.model,
                options: DomainContract.codingModelValues.map { ComposerFieldSelect.Option(label: LaunchVocabulary.modelLabel($0), value: $0) },
                value: DomainContract.deviceAgentDefaultsModel, placeholder: NewComposerFieldCopy.model,
                maxWidth: width, open: $modelOpen
            )
        case .model:
            value(
                "composer-model", NewComposerFieldCopy.model,
                field.mode == .read ? "Fable" : tabKind == .device ? "Opus · High" : "Opus",
                icon: field.mode == .read ? "coding-assistant" : nil, width: width, read: field.mode == .read
            )
        case .repository:
            value("composer-repository", NewComposerFieldCopy.repository, "acme/mobile-app", icon: "settings-repositories", width: width)
        }
    }

    private func value(_ id: String, _ title: String, _ label: String, icon: String?, width: CGFloat, read: Bool = false) -> some View {
        ComposerFieldSelect(
            surfaceId: id, title: title,
            options: [ComposerFieldSelect.Option(label: label, value: "v", icon: icon)],
            value: "v", placeholder: label, readOnly: read, maxWidth: width
        )
    }
}

/// The + menu's Context page over sample issues: two picked (checked), the
/// list still open.
private struct SpecimenContextList: View {
    @State private var query = ""

    private static let issues: [(String, String, String)] = [
        ("i5", "APP-5", "Reduce cold start below 800 ms"),
        ("i10", "APP-10", "Lazy-load the settings bundles"),
        ("i3", "APP-3", "Dark mode contrast pass across settings"),
        ("i6", "APP-6", "Push notification deep links open the wrong tab"),
        ("i14", "APP-14", "Group board issues by assignee"),
    ]

    var body: some View {
        SearchListView(
            items: Self.issues.map { id, identifier, title in
                PickerItem(
                    value: id, label: "\(identifier) \(title)", icon: IssueStatus.backlog.iconName,
                    color: IssueStatus.backlog.color, keywords: [identifier, title], identifier: identifier
                )
            },
            query: $query,
            placeholder: IssueSearchCopy.placeholder,
            mode: .multi,
            value: ["i5", "i10"],
            emptyText: IssueSearchCopy.noMatches,
            onPick: { _ in }
        )
        .accessibilityIdentifier("new-composer-context-picker")
    }
}
