import ExpUI
import ExpCore
import PhotosUI
import SwiftUI
import GRDB
import UniformTypeIdentifiers

/// #EXP-1381 (fixtures/settings-nav.json): the Team page's phone rows, each
/// opening its OWN page (the row's label as the title, the native back) that
/// shows and observes only that category. The page of every section stacked
/// (and the scroll-to inside it) is gone.
enum TeamSettingsSection: String, Hashable, CaseIterable {
    case general, members, labels, boards, agents, repositories, prompts, mcp, skills
    /// #EXP-2329 (design-system-pages.json `navRow`).
    case designSystems = "design-systems"

    init?(_ id: SettingsNav.Id) { self.init(rawValue: id.rawValue) }

    /// The generated row (label = the page's title, icon concept, count).
    var row: SettingsNav.Row { SettingsNav.rows.first { $0.id == rawValue }! }
}

/// The page a `teamSettingsSection` route opens.
struct TeamSettingsPage: View {
    let teamId: String
    let section: TeamSettingsSection

    @Environment(TeamState.self) private var teamState

    var body: some View {
        page
            // #EXP-2549: the head line names the team (`{team}`).
            .environment(\.settingsTeamName, teamState.team(teamId)?.name)
    }

    @ViewBuilder
    private var page: some View {
        switch section {
        case .general: TeamGeneralPage(teamId: teamId)
        case .members: TeamMembersPage(teamId: teamId)
        case .labels: TeamLabelsPage(teamId: teamId)
        case .boards: TeamBoardsPage(teamId: teamId)
        case .agents: TeamAgentsPage(teamId: teamId)
        case .repositories: TeamRepositoriesPage(teamId: teamId)
        case .prompts: TeamPromptsPage(teamId: teamId)
        // #VAPP-185: Settings › MCP (settings-mcp.json).
        case .mcp: McpSettingsPage(teamId: teamId)
        // #EXP-1661: Settings › Skills (skills.json `list`), read-only.
        case .skills: SkillsSettingsPage(teamId: teamId)
        // #EXP-2329: Settings › Design systems (THE LIST).
        case .designSystems: DesignSystemsListPage(teamId: teamId)
        }
    }
}

// MARK: - Shared

/// One settings page's chrome: the app background, the scrolling column, the
/// row's label as the inline title.
struct TeamSettingsPageChrome<Content: View>: View {
    let section: TeamSettingsSection
    @ViewBuilder let content: Content
    @Environment(\.settingsTeamName) private var teamName

    var body: some View {
        SettingsPageScaffold(
            title: section.row.label,
            description: SettingsDialog.pageHead(section.rawValue, team: teamName).description
        ) {
            content
        }
        .accessibilityIdentifier(SettingsNav.pageTestId)
    }
}

enum TeamPageQueries {
    /// The viewer OWNS the team (settings-nav.json `owner`).
    static func isOwner(_ db: Database, teamId: String, userId: String?) throws -> Bool {
        guard let userId else { return false }
        return try TeamMemberEntity
            .filter(Column("team_id") == teamId && Column("user_id") == userId)
            .filter(Column("role") == DomainContract.teamRoleOwner)
            .fetchCount(db) > 0
    }
}

/// Runs ONE tracked fetch (a page's whole data) and hands every distinct
/// value to `apply` until the calling `.task` is cancelled (the page left).
@MainActor
private func observePage<T: Equatable & Sendable>(
    _ deps: AppDependencies,
    accountId: String,
    _ fetch: @escaping @Sendable (Database) throws -> T,
    apply: (T) -> Void
) async {
    guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
    do {
        for try await value in ValueObservation.tracking(fetch).removeDuplicates().values(in: pool) {
            apply(value)
        }
    } catch {}
}

// MARK: - General

/// #EXP-1645 (team-image.json): the General row (web `TeamImageRow`): the
/// label, the mark, the Upload pill opening the composers' Photo | File choice
/// (a phone's library and its Files app are two pickers), and, only with an
/// image, the icon-only Remove.
struct TeamImageRow: View {
    let iconUrl: String?
    /// #EXP-2277: a picked image not uploaded yet (the team setup's Team
    /// step uploads it once the team exists).
    var preview: UIImage? = nil
    /// The team setup draws the mark at `TeamSetup.markSize`.
    var markSize = CGFloat(TeamImage.Row.markSize)
    /// The team setup's card owns the row's inset.
    var inset: CGFloat = 16
    var busy = false
    var enabled = true
    var onPick: (PendingCommentAttachment) -> Void = { _ in }
    var onPickFailed: (String?) -> Void = { _ in }
    var onRemove: () -> Void = {}

    @State private var choiceOpen = false
    @State private var choiceAnchor: CGRect = .zero
    @State private var photoPicker = false
    @State private var photoItem: PhotosPickerItem?
    @State private var fileImporter = false

    private var canAct: Bool { enabled && !busy }

    private var hasImage: Bool {
        if preview != nil { return true }
        if case .image = TeamImage.mark(iconUrl: iconUrl) { return true }
        return false
    }

