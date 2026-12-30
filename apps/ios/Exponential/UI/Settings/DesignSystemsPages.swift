import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI

// #EXP-2329 (fixtures/design-system-pages.json): the design systems on a
// phone, pages of their own (#EXP-3001): THE LIST, THE SPECIMEN PAGE and THE
// IMPORT SHEET (the editor is `DesignSystemEditorScreen`). Every member lists,
// opens, creates, edits, publishes, sets the team default and deletes (no
// owner rule).

// MARK: - The list

/// THE LIST (view `settings-design-systems`): the header `copy.title` whose
/// `copy.new` pill opens THE Menu `newMenu` (New = `designSystems.create`
/// then its editor; the imports open THE IMPORT SHEET; a screenshot creates,
/// sends the picture with `imports.screenshotPrompt` and opens the chat),
/// then one row per system (`DesignSystems.listRows`); empty = the list-size
/// EmptyState `copy.empty`.
struct DesignSystemsListPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var systems: [DesignSystemEntity] = []
        var teamDefaultId: String?
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.toaster) private var toaster
    @State private var data: Data?
    @State private var menuOpen = false
    @State private var pendingPick: String?
    @State private var importKind: String?
    @State private var photoPicker = false
    @State private var photoItem: PhotosPickerItem?
    @State private var busy = false

    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let data {
                        let rows = DesignSystems.listRows(data.systems.map(\.listInput), teamDefaultId: data.teamDefaultId)
                        if rows.isEmpty {
                            EmptyState(title: DesignSystems.Copy.empty, icon: AppIcons.settingsDesignSystems, size: .list)
                                .frame(maxWidth: .infinity)
                        }
                        ForEach(rows) { row in
                            DesignSystemListRowView(row: row) {
                                pushRoute(.designSystem(accountId: accountId, teamId: teamId, id: row.id))
                            }
                            if row.id != rows.last?.id { GlassDivider() }
                        }
                    } else {
                        SkeletonRows(rows: 2, rowHeight: 52)
                    }
                }
                .padding(16)
            }
        }
        .pageHeader(
            DesignSystems.Copy.title, pushed: true, glyph: .icon(AppIcons.settingsDesignSystems, color: nil)
        ) {
            GlassPill(DesignSystems.Copy.new, icon: AppIcons.uiAdd, size: .md, mode: .action { menuOpen = true }, enabled: !busy)
                .fixedSize()
                .accessibilityIdentifier(DesignSystems.TestIds.new)
        } more: {}
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DesignSystems.TestIds.list)
        .task(id: "\(accountId)/\(teamId)") {
            guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            let teamId = teamId
            let observation = ValueObservation.tracking { db in
                let list = try DesignSystemQueries.list(db, teamId: teamId)
                return Data(systems: list.systems, teamDefaultId: list.teamDefaultId)
            }.removeDuplicates()
            do {
                for try await next in observation.values(in: pool) { data = next }
            } catch {}
        }
        .background {
            Color.clear
                .sheet(isPresented: $menuOpen, onDismiss: runPendingPick) {
                    DesignSystemMenuSheet(
                        title: nil,
                        items: DesignSystems.newMenu.map { id in
                            .init(id: id, label: DesignSystems.Copy.newMenu[id] ?? id, icon: DesignSystems.newMenuIcons[id] ?? "ui-add")
                        }
                    ) { picked in
                        pendingPick = picked
                        menuOpen = false
                    }
                }
        }
        .background {
            Color.clear
                .sheet(item: Binding(get: { importKind.map(ImportKind.init) }, set: { importKind = $0?.id })) { kind in
                    DesignSystemImportSheet(teamId: teamId, kind: kind.id) { id in
                        pushRoute(.designSystemEditor(accountId: accountId, teamId: teamId, id: id, tab: DesignSystems.EditorTab.details.rawValue))
                    }
                }
        }
        .photosPicker(isPresented: $photoPicker, selection: $photoItem, matching: .images)
        .onChange(of: photoItem) { _, item in
            guard let item else { return }
            photoItem = nil
            Task { await importScreenshot(item) }
        }
    }

    private struct ImportKind: Identifiable { let id: String }

    /// A New menu pick, once its sheet has dismissed.
    private func runPendingPick() {
        guard let pick = pendingPick else { return }
        pendingPick = nil
        switch pick {
        case "new": Task { await createNew() }
        case "screenshot": photoPicker = true
        default: importKind = pick
        }
    }

    private func createNew() async {
        busy = true
        defer { busy = false }
        do {
            let id = try await deps.designSystemsApi.create(accountId: accountId, teamId: teamId)
            pushRoute(.designSystemEditor(accountId: accountId, teamId: teamId, id: id, tab: nil))
        } catch {
            toaster.error(FeedbackStates.Errors.title(verb: "create", thing: "the design system"), description: error.userFacingMessage)
        }
    }

    /// IMPORTS `screenshot`: an empty draft whose source is the picture, then
    /// the editor's chat SENDS it with `imports.screenshotPrompt`.
    private func importScreenshot(_ item: PhotosPickerItem) async {
        guard let image = try? await item.loadTransferable(type: Foundation.Data.self) else {
            toaster.error(FeedbackStates.Errors.title(verb: "import", thing: "the screenshot"))
            return
        }
        busy = true
        defer { busy = false }
        let type = item.supportedContentTypes.first
        let ext = type?.preferredFilenameExtension ?? "png"
        let fileName = "screenshot.\(ext)"
        do {
            let created = try await deps.designSystemsApi.importSystem(
                accountId: accountId, DesignSystemImportInput(teamId: teamId, kind: "screenshot", fileName: fileName)
            )
            let uploaded = try await deps.attachmentsApi.uploadTeamSessionImage(
                accountId: accountId, teamId: teamId, data: image, filename: fileName,
                contentType: type?.preferredMIMEType ?? "image/png"
            )
            do {
                _ = try await deps.sessionsApi.send(
                    accountId: accountId,
                    .designSystem(
                        designSystemId: created.id, teamId: teamId, deviceId: nil,
                        text: DesignSystems.Imports.screenshotPrompt, attachmentIds: [uploaded.id]
                    )
                )
            } catch {
                toaster.error(DesignSystems.Copy.noDevice, description: error.userFacingMessage)
            }
            pushRoute(.designSystemEditor(accountId: accountId, teamId: teamId, id: created.id, tab: DesignSystems.EditorTab.chat.rawValue))
        } catch {
            toaster.error(FeedbackStates.Errors.title(verb: "import", thing: "the screenshot"), description: error.userFacingMessage)
        }
    }
}

