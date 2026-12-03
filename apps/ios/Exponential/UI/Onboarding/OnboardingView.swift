import ExpCore
import ExpUI
import GRDB
import SwiftUI

/// First-run wizard (EXP-8 + EXP-188 + EXP-725), since #EXP-2277 THE team
/// setup flow (`TeamSetupFlow`, team-setup.json) on its `first` or `join`
/// entry: welcome → team → board → people → devices → done, or join →
/// devices → done for an invitee.
///
/// The entry is `TeamSetup.entry`: a pending invite link = join; no team =
/// first; a team the person OWNS = a resumed first; a team they only belong
/// to (a claimed email invite, EXP-630) = join. A wizard opened on an
/// existing team starts at `TeamSetup.resumeStep`. `onboarding.complete` is
/// stamped by the first board (the rest is skippable) and again by the done
/// step's Open, which also flips the local `needsOnboarding` flag that swaps
/// this screen out (AppNavigator). The server also backfills
/// onboardingCompletedAt for users who already have a board in a team
/// (lib/auth/onboarding.ts); `reconcileWithServer` picks that up on appear.
struct OnboardingView: View {
    @Environment(AppDependencies.self) private var deps

    @State private var model: TeamSetupModel?
    /// FEED-79: the team lookup runs on appear, so a failure is quiet (the
    /// Retry); only a failed Retry tap toasts.
    @State private var loadFailed = false
    @Environment(\.toaster) private var toaster
    // Deliberately sticky once set: flipping needsOnboarding swaps this view out.
    @State private var finishing = false

    var body: some View {
        ZStack {
            AppBackground()
            if let model {
                TeamSetupFlow(model: model) { _ in finish() }
                    .id(ObjectIdentifier(model))
            } else if loadFailed {
                VStack(spacing: 24) {
                    GlassSubmitButton(OnboardingCopy.retry) {
                        Task { await resolve(retried: true) }
                    }
                    OnboardingSignedInFooter(email: deps.auth.userEmail) { signOut() }
                }
                .padding(32)
            } else {
                SkeletonRows(dot: false)
                    .frame(maxWidth: CGFloat(TeamSetup.maxWidth))
                    .padding(CGFloat(TeamSetup.phonePadding))
                    .frame(maxHeight: .infinity, alignment: .top)
            }
        }
        .task { await reconcileWithServer() }
        .task {
            openInviteFromCaptureHook()
            await resolve()
        }
        .onChange(of: deps.deepLinkBus.pendingInviteToken) { _, token in
            // #EXP-1632: an invite link opened mid-wizard (the main
            // navigator, which normally routes it, is not mounted yet).
            guard let token, let accountId = deps.auth.activeAccountId else { return }
            _ = deps.deepLinkBus.consumeInvite()
            model = TeamSetupModel(deps: deps, accountId: accountId, entry: .join, inviteToken: token)
        }
    }

    /// Screenshot hook (capture only, #EXP-1632): under `-uiTesting`, the
    /// launch argument `-uiTestingOpenInvite <token>` opens that invite's
    /// join step, as an invite link tapped mid-wizard would.
    private func openInviteFromCaptureHook() {
        guard let token = Self.captureArgument("-uiTestingOpenInvite") else { return }
        deps.deepLinkBus.navigateToInvite(token)
    }

    /// The value after `key` in the launch arguments, under `-uiTesting` only.
    private static func captureArgument(_ key: String) -> String? {
        let arguments = ProcessInfo.processInfo.arguments
        guard arguments.contains("-uiTesting"),
              let keyIndex = arguments.firstIndex(of: key),
              arguments.index(after: keyIndex) < arguments.endIndex
        else { return nil }
        return arguments[arguments.index(after: keyIndex)]
    }

    // MARK: - Entry