    var body: some View {
        HStack(spacing: 12) {
            Text(TeamImage.Copy.row)
                .foregroundStyle(.white.opacity(TextOpacity.primary))
                .lineLimit(1)
            Spacer(minLength: 8)
            if let preview {
                let size = markSize
                Image(uiImage: preview)
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(RoundedRectangle(cornerRadius: size * CGFloat(TeamImage.MarkStyle.radiusFraction), style: .continuous))
            } else {
                TeamAvatar(iconUrl: iconUrl, size: markSize)
                    .foregroundStyle(.white)
            }
            uploadPill
            if hasImage {
                Button(action: onRemove) {
                    AppIcon(AppIcons.uiDelete, size: 16)
                        .foregroundStyle(.white.opacity(canAct ? TextOpacity.secondary : TextOpacity.quaternary))
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!canAct)
                .accessibilityLabel(TeamImage.Copy.remove)
                .accessibilityIdentifier(TeamImage.TestIds.remove)
            }
        }
        .padding(.horizontal, inset)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(TeamImage.TestIds.row)
        .background {
            Color.clear
                .photosPicker(isPresented: $photoPicker, selection: $photoItem, matching: .images)
        }
        .background {
            Color.clear
                .fileImporter(
                    isPresented: $fileImporter,
                    allowedContentTypes: TeamImage.Upload.accept.compactMap { UTType(mimeType: $0) }
                ) { result in
                    guard case let .success(url) = result else { return }
                    Task { deliver(await AttachmentPicks.readPickedFile(at: url)) }
                }
        }
        .onChange(of: photoItem) { _, item in
            guard let item else { return }
            Task {
                deliver(await AttachmentPicks.ingestPhotoItem(item))
                photoItem = nil
            }
        }
    }

    private var uploadPill: some View {
        GlassPill(
            TeamImage.Copy.upload,
            mode: .action {
                var transaction = Transaction()
                transaction.disablesAnimations = true
                withTransaction(transaction) { choiceOpen = true }
            },
            enabled: canAct
        ) {
            if busy {
                InlineSpinner(size: InlineSpinner.compact, color: .white)
            }
        }
        .fixedSize()
        .accessibilityIdentifier(TeamImage.TestIds.upload)
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
            choiceAnchor = frame
        }
        .steerAttachChoiceMenu(
            isPresented: $choiceOpen,
            anchor: choiceAnchor,
            onPhoto: { photoPicker = true },
            onFile: { fileImporter = true }
        )
    }

    private func deliver(_ outcome: AttachmentPickOutcome) {
        if let attachment = outcome.attachment {
            onPick(attachment)
        } else {
            onPickFailed(outcome.failure)
        }
    }
}