/// One list row: the palette glyph, the name + the Default pill over the
/// one-line description, the version meta trailing.
private struct DesignSystemListRowView: View {
    let row: DesignSystems.ListRow
    let onOpen: () -> Void

    var body: some View {
        Button(action: onOpen) {
            HStack(spacing: 12) {
                AppIcon(AppIcons.settingsDesignSystems, size: AppIcon.Size.small)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(row.title)
                            .font(.expSubheadline.weight(.medium))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        if let pill = row.pill {
                            GlassPill(pill).fixedSize()
                        }
                    }
                    if let caption = row.caption {
                        Text(caption)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                Spacer(minLength: 8)
                Text(row.meta)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .lineLimit(1)
                    .fixedSize()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .flatRow()
        .accessibilityIdentifier(DesignSystems.TestIds.row)
    }
}

// MARK: - THE Menu (sheet look)

/// THE Menu in its sheet look (the New menu, a page's `…`): rows of label +
/// glyph, a divider before a `separator` id's next row.
struct DesignSystemMenuSheet: View {
    struct Item: Hashable {
        let id: String
        let label: String
        let icon: String
        var destructive = false
    }

    let title: String?
    let items: [Item]
    let onPick: (String) -> Void

    var body: some View {
        GlassSheetChrome(title: title) {
            VStack(spacing: 0) {
                ForEach(items, id: \.self) { item in
                    if item.id == DesignSystems.MenuItem.separator.rawValue {
                        GlassDivider().padding(.vertical, 4)
                    } else {
                        Button {
                            onPick(item.id)
                        } label: {
                            GlassMenuItemLabel(
                                item.label,
                                icon: AppIcons.conceptOrName(item.icon) ?? item.icon,
                                destructive: item.destructive
                            )
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("design-system-menu-\(item.id)")
                    }
                }
            }
            .padding(.horizontal, GlassSheetTokens.headerHPadding - GlassMenuTokens.itemHPadding)
            .padding(.top, title == nil ? GlassSheetTokens.headerTopPadding : 0)
            .padding(.bottom, 16)
        }
    }

    /// `detailMenu`'s rows (labels `copy.menu`, icons `menuIcons`).
    static func detailItems(_ menu: [DesignSystems.MenuItem]) -> [Item] {
        menu.map { entry in
            Item(
                id: entry.rawValue,
                label: DesignSystems.Copy.menu[entry] ?? "",
                icon: DesignSystems.menuIcons[entry] ?? "",
                destructive: entry == .delete
            )
        }
    }
}

// MARK: - The specimen page

/// THE SPECIMEN PAGE (view `settings-design-system`): the page titled by the
/// name after the palette glyph; trailing `copy.edit` (THE one default button, opens
/// THE EDITOR) and the `…` (`detailMenu`). Body: the version Select + the
/// mode Segmented, then the specimens (`DesignSystemSpecimenSections`) with
/// the version's stamped theme, Sources and Extensions.
struct DesignSystemPage: View {
    let teamId: String
    let designSystemId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.toaster) private var toaster
    @State private var system: DesignSystemEntity?
    @State private var isDefault = false
    @State private var missing = false
    @State private var version: DesignSystems.VersionPick?
    @State private var mode = DesignSystems.defaultMode
    /// A published version's document + theme (`designSystems.get`).
    @State private var loaded: [DesignSystems.VersionPick: DesignSystemGetResult] = [:]
    @State private var loadFailed = false
    @State private var menuOpen = false
    @State private var pendingPick: String?
    @State private var deleteOpen = false
    @State private var deleting = false
    /// What the header leaves the name beside back, glyph, Edit and `…`.
    @State private var titleWidth: CGFloat = 100

    private var options: [DesignSystems.VersionOption] {
        guard let system else { return [] }
        return DesignSystems.versionOptions(publishedVersion: system.publishedVersion, hasDraft: system.hasDraft)
    }

    /// The picked version (opens on the FIRST option).
    private var shown: DesignSystems.VersionPick? {
        if let version, options.contains(where: { $0.value == version }) { return version }
        return options.first?.value
    }

    /// The shown version's document and stamped theme (nil = loading).
    private var rendered: (document: CardJSON, theme: CardJSON)? {
        guard let system, let shown else { return nil }
        if shown == .draft, let draft = system.draftDocument {
            return (draft, DesignSystems.stampTheme(document: draft, systemId: system.id, name: system.name, version: .draft))
        }
        guard let result = loaded[shown], let document = result.document else { return nil }
        return (document, result.theme ?? DesignSystems.stampTheme(document: document, systemId: system.id, name: system.name, version: shown))
    }

    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    if let system {
                        toolbar(system)
                        if let rendered {
                            DesignSystemSpecimenSections(
                                systemId: system.id,
                                document: rendered.document,
                                theme: rendered.theme,
                                mode: mode,
                                documentSections: true
                            )
                        } else if loadFailed {
                            EmptyState(title: DesignSystems.Copy.empty, icon: AppIcons.settingsDesignSystems, size: .list)
                        } else {
                            SkeletonRows(rows: 4, rowHeight: 52)
                        }
                    } else if missing {
                        EmptyState(title: "Design system not found", icon: AppIcons.settingsDesignSystems, size: .list)
                            .frame(maxWidth: .infinity)
                    } else {
                        SkeletonRows(rows: 4, rowHeight: 52)
                    }
                }
                .padding(16)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { titleWidth = max(80, $0 - 276) }
        .pageHeader(
            system?.name ?? DesignSystems.Copy.title, pushed: true,
            glyph: .icon(AppIcons.settingsDesignSystems, color: nil), titleWidth: titleWidth
        ) {
            if system != nil {
                GlassPill(DesignSystems.Copy.edit, icon: AppIcons.uiEdit, size: .md, mode: .action {
                    pushRoute(.designSystemEditor(accountId: accountId, teamId: teamId, id: designSystemId, tab: nil))
                }, primary: true)
                .fixedSize()
                .accessibilityIdentifier(DesignSystems.TestIds.edit)
            }
        } more: {
            if system != nil {
                PageHeaderButton(icon: AppIcons.uiMore, label: "More", identifier: "design-system-more") {
                    menuOpen = true
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DesignSystems.TestIds.page)
        .task(id: "\(accountId)/\(designSystemId)") { await observe() }
        .task(id: "\(shown.map { "\($0)" } ?? "")/\(system?.publishedVersion ?? 0)") { await loadShown() }
        .background {
            Color.clear
                .sheet(isPresented: $menuOpen, onDismiss: runPendingPick) {
                    DesignSystemMenuSheet(
                        title: system?.name,
                        items: DesignSystemMenuSheet.detailItems(
                            DesignSystems.detailMenu(hasDraft: system?.hasDraft ?? false, isDefault: isDefault, editor: false)
                        )
                    ) { picked in
                        pendingPick = picked
                        menuOpen = false
                    }
                }
        }
        .background {
            DesignSystemDeleteAlert(
                isPresented: $deleteOpen, name: system?.name ?? "", deleting: deleting
            ) { deleteSystem() }
        }
    }

    private func toolbar(_ system: DesignSystemEntity) -> some View {
        HStack(spacing: 8) {
            if let shown {
                DesignSystemVersionPicker(options: options, selection: shown) { version = $0 }
            }
            Spacer(minLength: 0)
            DesignSystemModeControl(mode: $mode)
        }
    }

    private func observe() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let id = designSystemId
        let teamId = teamId
        let observation = ValueObservation.tracking { db -> (DesignSystemEntity?, Bool) in
            (try DesignSystemQueries.system(db, id: id), try DesignSystemQueries.teamDefaultId(db, teamId: teamId) == id)
        }
        let grace = Task {
            try? await Task.sleep(for: .seconds(4))
            if system == nil, !Task.isCancelled { missing = true }
        }
        defer { grace.cancel() }
        do {
            for try await (row, isDefault) in observation.values(in: pool) {
                if let row { system = row; missing = false } else if system != nil { system = nil; missing = true }
                self.isDefault = isDefault
            }
        } catch {}
    }

    /// A published version's document (a failure = the failed-action toast
    /// and the empty state).
    private func loadShown() async {
        guard let shown, shown != .draft, loaded[shown] == nil else { return }
        loadFailed = false
        do {
            loaded[shown] = try await deps.designSystemsApi.get(accountId: accountId, id: designSystemId, version: shown)
        } catch {
            loadFailed = true
            toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the design system"), description: error.userFacingMessage)
        }
    }

    private func runPendingPick() {
        guard let pick = pendingPick.flatMap(DesignSystems.MenuItem.init(rawValue:)), let system else { return }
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

/// The `…` menu's writes (page and editor alike).
@MainActor
struct DesignSystemActions {
    let deps: AppDependencies
    let accountId: String
    let toaster: Toaster

    func run(_ pick: DesignSystems.MenuItem, system: DesignSystemEntity, teamId: String, onDelete: () -> Void) {
        switch pick {
        case .publish:
            Task {
                do {
                    let n = try await deps.designSystemsApi.publish(
                        accountId: accountId, id: system.id, expectedRevision: system.revision
                    )
                    toaster.success(DesignSystems.Copy.publishedToast(n))
                } catch {
                    toaster.error(FeedbackStates.Errors.title(verb: "publish", thing: "the design system"), description: error.userFacingMessage)
                }
            }
        case .setDefault, .clearDefault:
            Task {
                do {
                    try await deps.designSystemsApi.setTeamDefault(
                        accountId: accountId, teamId: teamId, designSystemId: pick == .setDefault ? system.id : nil
                    )
                } catch {
                    toaster.error(FeedbackStates.Errors.title(verb: "update", thing: "the team default"), description: error.userFacingMessage)
                }
            }
        case .delete: onDelete()
        case .separator: break
        }
    }
}

/// THE confirm prompt of Delete (`copy.deleteTitle`, `deleteBody`, destructive `deleteConfirm`).
struct DesignSystemDeleteAlert: View {
    @Binding var isPresented: Bool
    let name: String
    let deleting: Bool
    let onConfirm: () -> Void

    var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
            .glassAlert(isPresented: $isPresented) {
                GlassAlert(
                    title: DesignSystems.Copy.deleteTitle(name),
                    message: DesignSystems.Copy.deleteBody,
                    actions: [
                        GlassAlertAction("Cancel", role: .outline, isCancel: true, id: "cancel") {},
                        GlassAlertAction(DesignSystems.Copy.deleteConfirm, role: .destructive, enabled: !deleting, id: "design-system-delete-confirm") {
                            onConfirm()
                        },
                    ]
                )
            }
    }
}

/// The version Select (`versionOptions`): THE picker behind a pill trigger.
struct DesignSystemVersionPicker: View {
    let options: [DesignSystems.VersionOption]
    let selection: DesignSystems.VersionPick
    let onPick: (DesignSystems.VersionPick) -> Void

    var body: some View {
        GlassPicker(
            items: options.map { PickerItem(value: $0.value.key, label: $0.label) },
            mode: .single,
            value: [selection.key],
            onChange: { picked in
                guard let key = picked.first, let option = options.first(where: { $0.value.key == key }) else { return }
                onPick(option.value)
            },
            title: nil
        ) {
            GlassPill(options.first { $0.value == selection }?.label ?? "", size: .md) {
                EmptyView()
            } trailing: {
                AppIcon(AppIcons.uiChevronDown, size: GlassPillSize.md.glyphSize)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
        }
        .accessibilityIdentifier(DesignSystems.TestIds.version)
    }
}

/// The mode Segmented (`modes`, labels `copy.modes`).
struct DesignSystemModeControl: View {
    @Binding var mode: DesignSystems.Mode

    var body: some View {
        GenUITabsBar(
            surfaceId: DesignSystems.TestIds.mode,
            options: DesignSystems.modes,
            selection: mode,
            label: { DesignSystems.Copy.modes[$0] ?? $0.rawValue },
            onSelect: { mode = $0 }
        )
        .fixedSize()
        .accessibilityIdentifier(DesignSystems.TestIds.mode)
    }
}

// MARK: - The specimens

/// The specimen page's body (and the editor's Preview): the Section
/// `copy.sections.components` = THE COMPONENT SPECIMEN, `screens` = each
/// screen as a framed Card `specimen.screenHeight` tall, all drawn with
/// `DesignSystemSurface` (the stamped theme, the mode, the document's
/// density); then (`documentSections`) Sources and Extensions.
struct DesignSystemSpecimenSections: View {
    let systemId: String
    let document: CardJSON
    let theme: CardJSON
    let mode: DesignSystems.Mode
    var documentSections = false
    /// Details' Unlink on a linked source (nil = none).
    var onUnlink: ((String) -> Void)? = nil

    private var density: String { DesignSystems.density(document) }
    private var background: Color { DesignSystemSurface.background(theme, mode: mode) }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            section("components") {
                if let root = DesignSystems.specimen.components.objectValue?["root"] {
                    DesignSystemSurface(root: root, theme: theme, mode: mode, density: density, surfaceKey: "\(systemId)-components")
                        .padding(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(background, in: RoundedRectangle(cornerRadius: GlassTokens.cardRadius))
                        .clipShape(RoundedRectangle(cornerRadius: GlassTokens.cardRadius))
                        .overlay(RoundedRectangle(cornerRadius: GlassTokens.cardRadius).strokeBorder(GlassTokens.strokeCard))
                        .accessibilityIdentifier(DesignSystems.TestIds.specimen)
                }
            }
            section("screens") {
                VStack(spacing: 16) {
                    ForEach(DesignSystems.specimen.screens, id: \.id) { screen in
                        screenCard(screen)
                    }
                }
            }
            if documentSections {
                DesignSystemDocumentSections(document: document, onUnlink: onUnlink)
            }
        }
    }

    private func section<Content: View>(_ id: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            GlassSectionBand(DesignSystems.Copy.sections[id] ?? id)
            content()
        }
    }

    private func screenCard(_ screen: DesignSystems.Screen) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(screen.title)
                .font(.expSubheadline.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            if let root = screen.surface.objectValue?["root"] {
                DesignSystemSurface(root: root, theme: theme, mode: mode, density: density, surfaceKey: "\(systemId)-\(screen.id)")
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .frame(height: DesignSystems.specimen.screenHeight, alignment: .top)
                    .background(background)
                    .clipped()
            }
        }
        .glassSection()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("design-system-screen-\(screen.id)")
    }
}

