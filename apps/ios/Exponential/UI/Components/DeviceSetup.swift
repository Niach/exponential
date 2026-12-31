import ExpUI
import ExpCore
import GRDB
import SwiftUI

/// The ONE device setup block (EXP-725, EXP-1169): point the user at the two
/// places a coding session can actually run. Four hosts render it unchanged:
///
///   1. the first-run wizard's step 4 (create path), via `DevicesStepView`
///   2. the join step after `teamInvites.accept` when the caller owns no
///      machine, via `DevicesStepView` (wizard, invite deep link, team sheet)
///   3. `AddDeviceSheet`, the Devices tab's "Add device" pill
///   4. the coding readiness sheet's server fix, via `AddDeviceSheet`
///
/// Both sub-cards reuse the getting-started checklist's copy (`desktop*` /
/// `server*`), because they are the same two steps said once: download the
/// desktop app, or copy the daemon install one-liner for an always-on box.
///
/// Under the cards, ONLY for the onboarding hosts (`listsDevices`), the
/// caller's OWN registered machines off the synced `devices` shape: the same
/// rows (and the same settings sheet) the Devices tab renders, so a machine
/// that signed in while the step was open shows up here and the trailing
/// button turns from "Skip for now" into "Continue". The Add device sheet
/// opens over the tab that already lists them, so it shows the cards alone.
struct DeviceSetup: View {
    let accountId: String
    /// The onboarding hosts list the caller's machines under the cards; the
    /// Add device sheet does not.
    var listsDevices = true
    /// #EXP-2372: the team the block is shown in (the wizard's team, the
    /// Add device sheet's): the cloud card's `cloud.create {teamId}`.
    var teamId: String? = nil
    /// #EXP-2372: the cloud card's Write the first prompt (THE composer with
    /// this seed); nil = the button does nothing.
    var onFirstPrompt: ((AgentComposerSeed) -> Void)? = nil
    /// A host's trailing button, rendered by the host below this view. The
    /// block only reports whether at least one own machine exists.
    let onDevicesChanged: (Bool) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.openURL) private var openURL
    /// Absent on a host mounted before the team state exists.
    @Environment(TeamState.self) private var teamState: TeamState?
    /// #EXP-2369: a listed cloud device's state (`devicePresence`).
    @Environment(\.cloudDeviceSource) private var cloudSource

    @State private var viewModel: AgentsViewModel?
    /// `teamId`'s slug: the cloud card's starter remote before its
    /// repository row synced (#EXP-2372).
    @State private var teamSlug: String?
    @State private var settingsTarget: DeviceSettingsTarget?
    /// The server card's one-time install token (`devices.createInstallToken`).
    /// Nil until it lands, and after any failed mint: the box then shows the
    /// plain command.
    @State private var installToken: String?
    /// The code field only exists once the command was copied: that is the
    /// moment a CLI code can turn up.
    @State private var commandCopied = false
    @State private var userCode = ""
    @State private var codeBusy = false
    /// FEED-79: a rejected code (used/expired/invalid/other account) is
    /// INPUT, inline under the field; a plain failure (`.failed`) toasts.
    @State private var codeError: DeviceCodeError?
    @Environment(\.toaster) private var toaster
    @State private var codeApproved = false
    /// #EXP-2175: a flipped runner switch wins until the synced row catches up.
    @State private var pendingRunner: [String: RunnerSettings.Settings] = [:]

    /// The sheet's target is the ID only: the sheet reads the LIVE row itself
    /// (EXP-490), so a captured value would only go stale under it.
    private struct DeviceSettingsTarget: Identifiable {
        let id: String
    }

    /// Own machines only. The block never lists a teammate's shared server:
    /// it is about the user's OWN setup.
    private var myDevices: [SteerDevice] {
        viewModel?.devices?.filter(\.isMine) ?? []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            // #EXP-2369: the cloud device's card comes first (none live until
            // the seam has data, #EXP-2363).
            CloudDeviceCreateCard(teamId: teamId, teamSlug: teamSlug, onFirstPrompt: onFirstPrompt)
            desktopCard
            serverCard
            runnerSwitches

            if listsDevices {
                GlassSectionHeader(OnboardingCopy.devicesYours)

                if myDevices.isEmpty {
                    // EXP-1554: web's empty state: the monitor-off glyph over
                    // the muted line, centred, on no card.
                    VStack(spacing: 8) {
                        AppIcon(AppIcons.uiDeviceOffline, size: AppIcon.Size.medium)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                        Text(OnboardingCopy.devicesNone)
                            .font(.expCaption)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                            .multilineTextAlignment(.center)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                } else {
                    // #EXP-2502: the host card's rows, hairline-divided (no
                    // card per row).
                    VStack(spacing: 0) {
                        ForEach(Array(myDevices.enumerated()), id: \.element.id) { index, device in
                            if index > 0 { GlassDivider() }
                            deviceRow(device)
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("onboarding-devices-step")
        .onAppear {
            if viewModel == nil {
                viewModel = AgentsViewModel(
                    accountId: accountId, userId: deps.auth.userId(forAccountId: accountId), db: deps.db
                )
            }
            viewModel?.startObserving()
        }
        .onDisappear {
            viewModel?.stopObserving()
            installToken = nil
            commandCopied = false
            userCode = ""
            codeError = nil
            codeApproved = false
        }
        // Cancelled on disappear, which orphans an in-flight mint.
        .task { await mintInstallTokens() }
        .task(id: teamId) {
            guard let teamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            teamSlug = try? await pool.read { db in try TeamEntity.fetchOne(db, key: teamId)?.slug }
        }
        .onChange(of: myDevices.isEmpty) { _, empty in
            onDevicesChanged(!empty)
        }
        .sheet(item: $settingsTarget) { target in
            if let viewModel {
                // #EXP-2305: the real teams, so the Teams section's pickers
                // work here too (none synced yet = its `noTeams` line).
                DeviceSettingsSheet(
                    viewModel: viewModel, deviceId: target.id, teams: teamState?.teams ?? []
                )
            }
        }
    }

    // MARK: - The runner switches (#EXP-2175, runner-settings.json `onboarding`)

    /// The settings a device's switch starts from (`defaults` fill a null runner).
    private func runnerSettings(_ device: SteerDevice) -> RunnerSettings.Settings {
        pendingRunner[device.deviceId] ?? device.runner
    }

    @ViewBuilder
    private var runnerSwitches: some View {
        let rows = RunnerSettings.runnerOnboardingRows(myDevices.map { device in
            RunnerSettings.Onboarding.Device(
                id: device.deviceId, label: deviceName(device), kind: device.kind, platform: device.platform,
                caps: device.caps ?? [], runnerEnabled: runnerSettings(device).enabled
            )
        })
        if !rows.isEmpty {
            CiSurface(surfaceId: "runner-onboarding", tree: CiRunView.runnerOnboardingTree(rows)) { name, context, payload in
                guard case let .string(deviceId)? = context?["deviceId"],
                      let device = myDevices.first(where: { $0.deviceId == deviceId }) else { return }
                let (next, _) = CiRunView.runnerSettingsAfter(runnerSettings(device), event: name, payload: payload)
                guard let next else { return }
                pendingRunner[deviceId] = next
                Task {
                    if !(await RunnerSettingsSection.write(next, deviceId: deviceId, accountId: accountId, deps: deps, toaster: toaster)) {
                        pendingRunner[deviceId] = nil
                    }
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("runner-onboarding")
            .onChange(of: myDevices.map(\.runner)) { _, _ in pendingRunner = [:] }
        }
    }

    // MARK: - The two install cards

    private var desktopCard: some View {
        installCard(
            icon: AppIcons.uiDevice,
            title: GettingStartedCopy.desktopTitle,
            description: GettingStartedCopy.desktopDescription,
            actionLabel: GettingStartedCopy.desktopAction,
            actionIcon: AppIcons.uiDownload,
            secondary: (DeviceSetupCopy.allPlatforms, { openURL(AppConstants.desktopReleasesUrl) })
        ) {
            openURL(AppConstants.desktopReleasesUrl)
        }
    }

    /// EXP-1169: the same server card on all four clients (web's
    /// `device-setup.tsx` is the reference): the install command in a box with
    /// a copy control, then, once copied, the field that approves the CLI's
    /// device code in place.
    private var serverCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                AppIcon(AppIcons.uiServer, size: AppIcon.Size.medium)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(GettingStartedCopy.serverTitle)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                Spacer(minLength: 8)
            }

            Text(GettingStartedCopy.serverDescription)
                .font(.expCaption)
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)

            if let origin = ServerInstallSnippet.origin(accountId: accountId, auth: deps.auth) {
                commandBox(origin: origin)
            }

            if codeApproved {
                Text(DeviceSetupCopy.approved)
                    .font(.expCaption)
                    .foregroundStyle(.ink)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("device-code-approved")
            } else if commandCopied {
                codeEntry
            }
        }
        // #EXP-2502 (one card level): a plain section of its host's card
        // (the team-setup step card, the Add device sheet), no card of its own.
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func commandBox(origin: String) -> some View {
        CopyCommandLine(
            ServerInstallCommand.displayed(origin: origin, token: installToken), identifier: "install-snippet"
        ) {
            copyInstallCommand(origin: origin)
        }
    }

    private var codeEntry: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(DeviceSetupCopy.codeLabel)
                .font(.expCaption)
                .foregroundStyle(.ink(TextOpacity.secondary))
                .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: 8) {
                GlassTextField(
                    DeviceSetupCopy.codePlaceholder,
                    text: Binding(
                        get: { userCode },
                        set: { typed in
                            userCode = DeviceUserCode.normalize(typed)
                            codeError = nil
                        }
                    ),
                    accessibilityIdentifier: "device-code-field"
                )
                .font(.expMono(.subheadline))
                .textInputAutocapitalization(.characters)
                .autocorrectionDisabled()
                .onSubmit { approveCode() }
                .overlay {
                    if codeError != nil {
                        RoundedRectangle(cornerRadius: DesignTokens.Radius.md)
                            .strokeBorder(DesignTokens.Semantic.red, lineWidth: 1)
                    }
                }

                GlassPill(
                    DeviceSetupCopy.approve,
                    mode: .action { approveCode() },
                    enabled: DeviceUserCode.isComplete(userCode) && !codeBusy
                )
            }

            if let codeError {
                Text(DeviceSetupCopy.message(codeError))
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func installCard(
        icon: String,
        title: String,
        description: String,
        actionLabel: String,
        actionIcon: String? = nil,
        secondary: (label: String, action: () -> Void)? = nil,
        action: @escaping () -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                AppIcon(icon, size: AppIcon.Size.medium)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(title)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                Spacer(minLength: 8)
            }

            Text(description)
                .font(.expCaption)
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)

            // ×4 (polish round): the download action, then the outline
            // "All platforms" link to every release asset (web's
            // `DESKTOP_RELEASES_URL` button).
            HStack(spacing: 8) {
                // EXP-1554: the download is web's PRIMARY button with its
                // glyph.
                if let actionIcon {
                    GlassPill(actionLabel, icon: actionIcon, size: .sm, mode: .action(action), primary: true)
                        .fixedSize()
                } else {
                    GlassPill(actionLabel, size: .sm, mode: .action(action))
                }
                if let secondary {
                    GlassPill(secondary.label, size: .sm, mode: .action(secondary.action))
                        .fixedSize()
                }
            }
        }
        // #EXP-2502 (one card level): a plain section of its host's card
        // (the team-setup step card, the Add device sheet), no card of its own.
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: - Machine rows

    /// The Devices tab's row, minus the launcher and the overflow menu: the
    /// block is about setting a machine up, and its only affordance is opening
    /// the settings sheet to sign an agent in.
    private func deviceRow(_ device: SteerDevice) -> some View {
        Button {
            settingsTarget = DeviceSettingsTarget(id: device.deviceId)
        } label: {
            HStack(spacing: 12) {
                // EXP-924: the owner's pick, else the kind default.
                AppIcon(
                    DeviceIconDisplay.iconName(for: device),
                    size: AppIcon.Size.medium
                )
                .foregroundStyle(.ink(TextOpacity.secondary))

                VStack(alignment: .leading, spacing: 3) {
                    Text(deviceName(device))
                        .font(.expSubheadline.weight(.medium))
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                    statusLine(device)
                    // EXP-1196/1219: a machine reporting a doctor shows the
                    // rows that need attention, not the signed-out line.
                    if let doctor = device.doctor {
                        let rows = DeviceReadiness.attentionRows(doctor, remote: true)
                        if !rows.isEmpty {
                            DeviceReadinessView(compactRows: rows)
                        }
                    }
                }

                Spacer(minLength: 0)
            }
            .padding(.vertical, 12)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .opacity(device.needsAgentSignIn ? 0.6 : 1)
    }

    /// The Devices tab's live/offline caption, minus the update states a
    /// freshly set up machine can never produce (EXP-409: signed-out agents replace "Online"
    /// when nothing is runnable, and annotate it otherwise).
    @ViewBuilder
    private func statusLine(_ device: SteerDevice) -> some View {
        // EXP-1196: with a doctor report its rows say what is missing.
        let signedOut = device.doctor == nil ? device.unauthedAgentIds.joined(separator: ", ") : ""
        let signInNeeded = device.doctor == nil && device.needsAgentSignIn
        HStack(spacing: 5) {
            if let line = DevicesList.signedOutLine(signedOut: device.signedOut, mine: device.isMine) {
                // #EXP-2873: wins over every other state.
                DeviceSignedOutLine(line)
            } else if let badge = cloudSource.presence(device).badge {
                // #EXP-2369: a cloud device that is not running.
                CloudStateBadge(badge: badge)
            } else if device.isOnline {
                Circle()
                    .fill(signInNeeded ? DesignTokens.Semantic.yellow : DesignTokens.Semantic.green)
                    .frame(width: 6, height: 6)
                if signInNeeded {
                    Text("\(signedOut) not signed in")
                } else {
                    Text("Online")
                    if !signedOut.isEmpty {
                        Text("· \(signedOut) not signed in")
                            .foregroundStyle(.ink(TextOpacity.quaternary))
                            .lineLimit(1)
                    }
                }
            } else {
                Text("Offline")
            }
        }
        .font(.expCaption)
        .foregroundStyle(.ink(TextOpacity.tertiary))
    }

    private func deviceName(_ device: SteerDevice) -> String {
        device.deviceLabel.isEmpty ? device.deviceId : device.deviceLabel
    }

    private func copyInstallCommand(origin: String) {
        Platform.copyToPasteboard(ServerInstallCommand.copied(origin: origin, token: installToken))
        commandCopied = true
    }

    /// Mint the install token, and remint whenever it lapses while the block
    /// is visible. Any failure (offline, the mint rate limit) is silent: the
    /// box keeps the plain command.
    private func mintInstallTokens() async {
        while !Task.isCancelled {
            guard let minted = try? await deps.devicesApi.createInstallToken(accountId: accountId),
                  !Task.isCancelled else {
                if !Task.isCancelled { installToken = nil }
                return
            }
            installToken = minted.token
            guard let expiresAt = minted.expiresAtDate else { return }
            try? await Task.sleep(for: .seconds(max(0, expiresAt.timeIntervalSinceNow)))
        }
    }

    /// The /auth/device page's claim + approve, in place.
    private func approveCode() {
        guard !codeBusy, DeviceUserCode.isComplete(userCode) else { return }
        let code = userCode
        codeBusy = true
        codeError = nil
        Task {
            let error = await deps.authApi.approveDeviceCode(accountId: accountId, userCode: code)
            codeBusy = false
            if error == .failed {
                toaster.error(FeedbackStates.Errors.title(verb: "approve", thing: "the code"))
            } else if let error {
                codeError = error
            } else {
                codeApproved = true
            }
        }
    }
}

/// THE copyable command line (the Add device block, the signed-out notice):
/// plain mono lines, the copy control trailing, no box (#EXP-2502).
struct CopyCommandLine: View {
    /// The shown command; `copy` puts the real one on the pasteboard.
    let text: String
    let identifier: String
    let copy: () -> Void
    /// The pasteboard is silent: the copy control shows a check for 1.5s.
    @State private var copyFlash = false
    @State private var copyFlashTask: Task<Void, Never>?

    init(_ text: String, identifier: String, copy: @escaping () -> Void) {
        self.text = text
        self.identifier = identifier
        self.copy = copy
    }

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Text(Self.breakAnywhere(text))
                .font(.expMono(.caption))
                .foregroundStyle(.ink(TextOpacity.secondary))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 6)
                .padding(.trailing, 36)
                .accessibilityIdentifier(identifier)

            Button {
                copy()
                copyFlash = true
                copyFlashTask?.cancel()
                copyFlashTask = Task {
                    try? await Task.sleep(for: .seconds(1.5))
                    if !Task.isCancelled { copyFlash = false }
                }
            } label: {
                AppIcon(copyFlash ? AppIcons.uiCheck : AppIcons.uiCopy, size: AppIcon.Size.small)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(2)
            .accessibilityLabel(DeviceSetupCopy.copyCommand)
            .accessibilityIdentifier("\(identifier)-copy")
        }
        .onDisappear {
            copyFlashTask?.cancel()
            copyFlash = false
        }
    }

    /// The web box wraps with `break-all`: a long token breaks where the line
    /// ends, not at the nearest word boundary (which strands the indent on an
    /// empty line). Text has no such mode, so the DISPLAYED string gets a
    /// zero-width break opportunity after every character. The pasteboard
    /// never sees this string, which is also why the box is not selectable:
    /// the copy control is the one way out.
    private static func breakAnywhere(_ text: String) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false)
            .map { line in line.map(String.init).joined(separator: "\u{200B}") }
            .joined(separator: "\n")
    }
}
