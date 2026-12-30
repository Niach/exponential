import ExpCore
import ExpUI
import ExponentialUI
import GRDB
import SwiftUI

/// #EXP-2329 (design-system-pages.json THE EDITOR, view `design-system-editor`,
/// testId `testIds.editor`), the app editor's layout on a phone: THE chat
/// header (Back · the name + the `copy.draft` pill while the saved row has a
/// draft · `copy.save` while DIRTY (THE one default button) · `copy.publish`
/// (outline) while clean with a draft · the `…` = `detailMenu` without
/// publish), then ONE Segmented of `tabs.phone` (opening on
/// `DesignSystems.editorTab`) over one pane:
///
/// * Chat = THE in-place session view of my EDITOR CHAT
///   (`designSystems.editorSession`) with its composer; none yet = the
///   chat-size EmptyState `copy.chatEmpty` over THE floating composer whose
///   first send is `sessions.send {designSystemId, deviceId, …}` (sealed as a
///   new tree), on my default online device (none = `copy.noDevice`).
/// * Preview = the mode Segmented, then the specimens of the EDITED document.
/// * Tokens = THE TOKEN EDITOR (`tokenGroups`).
/// * Details = name, description, guidance, then Extensions and Sources (a
///   linked source's Unlink).
///
/// SAVE = `designSystems.update` (a conflict keeps the edits, toast); a save
/// never publishes. While clean the editor follows the synced draft (the
/// agent's edits show live); while dirty it keeps the edits.
struct DesignSystemEditorScreen: View {
    let teamId: String
    let designSystemId: String
    var requestedTab: String? = nil

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.pushRoute) private var pushRoute
    @State private var model = DesignSystemEditorModel()
    @State private var tab: DesignSystems.EditorTab = .chat
    @State private var tabApplied = false
    @State private var mode = DesignSystems.defaultMode
    @State private var colorMode = DesignSystems.defaultMode
    @State private var saving = false
    @State private var publishing = false
    @State private var menuOpen = false
    @State private var pendingPick: String?
    @State private var deleteOpen = false
    @State private var deleting = false
    @State private var firstDraft: AppFirstMessageDraft?

    var body: some View {
        ZStack {
            AppBackground()
            if let system = model.system, let edited = model.edited {
                pane(system, edited)
            } else if model.missing {
                EmptyState(title: "Design system not found", icon: AppIcons.settingsDesignSystems, size: .list)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                SkeletonRows()
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .workHeaderBand {
            ChatHeader {
                title
                    .frame(maxWidth: .infinity, alignment: .leading)
            } trailing: {
                trailing
            }
            GenUITabsBar(
                surfaceId: DesignSystems.TestIds.tabs,
                options: DesignSystems.phoneTabs,
                selection: tab,
                fill: true,
                label: { DesignSystems.Copy.tabs[$0] ?? $0.rawValue },
                identifier: { "design-system-tab-\($0.rawValue)" },
                onSelect: { next in
                    UIApplication.endEditing()
                    tab = next
                }
            )
            .padding(.horizontal, 16)
            .padding(.bottom, 8)
            .accessibilityIdentifier(DesignSystems.TestIds.tabs)
        }
        .toolbar(.hidden, for: .navigationBar)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DesignSystems.TestIds.editor)
        .onAppear {
            if !tabApplied {
                tabApplied = true
                tab = DesignSystems.editorTab(phone: true, requested: requestedTab)
            }
            model.bind(accountId: accountId, designSystemId: designSystemId, teamId: teamId, userId: deps.auth.userId(forAccountId: accountId), deps: deps)
        }
        .onDisappear { model.stop() }
        .task(id: designSystemId) {
            if firstDraft?.designSystemId != designSystemId {
                let draft = AppFirstMessageDraft(
                    appId: "", designSystemId: designSystemId, teamId: teamId, accountId: accountId,
                    sessionsApi: deps.sessionsApi, attachmentsApi: deps.attachmentsApi
                )
                draft.onSent = { [model] result in model.adoptSession(result.sessionId) }
                draft.picks = { [model] in model.sendPicks }
                firstDraft = draft
            }
        }
        .background {
            Color.clear
                .sheet(isPresented: $menuOpen, onDismiss: runPendingPick) {
                    DesignSystemMenuSheet(
                        title: model.system?.name,
                        items: DesignSystemMenuSheet.detailItems(
                            DesignSystems.detailMenu(hasDraft: model.system?.hasDraft ?? false, isDefault: model.isDefault, editor: true)
                        )
                    ) { picked in
                        pendingPick = picked
                        menuOpen = false
                    }
                }
        }
        .background {
            DesignSystemDeleteAlert(isPresented: $deleteOpen, name: model.system?.name ?? "", deleting: deleting) {
                deleteSystem()
            }
        }
    }

    // MARK: Header

    private var title: some View {
        HStack(spacing: 8) {
            Text(model.system?.name ?? DesignSystems.Copy.title)
                .font(.expHeadline)
                .foregroundStyle(.white)
                .lineLimit(1)
            if model.system?.hasDraft == true {
                GlassPill(DesignSystems.Copy.draft).fixedSize()
            }
        }
    }

    @ViewBuilder
    private var trailing: some View {
        HStack(spacing: 8) {
            if model.dirty {
                GlassPill(DesignSystems.Copy.save, size: .md, mode: .action { save() }, primary: true, enabled: !saving)
                    .fixedSize()
                    .accessibilityIdentifier(DesignSystems.TestIds.save)
            } else if model.system?.hasDraft == true {
                GlassPill(DesignSystems.Copy.publish, size: .md, mode: .action { publish() }, enabled: !publishing)
                    .fixedSize()
                    .accessibilityIdentifier(DesignSystems.TestIds.publish)
            }
            if model.system != nil {
                HeaderCircleButton(icon: AppIcons.uiMore, label: "More", identifier: "design-system-more") {
                    UIApplication.endEditing()
                    menuOpen = true
                }
            }
        }
    }

    // MARK: Panes

    @ViewBuilder
    private func pane(_ system: DesignSystemEntity, _ edited: CardJSON) -> some View {
        ZStack {
            // The chat stays mounted under every other tab (its draft and
            // scroll survive a tab switch).
            chat(system)
                .opacity(tab == .chat ? 1 : 0)
                .allowsHitTesting(tab == .chat)
                .accessibilityHidden(tab != .chat)
            switch tab {
            case .chat: EmptyView()
            case .preview: preview(system, edited)
            case .tokens: tokens(system, edited)
            case .details: details(system, edited)
            }
        }
    }

    @ViewBuilder
    private func chat(_ system: DesignSystemEntity) -> some View {
        if let session = model.session {
            AgentSessionView(accountId: accountId, session: session, embedded: true)
                .id(session.id)
        } else {
            EmptyState(title: DesignSystems.Copy.chatEmpty, icon: AppIcons.settingsDesignSystems, size: .list)
                .padding(.horizontal, 24)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
                .onTapGesture { UIApplication.endEditing() }
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    AppFirstMessageComposer(
                        draft: firstDraft,
                        deviceId: model.deviceId,
                        deviceMenu: model.deviceMenu,
                        picks: model.picks,
                        teamId: teamId,
                        noDevice: DesignSystems.Copy.noDevice,
                        composerPlaceholder: DesignSystems.Copy.chatEmpty
                    )
                }
        }
    }

    private func scrolling<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                content()
            }
            .padding(16)
        }
        .scrollDismissesKeyboard(.interactively)
    }

    private func preview(_ system: DesignSystemEntity, _ edited: CardJSON) -> some View {
        scrolling {
            HStack {
                Spacer(minLength: 0)
                DesignSystemModeControl(mode: $mode)
            }
            DesignSystemSpecimenSections(
                systemId: system.id,
                document: edited,
                theme: DesignSystems.stampTheme(document: edited, systemId: system.id, name: model.name, version: .draft),
                mode: mode
            )
        }
    }

    private func tokens(_ system: DesignSystemEntity, _ edited: CardJSON) -> some View {
        scrolling {
            DesignSystemTokenEditor(
                document: edited,
                colorMode: $colorMode,
                onSet: { path, value in model.setField(path: path, mode: colorMode, value: value) }
            )
        }
    }

    private func details(_ system: DesignSystemEntity, _ edited: CardJSON) -> some View {
        scrolling {
            VStack(alignment: .leading, spacing: 8) {
                fieldLabel(DesignSystems.Copy.details["name"] ?? "")
                GlassTextField(DesignSystems.Copy.untitled, text: $model.name, accessibilityIdentifier: "design-system-name")
                    .font(.expSubheadline)
                fieldLabel(DesignSystems.Copy.details["description"] ?? "")
                GlassTextField("", text: $model.description, lines: 2...6, accessibilityIdentifier: "design-system-description")
                    .font(.expSubheadline)
                fieldLabel(DesignSystems.Copy.details["guidance"] ?? "")
                GlassTextField(
                    "",
                    text: Binding(get: { DesignSystems.guidance(edited) }, set: { model.setGuidance($0) }),
                    lines: 4...14,
                    accessibilityIdentifier: "design-system-guidance"
                )
                .font(.expSubheadline)
            }
            DesignSystemDocumentSections(document: edited) { ref in model.unlink(ref) }
        }
    }

    private func fieldLabel(_ text: String) -> some View {
        Text(text)
            .font(.expCaption.weight(.medium))
            .foregroundStyle(.white.opacity(TextOpacity.secondary))
            .padding(.horizontal, 4)
            .padding(.top, 4)
    }

    // MARK: Writes

    private func save() {
        guard let system = model.system, let edited = model.edited else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                try await deps.designSystemsApi.update(
                    accountId: accountId, id: system.id, expectedRevision: system.revision,
                    document: edited,
                    name: model.name != system.name ? model.name : nil,
                    description: model.description != system.description ? model.description : nil,
                    unlink: model.unlinked
                )
                model.saved(edited)
                toaster.success(DesignSystems.Copy.savedToast)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the design system"), description: error.userFacingMessage)
            }
        }
    }

    private func publish() {
        guard let system = model.system else { return }
        publishing = true
        Task {
            defer { publishing = false }
            do {
                let n = try await deps.designSystemsApi.publish(accountId: accountId, id: system.id, expectedRevision: system.revision)
                toaster.success(DesignSystems.Copy.publishedToast(n))
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "publish", thing: "the design system"), description: error.userFacingMessage)
            }
        }
    }

    private func runPendingPick() {
        guard let pick = pendingPick.flatMap(DesignSystems.MenuItem.init(rawValue:)), let system = model.system else { return }
        pendingPick = nil
        DesignSystemActions(deps: deps, accountId: accountId, toaster: toaster).run(
            pick, system: system, teamId: teamId, onDelete: { deleteOpen = true }
        )
    }

    private func deleteSystem() {
        deleting = true
        Task {
            defer { deleting = false }
            do {
                try await deps.designSystemsApi.delete(accountId: accountId, id: designSystemId)
                pushRoute(.designSystems(accountId: accountId, teamId: teamId))
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "delete", thing: "the design system"), description: error.userFacingMessage)
            }
        }
    }
}

