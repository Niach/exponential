import ExpUI
import ExpCore
import SwiftUI

/// EXP-1170 — the New issue page: a DRAFT in the phone issue face's layout
/// (`IssueFaceView` as hosted by `IssueScreen`), identical ×4. The differences
/// are the whole spec: the header's identifier slot reads
/// `IssueDraftPage.header` (collapsing over the typed title), the trailing
/// cluster is `Create` alone (EXP-1239: no `×` beside the Back), and the body is
/// title → property chips → description → Files, nothing else. The draft
/// autosaves (`IssueDraftViewModel`). EXP-1212: a draft WITH content never
/// goes silently: Back or any navigator path change (held through `IssueDraftLeaveGuard`) asks
/// `IssueDraftPage.Leave`. With the system back button hidden, the
/// interactive swipe-back is off, so the custom Back is the only pop.
struct IssueDraftPageView: View {
    /// The created issue's id — the host replaces this page with it.
    let onCreated: (String) -> Void
    /// Leave the page (Back, Discard, a board that is gone).
    let onClose: () -> Void
    private let draftId: String

    @State private var vm: IssueDraftViewModel

    init(
        draftId: String,
        boardId: String?,
        statusId: String? = nil,
        parentId: String? = nil,
        chatId: String? = nil,
        resolved: Bool = false,
        onCreated: @escaping (String) -> Void,
        onClose: @escaping () -> Void
    ) {
        self.onCreated = onCreated
        self.onClose = onClose
        self.draftId = draftId
        _vm = State(initialValue: IssueDraftViewModel(
            draftId: draftId, boardId: boardId, statusId: statusId, parentId: parentId,
            chatId: chatId, resolved: resolved
        ))
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.issueDraftLeaveGuard) private var leaveGuard
    @FocusState private var titleFocused: Bool
    /// The picker a chip opened (the face's direct path).
    @State private var child: IssuePropertyChild?
    /// EXP-1162: the header title's collapse, flipped only on the edge.
    @State private var titleScrolledAway = false
    @State private var titleEdges = TitleCollapseTracker()
    /// The page and the submit's text, as wide as they are: the header's
    /// title takes what they leave, else the bar hides Back (#EXP-3004).
    @State private var pageWidth: CGFloat?
    @State private var submitWidth: CGFloat?
    /// EXP-1212: the navigation the leave dialog holds, and the dialog.
    @State private var heldLeave: IssueDraftLeaveGuard.Held?
    @State private var leavePresented = false
    /// Set by EVERY leave-dialog button (Cancel too) before the dialog's
    /// `isPresented` flip is observed, so a flip without it = dismissed.
    @State private var leaveAnswered = false
    /// A Create / Keep answer is running: nothing more is held meanwhile.
    @State private var leaveAnswerInFlight = false
    /// The page is on screen: an async answer that lands after the page
    /// was left (another navigation went through meanwhile) never replays.
    @State private var onScreen = false

