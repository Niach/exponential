import ExpUI
import ExpCore
import SwiftUI

import GRDB

/// A settings row: the glyph, the title, the count, the chevron.
struct SettingsLinkRow<Leading: View>: View {
    let title: String
    var count: Int?
    var chevron = true
    @ViewBuilder let leading: Leading

    var body: some View {
        HStack(spacing: 12) {
            leading
                .fixedGlyphs()
                .frame(width: 22)
            Text(title)
                .font(.expBody)
                .foregroundStyle(.white)
            Spacer()
            if let count {
                Text("\(count)")
                    .font(.expBody)
                    .monospacedDigit()
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
            if chevron {
                AppIcon(AppIcons.uiChevronRight, size: AppIcon.Size.small)
                    .foregroundStyle(.white.opacity(TextOpacity.quaternary))
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}

/// A settings row's glyph at the list's size.
struct SettingsRowGlyph: View {
    let icon: String

    var body: some View {
        AppIcon(icon, size: AppIcon.Size.medium)
            .foregroundStyle(.white.opacity(TextOpacity.secondary))
    }
}

/// #EXP-2549 (settings-nav.json `dialog`, phones): THE SETTINGS LIST, the
/// layer's first page (More › Settings, and a team's `…` › Settings with
/// that team in the switcher): the search field, then `phone.groups`:
/// Personal, Devices (the viewer's own devices, each its settings PAGE),
/// Team (the switcher as its band's trailing control; switching re-scopes
/// the rows), About; then the app's own rows (each server's signed-in
/// account and Add server, Getting started for the first team, the staging
/// Sync diagnostics, the device's Keep tool steps). A query replaces the
/// groups with the RESULTS over every row the viewer sees.
struct SettingsTabView: View {
    var body: some View {
        SettingsListView(initialTeamId: nil, pushed: false)
            .tabSwitchContent(.settings, ready: true)
            .accessibilityIdentifier("settings-tab")
    }
}

/// A team's `…` › Settings: the same list, that team in the switcher.
struct TeamSettingsView: View {
    let teamId: String

    var body: some View {
        SettingsListView(initialTeamId: teamId, pushed: true)
            .accessibilityIdentifier("team-settings")
    }
}

struct SettingsListView: View {
    let initialTeamId: String?
    let pushed: Bool

    @Environment(AppDependencies.self) private var deps
    @Environment(TeamState.self) private var teamState
    /// EXP-1270: Getting started's signals for the first team.
    @State private var gettingStarted = GettingStartedProgress()
    @State private var showGettingStarted = false
    @State private var showAddServer = false
    // The account that was active before Add-server opened, so a cancelled /
    // incomplete add can be rolled back off the tokenless pending account.
    @State private var previousActiveAccountId: String?
    /// #EDE-114 THE STORAGE SETTING (this device): `Keep tool steps`.
    @State private var keepToolSteps = KeepToolSteps.windowDays()
    /// The search field (`dialog.search`).
    @State private var query = ""
    /// The switcher's team (nil = the first).
    @State private var pickedTeamId: String?
    /// The viewer owns the switcher's team (`visible: owner`).
    @State private var isOwner = false
    /// The viewer's own devices (`devices-list.json` `mine`).
    @State private var devicesModel: AgentsViewModel?

    private var accountId: String { deps.auth.activeAccountId ?? "" }
    private var firstTeamId: String? { teamState.orderedTeams.first?.id }

    private var team: TeamEntity? {
        teamState.team(pickedTeamId ?? initialTeamId) ?? teamState.orderedTeams.first
    }

    private var myDevices: [SteerDevice] { (devicesModel?.devices ?? []).filter(\.isMine) }

    private var viewer: SettingsDialog.Viewer {
        SettingsDialog.Viewer(
            platform: .ios,
            isOwner: isOwner,
            // The natives are never "cloud" (settings-nav.json `ownerCloud`).
            isCloud: false,
            devices: myDevices.map { SettingsDialog.Device(id: $0.deviceId, name: deviceName($0)) },
            teams: teamState.orderedTeams.map(\.id)
        )
    }

    var body: some View {
        ZStack {
            AppBackground()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    GlassSheetSearchField(
                        placeholder: SettingsDialogTables.Search.placeholder,
                        text: $query,
                        accessibilityIdentifier: SettingsDialogTables.TestIds.search
                    )
                    if SettingsDialog.searchWords(query).isEmpty {
                        ForEach(SettingsDialog.groups(viewer)) { group($0) }
                        serversSection
                        deviceSection
                    } else {
                        results
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 16)
            }
            .scrollDismissesKeyboard(.immediately)
        }
        .pageHeader(SettingsDialogTables.phoneTitle, pushed: pushed)
        .task(id: "\(accountId)/\(team?.id ?? "")") { await observeOwner() }
        .task(id: "\(accountId)/\(firstTeamId ?? "")") {
            if let firstTeamId {
                gettingStarted.bind(accountId: accountId, teamId: firstTeamId, deps: deps)
            } else {
                gettingStarted.stop()
            }
        }
        .onAppear {
            if devicesModel == nil {
                devicesModel = AgentsViewModel(accountId: accountId, userId: deps.auth.userId, db: deps.db)
            }
            devicesModel?.startObserving()
        }
        .onDisappear { devicesModel?.stopObserving() }
        .sheet(isPresented: $showGettingStarted) {
            if let firstTeamId {
                GettingStartedSheet(progress: gettingStarted, accountId: accountId, teamId: firstTeamId)
            }
        }
        .fullScreenCover(isPresented: $showAddServer) {
            InstanceView(showCancel: true) {
                // Add-server activates a tokenless pending account the moment a
                // URL is entered (setInstanceUrl → upsertAndActivate). If the
                // user backs out before login resolves a token, remove that
                // half-added pending and roll back to the account that was
                // active before — so the app is never left pointed at a
                // tokenless server, and a cancelled add leaves no phantom entry.
                if deps.auth.token == nil,
                   let prev = previousActiveAccountId,
                   let stranded = deps.auth.activeAccountId,
                   stranded != prev {
                    deps.auth.removeAccount(id: stranded)
                    deps.auth.switchAccount(id: prev)
                }
                showAddServer = false
            }
        }
    }

    private func observeOwner() async {
        isOwner = false
        guard let teamId = team?.id, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let userId = deps.auth.userId
        let observation = ValueObservation.tracking { db in
            try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
        }.removeDuplicates()
        do {
            for try await next in observation.values(in: pool) { isOwner = next }
        } catch {}
    }

    private func deviceName(_ device: SteerDevice) -> String {
        device.deviceLabel.isEmpty ? device.deviceId : device.deviceLabel
    }

    // MARK: - Groups

    private func group(_ group: SettingsDialog.Group) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if group.id == "team" {
                GlassSectionBand(group.label ?? "") { teamSwitcher }
            } else if let label = group.label {
                GlassSectionBand(label)
            }
            VStack(spacing: 0) {
                ForEach(group.items, id: \.self) { row($0) }
            }
            .glassSection()
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings-group-\(group.id)")
    }

    /// The TEAM SWITCHER: an inline picker of the viewer's teams.
    @ViewBuilder
    private var teamSwitcher: some View {
        let teams = teamState.orderedTeams
        if let team {
            GlassPicker(
                items: teams.map { PickerItem(value: $0.id, label: $0.name) },
                mode: .single,
                value: [team.id],
                onChange: { picked in
                    guard let next = picked.first else { return }
                    pickedTeamId = next
                },
                title: SettingsDialogTables.phoneGroups.first { $0.id == "team" }?.label ?? ""
            ) {
                HStack(spacing: 6) {
                    TeamAvatar(iconUrl: team.iconUrl, size: 16)
                        .foregroundStyle(.white)
                    Text(team.name)
                        .font(.expSubheadline)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(1)
                    AppIcon(AppIcons.uiSelector, size: AppIcon.Size.small)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                .contentShape(Rectangle())
            }
            .disabled(teams.count < 2)
            .accessibilityIdentifier(SettingsDialogTables.TestIds.switcher)
        }
    }

    // MARK: - Rows

    /// The page a row (or a result group's Open) pushes; nil = none here.
    private func route(_ id: String) -> AppRoute? {
        if let deviceId = SettingsDialog.devicePageDevice(id) {
            return .deviceSettings(accountId: accountId, deviceId: deviceId)
        }
        switch id {
        case "account": return .serverDetail(accountId: accountId)
        case "assistant": return .assistantSettings(accountId: accountId)
        case "notifications": return .notificationSettings(accountId: accountId)
        case "security": return .securitySettings(accountId: accountId)
        case "about": return .about
        default:
            guard let team, let section = TeamSettingsSection(rawValue: id) else { return nil }
            return .teamSettingsSection(accountId: accountId, teamId: team.id, section: section)
        }
    }

    private func label(_ id: String) -> String {
        if let deviceId = SettingsDialog.devicePageDevice(id) {
            return myDevices.first { $0.deviceId == deviceId }.map(deviceName) ?? deviceId
        }
        // #EXP-1987: the viewer's ONE Assistant.
        if id == "assistant" { return AgentSettings.AssistantCopy.title }
        return SettingsDialog.page(id)?.label ?? id
    }

    private func icon(_ id: String) -> String {
        if let deviceId = SettingsDialog.devicePageDevice(id) {
            // The device's own icon (its owner's pick, else its kind's).
            let device = myDevices.first { $0.deviceId == deviceId }
            return DeviceIconDisplay.iconName(icon: device?.icon, kind: device?.kind)
        }
        return SettingsDialog.page(id).flatMap { AppIcons.conceptOrName($0.icon) } ?? AppIcons.uiChevronRight
    }

    @ViewBuilder
    private func row(_ id: String) -> some View {
        if let route = route(id) {
            NavigationLink(value: route) {
                SettingsLinkRow(title: label(id)) {
                    if id == "assistant" {
                        // #EXP-1987: its brand mark.
                        AssistantAvatar(size: 22)
                    } else {
                        SettingsRowGlyph(icon: icon(id))
                    }
                }
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier(rowTestId(id))
        }
    }

    private func rowTestId(_ id: String) -> String {
        if id == "assistant" { return "assistant-settings-row" }
        if TeamSettingsSection(rawValue: id) != nil { return SettingsNav.rowTestId }
        return "settings-\(id)-row"
    }

    // MARK: - Search

    @ViewBuilder
    private var results: some View {
        let groups = SettingsDialog.search(query, viewer: viewer)
        let head = SettingsDialog.searchHead(query, groups: groups)
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 2) {
                Text(head.title)
                    .font(.expHeadline)
                    .foregroundStyle(.white)
                Text(head.caption)
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
            }
            .padding(.horizontal, 4)
            if groups.isEmpty {
                EmptyState(title: SettingsDialog.searchEmpty(query), icon: AppIcons.navSearch, size: .list)
                    .frame(maxWidth: .infinity)
            }
            ForEach(groups, id: \.page) { group in
                VStack(alignment: .leading, spacing: 0) {
                    GlassSectionBand(label(group.page)) {
                        if let route = route(group.page) {
                            GlassPill(SettingsDialogTables.Search.open, mode: .action { open(route) })
                        }
                    }
                    VStack(spacing: 0) {
                        ForEach(Array(group.rows.enumerated()), id: \.offset) { _, row in
                            resultRow(row, page: group.page)
                        }
                    }
                    .glassSection()
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(SettingsDialogTables.TestIds.resultGroup)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(SettingsDialogTables.TestIds.results)
    }

    /// A matching row: its label over its muted description; a tap opens
    /// its page.
    private func resultRow(_ row: SettingsDialogTables.IndexRow, page: String) -> some View {
        Button {
            if let route = route(page) { open(route) }
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.label)
                        .font(.expBody)
                        .foregroundStyle(.white)
                    if let description = row.description, !description.isEmpty {
                        Text(description)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    }
                }
                Spacer(minLength: 0)
                AppIcon(AppIcons.uiChevronRight, size: AppIcon.Size.small)
                    .foregroundStyle(.white.opacity(TextOpacity.quaternary))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    @Environment(\.pushRoute) private var pushRoute

    /// Opens a result's page and clears the search.
    private func open(_ route: AppRoute) {
        query = ""
        pushRoute(route)
    }

    // MARK: - The app's own rows

    private var serversSection: some View {
        VStack(spacing: 0) {
            ForEach(deps.auth.accounts, id: \.id) { account in
                NavigationLink(value: AppRoute.serverDetail(accountId: account.id)) {
                    serverRow(account)
                }
                .buttonStyle(.plain)
            }
            Button {
                previousActiveAccountId = deps.auth.activeAccountId
                showAddServer = true
            } label: {
                SettingsLinkRow(title: "Add server", chevron: false) { SettingsRowGlyph(icon: AppIcons.uiAdd) }
            }
            .buttonStyle(.plain)
        }
        .glassSection()
    }

    @ViewBuilder
    private func serverRow(_ account: ServerAccount) -> some View {
        // EXP-311: the row is always titled by the server ("Exponential
        // Cloud" / hostname) with the signed-in email below — the account
        // identity (avatar, name, email) lives in the detail view.
        HStack(spacing: 12) {
            AppIcon(AppIcons.settingsServers, size: AppIcon.Size.medium)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .fixedGlyphs()
                .frame(width: 22)
            VStack(alignment: .leading, spacing: 2) {
                Text(account.displayName)
                    .font(.expBody)
                    .foregroundStyle(.white)
                if account.token == nil {
                    Text("Signed out")
                        .font(.expCaption)
                        .foregroundStyle(.orange.opacity(0.85))
                } else if let email = account.userEmail, !email.isEmpty {
                    Text(email)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
            }
            Spacer()
            AppIcon(AppIcons.uiChevronRight, size: AppIcon.Size.small)
                .foregroundStyle(.white.opacity(TextOpacity.quaternary))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
    }

    /// The app's own rows (Getting started, the staging Sync diagnostics, Keep tool
    /// steps); gone when it has none.
    @ViewBuilder
    private var deviceSection: some View {
        let showStorage = ChatStoreHub.shared.isAvailable
        let showGettingStarted = !gettingStarted.loading && !gettingStarted.complete && !gettingStarted.entries.isEmpty
        if showGettingStarted || showStorage || AppConstants.isStaging {
            VStack(spacing: 0) {
                // EXP-1270: gone once every step is done.
                if showGettingStarted {
                    Button { self.showGettingStarted = true } label: {
                        SettingsLinkRow(title: GettingStarted.title) {
                            SettingsRowGlyph(icon: AppIcons.navGettingStarted)
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier(GettingStarted.TestId.entry)
                }
                // EXP-232: staging-only — exposes live shape status and a
                // "Resync now" data-wipe hatch, not for store builds.
                if AppConstants.isStaging {
                    NavigationLink(value: AppRoute.syncDebug) {
                        SettingsLinkRow(title: "Sync diagnostics") { SettingsRowGlyph(icon: AppIcons.settingsSync) }
                    }
                    .buttonStyle(.plain)
                }
                if showStorage {
                    keepToolStepsRow
                }
            }
            .glassSection()
        }
    }

    /// #EDE-114 (chat-store.json THE STORAGE SETTING): how long this device
    /// keeps tool steps in its chat store; a shorter window applies at once.
    private var keepToolStepsRow: some View {
        let options = KeepToolSteps.options
        return GlassPicker(
            items: options.indices.map { PickerItem(value: $0, label: KeepToolSteps.optionLabel(options[$0])) },
            mode: .single,
            value: options.firstIndex(of: keepToolSteps).map { [$0] } ?? [],
            onChange: { picked in
                guard let index = picked.first, options.indices.contains(index) else { return }
                keepToolSteps = options[index]
                ChatStoreHub.shared.setWindowDays(options[index])
            },
            title: KeepToolSteps.label
        ) {
            // THE picker row (label, value, chevron; Android `PickerValueRow`).
            GlassPickerRowLabel(KeepToolSteps.label, value: KeepToolSteps.optionLabel(keepToolSteps))
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
        }
        .accessibilityIdentifier("settings-keep-tool-steps")
    }
}

/// #EXP-2109 (settings-nav.json `nav.phone`): Settings › Security: how the
/// account signs in (methods, passkeys; EXP-1126).
struct SecuritySettingsPage: View {
    let accountId: String

    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    SignInMethodsSection(accountId: accountId)
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
        }
        .settingsPageHead(page: "security")
        .pageHeader(SettingsNav.page("security")?.label ?? "", pushed: true)
        .accessibilityIdentifier("security-settings")
    }
}