// MARK: - The token editor

/// THE TOKEN EDITOR: one Group per `tokenGroups` entry (`copy.tokenGroups`),
/// a row per field labelled `label`; a field's value = the document's, else
/// the BASE theme's (the `extends` built-in, colours by name and mode);
/// `select` = THE picker, `color` = a round swatch + a mono hex Input
/// (`normalizeHex`, inline `copy.colorInvalid`), `number` = THE numeric
/// Input with its unit suffix. A row whose
/// path the document sets has the ghost `copy.reset`.
struct DesignSystemTokenEditor: View {
    let document: CardJSON
    @Binding var colorMode: DesignSystems.Mode
    let onSet: (String, CardJSON?) -> Void

    private var base: ThemeHandle? {
        let extends = DesignSystems.fieldValue(document, path: "theme.extends", mode: .dark)?.stringValue ?? DesignSystems.defaultTheme
        return ThemeHandle.builtin(extends) ?? ThemeHandle.builtin(DesignSystems.defaultTheme)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            ForEach(DesignSystems.tokenGroups) { group in
                VStack(alignment: .leading, spacing: 0) {
                    GlassSectionBand(DesignSystems.Copy.tokenGroups[group.id] ?? group.id) {
                        if group.modeSwitch { DesignSystemModeControl(mode: $colorMode) }
                    }
                    VStack(spacing: 0) {
                        ForEach(group.fields, id: \.path) { field in
                            DesignSystemTokenRow(
                                field: field,
                                value: DesignSystems.fieldValue(document, path: field.path, mode: colorMode),
                                baseValue: baseValue(field),
                                onSet: { onSet(field.path, $0) }
                            )
                            .id("\(field.path)|\(colorMode.rawValue)")
                        }
                    }
                    .glassSection()
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("design-system-tokens-\(group.id)")
            }
        }
    }