/// Sources (only while the document has one) and Extensions (only while it
/// has some), the specimen page's and Details' sections.
struct DesignSystemDocumentSections: View {
    let document: CardJSON
    var onUnlink: ((String) -> Void)? = nil

    var body: some View {
        let sources = DesignSystems.sources(document)
        let extensions = DesignSystems.extensions(document)
        VStack(alignment: .leading, spacing: 24) {
            if !sources.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    GlassSectionBand(DesignSystems.Copy.sections["sources"] ?? "")
                    VStack(spacing: 0) {
                        ForEach(Array(sources.enumerated()), id: \.offset) { _, source in
                            sourceRow(source)
                            ForEach(Array(source.warnings.enumerated()), id: \.offset) { _, warning in
                                warningRow(title: warning.message, subtitle: warning.path)
                            }
                        }
                    }
                    .glassSection()
                }
            }
            if !extensions.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    GlassSectionBand(DesignSystems.Copy.sections["extensions"] ?? "")
                    VStack(spacing: 0) {
                        ForEach(Array(extensions.enumerated()), id: \.offset) { _, ext in
                            row(
                                title: "\(ext.name)@\(ext.version)",
                                subtitle: ext.components.joined(separator: ", "),
                                meta: ext.requires
                            )
                            if let line = DesignSystems.extensionWarning(requires: ext.requires, platforms: ext.platforms) {
                                warningRow(title: line, subtitle: nil)
                            }
                        }
                    }
                    .glassSection()
                }
            }
        }
    }

    private func sourceRow(_ source: DesignSystems.Source) -> some View {
        row(
            title: source.ref,
            subtitle: DesignSystems.Copy.sourceKinds[source.kind] ?? source.kind,
            pill: source.linked ? DesignSystems.Copy.linked : nil,
            meta: DesignSystems.warningCount(source.warnings.count),
            unlink: source.linked && onUnlink != nil ? { onUnlink?(source.ref) } : nil
        )
    }

    private func row(title: String, subtitle: String?, pill: String? = nil, meta: String?, unlink: (() -> Void)? = nil) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(.expSubheadline.weight(.medium))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    if let pill { GlassPill(pill).fixedSize() }
                }
                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            if let meta {
                Text(meta)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .fixedSize()
            }
            if let unlink {
                GlassPill(DesignSystems.Copy.unlink, mode: .action(unlink)).fixedSize()
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .flatRow()
    }

    /// A compact warning Row: ui-warning, the message over its path.
    private func warningRow(title: String, subtitle: String?) -> some View {
        HStack(alignment: .top, spacing: 10) {
            AppIcon(AppIcons.uiWarning, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.yellow)
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.expMono(.caption2))
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
    }
}