    /// Which flow runs, and where (`TeamSetup.entry` + `resumeStep`).
    private func resolve(retried: Bool = false) async {
        guard let accountId = deps.auth.activeAccountId else { return }
        if let token = deps.deepLinkBus.consumeInvite() {
            model = TeamSetupModel(deps: deps, accountId: accountId, entry: .join, inviteToken: token)
            return
        }
        guard model == nil else { return }
        loadFailed = false
        do {
            guard let team = try await deps.teamsApi.getDefault(accountId: accountId) else {
                model = TeamSetupModel(deps: deps, accountId: accountId, entry: .first, step: captureStep())
                return
            }
            let signals = await resumeSignals(accountId: accountId, teamId: team.id)
            let decided = TeamSetup.entry(pendingInvite: false, hasTeam: true, ownsTeam: signals.owns, onboarded: false)
            guard case let .entry(entry) = decided else { return }
            let step = TeamSetup.resumeStep(
                entry,
                hasBoard: signals.board,
                hasPeople: signals.people,
                hasDevices: signals.devices || (entry == .first && signals.ownsDevice)
            )
            model = TeamSetupModel(
                deps: deps, accountId: accountId, entry: entry, step: captureStep() ?? step, team: (team.id, team.name)
            )
        } catch {
            loadFailed = true
            if retried {
                toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "your teams"), description: error.trpcUserMessage)
            }
        }
    }

    private struct ResumeSignals {
        var owns = false
        var board = false
        var people = false
        var devices = false
        var ownsDevice = false
    }

    private func resumeSignals(accountId: String, teamId: String) async -> ResumeSignals {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return ResumeSignals() }
        let userId = deps.auth.userId
        return (try? await pool.read { db in
            let members = try TeamMemberEntity.fetchAll(db).filter { $0.teamId == teamId }
            let invites = try TeamInviteEntity.fetchAll(db).filter { $0.teamId == teamId && $0.acceptedAt == nil }
            let mine = DeviceEntity.listed(try DeviceEntity.fetchAll(db)).filter { $0.userId == userId }
            return ResumeSignals(
                owns: members.contains { $0.userId == userId && $0.role == "owner" },
                board: try BoardEntity.fetchAll(db).contains { $0.teamId == teamId },
                people: !invites.isEmpty || members.contains { $0.userId != userId },
                devices: mine.contains { $0.sharedTeamIds.contains(teamId) },
                ownsDevice: !mine.isEmpty
            )
        }) ?? ResumeSignals()
    }

    /// Screenshot hook (capture only, EXP-725): `-uiTestingOnboardingStep
    /// <step>` parks the wizard on that step once the entry resolved
    /// (`invite` = the people step, the lanes' older name).
    private func captureStep() -> TeamSetup.Step? {
        let value = Self.captureArgument("-uiTestingOnboardingStep")
        return (value == "invite" ? "people" : value).flatMap(TeamSetup.Step.init(rawValue:))
    }

    // MARK: - Actions

    /// Local-only sign-out of the active account — the same teardown the
    /// dead-session gate performs (SessionGate → SyncManager).
    private func signOut() {
        guard let accountId = deps.auth.activeAccountId else { return }
        Task {
            // EXP-1275 (D8 BLOCKING): signing out covers the window.
            await BlockingFeedback.shared.run(FeedbackStates.Blocking.signOut) {
                // #EDE-120: a deliberate sign-out deletes the account's chat store.
                deps.signOutChatStore(accountId: accountId)
                await deps.syncManager.signOut(accountId: accountId)
                deps.auth.signOutLocally(accountId: accountId)
            }
        }
    }

    /// Re-read the session on appear so an account the server already
    /// counts as onboarded leaves this screen.
    private func reconcileWithServer() async {
        guard let accountId = deps.auth.activeAccountId,
              let user = await deps.authApi.fetchSession(accountId: accountId),
              let completedAt = user.onboardingCompletedAt
        else { return }
        deps.auth.markOnboardingCompleted(completedAt)
    }

    /// The done step's Open: the server flag (a skipped board never stamped
    /// it), then the local flip that swaps the wizard out.
    private func finish() {
        guard !finishing, let accountId = deps.auth.activeAccountId else { return }
        finishing = true
        Task {
            try? await deps.onboardingApi.complete(accountId: accountId)
            deps.auth.markOnboardingCompleted(ISO8601DateFormatter().string(from: Date()))
        }
    }
}

/// Every step's footer ×4 (web `SignedInFooter`): muted "Signed in as
/// {email} · Sign out". The wizard is the FIRST authed surface, so a session
/// the server has invalidated must always have this way back to LoginView.
struct OnboardingSignedInFooter: View {
    let email: String?
    let onSignOut: () -> Void

    var body: some View {
        HStack(spacing: 4) {
            if let email, !email.isEmpty {
                Text("Signed in as \(email)")
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .accessibilityIdentifier("onboarding-signed-in-as")
                Text("·")
            }
            Button(OnboardingCopy.signOut, action: onSignOut)
                .buttonStyle(.plain)
                .fixedSize()
        }
        .font(.expCaption)
        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
        .frame(maxWidth: .infinity)
    }
}