    /// The base theme's value of a field (nil = none known).
    private func baseValue(_ field: DesignSystems.TokenField) -> CardJSON? {
        guard let base else { return nil }
        let parts = field.path.split(separator: ".").map(String.init)
        let mode: Mode = colorMode == .light ? .light : .dark
        switch field.kind {
        case .color:
            return base.colorHex(parts.last ?? "", mode: mode).map { .string(String($0.prefix(7)).lowercased()) }
        case .select:
            switch field.path {
            case "theme.extends": return .string(base.id)
            case "density": return .string("default")
            case "icons.style": return .string("outline")
            case "theme.tokens.type.family.sans": return base.sansFamily.map(CardJSON.string)
            case "theme.tokens.type.family.mono": return base.monoFamily.map(CardJSON.string)
            default: return nil
            }
        case .number:
            let name = parts.last ?? ""
            switch parts.dropLast().last {
            case "radius": return .number(Double(base.radius(name)))
            case "spacing": return .number(Double(base.spacing(name)))
            case "motion": return base.motion(name).map(CardJSON.number)
            case "weight": return base.fontWeight(name).map { .number(Double($0)) }
            case "size": return base.scale(name).map(CardJSON.number)
            case "icons": return name == "stroke" ? .number(2) : nil
            default: return nil
            }
        }
    }
}