/// General ×4 (web `general-section.tsx`): the General band over the Name
/// row (label left, value right, saves on submit and on leaving the field),
/// the Team image row (#EXP-1645), the time zone, the Merge mode (#EXP-1710), the Team prompt (raw monospace field, byte counter, autosaves),
/// then the Danger zone (delete team, owner only; EXP-364: an owner may
/// delete ANY team).
private struct TeamGeneralPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var team: TeamEntity?
        var isOwner = false
    }

    private enum Field: Hashable { case name, slug, prompt }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    /// #EXP-2549: a settings search (nil = the page as is).
    @Environment(\.settingsFilter) private var filter
    @State private var data = Data()
    @State private var showDeleteTeam = false
    @State private var deletingTeam = false
    @FocusState private var focused: Field?
    @State private var name = ""
    @State private var savingName = false
    /// #EXP-2767 (renames.json FORM): the URL row's draft, `slugEdited` once
    /// the person typed into it; `slugError` = the inline invalid/taken line.
    @State private var slug = ""
    @State private var slugEdited = false
    @State private var slugError: String?
    /// #EXP-1710: the Merge mode pick while its write is in flight.
    @State private var mergeModePending: String?
    /// VAPP-201: the zone pick while its write is in flight (`.some(nil)` =
    /// clearing it).
    @State private var zonePending: String??
    /// #EXP-1645: the team image's upload or removal is in flight.
    @State private var imageBusy = false
    /// nil = still loading (the field stays a skeleton, so a blur can never
    /// save an empty draft over a prompt that has not arrived).
    @State private var prompt: String?
    @State private var savedPrompt = ""
    @State private var promptLoadFailed = false
    @State private var promptSaving = false
    @State private var promptJustSaved = false
    @State private var promptSaveTask: Task<Void, Never>?

    private var promptOver: Bool { TeamPrompt.bytes(prompt ?? "") > TeamPrompt.maxBytes }
    private var promptDirty: Bool {
        guard let prompt else { return false }
        return prompt.trimmingTrailingWhitespace != savedPrompt
    }

    var body: some View {
        TeamSettingsPageChrome(section: .general) {
            if let team = data.team {
                VStack(alignment: .leading, spacing: 4) {
                    GlassSectionBand("General")
                    VStack(spacing: 0) {
                        nameRow(team)
                        Rectangle()
                            .fill(GlassTokens.strokeCard)
                            .frame(height: GlassTokens.hairline)
                            .settingsChrome()
                        slugRow(team)
                        Rectangle()
                            .fill(GlassTokens.strokeCard)
                            .frame(height: GlassTokens.hairline)
                            .settingsChrome()
                        TeamImageRow(
                            iconUrl: team.iconUrl,
                            busy: imageBusy,
                            enabled: data.isOwner,
                            onPick: { uploadImage($0) },
                            onPickFailed: { failedImage(verb: "upload", description: $0) },
                            onRemove: { removeImage() }
                        )
                        .settingsRow(TeamImage.Copy.row)
                        Rectangle()
                            .fill(GlassTokens.strokeCard)
                            .frame(height: GlassTokens.hairline)
                            .settingsChrome()
                        // #EXP-2549: the zone's `GlassPickerRowLabel` counts
                        // itself; its padding goes with it in a search.
                        if filter?.matches(TeamZone.Copy.row) ?? true {
                            zoneRow(team)
                        }
                    }
                    .glassSection()
                    RenameErrorLine(text: slugError, accessibilityIdentifier: "team-slug-error")
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("team-settings-identity")
                .settingsBand()

                // #EXP-1710 (merge-train.json MODE): the yolo switch became
                // ONE Merge select row (Automatic | After approval), owners only.
                mergeModeRow(team)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .glassSection()
                    .accessibilityIdentifier(MergeTrain.TestIds.settingsRow)
                    .settingsBand()

                promptSection
                    .settingsBand()

                if data.isOwner {
                    dangerZone
                        .settingsBand()
                }
            }
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            let userId = deps.auth.userId(forAccountId: accountId)
            await observePage(deps, accountId: accountId, { db in
                Data(
                    team: try TeamEntity.fetchOne(db, key: teamId),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
                )
            }, apply: { next in
                if focused != .name, !savingName, next.team?.name != data.team?.name {
                    name = next.team?.name ?? ""
                }
                if focused != .slug, !savingName, next.team?.slug != data.team?.slug {
                    slug = next.team?.slug ?? ""
                    slugEdited = false
                    slugError = nil
                }
                if let pending = mergeModePending, next.team?.mergeMode == pending { mergeModePending = nil }
                if let pending = zonePending, let team = next.team, team.timeZone == pending { zonePending = nil }
                data = next
            })
        }
        .task(id: "prompt/\(accountId)/\(teamId)") { await loadPrompt(retried: false) }
        .onChange(of: focused) { old, new in
            if old == .name, new != .name { saveName() }
            if old == .slug, new != .slug { saveSlug() }
            if old == .prompt, new != .prompt { savePrompt() }
        }
        // Leaving the page inside the debounce window never drops the edit.
        .onDisappear { savePrompt() }
        // EXP-1215: the app's own alert card (`GlassAlert`) on a zero-size
        // node of its own (EXP-240).
        .background {
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(isPresented: $showDeleteTeam) {
                    GlassAlert(
                        prompt: Prompts.DeleteTeam.copy(name: data.team?.name ?? "this team"),
                        enabled: ["delete": !deletingTeam],
                        handlers: ["delete": { Task { await deleteTeam() } }]
                    )
                }
        }
    }

    /// EXP-818: the Linear settings row, saving itself (no Save button).
    private func nameRow(_ team: TeamEntity) -> some View {
        HStack(spacing: 8) {
            Text("Name")
                .foregroundStyle(.white.opacity(TextOpacity.primary))
            Spacer(minLength: 8)
            GlassTextField("Name", text: Binding(
                get: { name },
                set: { next in
                    name = String(next.prefix(255))
                    // #EXP-2767 (renames.json `slugDraft`): the URL follows
                    // the name until it is typed into.
                    slug = Renames.slugDraft(
                        savedName: team.name, savedSlug: team.slug, name: name, slug: slug, edited: slugEdited
                    )
                    slugError = nil
                }
            ), bordered: false, accessibilityIdentifier: "team-name", foreground: .white.opacity(TextOpacity.secondary)) {
                EmptyView()
            } trailing: {
                if savingName { InlineStatus(FeedbackStates.Inline.saving) }
            }
            .multilineTextAlignment(.trailing)
            .submitLabel(.done)
            .focused($focused, equals: .name)
            .onSubmit { saveName() }
            .disabled(!data.isOwner)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .onAppear { if name.isEmpty { name = team.name } }
        .settingsRow("Name")
    }

    /// #EXP-2767 (renames.json FORM): the URL row under Name, saving itself on
    /// blur and Enter; invalid and taken read inline under the field.
    private func slugRow(_ team: TeamEntity) -> some View {
        SlugSettingsRow(
            label: Renames.Copy.slugLabel,
            text: Binding(
                get: { slug },
                set: { next in
                    slug = String(next.prefix(Renames.slugMax))
                    slugEdited = true
                    slugError = nil
                }
            ),
            saving: false,
            enabled: data.isOwner,
            accessibilityIdentifier: "team-slug",
            focus: $focused,
            field: .slug,
            onSubmit: { saveSlug() }
        )
        .onAppear { if slug.isEmpty { slug = team.slug } }
        .settingsRow(Renames.Copy.slugLabel)
    }

    /// #EXP-2767: the URL row's own save (`teams.update {teamId, slug}`).
    private func saveSlug() {
        guard let team = data.team, data.isOwner, !savingName else { return }
        let draft = slug.trimmingCharacters(in: .whitespacesAndNewlines)
        guard draft != team.slug else { return }
        guard Renames.validSlug(draft) else {
            slugError = Renames.Copy.slugInvalid
            return
        }
        savingName = true
        Task {
            defer { savingName = false }
            await sendTeamUpdate(UpdateTeamInput(teamId: teamId, slug: draft), thing: "the team URL")
        }
    }

    /// One `teams.update` of the name and/or slug: CONFLICT = the slug is
    /// taken (inline), anything else a toast.
    private func sendTeamUpdate(_ input: UpdateTeamInput, thing: String) async {
        do {
            try await deps.teamsApi.update(accountId: accountId, input)
            slugEdited = false
        } catch let error where input.slug != nil && error.trpcErrorCode == "CONFLICT" {
            slugError = Renames.Copy.slugTaken
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "save", thing: thing),
                description: error.trpcUserMessage
            )
        }
    }

    /// EXP-1025: a RAW monospace field (a model reads it, so the bytes shown
    /// are the bytes it gets); the counter is the footer.
    private var promptSection: some View {
        VStack(alignment: .leading, spacing: 4) {
            GlassSectionBand(TeamPrompt.title) {
                if promptSaving {
                    InlineStatus(FeedbackStates.Inline.saving)
                } else if promptJustSaved {
                    InlineStatus(FeedbackStates.Inline.saved, busy: false)
                }
            }
            VStack(spacing: 0) {
                if let current = prompt {
                    GlassTextField(TeamPrompt.placeholder, text: Binding(
                        get: { current },
                        set: { prompt = $0; schedulePromptSave() }
                    ), lines: 10...40, bordered: false, accessibilityIdentifier: "team-agent-prompt")
                    .font(.expMono(.footnote))
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .focused($focused, equals: .prompt)
                    .frame(minHeight: 180, alignment: .topLeading)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .disabled(!data.isOwner)
                } else if promptLoadFailed {
                    VStack(spacing: 12) {
                        Text("Prompt unavailable")
                            .font(.expSubheadline)
                            .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        GlassPill(FeedbackStates.Errors.retry, icon: AppIcons.uiRefresh, mode: .action {
                            Task { await loadPrompt(retried: true) }
                        })
                    }
                    .frame(maxWidth: .infinity, minHeight: 180)
                } else {
                    SkeletonRows(rows: 2, rowHeight: 22, dot: false, dividers: false)
                        .padding(.vertical, 12)
                }
                Rectangle()
                    .fill(GlassTokens.strokeCard)
                    .frame(height: GlassTokens.hairline)
                Text(TeamPrompt.counter(prompt ?? ""))
                    .font(.expCaption)
                    .monospacedDigit()
                    .foregroundStyle(promptOver ? DesignTokens.Semantic.red : .white.opacity(TextOpacity.tertiary))
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                    .accessibilityIdentifier("team-agent-prompt-counter")
            }
            // #EXP-2549: the field with its counter = ONE row.
            .settingsRow(TeamPrompt.title)
            .glassSection()
            if promptOver {
                Text(TeamPrompt.tooLong(prompt ?? ""))
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
                    .padding(.top, 4)
            }
        }
    }

    private func saveName() {
        guard let team = data.team, data.isOwner, !savingName else { return }
        let draft = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !draft.isEmpty else {
            name = team.name
            return
        }
        guard draft != team.name else { return }
        // #EXP-2767 (renames.json FORM): the name saves the draft slug with
        // it when it differs; a bad one = inline, nothing saved.
        let nextSlug = slug.trimmingCharacters(in: .whitespacesAndNewlines)
        let sendSlug = nextSlug != team.slug ? nextSlug : nil
        if let sendSlug, !Renames.validSlug(sendSlug) {
            slugError = Renames.Copy.slugInvalid
            return
        }
        savingName = true
        Task {
            defer { savingName = false }
            await sendTeamUpdate(UpdateTeamInput(teamId: teamId, name: draft, slug: sendSlug), thing: "the team name")
        }
    }

    /// #EXP-1645 (team-image.json `upload`): the server normalises the pick and
    /// the shape delivers the new `icon_url`.
    private func uploadImage(_ file: PendingCommentAttachment) {
        guard data.isOwner, !imageBusy else { return }
        imageBusy = true
        Task {
            defer { imageBusy = false }
            do {
                _ = try await deps.attachmentsApi.uploadTeamImage(
                    accountId: accountId,
                    teamId: teamId,
                    data: file.data,
                    filename: file.filename,
                    contentType: file.contentType
                )
            } catch {
                failedImage(verb: "upload", description: error.trpcUserMessage)
            }
        }
    }

    private func removeImage() {
        guard data.isOwner, !imageBusy else { return }
        imageBusy = true
        Task {
            defer { imageBusy = false }
            do {
                try await deps.teamsApi.update(accountId: accountId, UpdateTeamInput(teamId: teamId, iconUrl: .some(nil)))
            } catch {
                failedImage(verb: "remove", description: error.trpcUserMessage)
            }
        }
    }

    private func failedImage(verb: String, description: String?) {
        toaster.error(FeedbackStates.Errors.title(verb: verb, thing: "the team image"), description: description)
    }

    /// VAPP-201 (team-zone.json): THE schedule zone picker, `Device time
    /// zone` (= nil) first; an owner's pick saves at once.
    private func zoneRow(_ team: TeamEntity) -> some View {
        ScheduleZonePicker(
            title: TeamZone.Copy.row,
            value: zonePending ?? team.timeZone,
            nullLabel: TeamZone.Copy.device,
            disabled: !data.isOwner || zonePending != nil,
            onChange: { saveZone($0) }
        )
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityIdentifier(TeamZone.TestIds.row)
    }

    private func saveZone(_ next: String?) {
        guard let team = data.team, data.isOwner, next != team.timeZone else { return }
        zonePending = .some(next)
        Task {
            do {
                try await deps.teamsApi.update(accountId: accountId, UpdateTeamInput(teamId: teamId, timeZone: .some(next)))
            } catch {
                zonePending = nil
                toaster.error(
                    FeedbackStates.Errors.title(verb: "save", thing: "the time zone"),
                    description: error.trpcUserMessage
                )
            }
        }
    }

    /// #EXP-1710: THE select row of the page (the zone row's look): Merge,
    /// Automatic | After approval; an owner's pick saves at once.
    private func mergeModeRow(_ team: TeamEntity) -> some View {
        GlassPickerRow(
            MergeTrain.Copy.Settings.label,
            selection: Binding(
                get: { mergeModePending ?? team.mergeMode },
                set: { saveMergeMode($0) }
            ),
            options: DomainContract.teamMergeModeValues,
            label: { mode in
                mode == DomainContract.teamMergeModeApproval
                    ? MergeTrain.Copy.Settings.approval
                    : MergeTrain.Copy.Settings.auto
            },
            enabled: data.isOwner && mergeModePending == nil
        )
    }

    /// #EXP-1710: `teams.update {mergeMode}`, owner-only.
    private func saveMergeMode(_ next: String) {
        guard let team = data.team, data.isOwner, next != team.mergeMode else { return }
        mergeModePending = next
        Task {
            do {
                try await deps.teamsApi.update(accountId: accountId, UpdateTeamInput(teamId: teamId, mergeMode: next))
            } catch {
                mergeModePending = nil
                toaster.error(
                    FeedbackStates.Errors.title(verb: "update", thing: "the merge mode"),
                    description: error.trpcUserMessage
                )
            }
        }
    }

    /// FEED-79: the load runs on open, so a failure is quiet (the Retry
    /// state); only a failed Retry tap toasts.
    private func loadPrompt(retried: Bool) async {
        promptLoadFailed = false
        do {
            let text = try await deps.teamsApi.agentPrompt(accountId: accountId, teamId: teamId)
            prompt = text
            savedPrompt = text.trimmingTrailingWhitespace
        } catch {
            guard !Task.isCancelled else { return }
            promptLoadFailed = true
            if retried {
                toaster.error(
                    FeedbackStates.Errors.title(verb: "load", thing: "the team prompt"),
                    description: error.trpcUserMessage
                )
            }
        }
    }

    /// EXP-1275 (D9): autosave a beat after the last keystroke.
    private func schedulePromptSave() {
        promptSaveTask?.cancel()
        guard promptDirty, !promptOver else { return }
        promptSaveTask = Task {
            // feedback-states.json `autosave.debounceMs`.
            try? await Task.sleep(for: .milliseconds(800))
            guard !Task.isCancelled else { return }
            savePrompt()
        }
    }

    private func savePrompt() {
        promptSaveTask?.cancel()
        promptSaveTask = nil
        guard data.isOwner, let text = prompt, promptDirty, !promptOver else { return }
        let account = accountId
        let team = teamId
        promptSaving = true
        promptJustSaved = false
        Task {
            do {
                try await deps.teamsApi.update(accountId: account, UpdateTeamInput(teamId: team, agentPrompt: text))
                savedPrompt = text.trimmingTrailingWhitespace
                promptSaving = false
                promptJustSaved = true
                // `autosave.savedHoldMs`.
                try? await Task.sleep(for: .milliseconds(2000))
                promptJustSaved = false
            } catch {
                promptSaving = false
                toaster.error(
                    FeedbackStates.Errors.title(verb: "save", thing: "the team prompt"),
                    description: error.trpcUserMessage
                )
            }
        }
    }

    /// ×4: the Danger zone heading is a filled band with its label in the
    /// danger red; its ONE row = the muted consequence + THE destructive
    /// button trailing (EXP-1554, web's row).
    private var dangerZone: some View {
        VStack(alignment: .leading, spacing: 8) {
            GlassSectionBand("Danger zone", danger: true)

            HStack(spacing: 12) {
                Text("Permanently delete this team and all its data.")
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .frame(maxWidth: .infinity, alignment: .leading)
                DestructiveButton("Delete team") { showDeleteTeam = true }
                    .accessibilityIdentifier("team-delete")
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .settingsRow("Delete team", description: "Permanently delete this team and all its data.")
            .glassSection()
        }
    }

    private func deleteTeam() async {
        deletingTeam = true
        defer { deletingTeam = false }
        do {
            // An owner may delete ANY of their teams, including the last one
            // (EXP-188) — a team-less account lands on the zero-team state.
            try await deps.teamsApi.delete(accountId: accountId, teamId: teamId)
            // Membership changed, so every shape's where clause rotated —
            // relaunch the pipeline so all shapes re-scope immediately.
            await deps.syncManager.restartPipeline(accountId: accountId)
            await MainActor.run {
                // Pop the whole stack to root — parent views may still
                // target the deleted team.
                NotificationCenter.default.post(name: .teamDeleted, object: nil)
            }
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "delete", thing: "the team"),
                description: error.trpcUserMessage
            )
        }
    }
}