    var body: some View {
        ZStack {
            AppBackground()
            content
                // The detail chrome's header band, with no face tabs.
                .workHeaderBand(onBottom: { bottom in
                    titleEdges.headerBottom = bottom
                    titleEdgesChanged()
                }) { EmptyView() }
                .onPreferenceChange(IssueTitleRowBottomKey.self) { bottom in
                    titleEdges.titleBottom = bottom
                    titleEdgesChanged()
                }
        }
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { pageWidth = $0 }
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        // The page owns its Back: leaving runs the draft's final write.
        .navigationBarBackButtonHidden(true)
        // #EXP-2168: THE round back, the title LEFT after it, in one item
        // (no iOS 26 shared glass: the face draws its own circle).
        .ownChromeToolbarItem(placement: .topBarLeading) {
            HStack(spacing: CGFloat(HeaderActions.gap)) {
                backButton
                WidthCap(width: PageHeaderDetailTitle.customWidth(page: pageWidth, trailing: 0, button: submitWidth)) {
                    WorkTitle(
                        text: IssueDraftPage.header,
                        issueTitle: vm.trimmedTitle.isEmpty ? IssueDraftPage.untitled : vm.trimmedTitle,
                        collapsed: titleScrolledAway
                    )
                }
            }
        }
        .toolbar { toolbarContent }
        // Lifecycle on the always-present root (never an empty Group).
        .onAppear {
            vm.start(deps: deps, accountId: accountId)
            // Back from a route pushed over the page: editing resumes.
            vm.resume()
            titleFocused = true
            onScreen = true
            vm.onRetryCreate = { create() }
            leaveGuard.register(draftId: draftId) { held in hold(held) }
        }
        .onDisappear {
            onScreen = false
            vm.onRetryCreate = nil
            leaveGuard.unregister(draftId: draftId)
            vm.leave()
        }
        // #EXP-2275: what is written may move a fresh draft's board.
        .task(id: cueKey) { await vm.followCues(ScopePicker.textCues("\(vm.title)\n\(vm.draftDescription)")) }
        .onChange(of: scenePhase) { _, phase in
            if phase == .background { vm.saveNow() }
        }
        .onChange(of: vm.error) { _, message in
            guard let message else { return }
            toaster.error(message)
            vm.error = nil
        }
        .onChange(of: vm.loadFailed) { _, failed in
            if failed { onClose() }
        }
        // EXP-1231: another client consumed the draft. Created elsewhere =
        // this page becomes that issue at once, exactly like its own Create
        // (no prompt, no toast); discarded elsewhere = a toast and Back. Both
        // are the page's own exits: never held, and any open prompt (with
        // the navigation it held) is dropped.
        .onChange(of: vm.consumedElsewhere) { _, consumed in
            guard let consumed else { return }
            dropPrompts()
            switch consumed {
            case let .created(issueId):
                onCreated(issueId)
            case .discarded:
                toaster.info(IssueDraftPage.discardedElsewhere)
                onClose()
            }
        }
        // Presenting a picker over a focused editor kept it first responder
        // (EXP-246): resign before the picker lands.
        .onChange(of: child) { _, shown in
            if shown != nil { UIApplication.endEditing() }
        }
        // The description's blur flushes the autosave.
        .onChange(of: vm.editor.focusedBlockId) { _, focused in
            if focused == nil { vm.saveNow() }
        }
        // EXP-1212: the app's own centred alert card (`GlassAlert`), never
        // the system alert, on a zero-size node of its own (EXP-240):
        // stacked with the child sheet on one node SwiftUI drops it.
        // The leave dialog: Discard (quiet, leading) … Save draft (plain) ·
        // Create issue (the default, primary, trailing); a sub-issue draft
        // offers no Keep (`IssueDraftPage.leaveChoices`). Create without a
        // title shows disabled, never hidden, and Return moves to Save
        // draft (`IssueDraftPage.leaveDefault`). A scrim tap is the
        // no-answer path (Cancel).
        .background {
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(
                    isPresented: $leavePresented,
                    title: IssueDraftPage.Leave.title,
                    actions: leaveActions,
                    onDismiss: { answerLeave(nil) }
                )
        }
        // Gone WITHOUT an answer (the page torn down under it; a scrim tap
        // already answers nil above): the held navigation is dropped, the page
        // stays. Every button sets `leaveAnswered` synchronously in the tap
        // that also flips `isPresented`; `onChange` is delivered on the
        // following view update, so it always sees the flag.
        .onChange(of: leavePresented) { _, presented in
            guard !presented else { return }
            defer { leaveAnswered = false }
            guard !leaveAnswered, let held = heldLeave else { return }
            heldLeave = nil
            held.dropped()
        }
        .sheet(item: issueViewChild($child)) { target in
            childSheet(target)
        }
        .background {
            IssuePropertyPickers(
                model: vm,
                child: $child,
                // #EXP-2668: the board chip hosts THE scope Select itself.
                onSelectBoard: nil,
                onDismiss: {}
            )
        }
    }

    // MARK: - Header

    private func titleEdgesChanged() {
        let away = titleEdges.collapsed
        if away != titleScrolledAway { titleScrolledAway = away }
    }