/// One token row: the label, the control, the ghost Reset while set.
private struct DesignSystemTokenRow: View {
    let field: DesignSystems.TokenField
    let value: CardJSON?
    let baseValue: CardJSON?
    let onSet: (CardJSON?) -> Void

    @State private var text = ""
    @State private var invalid = false
    @FocusState private var focused: Bool

    private var shown: CardJSON? { value ?? baseValue }

    private var shownText: String {
        switch shown {
        case let .string(s)?: s
        case let .number(n)?: n == n.rounded() ? String(Int(n)) : String(n)
        default: ""
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 10) {
                Text(field.label)
                    .font(.expSubheadline)
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 8)
                control
                if value != nil, field.resettable {
                    GlassPill(DesignSystems.Copy.reset, mode: .action { onSet(nil) }).fixedSize()
                }
            }
            if invalid {
                Text(DesignSystems.Copy.colorInvalid)
                    .font(.expCaption)
                    .foregroundStyle(DesignTokens.Semantic.red)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .flatRow()
        .onAppear { text = shownText }
        .onChange(of: shownText) { _, next in if !focused { text = next } }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("design-system-token-\(field.path)")
    }

    @ViewBuilder
    private var control: some View {
        switch field.kind {
        case .select:
            let options = DesignSystems.fieldOptions(field)
            GlassPicker(
                items: options.map { PickerItem(value: $0, label: $0) },
                mode: .single,
                value: Set([shownText]),
                onChange: { picked in if let next = picked.first { onSet(.string(next)) } },
                title: field.label
            ) {
                GlassPill(shownText, size: .sm) {
                    EmptyView()
                } trailing: {
                    AppIcon(AppIcons.uiChevronDown, size: GlassPillSize.sm.glyphSize)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
            }
        case .color:
            Circle()
                .fill(Color(hex: shownText) ?? .clear)
                .frame(width: 20, height: 20)
                .overlay(Circle().strokeBorder(GlassTokens.strokeCard))
            GlassTextField("#000000", text: $text, horizontalPadding: 8, verticalPadding: 6)
                .font(.expMono(.footnote))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .frame(width: 104)
                .focused($focused)
                .onSubmit { commitHex() }
                .onChange(of: focused) { _, now in if !now { commitHex() } }
        case .number:
            HStack(spacing: 4) {
                GlassTextField("", text: $text, horizontalPadding: 8, verticalPadding: 6)
                    .font(.expMono(.footnote))
                    .keyboardType(.decimalPad)
                    .multilineTextAlignment(.trailing)
                    .frame(width: 72)
                    .focused($focused)
                    .onSubmit { commitNumber() }
                    .onChange(of: focused) { _, now in if !now { commitNumber() } }
                if let unit = field.unit {
                    Text(unit)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
            }
        }
    }

    private func commitHex() {
        guard text != shownText else { invalid = false; return }
        if let hex = DesignSystems.normalizeHex(text) {
            invalid = false
            text = hex
            onSet(.string(hex))
        } else {
            invalid = true
        }
    }

    private func commitNumber() {
        guard text != shownText, let number = Double(text.replacingOccurrences(of: ",", with: ".")) else {
            text = shownText
            return
        }
        onSet(.number(number))
    }
}

// MARK: - The model

/// The editor's state: the synced row, the EDITED document (+ name,
/// description, the refs to unlink), my editor chat and the device a first
/// send runs on (my default online one).
@MainActor
@Observable
final class DesignSystemEditorModel {
    private(set) var system: DesignSystemEntity?
    private(set) var isDefault = false
    private(set) var missing = false
    /// The document being edited (nil = loading).
    private(set) var edited: CardJSON?
    /// What `edited` is dirty against.
    private(set) var baseline: CardJSON?
    var name = ""
    var description = ""
    private(set) var unlinked: [String] = []
    private(set) var session: SessionEntity?
    private(set) var sessionId: String?
    private(set) var deviceId: String?
    private(set) var deviceRows: [DevicePickerDevice] = []

    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var sessionTask: Task<Void, Never>?
    @ObservationIgnored private var bound = ""
    @ObservationIgnored private var accountId = ""
    @ObservationIgnored private var userId = ""
    @ObservationIgnored private var teamId = ""
    @ObservationIgnored private weak var deps: AppDependencies?
    @ObservationIgnored private var composedDevices: [SteerDevice] = []
    @ObservationIgnored private var launchState: LaunchOptionsState?
    @ObservationIgnored private var lastDevices: (rows: [DeviceEntity], owners: [UserEntity]) = ([], [])
    /// #EXP-2466: the cloud devices' states (`CloudDeviceRows.presence`).
    @ObservationIgnored private var cloudStates: [String: CloudDeviceRows.State] = [:]

    var dirty: Bool {
        guard let system, let edited else { return false }
        return edited != baseline || name != system.name || description != system.description || !unlinked.isEmpty
    }

    var launch: LaunchOptionsState {
        if let launchState { return launchState }
        let made = LaunchOptionsState()
        launchState = made
        return made
    }

    var sendPicks: (cli: String?, account: String?, model: String?) {
        (launch.agent, AccountOptions.wireAccount(launch.account), launch.wireModel)
    }

    var deviceMenu: SessionComposerFooter.DeviceMenu {
        SessionComposerFooter.DeviceMenu(
            devices: deviceRows,
            current: deviceId,
            onPick: { [weak self] picked in self?.pickDevice(picked) }
        )
    }

    var picks: ChatEditorPicks {
        let device = composedDevices.first { $0.deviceId == deviceId }
        let launch = launch
        let options = launch.accountOptions(on: device)
        return ChatEditorPicks(
            account: SessionComposerFooter.AccountMenu(
                options: options,
                current: launch.selectedAccount(in: options),
                disabledKeys: [],
                onPick: { key in
                    guard let option = options.first(where: { $0.key == key }) else { return }
                    launch.selectAccount(option, device: device)
                }
            ),
            agent: launch.agent,
            model: launch.model,
            onPickModel: { launch.model = $0 },
            liveAccount: nil
        )
    }

    func bind(accountId: String, designSystemId: String, teamId: String, userId: String?, deps: AppDependencies) {
        guard bound != designSystemId || task == nil else { return }
        stop()
        bound = designSystemId
        self.accountId = accountId
        self.teamId = teamId
        self.userId = userId ?? ""
        self.deps = deps
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            let devices = DeviceEntity.listed(try DeviceEntity.fetchAll(db))
            let owners = Set(devices.map(\.userId))
            return (
                try DesignSystemQueries.system(db, id: designSystemId),
                try DesignSystemQueries.teamDefaultId(db, teamId: teamId) == designSystemId,
                devices,
                try UserEntity.filter(owners.contains(Column("id"))).fetchAll(db),
                try CloudDeviceRows.fetchStates(db)
            )
        }
        Task { [weak self] in await self?.loadEditorSession() }
        task = Task { [weak self] in
            do {
                for try await (row, isDefault, devices, ownerRows, cloudStates) in observation.values(in: pool) {
                    guard let self else { return }
                    self.lastDevices = (devices, ownerRows)
                    self.cloudStates = cloudStates
                    self.settleDevice()
                    self.isDefault = isDefault
                    if let row {
                        await self.take(row)
                    } else if self.system != nil {
                        self.system = nil
                        self.missing = true
                    }
                }
            } catch {}
        }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard let self, self.system == nil, self.bound == designSystemId else { return }
            self.missing = true
        }
    }