private extension String {
    /// The server's normalisation (`trimEnd`).
    var trimmingTrailingWhitespace: String {
        var copy = self
        while let last = copy.last, last.isWhitespace { copy.removeLast() }
        return copy
    }
}

// MARK: - Members

/// Members (view/manage only — inviting by email stays web-only, EXP-216).
private struct TeamMembersPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var teamName: String?
        var members: [TeamMemberEntity] = []
        var users: [UserEntity] = []
        var invites: [TeamInviteEntity] = []
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var data = Data()

    private var isOwner: Bool {
        guard let me = deps.auth.userId(forAccountId: accountId) else { return false }
        return data.members.contains { $0.userId == me && $0.role == DomainContract.teamRoleOwner }
    }

    var body: some View {
        TeamSettingsPageChrome(section: .members) {
            TeamMembersSection(
                accountId: accountId,
                teamId: teamId,
                members: data.members,
                users: data.users,
                invites: data.invites,
                currentUserId: deps.auth.userId(forAccountId: accountId),
                membersApi: deps.teamMembersApi,
                isOwner: isOwner,
                teamName: data.teamName
            )
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            await observePage(deps, accountId: accountId, { db in
                // Members ×4 list in JOIN order.
                let members = try TeamMemberEntity.filter(Column("team_id") == teamId)
                    .order(Column("created_at"), Column("id")).fetchAll(db)
                let userIds = members.map(\.userId)
                return Data(
                    teamName: try TeamEntity.fetchOne(db, key: teamId)?.name,
                    members: members,
                    users: try UserEntity.filter(userIds.contains(Column("id"))).fetchAll(db),
                    invites: try TeamInviteEntity.filter(Column("team_id") == teamId).fetchAll(db)
                )
            }, apply: { data = $0 })
        }
    }
}