// MARK: - The import sheet

/// THE IMPORT SHEET (`testIds.importSheet`, title `copy.importTitles[kind]`):
/// css / tailwind = a mono Textarea + an optional name; app = THE Select over
/// the team's apps; package = a mono Textarea for the package's JSON. Submit
/// = `designSystems.import` → toast `copy.importedToast`, the editor opens on
/// Details.
struct DesignSystemImportSheet: View {
    let teamId: String
    let kind: String
    let onImported: (String) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.dismiss) private var dismiss
    @Environment(\.toaster) private var toaster
    @State private var content = ""
    @State private var name = ""
    @State private var apps: [AppEntity] = []
    @State private var appId: String?
    @State private var importing = false

    private var ready: Bool {
        guard !importing else { return false }
        return kind == "app" ? appId != nil : !content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        GlassSheetChrome(
            title: DesignSystems.Copy.importTitles[kind],
            content: {
                VStack(alignment: .leading, spacing: 8) {
                    if kind == "app" {
                        GlassPickerRow(
                            DesignSystems.Copy.importApp,
                            selection: Binding(get: { appId ?? "" }, set: { appId = $0.isEmpty ? nil : $0 }),
                            options: apps.map(\.id),
                            label: { id in apps.first { $0.id == id }?.name ?? "" }
                        )
                        .glassSection()
                    } else {
                        GlassTextField(DesignSystems.Copy.importPaste, text: $content, lines: 6...12)
                            .font(.expMono(.footnote))
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .keyboardType(.asciiCapable)
                        if kind != "package" {
                            GlassTextField(DesignSystems.Copy.importName, text: $name)
                                .font(.expSubheadline)
                        }
                    }
                }
                .padding(16)
            },
            primaryAction: {
                GlassSubmitButton(DesignSystems.Copy.importSubmit, enabled: ready, loading: importing) {
                    Task { await submit() }
                }
                .accessibilityIdentifier("design-system-import-submit")
            }
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DesignSystems.TestIds.importSheet)
        .task(id: teamId) {
            guard kind == "app", let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            let teamId = teamId
            apps = (try? await pool.read { db in
                try AppEntity.filter(Column("team_id") == teamId).order(Column("name")).fetchAll(db)
            }) ?? []
        }
    }

    private func submit() async {
        importing = true
        defer { importing = false }
        do {
            let created = try await deps.designSystemsApi.importSystem(
                accountId: accountId,
                DesignSystemImportInput(
                    teamId: teamId, kind: kind, name: kind == "package" || kind == "app" ? nil : name,
                    content: kind == "app" ? nil : content, appId: kind == "app" ? appId : nil
                )
            )
            toaster.success(DesignSystems.Copy.importedToast(created.warnings))
            dismiss()
            onImported(created.id)
        } catch {
            toaster.error(FeedbackStates.Errors.title(verb: "import", thing: "the design system"), description: error.userFacingMessage)
        }
    }
}
