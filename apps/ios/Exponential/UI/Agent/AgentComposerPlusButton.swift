import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit

/// #EXP-2696: THE composer "+" (EXP-1249 ×4, `ComposerPlusMenu`, a bottom
/// sheet) over an `AgentComposerModel`, with every picker it hands off to:
/// Photo or file (Camera | Photos | File), Effort, MCP servers, Skills; the
/// Issue, Prompts and runner submenus are pages of the sheet itself. Each
/// picker hangs off ITS OWN zero-size node (stacking presentations on one
/// node is where SwiftUI starts dropping them). `newComposer` = the New
/// composer's +: its bottom row holds the device, account, model, effort and
/// repository, and the Issue page is the Context multi-pick (`#IDENT` chips
/// into the text, the list stays open).
struct AgentComposerPlusButton: View {
    let model: AgentComposerModel
    var newComposer = false
    var identifier = ComposerMenu.plusTestId
    /// #EXP-2763: the phone New composer's Team row; `onOpen` runs once the
    /// "+" sheet finished closing.
    var teamRow: ComposerPlusMenu.TeamRow? = nil

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var showPhotoPicker = false
    @State private var photoItems: [PhotosPickerItem] = []
    /// EXP-1635: "Add file or image" = the Camera | Photos | File sub-choice,
    /// floated from the "+" once its sheet closed.
    @State private var showAttachMenu = false
    @State private var showFileImporter = false
    @State private var showCamera = false
    @State private var plusAnchor: CGRect = .zero
    /// EXP-1249: the "+" sheet, and the row it closed on — promoted to its
    /// picker once the sheet finished dismissing.
    @State private var showMenu = false
    @State private var menuPick: ComposerMenu.RowId?
    @State private var teamsPicked = false
    @State private var showEffortPicker = false
    @State private var showMcpPicker = false
    /// The team's MCP servers (`mcpServers.list`), read once per team.
    @State private var mcpServers: [McpServerRow] = []
    /// #EXP-1661: the team's skills (synced), and their picker.
    @State private var skills: [SkillEntity] = []
    @State private var showSkillsPicker = false
    /// #EXP-2772: the Design row's Select sheet.
    @State private var showDesignPicker = false