// MARK: - Labels

private struct TeamLabelsPage: View {
    let teamId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var labels: [LabelEntity] = []

    var body: some View {
        TeamSettingsPageChrome(section: .labels) {
            TeamLabelsSection(
                accountId: accountId,
                teamId: teamId,
                labels: labels,
                labelsApi: deps.labelsApi
            )
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            await observePage(deps, accountId: accountId, { db in
                try LabelEntity.filter(Column("team_id") == teamId).fetchAll(db)
            }, apply: { labels = $0 })
        }
    }
}

// MARK: - Boards

/// Boards = the team's boards (a row opens the board's settings) + New board.
private struct TeamBoardsPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var boards: [BoardEntity] = []
        var isOwner = false
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    // FEED-79: a failed board delete is a toast, never a rose line.
    @Environment(\.toaster) private var toaster
    @State private var data = Data()
    @State private var deleteBoardTarget: BoardEntity?
    @State private var deletingBoard = false
    @State private var openBoard: BoardPageTarget?

    var body: some View {
        TeamSettingsPageChrome(section: .boards) {
            TeamBoardsSection(
                boards: data.boards,
                accountId: accountId,
                teamId: teamId,
                isOwner: data.isOwner,
                boardsApi: deps.boardsApi,
                issuesApi: deps.issuesApi,
                repositoriesApi: deps.repositoriesApi,
                onDelete: { board in deleteBoardTarget = board },
                onOpen: { openBoard = BoardPageTarget(boardId: $0.id) }
            )
        }
        .navigationDestination(item: $openBoard) { target in
            BoardSettingsPage(teamId: teamId, boardId: target.boardId)
                .bareBackButton()
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            let userId = deps.auth.userId(forAccountId: accountId)
            await observePage(deps, accountId: accountId, { db in
                Data(
                    boards: try BoardEntity.filter(Column("team_id") == teamId).fetchAll(db),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
                )
            }, apply: { data = $0 })
        }
        .background {
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(item: $deleteBoardTarget) { board in
                    GlassAlert(
                        prompt: Prompts.TrashBoard.copy(name: board.name),
                        enabled: ["trash": !deletingBoard],
                        handlers: ["trash": { Task { await deleteBoard(board) } }]
                    )
                }
        }
    }

    private func deleteBoard(_ board: BoardEntity) async {
        deletingBoard = true
        defer { deletingBoard = false; deleteBoardTarget = nil }
        do {
            try await deps.teamsApi.deleteBoard(accountId: accountId, boardId: board.id)
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "delete", thing: "the board"),
                description: error.trpcUserMessage
            )
        }
    }
}