    private var backButton: some View {
        HeaderCircleButton(icon: AppIcons.uiBack, label: "Back", identifier: "BackButton") {
            let held = IssueDraftLeaveGuard.Held(
                proceed: {
                    vm.leave()
                    onClose()
                },
                dropped: {}
            )
            if !hold(held) { held.proceed() }
        }
        // A close mid-create would race the draft against the issue; a
        // second Back during a Create/Keep answer would close the page
        // under the in-flight save (EXP-1272: a failed save = lost edit).
        .disabled(vm.creating || leaveAnswerInFlight)
    }

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            // #EXP-2263: the submit names the board ("Create FEED issue");
            // #EXP-2267: no board yet = "Choose board", disabled (the share page's).
            Button {
                create()
            } label: {
                Text(vm.board.map { ShareTargets.IssuePage.submit(prefix: $0.prefix) } ?? ScopePicker.Copy.chooseBoard)
                    .onGeometryChange(for: CGFloat.self, of: \.size.width) { submitWidth = $0 }
            }
            .fontWeight(.semibold)
            .disabled(!vm.canCreate)
            .accessibilityIdentifier("issue-draft-create")
        }
    }

    private func create() {
        Task {
            UIApplication.endEditing()
            if let id = await vm.create() { onCreated(id) }
        }
    }

    // MARK: - Leaving (EXP-1212)

    /// Hold `held` behind the leave dialog when the draft has content; false
    /// = nothing to ask, the caller goes now. Nothing is held while a Create
    /// is in flight (`vm.prompt` is `.none`): that navigation goes now.
    /// While a Create/Keep answer runs, a second navigation is SWALLOWED
    /// (held and dropped): letting it go would close the page under the
    /// in-flight save, and a failed save would lose the edit (EXP-1272);
    /// the answer continues its own held navigation when it lands.
    /// EXP-1272: a reopened draft is never asked: it runs Keep's save-then-
    /// continue at once (a failed save stays with the save error, as Keep
    /// does). Back and every navigator-driven change come through here.
    private func hold(_ held: IssueDraftLeaveGuard.Held) -> Bool {
        guard !leaveAnswerInFlight else {
            held.dropped()
            return true
        }
        switch vm.prompt(for: .leave) {
        case .none:
            return false
        case .keep:
            UIApplication.endEditing()
            keepThenContinue(held)
            return true
        case .leave:
            break
        }
        UIApplication.endEditing()
        // A second hold while the dialog is up replaces the first, which is
        // dropped (for a link that consumes it off the bus).
        heldLeave?.dropped()
        heldLeave = held
        leaveAnswered = false
        leavePresented = true
        return true
    }

    /// The leave dialog's buttons in reading order (`leaveChoices`): Discard
    /// (leading), then Save draft, then Create issue (primary). Create is the
    /// default answer; disabled, it hands Return to Save draft.
    private var leaveActions: [GlassAlertAction] {
        let choices = vm.leaveChoices
        // #EXP-2267: an unboarded draft has nowhere to file it yet.
        let createEnabled = IssueDraftPage.leaveCreateEnabled(title: vm.title, creating: vm.creating) && vm.boardId != nil
        let defaultChoice = IssueDraftPage.leaveDefault(
            canKeep: choices.contains(.keep),
            createEnabled: createEnabled
        )
        return choices.map { choice in
            switch choice {
            case .create:
                GlassAlertAction(
                    IssueDraftPage.Leave.create,
                    role: .primary,
                    enabled: createEnabled,
                    isDefault: defaultChoice == .create,
                    id: "leave-create"
                ) { answerLeave(.create) }
            case .keep:
                GlassAlertAction(
                    IssueDraftPage.Leave.keep,
                    role: .outline,
                    isDefault: defaultChoice == .keep,
                    id: "leave-keep"
                ) { answerLeave(.keep) }
            case .discard:
                GlassAlertAction(IssueDraftPage.Leave.discard, role: .quietDestructive, id: "leave-discard") {
                    answerLeave(.discard)
                }
            }
        }
    }

    /// A leave-dialog button; nil = dismissed without an answer (scrim tap).
    private func answerLeave(_ answer: IssueDraftPage.LeaveChoice?) {
        leaveAnswered = true
        guard let held = heldLeave else { return }
        // Claimed here, so the dismissal that follows never drops it.
        heldLeave = nil
        // R2: a Create that started meanwhile owns the draft.
        guard let answer, !vm.creating else {
            held.dropped()
            return
        }
        switch answer {
        case .create:
            // The page's Create; on success the held navigation continues
            // INSTEAD of opening the new issue. A failure toasts and stays.
            leaveAnswerInFlight = true
            Task {
                let created = await vm.create() != nil
                leaveAnswerInFlight = false
                if created, onScreen { held.proceed() } else { held.dropped() }
            }
        case .keep:
            keepThenContinue(held)
        case .discard:
            vm.discard()
            held.proceed()
        }
    }

    /// Keep: save, then continue `held`. A failed save toasts (the page's
    /// save error) and stays. EXP-1272: also a reopened draft's silent exit.
    private func keepThenContinue(_ held: IssueDraftLeaveGuard.Held) {
        leaveAnswerInFlight = true
        Task {
            let kept = await vm.flushForKeep()
            leaveAnswerInFlight = false
            if kept, onScreen { held.proceed() } else { held.dropped() }
        }
    }

    /// EXP-1231: the draft is gone from under the prompt: close it, and
    /// drop the navigation the leave dialog held (marked answered, so its
    /// dismissal never drops it twice).
    private func dropPrompts() {
        if let held = heldLeave {
            heldLeave = nil
            leaveAnswered = true
            held.dropped()
        }
        leavePresented = false
    }

    // MARK: - Body

    private var content: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 8) {
                    // Parent mode (EXP-1097): the line the face draws.
                    if let parent = vm.parentIssue {
                        IssueParentLine(
                            parent: IssueRelationsView.Row(
                                id: parent.id,
                                identifier: parent.identifier ?? "",
                                title: parent.title,
                                status: parent.status,
                                open: true
                            ),
                            status: IssueStatusResolver.resolve(parent, team: vm.teamStatuses),
                            onOpen: nil
                        )
                    }

                    // EXP-1284: a "New issue in this chat" draft names
                    // its chat (kept across leave + reopen from Drafts).
                    if let chat = vm.chat {
                        HStack(spacing: 6) {
                            Text(draftInChatPrefix)
                                .font(.expFootnote)
                                .foregroundStyle(.ink(TextOpacity.tertiary))
                                .fixedSize()
                            IssueChatChip(chat: chat) {}
                                .allowsHitTesting(false)
                            Spacer(minLength: 0)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityLabel("\(draftInChatPrefix) \(chat.title)")
                        .accessibilityIdentifier("issue-draft-chat")
                    }

                    IssueTitleField(
                        text: Binding(get: { vm.title }, set: { vm.setTitle($0) }),
                        placeholder: IssueDraftPage.titlePlaceholder,
                        focused: $titleFocused,
                        accessibilityIdentifier: "issue-title-field",
                        onBlur: { vm.saveNow() },
                        onSubmit: { vm.saveNow() }
                    )
                }

                IssuePropertyChipsBox(
                    subject: .init(
                        priority: vm.priority.rawValue,
                        assigneeId: vm.assigneeId,
                        assigneeAgentId: vm.assigneeAgentId,
                        dueDate: vm.dueDate
                    ),
                    status: vm.status,
                    assignee: vm.assignee,
                    assigneeAgent: vm.assigneeAgent,
                    assignedLabels: vm.assignedLabels,
                    hidesAssignee: vm.hidesAssignee,
                    estimationType: DomainContract.issueEstimationNone,
                    isModerator: vm.permissions.isModerator,
                    // #EXP-2668: the board is the FIRST chip (THE scope
                    // Select), never the face's trailing board chip.
                    board: nil,
                    leadingChip: AnyView(boardChip),
                    showsUnsetDueDate: true,
                    backgroundOpensProperties: false,
                    onTapProperty: { child = $0 },
                    // No Properties sheet behind a draft: "+" adds a label.
                    onOpenProperties: { child = .labels }
                )

                MarkdownEditor(
                    model: vm.editor,
                    placeholder: IssueDraftPage.descriptionPlaceholder,
                    baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                    accountId: accountId,
                    httpClient: deps.httpClient,
                    mentionMembers: vm.mentionMembers,
                    minHeight: 200,
                    onAttachFile: { url in vm.ingestFile(url) }
                )
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("issue-description")

                DraftFilesSection(files: vm.attachments) { file in
                    Task { await vm.removeAttachment(file) }
                }
            }
            .padding(20)
            // Tap-outside keyboard dismissal (EXP-246): a catcher BEHIND the
            // content, so only dead-space taps reach it.
            .background {
                Color.clear
                    .contentShape(Rectangle())
                    .onTapGesture { UIApplication.endEditing() }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        // EXP-592: the description's `@`/`#`/`:` menu rides above the keyboard.
        .safeAreaInset(edge: .bottom) {
            if vm.editor.showsAutocompleteMenu {
                EditorAutocompleteMenu(model: vm.editor)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 8)
            }
        }
    }

    /// The cues of the title and description (and whether the default is in).
    private var cueKey: String {
        guard vm.openedScope != nil else { return "" }
        let cues = ScopePicker.textCues("\(vm.title)\n\(vm.draftDescription)")
        return "\(cues.issueRefs)|\(cues.url ?? "")"
    }

    /// #EXP-2668 (scope-picker.json `chip`, mode `teamBoard`, surface
    /// `issue`): the FIRST property chip, the board's glyph in its colour +
    /// `ScopePicker.chipLabel`, the board's next identifier muted after it.
    /// It opens THE scope Select (host-driven, the trigger hidden). A chat's
    /// or a parent's draft offers its team's boards only (`vm.boards`).
    private var boardChip: some View {
        IssueDraftBoardChip(
            world: ScopeWorld.world(teams: vm.teams, boards: vm.boards),
            board: vm.board,
            reason: vm.scopeReason,
            teamIcons: Dictionary(
                vm.teams.compactMap { team in team.iconUrl.map { (team.id, $0) } },
                uniquingKeysWith: { first, _ in first }
            ),
            // #EXP-2267: an unboarded draft always offers its pick.
            disabled: vm.creating || (vm.board != nil && vm.boards.count < 2),
            flash: vm.liveScope.flash,
            nextIdentifier: vm.nextIdentifier
        ) { boardId in vm.setBoard(boardId) }
    }

    /// The property children that present a view of their own — on a draft
    /// only the due date (no estimate, no relations).
    @ViewBuilder
    private func childSheet(_ target: IssuePropertyChild) -> some View {
        switch target {
        case .dueDate:
            DueDateSheet(
                date: vm.dueDate.flatMap { AppDateFormatters.yyyyMMdd.date(from: $0) },
                onDateChange: { vm.setDueDate($0) }
            )
        default:
            EmptyView()
        }
    }
}

