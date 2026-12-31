import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2277 (team-setup.json): THE team setup flow ×4, evolving the EXP-725
/// wizard. ONE full-screen frame for the first sign-up (`OnboardingView`), a
/// NEW TEAM (Teams `+`, the zero-team empty state) and JOINING (an invite
/// link): `Step n of N · Label` (the collapsed Stepper), the step's card, the
/// Back / Skip for now / primary row, the signed-in footer. newTeam adds the
/// Close: before the team exists it returns, after it opens the new team.
struct TeamSetupFlow: View {
    @State var model: TeamSetupModel
    /// newTeam's Close before the team exists (nil = no Close).
    var onClose: (() -> Void)?
    /// The done step's Open (and newTeam's Close once the team exists).
    let onFinish: (String?) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.motion) private var motion

    var body: some View {
        ZStack {
            AppBackground()
            // #EXP-2766: the step scrolls, its buttons stay pinned at the
            // bottom (above the keyboard; one full-width primary in thumb reach).
            VStack(spacing: 0) {
            GeometryReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        topRow
                        Group {
                            switch model.step {
                            case .welcome: TeamSetupWelcomeStep(model: model)
                            case .team: TeamSetupTeamStep(model: model)
                            case .board: TeamSetupBoardStep(model: model)
                            case .people: TeamSetupPeopleStep(model: model)
                            case .devices:
                                // #EXP-2372: Write the first prompt stamps the
                                // onboarding complete (the done step's Open),
                                // leaves the wizard and opens THE composer.
                                TeamSetupDevicesStep(model: model) { seed in
                                    deps.deepLinkBus.navigateToLaunch(.composer(seed))
                                    onFinish(nil)
                                }
                                // #EXP-2369: the listed cloud devices' state.
                                .liveCloudDevices(accountId: model.accountId)
                            case .done: TeamSetupDoneStep(model: model) { onFinish(model.teamId) }
                            case .join: TeamSetupJoinStep(model: model)
                            }
                        }
                        .id(model.step)
                        .transition(.asymmetric(
                            insertion: .move(edge: .trailing).combined(with: .opacity),
                            removal: .move(edge: .leading).combined(with: .opacity)
                        ))
                        OnboardingSignedInFooter(email: deps.auth.userEmail) { signOut() }
                            .padding(.top, 8)
                    }
                    .padding(CGFloat(TeamSetup.phonePadding))
                    .frame(maxWidth: CGFloat(TeamSetup.maxWidth))
                    .frame(maxWidth: .infinity, minHeight: proxy.size.height, alignment: .top)
                    .animation(motion.standard, value: model.step)
                }
                .scrollDismissesKeyboard(.interactively)
            }
            if model.step != .welcome && model.step != .done {
                navRow
                    .padding(.horizontal, CGFloat(TeamSetup.phonePadding))
                    .padding(.bottom, CGFloat(TeamSetup.phonePadding))
                    .frame(maxWidth: CGFloat(TeamSetup.maxWidth))
                    .frame(maxWidth: .infinity)
            }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(TeamSetup.TestId.frame)
    }

    // MARK: - Chrome

    @ViewBuilder private var topRow: some View {
        if model.progress != nil || onClose != nil {
            HStack(spacing: 8) {
                if let progress = model.progress {
                    Text(progress)
                        .font(.expCaption.weight(.semibold))
                        .foregroundStyle(.ink)
                        .accessibilityIdentifier(TeamSetup.TestId.stepper)
                }
                Spacer(minLength: 0)
                if let onClose {
                    HeaderCircleButton(icon: AppIcons.uiClose, label: TeamSetup.Copy.close) {
                        if model.teamId == nil { onClose() } else { onFinish(model.teamId) }
                    }
                    .accessibilityIdentifier(TeamSetup.TestId.close)
                }
            }
            .frame(minHeight: 32)
        }
    }

    /// Back (ghost, leading), Skip for now (ghost), the primary.
    private var navRow: some View {
        TeamSetupNavRow(
            canGoBack: model.canGoBack,
            skippable: model.showSkip,
            showPrimary: model.showPrimary,
            primaryLabel: model.primaryLabel,
            primaryEnabled: model.primaryEnabled,
            busy: model.busy,
            onBack: { withAnimation(motion.standard) { model.back() } },
            onSkip: { withAnimation(motion.standard) { model.skip() } },
            onPrimary: {
                Task {
                    let before = model.step
                    await model.primary()
                    if model.step != before { await onStepEntered() }
                }
            }
        )
    }

    private func onStepEntered() async {
        if model.step == .done { await model.loadTeamIcon() }
    }

    private func signOut() {
        guard let accountId = deps.auth.activeAccountId else { return }
        Task {
            await BlockingFeedback.shared.run(FeedbackStates.Blocking.signOut) {
                deps.signOutChatStore(accountId: accountId)
                await deps.syncManager.signOut(accountId: accountId)
                deps.auth.signOutLocally(accountId: accountId)
            }
        }
    }
}