// MARK: - Agents

/// Agents = the team agents (a row opens the
/// agent's settings; read-only for members) + New agent (settings-nav.json
/// `nav` Agents group), then the team's Events band (NEW-2).
private struct TeamAgentsPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var agents: [AgentDefinitionEntity] = []
        var isOwner = false
        var events: [EventEntity] = []
        var sessionTitles: [String: String] = [:]
        var users: [UserEntity] = []
        /// #EXP-1735: the Lead Assistant row's options (the team's members
        /// and their display names).
        var members: [AgentSettings.LeadMember] = []
        /// The synced team row's `updated_at`: `agents.setLeadAssistant`
        /// bumps it, so the lead is re-read whenever it moves (iOS does not
        /// store `lead_assistant_id`).
        var teamUpdatedAt: String?
        /// #EXP-2593: the login names the synced devices report (own
        /// devices + devices shared with the team).
        var reportedLogins: [String] = []
        /// #EXP-2997: those devices' labels, by steer id.
        var deviceLabels: [String: String] = [:]
        /// #EXP-1788: false until the first local read lands (the bands
        /// draw skeleton rows, feedback-states.json `placeholder`).
        var loaded = false
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var data = Data()
    @State private var agentTarget: AgentPageTarget?
    /// #EXP-1735: the lead's member as an option id (`leadNone` = none),
    /// from `agents.lead`; nil = not read yet (#EXP-1788: the row stays
    /// disabled, like the IDE's agents_index).
    @State private var leadUserId: String?
    /// #EXP-1735: the Lead Assistant pick while its write is in flight.
    @State private var leadPending: String?
    /// #EXP-2593: the team's rotation accounts from
    /// `teams.getRotationAccounts`; nil = not read yet (the row stays
    /// disabled, never a false Any login).
    @State private var rotationAccounts: [String]?

    var body: some View {
        TeamSettingsPageChrome(section: .agents) {
            // #EXP-1735 (agent-settings.json `lead`): ONE settings Picker
            // row where the Coordinator row was, owners pick, members read.
            leadRow
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .glassSection()
                .accessibilityIdentifier(AgentSettings.leadRowTestId)
                .settingsBand()
            // #EXP-2593 (agent-settings.json `rotationAccounts`): right
            // under the Lead row, its look, multi-select.
            rotationAccountsRow
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .glassSection()
                .accessibilityIdentifier(AgentSettings.rotationAccountsRowTestId)
                .settingsBand()
            TeamAgentsSection(
                agents: data.agents,
                isOwner: data.isOwner,
                deviceLabels: data.deviceLabels,
                loading: !data.loaded,
                onOpen: { agentTarget = AgentPageTarget(agentId: $0) }
            )
            TeamEventsSection(events: data.events, sessionTitles: data.sessionTitles, users: data.users, loading: !data.loaded)
        }
        .navigationDestination(item: $agentTarget) { target in
            AgentSettingsPage(teamId: teamId, agentId: target.agentId, isOwner: data.isOwner)
                .bareBackButton()
        }
        // S-3: the Agents group mounting creates the viewer's Assistant on
        // first use (once per account + team per app run).
        .task(id: "ensure/\(accountId)/\(teamId)") {
            await AssistantEnsure.run(deps, accountId: accountId, teamId: teamId)
        }
        // #EXP-1735: the lead's member comes from the server (its Assistant
        // is another member's, never synced here), read on appear and again
        // whenever the synced team row changes (a lead pick bumps it).
        .task(id: "lead/\(accountId)/\(teamId)/\(data.teamUpdatedAt ?? "")") {
            await loadLead()
        }
        .task(id: "rotation/\(accountId)/\(teamId)") {
            await loadRotationAccounts()
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            let userId = deps.auth.userId(forAccountId: accountId)
            await observePage(deps, accountId: accountId, { db in
                let events = try EventEntity.filter(Column("team_id") == teamId)
                    .order(Column("created_at").desc, Column("id").desc)
                    .limit(TeamEventsSection.cap)
                    .fetchAll(db)
                let sessionIds = Array(Set(events.compactMap(\.sessionId)))
                let sessions = sessionIds.isEmpty
                    ? []
                    : try SessionEntity.filter(sessionIds.contains(Column("id"))).fetchAll(db)
                // #EXP-1714: the viewer's global Assistant lists in every team.
                let agents = try SessionQueries.teamAgents(db: db, teamId: teamId, me: userId)
                // #FEED-239 (`sidebarAgents`): an app's agent is listed
                // under Apps only.
                let appAgentIds = try AppEntity
                    .filter(Column("team_id") == teamId)
                    .filter(Column("deleted_at") == nil)
                    .fetchAll(db)
                    .map { $0.agentId }
                let devices = DeviceQueries.compose(
                    rows: try DeviceEntity.fetchAll(db), users: [], teamId: teamId, userId: userId
                )
                return Data(
                    // S-3: the team agents only (role agent); #EXP-1987: the
                    // viewer's own Assistant is Settings › Assistant.
                    agents: Chats.sidebarAgents(
                        agents.filter { !$0.isAssistant }, agentId: { $0.id }, appAgentIds: appAgentIds
                    ),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId),
                    events: events,
                    sessionTitles: Dictionary(
                        sessions.map { ($0.id, $0.title ?? "") }, uniquingKeysWith: { a, _ in a }
                    ),
                    users: try UserEntity.fetchAll(db),
                    members: try Self.leadMembers(db, teamId: teamId),
                    teamUpdatedAt: try TeamEntity.fetchOne(db, key: teamId)?.updatedAt,
                    reportedLogins: Self.reportedLogins(devices),
                    deviceLabels: Dictionary(devices.map { ($0.deviceId, $0.deviceLabel) }, uniquingKeysWith: { first, _ in first }),
                    loaded: true
                )
            }, apply: { data = $0 })
        }
    }

    /// #EXP-1735: the team's members with their display names.
    private nonisolated static func leadMembers(_ db: Database, teamId: String) throws -> [AgentSettings.LeadMember] {
        let userIds = try TeamMemberEntity.filter(Column("team_id") == teamId).fetchAll(db).map(\.userId)
        let users = try UserEntity.filter(userIds.contains(Column("id"))).fetchAll(db)
        let byId = Dictionary(users.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return userIds.map { AgentSettings.LeadMember(userId: $0, name: memberDisplayName(byId[$0], id: $0)) }
    }

    /// #EXP-2593: every login name the viewer's synced devices report for
    /// this team (its own, and those shared with the team): each profile's
    /// email and the account's.
    private nonisolated static func reportedLogins(_ devices: [SteerDevice]) -> [String] {
        devices.flatMap { device in
            (device.agentAccounts ?? [:]).values.flatMap { account in
                (account.profiles ?? []).compactMap(\.email) + [account.email].compactMap { $0 }
            }
        }
    }

    private func loadRotationAccounts() async {
        do {
            rotationAccounts = try await deps.agentsApi.rotationAccounts(accountId: accountId, teamId: teamId)
        } catch {
            // A failed read keeps the row unknown (disabled).
        }
    }

    /// #EXP-2593: THE Lead row's look, multi-select over the reported
    /// login names; empty = `Any login`. Every toggle saves the whole set.
    private var rotationAccountsRow: some View {
        let picked = rotationAccounts ?? []
        let options = AgentSettings.rotationAccountOptions(reported: data.reportedLogins, picked: picked)
        let enabled = data.isOwner && rotationAccounts != nil
        return GlassPicker(
            items: options.map { PickerItem(value: $0, label: $0) },
            mode: .multi,
            value: Set(picked),
            onChange: { next in
                // The options' order; a name past `max` is not taken.
                let names = options.filter { next.contains($0) }
                guard names.count <= AgentSettings.rotationAccountsMax else { return }
                saveRotationAccounts(names)
            },
            title: AgentSettings.RotationAccountsCopy.label,
            disabled: !enabled
        ) {
            GlassPickerRowLabel(
                AgentSettings.RotationAccountsCopy.label,
                value: AgentSettings.rotationAccountsValue(picked),
                enabled: enabled
            )
        }
    }

    /// #EXP-2593: `teams.update {teamId, rotationAccounts}`, owner-only; a
    /// failure restores the old set and toasts with Retry.
    private func saveRotationAccounts(_ next: [String]) {
        guard data.isOwner, let previous = rotationAccounts, next != previous else { return }
        rotationAccounts = next
        Task {
            do {
                try await deps.agentsApi.setRotationAccounts(accountId: accountId, teamId: teamId, names: next)
            } catch {
                if rotationAccounts == next { rotationAccounts = previous }
                toaster.error(
                    FeedbackStates.Errors.title(verb: "save", thing: "the rotation accounts"),
                    description: error.trpcUserMessage,
                    action: ToastAction(label: FeedbackStates.Errors.retry) {
                        Task { @MainActor in saveRotationAccounts(next) }
                    }
                )
            }
        }
    }

    private func loadLead() async {
        do {
            let lead = try await deps.agentsApi.lead(accountId: accountId, teamId: teamId)
            leadUserId = lead?.userId ?? AgentSettings.leadNone
        } catch {
            // A failed read keeps the last value (nil = still disabled, never
            // a false None); the next team change retries.
        }
    }

    /// #EXP-1735: THE select row (the Coordinator row's look): Lead
    /// Assistant, None or a team member; an owner's pick saves at once.
    private var leadRow: some View {
        let names = Dictionary(data.members.map { ($0.userId, $0.name) }, uniquingKeysWith: { first, _ in first })
        return GlassPickerRow(
            AgentSettings.LeadCopy.label,
            selection: Binding(
                get: { leadPending ?? leadUserId ?? AgentSettings.leadNone },
                set: { saveLead($0) }
            ),
            options: AgentSettings.leadOptions(data.members),
            label: { id in
                id == AgentSettings.leadNone ? AgentSettings.LeadCopy.none : names[id] ?? memberPseudonym(userId: id)
            },
            enabled: data.isOwner && leadPending == nil && leadUserId != nil
        )
    }

    /// #EXP-1735: `agents.setLeadAssistant {teamId, userId | null}`,
    /// owner-only; a failure toasts and keeps the previous lead.
    private func saveLead(_ next: String) {
        guard data.isOwner, leadPending == nil, let current = leadUserId, next != current else { return }
        leadPending = next
        let userId = next == AgentSettings.leadNone ? nil : next
        Task {
            do {
                try await deps.agentsApi.setLeadAssistant(accountId: accountId, teamId: teamId, userId: userId)
                leadUserId = next
            } catch {
                toaster.error(
                    FeedbackStates.Errors.title(verb: "save", thing: "the lead Assistant"),
                    description: error.trpcUserMessage
                )
            }
            leadPending = nil
        }
    }
}