    func stop() {
        task?.cancel()
        task = nil
        sessionTask?.cancel()
        sessionTask = nil
    }

    /// A synced row: the first one (or any while clean) sets the edits.
    private func take(_ row: DesignSystemEntity) async {
        let first = system == nil
        let wasDirty = dirty
        system = row
        missing = false
        if first || !wasDirty {
            name = row.name
            description = row.description
            if let draft = row.draftDocument {
                baseline = draft
                edited = draft
            } else if first || edited == nil || row.publishedVersion > 0 {
                let published = await publishedDocument(row)
                baseline = published
                edited = published
            }
        }
    }

    /// No draft: the newest published version's document (the editor edits
    /// a copy of it), else the empty document.
    private func publishedDocument(_ row: DesignSystemEntity) async -> CardJSON {
        if row.publishedVersion > 0, let deps,
           let result = try? await deps.designSystemsApi.get(accountId: accountId, id: row.id, version: .number(row.publishedVersion)),
           let document = result.document {
            return document
        }
        return .object(["format": .number(1), "theme": .object(["extends": .string(DesignSystems.defaultTheme)])])
    }

    func setField(path: String, mode: DesignSystems.Mode, value: CardJSON?) {
        guard let edited else { return }
        self.edited = DesignSystems.setField(edited, path: path, mode: mode, value: value)
    }

