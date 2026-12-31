import ExpUI
import ExpCore
import SwiftUI

// The device settings sheet (EXP-481) — the settings gear on a device row
// opens it, the iOS twin of the web/IDE device-settings dialog. Seven sections,
// no Save buttons above the last two (EXP-490):
//   Signed out — #EXP-2873 (devices-list.json `signedOut`): while the
//              device's sign-in is ended, `DeviceSignedOutNotice` leads.
//   Name     — devices.rename (registry-authoritative, works offline),
//              debounced while typing and flushed on blur/submit/close.
//              EXP-924: the icon picker shares the row (the board form's
//              identity layout ×4) — devices.setIcon over the DEVICE glyph
//              set, written straight through on the pick and reverted onto
//              this section's error line if the server refuses.
//   Default  — devices.setDefault (EXP-622), the device every device picker
//              prefills; a single toggle, written straight through.
//   Teams    — #EXP-2305 (device-sharing.json): Sessions, CI and Members'
//              Assistants, each ONE multiple genUI Select trailing its
//              settings row, any own device kind (a phone: Sessions alone).
//              A pick asks the fixture's confirms when its popup closes
//              (removal first), then writes devices.setShared /
//              ci.setRunnerTeams / devices.setAssistantTeam off the live row.
//              While Sessions holds a team, the Sandbox group sits right
//              under it (#EXP-2231 `DeviceSandboxRows`: devices.setSandbox,
//              turning off behind `copy.off*`, and devices.setSandboxHosts)
//              and the members list (#EXP-2161).
//   Defaults — the device's SERVER-AUTHORITATIVE launch defaults
//              (devices.setLaunchDefaults), debounced per edit: per agent,
//              Model / Effort / Plan. EXP-1158: no default
//              account — every start uses the login last used there. Editable while the device is OFFLINE too: the
//              row is the truth and the device's settings.json converges on its
//              next heartbeat, so the only offline concession is a footer
//              saying so.
//              EXP-1196: the DEVICE-level "Computer use" switch rides the
//              same debounced whole-object save as a top-level key; it lives
//              in the Readiness block's Computer use group (below).
//              EXP-1236: "Computer use model" (the alias the run's
//              screen-driving subagents run on, default Haiku) is that
//              group's last row, shown only while the switch is on, and rides
//              the same save beside it as `computerUseModel`.
//              NEW-59: "Work screen" (the display agents drive, fixture
//              `work-screen.json`) sits right under it under the same rule
//              and rides the same save as `computerUseDisplayId` (null = Auto).
//              #EXP-2524 (genui-model.json): the genUI block
//              (`DeviceGenuiSection`) sits right after the Computer use block
//              and rides the same save as `genuiModel` (Off = no key) +
//              `genuiFallback` (always sent).
//              EXP-862 took the ACCOUNT and USAGE rows back out (×4). A login
//              is a flow, not a setting: signing in lives on the account chips
//              (`AgentLoginSheet`) and the numbers live on ONE surface, Devices
//              → Accounts.
//   Readiness — EXP-1196/1218/1219: the device's doctor report as THE
//              readiness block (`DeviceReadinessView`, fixture
//              `device-doctor.json`), only when the row carries one; an
//              older build's row (no doctor) gets the bare Computer use switch. A phone
//              is always ANOTHER device: Update queues `agent_update {agent}`,
//              Sign in opens the remote `AgentLoginSheet`; local-only
//              actions render no pill.
//   Lanes    — #EXP-2582 (devices-list.json `lanes`): `DeviceLanesSection`,
//              the device's job queue, after the readiness block and the
//              genUI model block that follows it.
//   CI runner — #EXP-1804 (runner-settings.json): `RunnerSettingsSection`,
//              a genUI surface; one `ci.setRunner` per change; #EXP-2305:
//              only while Teams › CI holds a team.
//   Models   — #EXP-2248 (device-models.json): `DeviceModelsSection`, a
//              genUI surface; actions queue `devices.modelCommand`.
//   Update   — EXP-909, SERVER devices only (a desktop app updates itself):
//              the version, an amber "Update available" caption, and the
//              Update / Queued / Updating… control the device ROW used to
//              carry. The row now carries the gear alone ×4.
//   Remove   — EXP-909: devices.remove behind the confirm the row's menu used
//              to raise. The sheet closes itself when the row goes away.
//              #EXP-2519: the Danger zone (devices-list.json `dangerZone`),
//              the same band + row as team General's Delete team.
// EXP-1042 also retired the WORKTREES section: the inventory (shape 18) and
// its Remove/Prune commands are an IDE surface now, and a phone had no use
// for a list of branches it cannot open.
// EXP-490: the sheet renders the LIVE devices-shape row (looked up by id
// through the view model) rather than a value latched at open, so a rename or
// a defaults edit made on another client lands here while it is open. Every
// field auto-saves; the live row is echoed back into the drafts only while
// nothing is pending, in flight, or focused — a remote update must never stomp
// an edit in progress. Owner-only: the devices list offers the sheet on
// `isMine` rows exclusively, and the sheet closes itself if the row goes away.
struct DeviceSettingsSheet: View {
    let viewModel: AgentsViewModel
    let deviceId: String
    let teams: [TeamEntity]
    /// #EXP-2549 (settings-nav.json `dialog`): the device's PAGE of the
    /// settings layer (Settings › Devices › it): the device's name as the
    /// title, `devices.description` as the head line; else the sheet.
    var asPage = false

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.dismiss) private var dismiss
    @Environment(\.cloudDeviceSource) private var cloudSource

    /// Typing/tapping settles before a save goes out — the issue-detail
    /// autosave window.
    private static let autosaveDelay = Duration.seconds(1.2)

    /// One agent's editable defaults (the launchDefaults wire shape with the
    /// picker sentinels resolved).
    private struct AgentDraft: Equatable {
        var model: String
        var effort: String
        /// EXP-1005: claude's auto-rotate toggle as the row advertises it
        /// (nil = absent = ON). Echoed verbatim on a save until edited, so
        /// the whole-object replace never drops it.
        var autoRotateAccounts: Bool?
    }

    @State private var seeded = false
    @State private var name = ""
    @State private var savingName = false
    @FocusState private var nameFocused: Bool
    /// The DEBOUNCE timer only — never the request itself (see `saveNameNow`).
    @State private var nameSaveTask: Task<Void, Never>?
    /// An edit the server has not accepted yet: blocks the live echo and keeps
    /// the flush-on-close honest.
    @State private var namePending = false
    /// EXP-924: the optimistic icon pick, held only until the synced row
    /// moves (nil = render the row's own glyph).
    @State private var iconPick: String?
    /// #EXP-2305: a Teams write is out (every picker waits).
    @State private var savingTeams = false
    /// #EXP-2305: the picks made while a picker's popup is open, by row.
    @State private var teamDrafts: [DeviceSharing.RowId: [String]] = [:]
    /// #EXP-2305: the change whose confirms are being asked, one at a time.
    @State private var teamsPending: TeamsPending?
    @State private var confirmingSandboxOff = false
    @State private var savingSandbox = false
    @State private var spaceMembers = MemberSpaceMembersModel()
    @State private var savingDefaultDevice = false
    /// EXP-1158: the machine's LAST USED agent (`launchDefaults.defaultAgent`),
    /// READ-ONLY here — only the device writes it; the agent tab opens on it.
    @State private var lastUsedAgent = "claude"
    @State private var selectedAgent = "claude"
    @State private var drafts: [String: AgentDraft] = [:]
    /// EXP-1196: the device-level `launchDefaults.computerUse` draft. Off
    /// when the row has no value; sent explicitly on every defaults save.
    @State private var computerUse = false
    /// EXP-1236: the device-level `launchDefaults.computerUseModel` draft,
    /// seeded through `LaunchVocabulary.seedComputerUseModel` (contract
    /// default when the row has none).
    @State private var computerUseModel = DomainContract.deviceComputerUseDefaultsModel
    /// NEW-59: the device-level `launchDefaults.computerUseDisplayId` draft
    /// (the display's stable id; nil = Auto), sent explicitly on every
    /// defaults save.
    @State private var computerUseDisplayId: String?
    /// #EXP-2524: the `launchDefaults.genuiModel` / `genuiFallback` drafts
    /// (clamped; Off = `GenuiModel.off`), sent on every defaults save.
    @State private var genuiModel = GenuiModel.off
    @State private var genuiFallback = GenuiModel.fallbackDefault
    @State private var savingDefaults = false
    @State private var defaultsSaveTask: Task<Void, Never>?
    @State private var defaultsPending = false
    @Environment(\.toaster) private var toaster
    /// EXP-420/EXP-909: the instance's advertised latest versions — the Update
    /// section offers its button only when a newer CLI build really exists.
    /// Instance config, not machine state: one tRPC read when the sheet opens
    /// on a server device, never polled.
    @State private var latestVersions: LatestVersions?
    /// Optimistic "Updating…" until the flag lands on the synced row.
    @State private var updateRequested = false
    /// EXP-909: the device removal this sheet is confirming.
    @State private var confirmingRemove = false
    /// The confirm's line about other devices, asked before Remove is pressed
    /// (nil = none, or not known).
    @State private var removeSignsOut: String?
    /// EXP-1196: the readiness block's Sign in pill → the remote sign-in.
    @State private var loginTarget: AgentLoginTarget?
    /// EXP-1196: agents whose `agent_update` is on the wire.
    @State private var updatingAgents: Set<String> = []
    /// #EXP-2302: `devices.privateModels` (deviceId → the private `ui` items
    /// of the viewer's own devices); empty until read, kept on a failed read.
    @State private var privateModels: [String: [DeviceModels.Item]] = [:]

    /// The live row off the devices shape. Own machines only — the sheet is an
    /// owner surface, so a row that stops being ours reads as gone.
    private var liveDevice: SteerDevice? {
        viewModel.devices?.first { $0.deviceId == deviceId && $0.isMine }
    }

    var body: some View {
        if let device = liveDevice {
            content(device)
        } else {
            // Removed here or elsewhere (or un-shared out of reach): there is
            // nothing left to edit, so the sheet closes itself.
            Color.clear.onAppear { dismiss() }
        }
    }

    /// #EXP-2302: the viewer's own devices (the peers) + the private models.
    private func owned(_ device: SteerDevice) -> OwnerModels {
        OwnerModels(device: device, ownDevices: (viewModel.devices ?? []).filter(\.isMine), privateModels: privateModels)
    }

    /// Re-read `devices.privateModels` whenever one of the viewer's own
    /// reports or presences moves (an own device only: the query is the
    /// owner's).
    private struct OwnReportKey: Equatable {
        let deviceId: String
        let online: Bool
        let models: DeviceModels.Report?
    }

    private func privateModelsKey(_ device: SteerDevice) -> [OwnReportKey] {
        guard device.isMine else { return [] }
        return (viewModel.devices ?? []).filter(\.isMine)
            .map { OwnReportKey(deviceId: $0.deviceId, online: $0.isOnline, models: $0.models) }
    }

    @ViewBuilder
    private func chrome(_ device: SteerDevice) -> some View {
        if asPage {
            ZStack {
                AppBackground()
                form(device)
            }
            // #EXP-2998: the device's own icon and name (settings-nav.json `dialog` HEAD).
            .pageHeader(deviceName(device), pushed: true, glyph: .icon(DeviceIconDisplay.iconName(for: device), color: "#ffffff"))
        } else {
            // #EXP-2998: the same head as the page.
            GlassSheetChrome(
                title: deviceName(device),
                titleIcon: DeviceIconDisplay.iconName(for: device),
                height: .full,
                content: { form(device) }
            )
        }
    }

    private func form(_ device: SteerDevice) -> some View {
                Form {
                    if device.signedOut { signedOutSection(device) }
                    nameSection(device)
                    defaultDeviceSection(device)
                    // #EXP-2305: Sessions, CI and Members' Assistants.
                    teamsSection(device)
                    if sharesSessions(device) {
                        // #EXP-2231: the Sandbox group, right under Teams.
                        sandboxSection(device)
                        // #EXP-2161: who runs their Assistant here.
                        MemberSpaceMembersSection(model: spaceMembers, rowId: device.rowId)
                    }
                    if let doctor = device.doctor {
                        readinessSection(device, doctor: doctor)
                    } else {
                        computerUseSection
                    }
                    // #EXP-2524: the genUI block, after the Computer use one.
                    DeviceGenuiSection(
                        view: genuiView(device),
                        model: genuiBinding($genuiModel),
                        fallback: genuiBinding($genuiFallback)
                    )
                    // #EXP-2582 (devices-list.json `lanes`): the job queue,
                    // after the readiness block and the genUI model block.
                    if let lanes = device.doctor?.lanes {
                        Section {
                            DeviceLanesSection(lanes: lanes)
                                .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
                                .listRowBackground(Color.clear)
                        }
                    }
                    defaultsSection(device)
                    // #EXP-1617 / #EXP-1804 (runner-settings.json): the CI
                    // runner section, a genUI surface; #EXP-2305: only while
                    // the runner serves a team (Teams › CI).
                    if !device.runnerTeamIds.isEmpty, device.kind != "phone" {
                        Section {
                            RunnerSettingsSection(device: device)
                                .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
                                .listRowBackground(Color.clear)
                        }
                    }
                    // #EXP-2248 (device-models.json): the Models section, a
                    // genUI surface; none until the device reports `models`.
                    if device.models != nil {
                        Section {
                            DeviceModelsSection(device: device, owned: owned(device))
                                .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
                                .listRowBackground(Color.clear)
                        }
                    }
                    if device.isServer {
                        updateSection(device)
                    }
                    // #EXP-2934: a cloud device is deleted (its menu), never
                    // removed.
                    if device.rowId.flatMap(cloudSource.view) == nil {
                        removeSection(device)
                    }
                }
                // EXP-603: the sheet's own background shows through the
                // grouped list; rows carry the glass fill.
                .scrollContentBackground(.hidden)
                .listSectionSpacing(8)
    }

    /// #EXP-2873 (devices-list.json `signedOut`): the notice leads where the
    /// viewer's own device opens.
    private func signedOutSection(_ device: SteerDevice) -> some View {
        let cloud = device.rowId.flatMap(cloudSource.view)
        // The header, not a row: the list clips rows to its own rounder corners.
        return Section {
        } header: {
            DeviceSignedOutNotice(kind: cloud == nil ? device.kind ?? "desktop" : "cloud", cloud: cloud)
                .textCase(nil)
                .listRowInsets(EdgeInsets())
        }
    }

    private func content(_ device: SteerDevice) -> some View {
        chrome(device)
        // EXP-694: no Done button — every field autosaves, so the only exits
        // are a swipe down and the scrim, and both have to flush what the
        // debounce still owes.
        .onDisappear { flushAll() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("device-settings-sheet")
        .onAppear { seed(device) }
        // #EXP-2161: re-read whenever the opt-in moves (it may end spaces).
        .task(id: "\(device.rowId ?? "")/\(device.assistantTeamIds.joined(separator: ","))") {
            guard sharesSessions(device) else { return }
            await spaceMembers.run(deps: deps, accountId: accountId, rowId: device.rowId)
        }
        // #EXP-2302 (device-models.json STORAGE): the owner-only private
        // `ui` models of the viewer's devices; a failed read keeps the last.
        .task(id: privateModelsKey(device)) {
            guard device.isMine else { return }
            if let answer = try? await deps.devicesApi.privateModels(accountId: accountId) { privateModels = answer }
        }
        .task(id: deviceId) {
            removeSignsOut = nil
            guard device.isMine else { return }
            let devices = try? await deps.devicesApi.removeSignsOut(accountId: accountId, deviceId: deviceId)
            // A late answer for another device is never shown.
            guard !Task.isCancelled else { return }
            removeSignsOut = devices
        }
        // EXP-909: only a daemon server has an Update section to gate.
        .task {
            guard device.isServer, latestVersions == nil else { return }
            latestVersions = deps.devicesApi.latestVersionsCache.value(accountId: accountId)
            if let latest = try? await deps.devicesApi.latestVersions(accountId: accountId) { latestVersions = latest }
        }
        // Live echo: a rename/share/defaults change from another client (or
        // this one's own accepted save) lands in the drafts — but only while
        // the field is idle, so it can never stomp an edit in progress.
        .onChange(of: device.deviceLabel) { _, newValue in
            guard !nameFocused, !namePending, !savingName else { return }
            name = newValue
        }
        // EXP-924: the icon's live echo — the synced row moving (our own write
        // landing, or a pick made elsewhere) retires the optimistic value.
        .onChange(of: device.icon) { _, _ in
            iconPick = nil
        }
        .onChange(of: device.launchDefaults) { _, _ in
            guard seeded, !defaultsPending, !savingDefaults else { return }
            applyDefaults(device, keepTab: true)
        }
        // EXP-594: white control tint — system blue is retired (toggles,
        // menu pickers).
        .tint(DesignTokens.Palette.primary)
        // One presentation per node is the rule (SwiftUI drops the second),
        // so the device removal confirms off a zero-size node of its own.
        .background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(isPresented: $confirmingRemove) {
                    GlassAlert(
                        prompt: Prompts.RemoveDevice.copy(name: deviceName(device), devices: removeSignsOut),
                        handlers: ["remove": { removeDevice() }]
                    )
                }
        )
        // #EXP-2305: the Teams change's confirms, one after another.
        .background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(item: $teamsPending) { pending in
                    GlassAlert(
                        prompt: DeviceSharing.prompt(pending.asks[0]),
                        handlers: [DeviceSharing.answer(pending.asks[0]): { answerTeams(pending, device: device) }]
                    )
                }
        )
        .background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(isPresented: $confirmingSandboxOff) {
                    GlassAlert(prompt: DeviceSandbox.offPrompt(), handlers: ["off": { saveSandbox(false) }])
                }
        )
        .background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .sheet(item: $loginTarget) { target in
                    AgentLoginSheet(viewModel: viewModel, target: target)
                }
        )
    }

    private func deviceName(_ device: SteerDevice) -> String {
        device.deviceLabel.isEmpty ? device.deviceId : device.deviceLabel
    }

    // MARK: - Seeding

    /// Fill the drafts once per presentation; from there on the live echo above
    /// keeps them current whenever nothing is pending.
    private func seed(_ device: SteerDevice) {
        guard !seeded else { return }
        seeded = true
        name = device.deviceLabel
        applyDefaults(device, keepTab: false)
    }

    /// (Re)build the defaults drafts from the row. Callers own the guards —
    /// seeding runs once at open, the live echo only while nothing is pending.
    /// `keepTab` holds the agent tab the user is looking at (a re-seed must not
    /// yank it), as long as the row still offers that agent.
    private func applyDefaults(_ device: SteerDevice, keepTab: Bool) {
        let agents = device.editableAgentIds
        let advertisedDefault = device.launchDefaults?.defaultAgent
        lastUsedAgent = agents.contains(advertisedDefault ?? "") ? advertisedDefault! : (agents.first ?? "claude")
        // A re-seed must not yank the tab the reader is looking at.
        selectedAgent = keepTab && agents.contains(selectedAgent) ? selectedAgent : lastUsedAgent
        var next: [String: AgentDraft] = [:]
        for agent in agents {
            next[agent] = Self.draft(from: device.agentDefaults(for: agent), agent: agent)
        }
        drafts = next
        computerUse = device.launchDefaults?.computerUse ?? false
        computerUseModel = LaunchVocabulary.seedComputerUseModel(device.launchDefaults?.computerUseModel)
        computerUseDisplayId = device.launchDefaults?.computerUseDisplayId
        genuiModel = LaunchVocabulary.seedGenuiModel(device.launchDefaults)
        genuiFallback = LaunchVocabulary.seedGenuiFallback(device.launchDefaults)
    }

    /// The advertised per-agent defaults as a draft, contract-validated with
    /// static fallbacks (the Agent page composer's seeding semantics).
    private static func draft(from advertised: AgentLaunchDefaults?, agent: String) -> AgentDraft {
        // Every model is explicit: absent, blank or unknown = the contract
        // default for that agent.
        let model = LaunchVocabulary.seedModel(
            advertised?.model, for: agent, fallback: LaunchVocabulary.defaultModel(for: agent)
        )
        let effort: String
        if let value = advertised?.effort, LaunchVocabulary.effortValues(for: agent).contains(value) {
            effort = value
        } else {
            effort = LaunchVocabulary.cliDefault
        }
        return AgentDraft(
            model: model,
            effort: effort,
            autoRotateAccounts: advertised?.autoRotateAccounts
        )
    }

    // MARK: - Name

    private func nameSection(_ device: SteerDevice) -> some View {
        Section {
            // EXP-924: the IDENTITY row every form shares (the board form's
            // icon + name, ×4) — the 36pt picker swatch, then the name field.
            HStack(spacing: 8) {
                IconPicker(
                    selection: iconBinding(device),
                    icons: AppIcons.devicePickable
                )
                // EXP-862: the ONE glass input, borderless inside the already
                // chromed form row — the stock `TextField` was the last system
                // control among the glass rows.
                GlassTextField("Name", text: $name, bordered: false) {
                    EmptyView()
                } trailing: {
                    if savingName {
                        InlineSpinner(size: InlineSpinner.compact, color: InlineSpinner.systemColor)
                    }
                }
                .focused($nameFocused)
                .onSubmit { flushName() }
                .onChange(of: name) { _, _ in
                    scheduleNameAutosave(device)
                }
                .onChange(of: nameFocused) { _, focused in
                    guard !focused else { return }
                    let hadPending = namePending
                    flushName()
                    // A rename that arrived while the field was focused was
                    // deliberately skipped — catch up now that no edit is owed.
                    if !hadPending, !savingName {
                        name = device.deviceLabel
                    }
                }
            }
        }
        .listRowBackground(glassFormRowFill)
    }

    // MARK: - Icon (EXP-924)

    /// The picker's value is the RESOLVED glyph, so a machine that never
    /// picked one still shows its kind default as selected. A pick writes
    /// straight through (no debounce: it is one tap, not typing) and shows at
    /// once; the optimistic value is dropped as soon as the synced row moves —
    /// our own write landing, or a pick made on another client.
    private func iconBinding(_ device: SteerDevice) -> Binding<String> {
        Binding(
            get: { iconPick ?? DeviceIconDisplay.iconName(for: device) },
            set: { next in
                guard next != (iconPick ?? DeviceIconDisplay.iconName(for: device)) else { return }
                saveIcon(next)
            }
        )
    }

    private func saveIcon(_ icon: String) {
        iconPick = icon
        let api = deps.devicesApi
        let account = accountId
        let id = deviceId
        // INDEPENDENT of the sheet (see `saveNameNow`): closing it must not
        // abort a pick already on the wire.
        Task {
            do {
                try await api.setIcon(accountId: account, deviceId: id, icon: icon)
            } catch {
                // Revert to the row's own glyph and say so, as the error toast
                // a failed rename raises too (EXP-1031).
                if iconPick == icon { iconPick = nil }
                toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the icon"), description: error.userFacingMessage)
            }
        }
    }

    private var trimmedName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func scheduleNameAutosave(_ device: SteerDevice) {
        guard seeded else { return }
        namePending = trimmedName != device.deviceLabel
        nameSaveTask?.cancel()
        guard namePending else {
            nameSaveTask = nil
            return
        }
        nameSaveTask = Task {
            try? await Task.sleep(for: Self.autosaveDelay)
            guard !Task.isCancelled else { return }
            saveNameNow()
        }
    }

    /// Blur/submit: don't wait out the debounce window.
    private func flushName() {
        nameSaveTask?.cancel()
        nameSaveTask = nil
        guard namePending, !savingName else { return }
        saveNameNow()
    }

    private func saveNameNow() {
        nameSaveTask?.cancel()
        nameSaveTask = nil
        let label = trimmedName
        guard let live = liveDevice, !label.isEmpty, label != live.deviceLabel else {
            namePending = false
            return
        }
        savingName = true
        let api = deps.devicesApi
        let account = accountId
        let id = deviceId
        // INDEPENDENT of `nameSaveTask`: the next keystroke cancels the
        // debounce timer, and the sheet may close outright — neither may abort
        // a rename already on the wire, so nothing here is tied to either.
        Task {
            do {
                try await api.rename(accountId: account, deviceId: id, label: label)
                // A later keystroke already superseded this save — its own
                // debounce owns the pending flag.
                if trimmedName == label { namePending = false }
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "rename", thing: "the device"), description: error.userFacingMessage)
            }
            savingName = false
        }
    }

    // MARK: - Default machine (EXP-622)

    /// A single toggle, written straight through: the server clears the flag
    /// on the caller's other machines, and the switch re-renders off the live
    /// row rather than local state.
    private func defaultDeviceSection(_ device: SteerDevice) -> some View {
        Section {
            GlassToggleRow(
                "Default device",
                isOn: Binding(
                    get: { device.isDefaultDevice },
                    set: { saveDefaultDevice(isDefault: $0) }
                )
            )
            .disabled(savingDefaultDevice)
        }
        .listRowBackground(glassFormRowFill)
    }

    private func saveDefaultDevice(isDefault: Bool) {
        savingDefaultDevice = true
        Task {
            do {
                try await deps.devicesApi.setDefault(
                    accountId: accountId, deviceId: deviceId, isDefault: isDefault
                )
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the default device"), description: error.userFacingMessage)
            }
            savingDefaultDevice = false
        }
    }

    // MARK: - Teams (#EXP-2305, device-sharing.json)

    /// One Teams change waiting on its confirms (`asks`, removal first).
    private struct TeamsPending {
        let row: DeviceSharing.RowId
        let next: [String]
        let asks: [DeviceSharing.Confirm]
    }

    /// The viewer's teams, in their order (the pickers' options).
    private var sharingTeams: [DeviceSharing.Team] {
        TeamGroups.ordered(teams).map { DeviceSharing.Team(id: $0.id, name: $0.name, image: $0.iconUrl) }
    }

    /// The row's synced set.
    private func teamSet(_ row: DeviceSharing.RowId, _ device: SteerDevice) -> [String] {
        switch row {
        case .sessions: device.sharedTeamIds
        case .ci: device.runnerTeamIds
        case .assistants: device.assistantTeamIds
        }
    }

    /// The Sandbox group and the members list show while Sessions holds a
    /// team (a phone hosts neither).
    private func sharesSessions(_ device: SteerDevice) -> Bool {
        !device.sharedTeamIds.isEmpty && device.kind != "phone"
    }

    /// The section: a settings row per `DeviceSharing.rows`, the row's genUI
    /// Select trailing; no team at all = the `noTeams` line.
    @ViewBuilder
    private func teamsSection(_ device: SteerDevice) -> some View {
        let section = DeviceSharing.section(mine: device.isMine, teams: teams.count)
        if section != .hidden {
            Section {
                if section == .noTeams {
                    Text(DeviceSharing.Copy.noTeams)
                        .font(.expCaption)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                } else {
                    let optIn = MemberSpace.optInRow(checked: false, kind: device.kind, doctor: device.doctor)
                    let rows = DeviceSharing.rows(
                        kind: device.kind, platform: device.platform, sharedTeamIds: device.sharedTeamIds,
                        runnerTeamIds: device.runnerTeamIds, assistantsDisabled: optIn.disabled ? (optIn.detail ?? "") : nil,
                        teamIds: sharingTeams.map(\.id)
                    )
                    ForEach(rows, id: \.id) { row in
                        teamsRow(row, device: device)
                    }
                }
            } header: {
                GlassSectionHeader(DeviceSharing.Copy.section)
            }
            .listRowBackground(glassFormRowFill)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(DeviceSharing.TestIds.section)
        }
    }

    private func teamsRow(_ row: DeviceSharing.Row, device: SteerDevice) -> some View {
        let all = sharingTeams
        let options = row.options.map { ids in all.filter { ids.contains($0.id) } } ?? all
        let description = row.description ?? row.id.description
        let props = DeviceSharing.select(
            row: row.id, teams: all, teamIds: teamDrafts[row.id] ?? teamSet(row.id, device),
            options: row.options, disabled: row.disabled
        )
        return HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(row.id.label)
                    .foregroundStyle(.ink(row.disabled ? TextOpacity.tertiary : TextOpacity.primary))
                    .lineLimit(1)
                Text(description)
                    .font(.expCaption)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            PropertySelectControl(
                props: props,
                disabled: row.disabled || savingTeams,
                layoutWidth: 192,
                onDismiss: { commitTeams(row.id, device: device) },
                onChange: { raw in teamDrafts[row.id] = DeviceSharing.change(teams: options, value: raw) }
            )
        }
        .settingsRow(row.id.label, description: description)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(row.id.testId)
    }

    /// The popup closed: the picks it made ask their confirms, then write.
    private func commitTeams(_ row: DeviceSharing.RowId, device: SteerDevice) {
        guard let next = teamDrafts.removeValue(forKey: row) else { return }
        let prev = teamSet(row, device)
        guard Set(next) != Set(prev) else { return }
        let asks = DeviceSharing.confirm(
            row: row, prev: prev, next: next, sharedTeamIds: device.sharedTeamIds, sandbox: device.sandbox, teams: sharingTeams
        )
        if asks.isEmpty {
            writeTeams(row, prev: prev, next: next)
        } else {
            teamsPending = TeamsPending(row: row, next: next, asks: asks)
        }
    }

    /// One confirm accepted: the next one asks (after this card's exit), the
    /// last one writes. A cancel (the binding cleared) writes nothing.
    private func answerTeams(_ pending: TeamsPending, device: SteerDevice) {
        let rest = Array(pending.asks.dropFirst())
        guard rest.isEmpty else {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(250))
                teamsPending = TeamsPending(row: pending.row, next: pending.next, asks: rest)
            }
            return
        }
        writeTeams(pending.row, prev: teamSet(pending.row, device), next: pending.next)
    }

    /// The fixture's WRITES: `ci` = one `ci.setRunnerTeams` (the whole set);
    /// `sessions` / `assistants` = one write per changed team, removals first.
    private func writeTeams(_ row: DeviceSharing.RowId, prev: [String], next: [String]) {
        let added = next.filter { !prev.contains($0) }
        let removed = prev.filter { !next.contains($0) }
        savingTeams = true
        Task {
            do {
                switch row {
                case .ci:
                    try await deps.ciApi.setRunnerTeams(accountId: accountId, deviceId: deviceId, teamIds: next)
                case .sessions:
                    for teamId in removed + added {
                        try await deps.devicesApi.setShared(
                            accountId: accountId, deviceId: deviceId, teamId: teamId, shared: added.contains(teamId)
                        )
                    }
                case .assistants:
                    for teamId in removed + added {
                        try await deps.devicesApi.setAssistantTeam(
                            accountId: accountId, deviceId: deviceId, teamId: teamId, allowed: added.contains(teamId)
                        )
                    }
                }
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "update", thing: "the device's teams"), description: error.userFacingMessage)
            }
            savingTeams = false
        }
    }

    /// #EXP-2231 (device-sandbox.json): THE Sandbox group off the live row;
    /// on is one press, off confirms first.
    private func sandboxSection(_ device: SteerDevice) -> some View {
        Section {
            DeviceSandboxRows(
                checked: device.sandbox,
                owner: device.isMine,
                badge: device.sandboxBadge,
                hosts: device.sandboxHosts,
                busy: savingSandbox,
                onToggle: { next in
                    if next { saveSandbox(true) } else { confirmingSandboxOff = true }
                },
                onHosts: { saveSandboxHosts($0) }
            )
        }
        .listRowBackground(glassFormRowFill)
    }

    private func saveSandbox(_ sandbox: Bool) {
        savingSandbox = true
        Task {
            do {
                try await deps.devicesApi.setSandbox(accountId: accountId, deviceId: deviceId, sandbox: sandbox)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "update", thing: "the sandbox"), description: error.userFacingMessage)
            }
            savingSandbox = false
        }
    }

    private func saveSandboxHosts(_ hosts: [String]) {
        Task {
            do {
                try await deps.devicesApi.setSandboxHosts(accountId: accountId, deviceId: deviceId, hosts: hosts)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the allowed hosts"), description: error.userFacingMessage)
            }
        }
    }

    // MARK: - Readiness (EXP-1196/1218/1219)

    /// THE readiness block for this device. The Computer use group's switch
    /// row IS the device-level toggle: it shows the draft (the report only
    /// catches up on the next heartbeat) and saves through the debounced
    /// launch-defaults path. No header, no footer: the bands label it.
    private func readinessSection(_ device: SteerDevice, doctor: DeviceDoctor) -> some View {
        Section {
            DeviceReadinessView(
                groups: DeviceReadiness.groups(
                    doctor, remote: true, computerUseOn: computerUse
                ),
                computerUse: Binding(
                    get: { computerUse },
                    set: { newValue in
                        computerUse = newValue
                        defaultsPending = true
                        scheduleDefaultsAutosave()
                    }
                ),
                computerUseModel: computerUseModelBinding,
                workScreen: computerUseDisplayBinding,
                workScreenOptions: WorkScreen.options(
                    displays: doctor.displays, stored: computerUseDisplayId,
                    spaceOffered: WorkScreen.spaceOffered(doctor)
                ),
                busyActions: updatingAgents,
                onAction: { row in runReadinessAction(row, device: device) }
            )
            .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
        }
        .listRowBackground(Color.clear)
    }

    /// EXP-1236: the Computer use model draft's binding — a pick saves
    /// through the same debounced launch-defaults path as the switch.
    private var computerUseModelBinding: Binding<String> {
        Binding(
            get: { computerUseModel },
            set: { newValue in
                computerUseModel = newValue
                defaultsPending = true
                scheduleDefaultsAutosave()
            }
        )
    }

    // MARK: - genUI (#EXP-2524)

    /// The fixture's view over the drafts: a phone is never the device.
    private func genuiView(_ device: SteerDevice) -> GenuiModel.View {
        GenuiModel.view(GenuiModel.Context(
            settings: GenuiModel.Settings(genuiModel: genuiModel, genuiFallback: genuiFallback),
            models: owned(device).models,
            claudeSignedIn: GenuiModel.claudeSignedIn(device.agentAccounts),
            local: false,
            owner: device.isMine,
            online: device.isOnline,
            capable: (device.caps ?? []).contains(GenuiModel.cap),
            device: deviceName(device),
            peers: owned(device).peers
        ))
    }

    /// A genUI pick saves through the same debounced launch-defaults path.
    private func genuiBinding(_ draft: Binding<String>) -> Binding<String> {
        Binding(
            get: { draft.wrappedValue },
            set: { newValue in
                draft.wrappedValue = newValue
                defaultsPending = true
                scheduleDefaultsAutosave()
            }
        )
    }

    /// NEW-59: the Work screen draft's binding, saved the same way.
    private var computerUseDisplayBinding: Binding<String?> {
        Binding(
            get: { computerUseDisplayId },
            set: { newValue in
                computerUseDisplayId = newValue
                defaultsPending = true
                scheduleDefaultsAutosave()
            }
        )
    }

    /// An older build sends no doctor (fixture rule): no block, but the bare
    /// Computer use switch row stays reachable. Label + switch, no footer;
    /// EXP-1236: the model picker row under it while the switch is on.
    private var computerUseSection: some View {
        Section {
            GlassToggleRow(
                "Computer use",
                isOn: Binding(
                    get: { computerUse },
                    set: { newValue in
                        computerUse = newValue
                        defaultsPending = true
                        scheduleDefaultsAutosave()
                    }
                )
            )
            .accessibilityIdentifier("device-computer-use")
            if computerUse {
                ModelPickerRow("Computer use model", selection: computerUseModelBinding)
                .accessibilityIdentifier("device-computer-use-model")
                // NEW-59: no doctor = no reported displays: Auto (+ a stored
                // one as Not connected).
                WorkScreenPickerRow(
                    selection: computerUseDisplayBinding,
                    options: WorkScreen.options(displays: nil, stored: computerUseDisplayId)
                )
            }
        }
        .listRowBackground(glassFormRowFill)
    }

    /// A phone only ever sees the REMOTE actions (`DeviceReadiness` drops the
    /// rest): Update = `agent_update {agent}`, Sign in = the remote
    /// `agent_login` flow.
    private func runReadinessAction(_ row: DeviceReadiness.Row, device: SteerDevice) {
        switch row.action {
        case "update":
            requestAgentUpdate(row.key)
        case "sign_in":
            loginTarget = AgentLoginTarget(
                deviceId: device.deviceId,
                deviceLabel: deviceName(device),
                agent: row.key
            )
        default:
            break
        }
    }

    private func requestAgentUpdate(_ agent: String) {
        guard !updatingAgents.contains(agent) else { return }
        updatingAgents.insert(agent)
        let api = deps.devicesApi
        let account = accountId
        let id = deviceId
        Task {
            do {
                try await api.requestAgentUpdate(accountId: account, deviceId: id, agent: agent)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "update", thing: "the agent"), description: error.userFacingMessage)
            }
            updatingAgents.remove(agent)
        }
    }

    // MARK: - Agent defaults

    /// EXP-694: the agent block is the SHARED `LaunchOptionsSection` — the
    /// sheet used to hand-roll the same tabs/model/effort/toggle rows, which is
    /// how it drifted (bare tabs bleeding to the screen edge, no brand marks).
    /// EXP-1158: no account card above it — a start runs on the login last
    /// used on the machine, which is no setting.
    @ViewBuilder
    private func defaultsSection(_ device: SteerDevice) -> some View {
        let agents = device.editableAgentIds
        LaunchOptionsSection(
            variant: .device,
            devices: [],
            deviceId: .constant(deviceId),
            noDeviceNote: "",
            // Which agent's options are on screen — a view choice, never an
            // edit, so it deliberately bypasses the autosave.
            availableAgents: agents,
            agent: selectedAgent,
            onAgentChange: { selectedAgent = $0 },
            model: draftBinding(\.model),
            effort: draftBinding(\.effort),
            autoRotateAccounts: autoRotateBinding,
            // #EXP-2466: a pickable cloud device (a send wakes it) counts as online.
            footerNote: viewModel.presence(device).pickable ? nil : "Applies when the device comes online."
        )
    }

    /// EXP-1005: absent on the row = ON (web `draftSeed`); a flip stores
    /// the explicit value.
    private var autoRotateBinding: Binding<Bool> {
        let optional = draftBinding(\.autoRotateAccounts)
        return Binding(
            get: { optional.wrappedValue ?? true },
            set: { optional.wrappedValue = $0 }
        )
    }

    private func draftBinding<Value>(_ keyPath: WritableKeyPath<AgentDraft, Value>) -> Binding<Value> {
        Binding(
            get: {
                (drafts[selectedAgent] ?? Self.draft(from: nil, agent: selectedAgent))[keyPath: keyPath]
            },
            set: { newValue in
                var draft = drafts[selectedAgent] ?? Self.draft(from: nil, agent: selectedAgent)
                draft[keyPath: keyPath] = newValue
                drafts[selectedAgent] = draft
                defaultsPending = true
                scheduleDefaultsAutosave()
            }
        )
    }

    private func scheduleDefaultsAutosave() {
        defaultsSaveTask?.cancel()
        defaultsSaveTask = Task {
            try? await Task.sleep(for: Self.autosaveDelay)
            guard !Task.isCancelled else { return }
            saveDefaultsNow()
        }
    }

    /// Whole-object replace: every drafted agent rides, every model explicit
    /// and the effort sentinel resolved to the wire's blank "CLI default". The server clamps
    /// vocabulary field-wise, so version skew degrades a field, never the save.
    private func saveDefaultsNow() {
        defaultsSaveTask?.cancel()
        defaultsSaveTask = nil
        guard liveDevice != nil else {
            defaultsPending = false
            return
        }
        var agents: [String: AgentLaunchDefaultsInput] = [:]
        for (agent, draft) in drafts {
            agents[agent] = AgentLaunchDefaultsInput(
                model: draft.model,
                effort: draft.effort == LaunchVocabulary.cliDefault ? "" : draft.effort,
                // EXP-1082 §6: echoed verbatim until edited (see the draft).
                autoRotateAccounts: draft.autoRotateAccounts
            )
        }
        // Built synchronously: the payload is what the drafts say NOW, and a
        // later edit re-arms the debounce on its own.
        // EXP-1158: no `defaultAgent` — the device owns the last used agent
        // and the server carries it forward over this save.
        // EXP-1196: the device-level switch rides as an explicit boolean;
        // EXP-1236: its model alias beside it (always a contract value here).
        let payload = DeviceLaunchDefaultsInput(
            agents: agents,
            computerUse: computerUse,
            computerUseModel: computerUseModel,
            // NEW-59: explicit, Auto = null (clears the stored display).
            computerUseDisplayId: .init(computerUseDisplayId),
            // #EXP-2524: an omitted key clears: Off = no model key, the
            // fallback always (so the pick survives Off).
            genuiModel: genuiModel == GenuiModel.off ? nil : genuiModel,
            genuiFallback: genuiFallback
        )
        defaultsPending = false
        savingDefaults = true
        let api = deps.devicesApi
        let account = accountId
        let id = deviceId
        // INDEPENDENT of the debounce task (see `saveNameNow`).
        Task {
            do {
                try await api.setLaunchDefaults(
                    accountId: account, deviceId: id, launchDefaults: payload
                )
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the launch defaults"), description: error.userFacingMessage)
                defaultsPending = true
            }
            savingDefaults = false
        }
    }

    /// Closing the sheet commits whatever the debounce still owes. Idempotent:
    /// the in-flight flags make a second call (Done → onDisappear) a no-op.
    private func flushAll() {
        nameSaveTask?.cancel()
        nameSaveTask = nil
        defaultsSaveTask?.cancel()
        defaultsSaveTask = nil
        guard liveDevice != nil else {
            namePending = false
            defaultsPending = false
            return
        }
        if namePending, !savingName { saveNameNow() }
        if defaultsPending, !savingDefaults { saveDefaultsNow() }
    }

    // MARK: - Update (server devices only)

    /// EXP-909: the update control the device ROW used to carry, in the sheet
    /// the gear opens. Self-update is a daemon-server affordance only — the
    /// desktop app updates itself — and EXP-420 gates the button on a newer
    /// CLI build actually being advertised, so an up-to-date or offline server
    /// shows its version and nothing else.
    private func updateSection(_ device: SteerDevice) -> some View {
        let latest = latestVersions?.cli
        let outdated = device.updateAvailable(latest: latest)
        return Section {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(device.version.map { "v\($0)" } ?? "Version unknown")
                        .font(.expSubheadline)
                        .foregroundStyle(.ink(TextOpacity.primary))
                    if outdated, let latest {
                        Text("Update available: v\(latest)")
                            .font(.expCaption)
                            .foregroundStyle(DesignTokens.Semantic.yellow)
                    }
                }
                Spacer(minLength: 8)
                updateControl(device, outdated: outdated)
            }
        } header: {
            GlassSectionHeader("Update")
        } footer: {
            if isUpdateQueued(device) {
                // EXP-411/FEED-36: parked behind the machine's live coding
                // sessions — the daemon applies it once they close.
                Text("Live sessions are holding the update. The device applies it once they end.")
            }
        }
        .listRowBackground(glassFormRowFill)
    }

    @ViewBuilder
    private func updateControl(_ device: SteerDevice, outdated: Bool) -> some View {
        if isUpdateQueued(device) {
            GlassPill("Queued", icon: AppIcons.uiUpdate, enabled: false)
        } else if isUpdating(device) {
            HStack(spacing: 6) {
                InlineSpinner(size: InlineSpinner.compact, color: InlineSpinner.systemColor)
                Text("Updating…")
                    .font(.expCaption)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
        } else if device.isOnline, outdated {
            GlassPill("Update", icon: AppIcons.uiUpdate, mode: .action {
                requestUpdate()
            })
        }
    }

    /// The pending flag rides the server row until the daemon re-registers
    /// (which clears it server-side); the local flag covers the gap until sync
    /// delivers it.
    private func isUpdating(_ device: SteerDevice) -> Bool {
        device.updateRequested == true || updateRequested
    }

    /// EXP-411: the pending update is parked behind live coding sessions.
    private func isUpdateQueued(_ device: SteerDevice) -> Bool {
        device.updateRequested == true && device.updateBlocked == true
    }

    /// Ask the daemon to self-update. EXP-481: the outcome lands via sync (the
    /// devices shape), so this only has to report a failure.
    private func requestUpdate() {
        updateRequested = true
        Task {
            do {
                try await deps.devicesApi.requestUpdate(
                    accountId: accountId, deviceId: deviceId
                )
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "update", thing: "the device"), description: error.userFacingMessage)
            }
            updateRequested = false
        }
    }

    // MARK: - Remove

    /// EXP-909: the row menu's last entry, now the sheet's last section. The
    /// sheet closes itself once the row is gone (`liveDevice` → nil).
    /// #EXP-2519 (devices-list.json `dangerZone`): the app's ONE Danger zone
    /// (team General's Delete team): the danger band over ONE row, the muted
    /// sentence + THE small `DestructiveButton` trailing.
    private func removeSection(_ device: SteerDevice) -> some View {
        Section {
            HStack(spacing: 12) {
                Text(DevicesList.DangerZone.text)
                    .font(.expSubheadline)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
                    .frame(maxWidth: .infinity, alignment: .leading)
                DestructiveButton(DevicesList.DangerZone.button) {
                    confirmingRemove = true
                }
                .accessibilityIdentifier("device-remove")
            }
        } header: {
            GlassSectionBand(DevicesList.DangerZone.band, danger: true)
                .listRowInsets(EdgeInsets())
        }
        .listRowBackground(glassFormRowFill)
    }

    private func removeDevice() {
        confirmingRemove = false
        let api = deps.devicesApi
        let account = accountId
        let id = deviceId
        // INDEPENDENT of the sheet: the row vanishing closes it, and the
        // request must not die with the view (see `saveNameNow`).
        Task {
            do {
                try await api.remove(accountId: account, deviceId: id)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "remove", thing: "the device"), description: error.userFacingMessage)
            }
        }
    }
}