/// #EXP-2767: the board page's navigation item.
private struct BoardPageTarget: Hashable {
    let boardId: String
}

/// The agent page's navigation item: an agent id, or nil for a new one.
private struct AgentPageTarget: Hashable {
    let agentId: String?
}

// MARK: - Repositories

/// The repositories registry (server-only, read over tRPC). Member-visible
/// since EXP-557: any member connects/adds; row removal is sharer-or-owner.
private struct TeamRepositoriesPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var team: TeamEntity?
        var boards: [BoardEntity] = []
        var isOwner = false
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var data = Data()

    var body: some View {
        TeamSettingsPageChrome(section: .repositories) {
            TeamRepositoriesSection(
                accountId: accountId,
                team: data.team,
                currentUserId: deps.auth.userId(forAccountId: accountId),
                isOwner: data.isOwner,
                boards: data.boards,
                repositoriesApi: deps.repositoriesApi,
                integrationsApi: deps.integrationsApi,
                instanceBaseURL: deps.auth.instanceBaseURL(forAccountId: accountId)
            )
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            let userId = deps.auth.userId(forAccountId: accountId)
            await observePage(deps, accountId: accountId, { db in
                Data(
                    team: try TeamEntity.fetchOne(db, key: teamId),
                    boards: try BoardEntity.filter(Column("team_id") == teamId).fetchAll(db),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
                )
            }, apply: { data = $0 })
        }
    }
}