/// EXP-1284: the lead word of a draft's `In <chat>` line (web + Android
/// read the same word).
private let draftInChatPrefix = "In"

/// #EXP-2668: New issue's board chip. The pill-shaped trigger is the chip
/// itself (a `GlassPill` like its siblings); THE scope Select rides behind it
/// host-driven (`ScopePickerControl`, `hideTrigger`), so its popup, search and
/// reason description stay the one Select's. Each bump of `flash` (a live cue
/// moved the pick) paints the chip `primary` for `ScopePicker.flashMs`, as the
/// pill did (the control announces the reason to VoiceOver).
private struct IssueDraftBoardChip: View {
    let world: ScopePicker.World
    let board: BoardEntity?
    let reason: String?
    let teamIcons: [String: String]
    let disabled: Bool
    let flash: Int
    let nextIdentifier: String?
    let onPick: (String) -> Void

    @State private var open = false
    @State private var flashing = false
    @State private var flashSeen: Int?

    private var value: ScopePicker.Value { ScopePicker.Value(teamId: board?.teamId, boardId: board?.id) }

    var body: some View {
        HStack(spacing: 6) {
            GlassPill(
                ScopePicker.chipLabel(world: world, value: value),
                mode: .action { open = true },
                primary: flashing,
                enabled: !disabled
            ) {
                if let board {
                    AppIcon(BoardTypeDisplay.iconName(for: board), size: GlassPillTokens.glyphSm)
                        .foregroundStyle(flashing ? DesignTokens.Palette.primaryForeground : (Color(hex: board.color ?? BOARD_FALLBACK_COLOR) ?? .gray))
                } else {
                    AppIcon("square-kanban", size: GlassPillTokens.glyphSm)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                }
            }
            .accessibilityIdentifier(ScopePicker.chipTestId)
            .background {
                ScopePickerControl(
                    world: world,
                    mode: .teamBoard,
                    value: value,
                    reason: reason,
                    teamIcons: teamIcons,
                    disabled: disabled,
                    flash: flash,
                    open: $open,
                    hideTrigger: true,
                    title: ScopePicker.SelectCopy.createTitle
                ) { picked in
                    if let boardId = picked.boardId { onPick(boardId) }
                }
                .accessibilityHidden(true)
            }
            if let nextIdentifier {
                Text(nextIdentifier)
                    .font(.expMono(.caption))
                    .foregroundStyle(.ink(TextOpacity.tertiary))
                    .lineLimit(1)
                    .accessibilityIdentifier("issue-draft-next-identifier")
            }
        }
        .task(id: flash) {
            guard let seen = flashSeen else { flashSeen = flash; return }
            guard flash != seen else { return }
            flashSeen = flash
            flashing = true
            try? await Task.sleep(for: .milliseconds(ScopePicker.flashMs))
            flashing = false
        }
    }
}