    func setGuidance(_ text: String) {
        guard let edited else { return }
        self.edited = DesignSystems.settingGuidance(edited, text)
    }

    func unlink(_ ref: String) {
        guard let edited else { return }
        self.edited = DesignSystems.unlinking(edited, ref: ref)
        if !unlinked.contains(ref) { unlinked.append(ref) }
    }

    /// A save went through: the edits are the baseline now.
    func saved(_ document: CardJSON) {
        baseline = document
        unlinked = []
        if let system {
            self.system = DesignSystemEntity(
                id: system.id, teamId: system.teamId, name: name, description: description,
                draft: document.compactString, revision: system.revision + 1,
                publishedVersion: system.publishedVersion, createdById: system.createdById,
                updatedById: system.updatedById, createdAt: system.createdAt, updatedAt: system.updatedAt
            )
        }
    }

    // MARK: The editor chat

    private func loadEditorSession() async {
        guard let deps, let id = try? await deps.designSystemsApi.editorSession(accountId: accountId, id: bound) else { return }
        adoptSession(id)
    }

    /// My editor chat's root (from `editorSession` or the first send).
    func adoptSession(_ id: String) {
        guard sessionId != id, let deps, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        sessionId = id
        sessionTask?.cancel()
        let observation = ValueObservation.tracking { db in try SessionEntity.fetchOne(db, key: id) }
        sessionTask = Task { [weak self] in
            do {
                for try await row in observation.values(in: pool) {
                    if let row { self?.session = row }
                }
            } catch {}
        }
    }

    // MARK: The device

    private func pickDevice(_ picked: String) {
        UserDefaults.standard.set(picked, forKey: "exp.designSystems.editorDevice")
        settleDevice()
    }

    /// My online devices of the team; the remembered pick, else my default.
    private func settleDevice() {
        let devices = DeviceQueries.compose(
            rows: lastDevices.rows, users: lastDevices.owners, teamId: teamId, userId: userId, now: Date()
        )
        // #EXP-2466: a cloud device counts by `devicePresence(...).pickable`.
        let states = cloudStates
        // #EXP-2746: a phone runs only the launch composer's `local` agent.
        let candidates = devices.filter { CloudDeviceRows.presence($0, states: states).pickable && !$0.isPhone }
        let choice = Apps.editorDevice(
            rootStatus: nil,
            rootDeviceId: nil,
            candidates: candidates.map { (deviceId: $0.deviceId, isDefault: $0.isDefaultDevice) },
            remembered: UserDefaults.standard.string(forKey: "exp.designSystems.editorDevice"),
            slot: nil
        )
        deviceRows = candidates.map { device in
            let base = DevicePickerDevice(device)
            guard let badge = CloudDeviceRows.presence(device, states: states).badge else { return base }
            return DevicePickerDevice(
                id: base.id, name: base.name, icon: base.icon, description: badge.label,
                disabled: base.disabled, section: base.section, checked: base.checked, tag: base.tag
            )
        }
        deviceId = choice.deviceId
        composedDevices = devices
        launch.reconcile(device: devices.first { $0.deviceId == choice.deviceId })
    }
}