// MARK: - Shared pieces

/// #EXP-2766 (phones): the pinned buttons: Back (leading) and Skip for now
/// (trailing) as ghost buttons in a row over ONE full-width primary (#EXP-2973:
/// without a primary, Skip is that full-width button, outlined); every
/// target at least `minTarget` tall.
struct TeamSetupNavRow: View {
    static let minTarget: CGFloat = 48

    let canGoBack: Bool
    let skippable: Bool
    let showPrimary: Bool
    let primaryLabel: String
    let primaryEnabled: Bool
    let busy: Bool
    let onBack: () -> Void
    let onSkip: () -> Void
    let onPrimary: () -> Void

    var body: some View {
        VStack(spacing: 8) {
            if canGoBack || (skippable && showPrimary) {
                HStack(spacing: 4) {
                    if canGoBack {
                        Button(action: onBack) {
                            HStack(spacing: 6) {
                                AppIcon(AppIcons.uiBack, size: AppIcon.Size.small)
                                Text(TeamSetup.Copy.back)
                            }
                            .modifier(GhostLabel())
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)
                        .accessibilityIdentifier(TeamSetup.TestId.back)
                    }
                    Spacer(minLength: 0)
                    if skippable, showPrimary {
                        Button(action: onSkip) {
                            Text(TeamSetup.Copy.skip).modifier(GhostLabel())
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)
                        .accessibilityIdentifier(TeamSetup.TestId.skip)
                    }
                }
            }
            if showPrimary {
                GlassSubmitButton(primaryLabel, enabled: primaryEnabled, loading: busy, action: onPrimary)
                    .frame(minHeight: Self.minTarget)
                    .accessibilityIdentifier(TeamSetup.TestId.advance)
            } else if skippable {
                GlassSubmitButton(TeamSetup.Copy.skip, enabled: !busy, outline: true, action: onSkip)
                    .frame(minHeight: Self.minTarget)
                    .accessibilityIdentifier(TeamSetup.TestId.skip)
            }
        }
    }

    /// A ghost button's label: body text, a ≥ 48 pt whole target.
    private struct GhostLabel: ViewModifier {
        func body(content: Content) -> some View {
            content
                .font(.expBody.weight(.medium))
                .foregroundStyle(.ink)
                .padding(.horizontal, 12)
                .frame(minHeight: TeamSetupNavRow.minTarget)
                .contentShape(Rectangle())
        }
    }
}

/// A step's card: the title (left, semibold) over its content.
struct TeamSetupCard<Content: View>: View {
    let title: String
    /// The capture lanes' anchor (`onboarding-<step>-step`).
    var id = ""
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.exp(size: 18, weight: .semibold))
                .foregroundStyle(.ink)
                .accessibilityAddTraits(.isHeader)
            content()
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassCard()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(id)
    }
}

/// A field's label.
private struct FieldLabel: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.expSubheadline.weight(.medium))
            .foregroundStyle(.ink)
    }
}