    var body: some View {
        GlassComposerToolButton(AppIcons.uiAdd, accessibilityLabel: ComposerMenu.plusLabel) {
            showMenu = true
        }
        .accessibilityIdentifier(identifier)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
            plusAnchor = frame
        }
        .sheet(isPresented: $showMenu, onDismiss: promoteMenuPick) {
            ComposerPlusMenu(
                model: model,
                mcpServers: mcpServers,
                skills: skills,
                newComposer: newComposer,
                teamRow: teamRow.map { row in
                    ComposerPlusMenu.TeamRow(value: row.value) {
                        teamsPicked = true
                        showMenu = false
                    }
                },
                onPick: { id in
                    menuPick = id
                    showMenu = false
                },
                onClose: { showMenu = false }
            )
        }
        .background { effortPicker }
        .background { mcpPicker }
        .background { skillsPicker }
        .background { designPicker }
        .photosPicker(
            isPresented: $showPhotoPicker,
            selection: $photoItems,
            // #EXP-2900: what the shared cap still takes (≥ 1: 0 = no limit).
            maxSelectionCount: max(1, model.attachmentRoom),
            matching: .images
        )
        .onChange(of: photoItems) { _, newItems in
            guard !newItems.isEmpty else { return }
            Task {
                await model.ingestPhotos(newItems)
                photoItems = []
            }
        }
        .background {
            Color.clear
                .steerAttachChoiceMenu(
                    isPresented: $showAttachMenu,
                    anchor: plusAnchor,
                    onCamera: { showCamera = true },
                    onPhoto: { showPhotoPicker = true },
                    onFile: { showFileImporter = true }
                )
        }
        .background {
            // EXP-1635: a shot lands as a paste does.
            Color.clear
                .systemCamera(isPresented: $showCamera) { image in model.ingestPastedImage(image) }
        }
        .background {
            Color.clear
                .fileImporter(
                    isPresented: $showFileImporter,
                    allowedContentTypes: [.item],
                    allowsMultipleSelection: true
                ) { result in
                    guard case let .success(urls) = result else { return }
                    Task { await model.ingestFiles(urls) }
                }
        }
        // EXP-792: the team's MCP servers, and the pick they seed.
        .task(id: model.teamId) { await loadMcpServers() }
        // #EXP-1661: the team's skills, and the pick they seed.
        .task(id: model.teamId) { await observeSkills() }
        // EXP-1249 (web M12 rule ×4): the per-run computer use is the
        // person's explicit FLIP, nil = untouched — the toggle shows the
        // machine's current default and the start omits the key, so the
        // device's own setting applies. A device change clears the flip.
        .onChange(of: model.device?.deviceId, initial: true) { _, _ in
            model.launch.computerUse = nil
        }
    }

    // MARK: - The "+" menu's pickers (EXP-1249)

    /// The row the menu closed on opens its picker now the sheet is gone.
    private func promoteMenuPick() {
        if teamsPicked {
            teamsPicked = false
            teamRow?.onOpen()
            return
        }
        guard let pick = menuPick else { return }
        menuPick = nil
        switch pick {
        case .addFile:
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) { showAttachMenu = true }
        case .effort: showEffortPicker = true
        case .mcpServers: showMcpPicker = true
        case .skills: showSkillsPicker = true
        case .designSystem: showDesignPicker = true
        // Issue and the runner submenus are pages of the sheet itself.
        case .implementIssue, .prompts, .teams, .device, .account, .model, .repository, .computerUse: break
        }
    }

    private var effortPicker: some View {
        let launch = model.launch
        let values = [LaunchVocabulary.cliDefault] + LaunchVocabulary.effortValues(for: launch.agent)
        return GlassPicker(
            items: values.map { value in
                PickerItem(
                    value: value,
                    label: value == LaunchVocabulary.cliDefault ? "CLI default" : LaunchVocabulary.effortLabel(value)
                )
            },
            mode: .single,
            value: [launch.effort],
            onChange: { picked in if let value = picked.first { launch.effort = value } },
            title: LaunchVocabulary.effortTitle(for: launch.agent),
            open: $showEffortPicker,
            hideTrigger: true,
            sheetIdentifier: "agent-effort-picker",
            trigger: { EmptyView() }
        )
    }

    private var mcpPicker: some View {
        let launch = model.launch
        return McpServerPicker(
            servers: mcpServers,
            value: launch.mcpServerIds,
            onChange: { launch.mcpServerIds = $0 },
            open: $showMcpPicker,
            hideTrigger: true,
            trigger: { EmptyView() }
        )
    }

    /// #EXP-2772 (composer-menu.json `design-system`): THE genUI Select of
    /// the team's published systems + None, its phone sheet titled
    /// `Design system`; the pick = the new session's.
    private var designPicker: some View {
        let pick = model.designPick
        return ComposerFieldSelect(
            surfaceId: "composer-design-system",
            title: DesignSystemPick.Copy.title,
            options: pick.options.map { ComposerFieldSelect.Option(label: $0.label, value: $0.value) },
            value: pick.value,
            placeholder: pick.label,
            open: $showDesignPicker,
            hideTrigger: true
        ) { model.designPicked = $0 }
        .frame(width: 0, height: 0)
        .accessibilityIdentifier("composer-design-system-select")
    }

    private func loadMcpServers() async {
        guard let teamId = model.teamId else { return }
        let rows = (try? await McpServersApi(trpc: deps.trpc).list(accountId: accountId, teamId: teamId)) ?? []
        mcpServers = rows
        model.launch.mcpServerIds = McpServers.preselect(rows, saved: nil)
    }

    private var skillsPicker: some View {
        let launch = model.launch
        return SkillPicker(
            skills: skills,
            value: launch.skillIds,
            onChange: { launch.skillIds = $0 },
            open: $showSkillsPicker,
            hideTrigger: true,
            trigger: { EmptyView() }
        )
    }

    /// The team's skills off the store. The first non-empty read seeds the
    /// pick (`Skills.preselectSkillIds`, no saved pick on phones, like MCP);
    /// later reads clamp it to the skills that still exist.
    private func observeSkills() async {
        skills = []
        guard let teamId = model.teamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            try SkillEntity.filter(Column("team_id") == teamId).fetchAll(db)
        }.removeDuplicates()
        var seeded = false
        do {
            for try await rows in observation.values(in: pool) {
                skills = rows
                let launch = model.launch
                launch.skillIds = Skills.preselectSkillIds(rows, saved: seeded ? launch.skillIds : nil)
                if !rows.isEmpty { seeded = true }
            }
        } catch {}
    }
}

// MARK: - Starting (EXP-1271)

/// The composer card's starting row (feedback-states.json `starting`): the
/// mark, "Starting on <device>" and the seconds since the press, ticking in
/// tenths (web `StartingRow`).
struct ComposerStartingRow: View {
    let starting: AgentComposerModel.Starting
    /// EXP-1654: a frozen reading for the styleguide specimen (web's
    /// `feedback-specimen` pins 1.4 s): the live row ticks from the press,
    /// so a capture would read however long the screen took to settle.
    var frozenElapsed: TimeInterval? = nil

    var body: some View {
        HStack(spacing: 8) {
            FeedbackMark(size: CGFloat(FeedbackStates.Mark.inlineSize))
            Text(FeedbackStates.Starting.label(device: starting.deviceLabel))
                .font(.expSubheadline)
                .foregroundStyle(.white)
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 8)
            if let frozenElapsed {
                elapsedText(frozenElapsed)
            } else {
                TimelineView(.periodic(from: starting.since, by: 0.1)) { context in
                    elapsedText(context.date.timeIntervalSince(starting.since))
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(FeedbackStates.TestId.starting)
    }

    private func elapsedText(_ seconds: TimeInterval) -> some View {
        Text(Self.elapsed(seconds))
            .font(.expCaption.monospacedDigit())
            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
    }

    /// "1.4 s" (web `startingElapsed`).
    static func elapsed(_ seconds: TimeInterval) -> String {
        String(format: "%.1f s", max(seconds, 0))
    }
}