// MARK: - Prompts

/// NEW-7: Prompts — a row opens the prompt's page (read-only for members);
/// "New prompt" is the owner's.
private struct TeamPromptsPage: View {
    let teamId: String

    private struct Data: Equatable, Sendable {
        var prompts: [PromptEntity] = []
        var isOwner = false
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @State private var data = Data()

    var body: some View {
        TeamSettingsPageChrome(section: .prompts) {
            TeamPromptsSection(
                prompts: data.prompts,
                isOwner: data.isOwner,
                onOpen: { id in pushRoute(.prompt(accountId: accountId, teamId: teamId, id: id)) }
            )
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            let userId = deps.auth.userId(forAccountId: accountId)
            await observePage(deps, accountId: accountId, { db in
                Data(
                    prompts: try PromptEntity.filter(Column("team_id") == teamId)
                        .order(Column("sort_order"), Column("name"))
                        .fetchAll(db),
                    isOwner: try TeamPageQueries.isOwner(db, teamId: teamId, userId: userId)
                )
            }, apply: { data = $0 })
        }
    }
}

// MARK: - Skills

/// #EXP-1661 (skills.json `list`): Settings › Skills on a phone = ONE glass
/// group of the team's skills sorted by name (`Skills.sortSkills`), each row
/// the name + the Default pill + the description; a row opens the skill's
/// read-only page. Phones never create or edit a skill (no New button).
private struct SkillsSettingsPage: View {
    let teamId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @State private var skills: [SkillEntity]?

    var body: some View {
        TeamSettingsPageChrome(section: .skills) {
            Group {
                if let skills {
                    if skills.isEmpty {
                        EmptyState(.skills)
                            .settingsChrome()
                    } else {
                        VStack(spacing: 0) {
                            ForEach(skills) { skill in
                                row(skill)
                            }
                        }
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier(Skills.TestId.list)
                    }
                } else {
                    SkeletonRows(rows: 2, rowHeight: 52)
                        .settingsChrome()
                }
            }
            .glassSection()
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(Skills.TestId.page)
            .settingsBand()
        }
        .task(id: "\(accountId)/\(teamId)") {
            let teamId = teamId
            await observePage(deps, accountId: accountId, { db in
                try Skills.sortSkills(SkillEntity.filter(Column("team_id") == teamId).fetchAll(db))
            }, apply: { skills = $0 })
        }
    }

    /// The MCP server row's look (Settings › MCP): glyph, name + the Default
    /// pill (Built-in on a built-in, #VAPP-213), the description as a one-line caption.
    private func row(_ skill: SkillEntity) -> some View {
        Button {
            pushRoute(.skill(accountId: accountId, teamId: teamId, id: skill.id))
        } label: {
            HStack(spacing: 12) {
                AppIcon(AppIcons.uiDocs, size: AppIcon.Size.small)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(skill.name)
                            .font(.expSubheadline.weight(.medium))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        if let pill = Skills.skillPill(builtin: skill.builtin, enabledByDefault: skill.enabledByDefault) {
                            GlassPill(pill).fixedSize()
                        }
                    }
                    if !skill.description.isEmpty {
                        Text(skill.description)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .flatRow()
        .accessibilityIdentifier(Skills.TestId.row)
        .settingsRow(skill.name, description: skill.description.isEmpty ? nil : skill.description)
    }
}