/// One list row: glyph, title, muted subtitle, trailing.
private struct TeamSetupRow<Trailing: View>: View {
    let icon: String?
    var leading: AnyView?
    let title: String
    var subtitle: String?
    /// The subtitle in warning tone (a signed-out device).
    var warning = false
    /// Replaces the title line (a device's name + sandbox badge).
    var titleLine: AnyView?
    @ViewBuilder let trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 12) {
            if let leading {
                leading
            } else if let icon {
                AppIcon(icon, size: AppIcon.Size.small)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .frame(width: 20)
            }
            VStack(alignment: .leading, spacing: 2) {
                if let titleLine {
                    titleLine
                } else {
                    Text(title)
                        .font(.expSubheadline)
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                }
                if let subtitle {
                    Text(subtitle)
                        .font(.expCaption)
                        .foregroundStyle(warning ? DesignTokens.Semantic.yellow : .ink(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
            .layoutPriority(1)
            Spacer(minLength: 8)
            trailing()
                .fixedSize()
        }
        .padding(.vertical, 8)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }
}

private func initials(_ name: String) -> String {
    String(name.trimmingCharacters(in: .whitespaces).prefix(2)).uppercased()
}

// MARK: - Welcome

struct TeamSetupWelcomeStep: View {
    let model: TeamSetupModel
    @Environment(\.motion) private var motion

    var body: some View {
        VStack(spacing: 20) {
            AuthBrandHeading(title: TeamSetup.Copy.Welcome.title)
                .padding(.top, 32)
            VStack(spacing: 0) {
                choice(AppIcons.uiAdd, TeamSetup.Copy.Welcome.create, TeamSetup.Copy.Welcome.createHint, id: "team-setup-create") {
                    model.chooseCreate()
                }
                GlassDivider()
                choice(AppIcons.uiLink, TeamSetup.Copy.Welcome.join, TeamSetup.Copy.Welcome.joinHint, id: "team-setup-join") {
                    model.chooseJoin()
                }
            }
        }
    }

    private func choice(_ icon: String, _ title: String, _ hint: String, id: String, action: @escaping () -> Void) -> some View {
        Button { withAnimation(motion.standard) { action() } } label: {
            TeamSetupRow(icon: icon, title: title, subtitle: hint) {
                AppIcon(AppIcons.uiChevronRight, size: 14)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }
}

// MARK: - Team

struct TeamSetupTeamStep: View {
    @Bindable var model: TeamSetupModel

    var body: some View {
        TeamSetupCard(title: model.entry == .newTeam ? TeamSetup.Copy.Team.newTitle : TeamSetup.Copy.Team.title, id: "onboarding-team-step") {
            VStack(alignment: .leading, spacing: 8) {
                FieldLabel(TeamSetup.Copy.Team.name)
                GlassTextField(TeamSetup.Copy.Team.namePlaceholder, text: $model.teamName)
                    .font(.expSubheadline)
                    .accessibilityIdentifier("team-setup-name")
                if let error = model.teamError {
                    Text(error)
                        .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                        .foregroundStyle(DesignTokens.Semantic.red)
                }
                Text(model.slugPreview)
                    .font(.expCaption)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            TeamImageRow(
                iconUrl: nil,
                preview: model.teamImagePreview,
                markSize: CGFloat(TeamSetup.markSize),
                inset: 0,
                enabled: !model.busy,
                onPick: { model.teamImage = $0 },
                onRemove: { model.teamImage = nil }
            )
            if model.offersCopyFrom, let source = model.sourceTeamName {
                // The catalog Switch row; the label wraps (it names the team).
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(TeamSetup.Copy.fill(TeamSetup.Copy.Team.copyFrom, team: source))
                            .font(.expSubheadline.weight(.medium))
                            .foregroundStyle(.ink)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(TeamSetup.Copy.Team.copyFromHint)
                            .font(.expCaption)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 0)
                    GlassToggleRow(nil, isOn: $model.copyFrom)
                        .accessibilityLabel(TeamSetup.Copy.fill(TeamSetup.Copy.Team.copyFrom, team: source))
                        .accessibilityIdentifier("team-setup-copy-from")
                }
            }
        }
        .task { await model.loadCopyFrom() }
    }
}

// MARK: - Board

struct TeamSetupBoardStep: View {
    @Bindable var model: TeamSetupModel

    var body: some View {
        TeamSetupCard(title: TeamSetup.Copy.Board.title, id: "onboarding-board-step") {
            // EXP-862 (#EXP-2349: ONE group ×4, web `BoardIdentityRow` +
            // `BoardPrefixField`): the identity row (glyph, colour, the
            // unlabelled name), a hairline, then the Prefix row.
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    IconPicker(selection: Binding(get: { model.board.icon }, set: { model.board.icon = $0 }), tint: Color(hex: model.board.color))
                    ColorSwatchPicker(selection: Binding(get: { model.board.color }, set: { model.board.color = $0 }))
                    GlassTextField("Name", text: Binding(
                        get: { model.board.name }, set: { model.board.onNameChange($0) }
                    ), bordered: false, verticalPadding: 9, accessibilityIdentifier: "team-setup-board-name")
                    .font(.expSubheadline)
                }
                .padding(.leading, 12)
                .padding(.vertical, 6)
                GlassDivider()
                HStack(spacing: 8) {
                    Text("Prefix")
                        .font(.expSubheadline)
                        .foregroundStyle(.ink(TextOpacity.primary))
                    Spacer(minLength: 8)
                    GlassTextField("API", text: Binding(
                        get: { model.board.prefix }, set: { model.board.onPrefixChange($0) }
                    ), bordered: false, foreground: .ink(TextOpacity.secondary))
                    .font(.expMono(.subheadline))
                    .multilineTextAlignment(.trailing)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.characters)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
            }
            // #EXP-2502 (one card level): the rows are the step card's,
            // hairline-divided, no group frame of their own.
            if let error = model.board.errorText {
                Text(error)
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
            }
            FieldLabel(TeamSetup.Copy.Board.repo)
            RepoChoiceTiles(
                linked: model.linkedRepositories.map { ($0.id, $0.fullName) },
                choice: model.repoChoice,
                hostedName: TeamSetup.slugPreview(model.board.name)
            ) { model.repoChoice = $0 }
            if model.repoChoice == .github, let teamId = model.teamId {
                BoardRepoField(
                    accountId: model.accountId,
                    teamId: teamId,
                    repositoryId: model.board.repositoryId,
                    inlineRepo: model.board.inlineRepo,
                    onSelectRegistry: { model.board.selectRepository($0) },
                    onConnectNew: { model.board.connectRepository($0) },
                    branch: model.board.defaultBranch,
                    onBranchChange: { model.board.defaultBranch = $0 }
                )
            }
        }
        .task { await model.loadLinkedRepositories() }
    }
}

/// #EXP-2766 (team-setup.json BOARD, phones): the repository choice as ONE
/// column of the catalog's ChoiceTiles (the New › Repository page's
/// control): a whole-row target per option, the picked one ringed. The new
/// hosted repository shows the name it will get.
struct RepoChoiceTiles: View {
    /// The team's linked repositories (id, full name).
    let linked: [(id: String, fullName: String)]
    let choice: TeamSetupModel.RepoChoice
    let hostedName: String
    let onChoose: (TeamSetupModel.RepoChoice) -> Void

    var body: some View {
        let options = Self.options(linked: linked, hostedName: hostedName)
        GlassChoiceTiles(
            options.map(\.tile),
            selected: Set(options.firstIndex { $0.choice == choice }.map { [$0] } ?? []),
            multiple: false,
            columns: 1,
            size: .row,
            onToggle: { onChoose(options[$0].choice) }
        ) { _ in EmptyView() }
        .accessibilityIdentifier("team-setup-repo")
    }

    static func options(linked: [(id: String, fullName: String)], hostedName: String) -> [(choice: TeamSetupModel.RepoChoice, tile: GlassChoiceTile)] {
        linked.map { repo in
            (.use(repo.id), GlassChoiceTile(
                label: Prompts.fill(TeamSetup.Copy.Board.repoUse, ["repository": repo.fullName]),
                hasPicture: false, identifier: "team-setup-repo-use-\(repo.id)"
            ))
        } + [
            (.hosted, GlassChoiceTile(label: TeamSetup.Copy.Board.repoHosted, description: hostedName, hasPicture: false, identifier: "team-setup-repo-hosted")),
            (.github, GlassChoiceTile(label: TeamSetup.Copy.Board.repoGithub, hasPicture: false, identifier: "team-setup-repo-github")),
            (.noCode, GlassChoiceTile(label: TeamSetup.Copy.Board.repoNone, hasPicture: false, identifier: "team-setup-repo-none")),
        ]
    }
}

// MARK: - People

struct TeamSetupPeopleStep: View {
    @Bindable var model: TeamSetupModel
    @FocusState private var fieldFocused: Bool

    var body: some View {
        TeamSetupCard(title: TeamSetup.Copy.People.title, id: "onboarding-invite-step") {
            FieldLabel(TeamSetup.Copy.People.emails)
            chipField
            ForEach(model.emails.filter { model.emailError($0) != nil }, id: \.self) { email in
                Text("\(email): \(model.emailError(email) ?? "")")
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
            }
            if !model.suggestions.isEmpty {
                GlassSectionBand(TeamSetup.Copy.People.suggestions, count: model.suggestions.count)
                VStack(spacing: 0) {
                    ForEach(Array(model.suggestions.enumerated()), id: \.element.userId) { index, person in
                        if index > 0 { GlassDivider() }
                        suggestion(person)
                    }
                }
            }
            GlassDivider()
            linkRow
        }
        .task { await model.loadSuggestions() }
    }

    /// The catalog ChipInput: removable chips, then the field (comma, space
    /// or return adds).
    private var chipField: some View {
        FlowLayout(spacing: 6, lineSpacing: 6) {
            ForEach(model.emails, id: \.self) { email in
                HStack(spacing: 4) {
                    Text(email)
                        .font(.expCaption.weight(.medium))
                        .foregroundStyle(model.emailError(email) == nil ? Color.ink : DesignTokens.Semantic.red)
                    Button { model.removeEmail(email) } label: {
                        AppIcon(AppIcons.uiClose, size: 12)
                            .foregroundStyle(.ink(TextOpacity.secondary))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Remove \(email)")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(Capsule().fill(GlassTokens.fillActive))
            }
            TextField(
                "",
                text: $model.emailText,
                prompt: Text(model.emails.isEmpty ? TeamSetup.Copy.People.emailsPlaceholder : "")
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            )
            .font(.expSubheadline)
            .foregroundStyle(.ink)
            .keyboardType(.emailAddress)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .focused($fieldFocused)
            .frame(minWidth: 140)
            .onSubmit { model.commitEmailText() }
            .onChange(of: model.emailText) { _, text in
                if text.contains(where: { $0 == "," || $0 == " " || $0 == "\n" || $0 == ";" }) { model.commitEmailText() }
            }
            .accessibilityIdentifier("team-setup-emails")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
        .glassRow()
        .contentShape(Rectangle())
        .onTapGesture { fieldFocused = true }
    }

    private func suggestion(_ person: SetupPerson) -> some View {
        let ticked = model.tickedPeople.contains(person.userId)
        return Button {
            if ticked { model.tickedPeople.remove(person.userId) } else { model.tickedPeople.insert(person.userId) }
        } label: {
            TeamSetupRow(
                icon: nil,
                leading: AnyView(UserAvatar(image: person.image, initials: initials(person.name), hueKey: person.userId, size: 24)),
                title: person.name,
                subtitle: person.teams.joined(separator: ", ")
            ) {
                ExpCheckbox(checked: ticked)
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(ticked ? .isSelected : [])
        .accessibilityIdentifier("team-setup-person-\(person.userId)")
    }

    private var linkRow: some View {
        TeamSetupRow(icon: AppIcons.uiLink, title: TeamSetup.Copy.People.link, subtitle: model.inviteURL?.absoluteString) {
            GlassPill(
                model.linkCopied ? TeamSetup.Copy.People.copied : TeamSetup.Copy.People.copy,
                icon: model.linkCopied ? AppIcons.uiSelected : AppIcons.uiCopy,
                mode: .action { Task { await model.copyInviteLink() } }
            )
            .fixedSize()
            .accessibilityIdentifier("team-setup-copy-link")
        }
    }
}

// MARK: - Devices

struct TeamSetupDevicesStep: View {
    @Bindable var model: TeamSetupModel
    /// #EXP-2369: a listed cloud device's state (`devicePresence`).
    @Environment(\.cloudDeviceSource) private var cloudSource
    /// #EXP-2372: the cloud card's Write the first prompt (THE composer).
    var onFirstPrompt: ((AgentComposerSeed) -> Void)? = nil

    /// first and join without own devices: the device-setup block.
    private var setupBlock: Bool { model.devicesLoaded && model.deviceRows.isEmpty && model.entry != .newTeam }

    var body: some View {
        Group {
            if setupBlock {
                TeamSetupCard(title: TeamSetup.Copy.Devices.title, id: "onboarding-devices-step") {
                    VStack(alignment: .leading, spacing: 0) {
                        // #EXP-2372 THE PLAN STEP (#EXP-2286): draws nothing yet.
                        CloudPlanStep()
                        DeviceSetup(
                            accountId: model.accountId,
                            teamId: model.teamId,
                            onFirstPrompt: onFirstPrompt,
                            onDevicesChanged: { _ in }
                        )
                    }
                    .liveCloudDevices(accountId: model.accountId)
                }
            } else {
                TeamSetupCard(title: TeamSetup.Copy.fill(TeamSetup.Copy.Devices.shareTitle, team: model.result.team), id: "onboarding-devices-step") {
                    if model.deviceRows.isEmpty {
                        Text(TeamSetup.Copy.Devices.none)
                            .font(.expCaption)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                    }
                    VStack(spacing: 0) {
                        ForEach(model.deviceRows, id: \.deviceId) { row in
                            if let device = model.device(row.deviceId) { deviceRow(row, device) }
                        }
                    }
                    if model.anyDeviceTicked { sandboxAlert }
                }
            }
        }
        .onAppear { model.observeDevices() }
        .onDisappear { model.stopDevices() }
    }

    private func deviceRow(_ row: TeamSetup.DeviceRow, _ device: SteerDevice) -> some View {
        TeamSetupRow(
            icon: DeviceIconDisplay.iconName(for: device),
            title: device.deviceLabel,
            subtitle: DevicesList.signedOutLine(signedOut: device.signedOut, mine: device.isMine) ?? subtitle(device),
            warning: device.signedOut,
            titleLine: row.badge.map { AnyView(SetupDeviceNameLine(deviceId: row.deviceId, name: device.deviceLabel, badge: $0)) }
        ) {
            GlassToggleRow(nil, isOn: Binding(
                get: { row.checked },
                set: { model.setDevice(row.deviceId, shared: $0) }
            ))
            .accessibilityLabel(device.deviceLabel)
            .accessibilityIdentifier("team-setup-device-\(row.deviceId)")
        }
    }

    private func subtitle(_ device: SteerDevice) -> String {
        let platform = switch device.platform {
        case "macos": "macOS"
        case "linux": "Linux"
        case "windows": "Windows"
        default: device.platform?.capitalized ?? ""
        }
        let kind = device.kind == "server" ? "\(platform) server" : platform
        // #EXP-2369: a cloud device that is not running says its state.
        let presence = cloudSource.presence(device)
        let live = presence.badge?.label ?? (presence.online ? "Online" : "Offline")
        return [kind, live].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The sandbox notice: the info glyph, the title over the muted body.
    /// #EXP-2502 (one card level): an inline row of the step card, never a
    /// framed box (web `devices-step.tsx`, desktop `team_setup.rs`).
    private var sandboxAlert: some View {
        HStack(alignment: .top, spacing: 10) {
            AppIcon(AppIcons.uiInfo, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.blue)
            VStack(alignment: .leading, spacing: 4) {
                Text(TeamSetup.Copy.Devices.sandboxTitle)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.ink)
                Text(TeamSetup.Copy.Devices.sandboxBody)
                    .font(.expCaption)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }
}

/// #EXP-2349 (team-setup.json DEVICES): a device row's name line. The
/// sandbox badge = THE catalog Badge (`outline`, its hairline and colours the
/// catalogue's, none of its own), the shield when sandboxed, the `ui-warning`
/// concept else (web `setupBadgeNode`, Android `SetupBadge`, desktop
/// `team_setup.rs`). It never truncates. Compact width (phones): the badge
/// always sits on its own line under the name, so every row shares one
/// layout and no name truncates for it. Regular width: inline after the
/// name, which truncates first.
private struct SetupDeviceNameLine: View {
    let deviceId: String
    let name: String
    let badge: DeviceSandbox.Badge

    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var handle = CiSurfaceHandle()
    /// The Badge's own width (it hugs its text in its horizontal Stack).
    @State private var badgeWidth: CGFloat = 0

    private var badgeId: String { "team-setup-badge-\(deviceId)-badge" }

    var body: some View {
        NameBadgeLayout(badgeWidth: badgeWidth, stacked: sizeClass != .regular) {
            Text(name)
                .font(.expSubheadline)
                .foregroundStyle(.ink)
                .lineLimit(1)
            CiSurface(surfaceId: "team-setup-badge-\(deviceId)", tree: tree, handle: handle) { _, _, _ in }
                .onGeometryChange(for: CGSize.self) { $0.size } action: { _ in
                    if let width = handle.frame(of: badgeId)?.width, width > 0 { badgeWidth = ceil(width) }
                }
                .accessibilityIdentifier("device-sandbox-badge-\(badge.rawValue)")
        }
    }

    private var tree: CardJSON {
        .object([
            "id": .string("team-setup-badge-\(deviceId)"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "gap": .string("none")]),
            "children": .array([.object([
                "id": .string(badgeId),
                "component": .string("Badge"),
                "props": .object([
                    "text": .string(badge.text),
                    "variant": .string("outline"),
                    "icon": .string(badge == .sandboxed ? DeviceSandbox.shieldIcon : "ui-warning"),
                ]),
                "style": .object(["flexShrink": .number(0)]),
            ])]),
        ])
    }
}

/// The name, then the badge at its own width on the same line (the name
/// truncating first); `stacked`: the badge on its own line under the name.
private struct NameBadgeLayout: Layout {
    let badgeWidth: CGFloat
    let stacked: Bool
    var gap: CGFloat = 8
    var lineGap: CGFloat = 4

    private func arrange(_ width: CGFloat, _ subviews: Subviews) -> (name: CGSize, badge: CGSize) {
        // Before the surface's first layout: a stand-in width.
        let badgeWidth = badgeWidth > 0 ? badgeWidth : 112
        let ideal = subviews[0].sizeThatFits(.unspecified)
        let room = width - badgeWidth - gap
        let nameWidth = max(0, min(ideal.width, stacked ? width : room))
        let name = subviews[0].sizeThatFits(ProposedViewSize(width: nameWidth, height: nil))
        let badge = subviews[1].sizeThatFits(ProposedViewSize(width: badgeWidth, height: nil))
        return (CGSize(width: nameWidth, height: name.height), CGSize(width: badgeWidth, height: badge.height))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let a = arrange(width, subviews)
        if stacked { return CGSize(width: min(width, max(a.name.width, a.badge.width)), height: a.name.height + lineGap + a.badge.height) }
        return CGSize(width: min(width, a.name.width + gap + a.badge.width), height: max(a.name.height, a.badge.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let a = arrange(bounds.width, subviews)
        if stacked {
            subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(a.name))
            subviews[1].place(at: CGPoint(x: bounds.minX, y: bounds.minY + a.name.height + lineGap), proposal: ProposedViewSize(a.badge))
        } else {
            let height = max(a.name.height, a.badge.height)
            subviews[0].place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(a.name))
            subviews[1].place(
                at: CGPoint(x: bounds.minX + a.name.width + gap, y: bounds.minY + (height - a.badge.height) / 2),
                proposal: ProposedViewSize(a.badge)
            )
        }
    }
}

// MARK: - Done

struct TeamSetupDoneStep: View {
    let model: TeamSetupModel
    let onOpen: () -> Void

    @Environment(AppDependencies.self) private var deps
    @State private var gettingStarted = GettingStartedProgress()

    private var next: [GettingStarted.Entry] {
        Array(gettingStarted.entries.filter { !$0.done }.prefix(3))
    }

    var body: some View {
        VStack(spacing: 16) {
            VStack(spacing: 12) {
                TeamAvatar(iconUrl: model.teamIconUrl, size: CGFloat(TeamSetup.markSize))
                    .foregroundStyle(.ink)
                Text(TeamSetup.Copy.fill(TeamSetup.Copy.Done.title, team: model.result.team))
                    .font(.exp(size: 24, weight: .bold))
                    .foregroundStyle(.ink)
                    .multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 24)

            if !model.doneRows.isEmpty {
                VStack(spacing: 0) {
                    GlassSectionBand(TeamSetup.Copy.Done.setUp)
                    ForEach(Array(model.doneRows.enumerated()), id: \.offset) { index, row in
                        if index > 0 { GlassDivider() }
                        TeamSetupRow(icon: AppIcons.uiSuccess, title: row.title, subtitle: row.subtitle) { EmptyView() }
                    }
                }
            }
            if !next.isEmpty {
                VStack(spacing: 0) {
                    GlassSectionBand(TeamSetup.Copy.Done.next)
                    ForEach(Array(next.enumerated()), id: \.element.id) { index, entry in
                        if index > 0 { GlassDivider() }
                        Button(action: onOpen) {
                            TeamSetupRow(icon: GettingStartedRow.icon(entry.key), title: GettingStarted.title(entry.key)) {
                                AppIcon(AppIcons.uiChevronRight, size: 14)
                                    .foregroundStyle(.ink(TextOpacity.tertiary))
                            }
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            GlassSubmitButton(TeamSetup.Copy.fill(TeamSetup.Copy.Done.open, team: model.result.team), action: onOpen)
                .accessibilityIdentifier(TeamSetup.TestId.advance)
        }
        .task(id: model.teamId) {
            if let teamId = model.teamId { gettingStarted.bind(accountId: model.accountId, teamId: teamId, deps: deps) }
            await model.loadTeamIcon()
        }
        .onDisappear { gettingStarted.stop() }
    }
}

// MARK: - Join

struct TeamSetupJoinStep: View {
    @Bindable var model: TeamSetupModel

    var body: some View {
        Group {
            if model.inviteToken != nil {
                preview
            } else {
                TeamSetupCard(title: TeamSetup.Copy.Welcome.join) {
                    FieldLabel(TeamSetup.Copy.Join.link)
                    GlassTextField(TeamSetup.Copy.Join.linkPlaceholder, text: $model.joinLink)
                        .font(.expSubheadline)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .accessibilityIdentifier("team-setup-join-link")
                    if let error = model.joinError {
                        Text(error)
                            .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                            .foregroundStyle(DesignTokens.Semantic.red)
                    }
                }
            }
        }
        .task { await model.loadInvite() }
    }

    /// The invite preview: the mark, `Join {team}`, who invited, the members.
    private var preview: some View {
        VStack(spacing: 10) {
            if let invite = model.invite {
                TeamAvatar(iconUrl: invite.teamIconUrl, size: CGFloat(TeamSetup.markSize))
                    .foregroundStyle(.ink)
                Text(TeamSetup.Copy.fill(TeamSetup.Copy.Join.title, team: invite.teamName))
                    .font(.exp(size: 20, weight: .bold))
                    .foregroundStyle(.ink)
                    .multilineTextAlignment(.center)
                if let inviter = invite.inviterName {
                    Text(Prompts.fill(TeamSetup.Copy.Join.invitedBy, ["inviter": inviter]))
                        .font(.expSubheadline)
                        .foregroundStyle(.ink(TextOpacity.secondary))
                }
                if let members = invite.members, !members.isEmpty {
                    HStack(spacing: -6) {
                        ForEach(Array(members.prefix(5).enumerated()), id: \.offset) { _, member in
                            UserAvatar(image: member.image, initials: initials(member.name), hueKey: member.name, size: 24)
                                .overlay(Circle().strokeBorder(Color(dark: .black.opacity(0.6), light: .white), lineWidth: 1.5))
                        }
                        let more = (invite.memberCount ?? members.count) - min(members.count, 5)
                        if more > 0 {
                            Text("+\(more)")
                                .font(.expCaption.weight(.medium))
                                .foregroundStyle(.ink(TextOpacity.secondary))
                                .padding(.leading, 10)
                        }
                    }
                }
                if model.inviteExpired {
                    notice(TeamSetup.Copy.Join.expired)
                } else if model.inviteUsed {
                    notice(TeamSetup.Copy.Join.used)
                }
            } else if let error = model.inviteError {
                AppIcon(AppIcons.uiWarning, size: AppIcon.Size.medium)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(error)
                    .font(.expSubheadline)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .multilineTextAlignment(.center)
            } else {
                SkeletonRows(dot: false)
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity)
        .glassCard()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("invite-accept-card")
    }

    private func notice(_ text: String) -> some View {
        HStack(spacing: 8) {
            AppIcon(AppIcons.uiWarning, size: AppIcon.Size.small)
            Text(text).font(.expSubheadline)
        }
        .foregroundStyle(.ink(TextOpacity.secondary))
        .padding(.top, 4)
    }
}
