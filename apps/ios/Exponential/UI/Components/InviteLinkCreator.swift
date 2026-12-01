import ExpUI
import ExpCore
import SwiftUI

/// The invite-LINK creator (EXP-725) — the one place the app mints an invite,
/// shared by the first-run wizard's step 3 and team settings → Members.
/// Members are unlimited (EXP-2259), so the control always renders.

/// The creator's own card, unless a host card already frames it.
private struct InviteCardChrome: ViewModifier {
    let enabled: Bool

    func body(content: Content) -> some View {
        if enabled { content.glassCard() } else { content }
    }
}

struct InviteLinkCreator: View {
    let accountId: String
    let teamId: String
    /// EXP-1554: inside the wizard's step card (web): no card of its own,
    /// and Generate is the small outline button with the link glyph.
    var embedded: Bool = false
    /// Fired once a link exists — the wizard's trailing button swaps from
    /// "Skip for now" to "Continue" on it.
    var onMinted: () -> Void = {}

    @Environment(AppDependencies.self) private var deps

    @State private var inviteURL: URL?
    @State private var generating = false
    @State private var copied = false
    @State private var shareTarget: ShareTarget?
    /// FEED-79: a failed mint is a toast.
    @Environment(\.toaster) private var toaster
    @State private var copyFlashTask: Task<Void, Never>?

    var body: some View {
        card
            .onDisappear {
                copyFlashTask?.cancel()
                copyFlashTask = nil
            }
            .sheet(item: $shareTarget) { target in
                ActivityShareSheet(items: [target.url])
            }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let inviteURL {
                Text(inviteURL.absoluteString)
                    .font(.expMono(.caption))
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .textSelection(.enabled)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading)

                HStack(spacing: 8) {
                    GlassPill(
                        copied ? OnboardingCopy.inviteCopied : OnboardingCopy.inviteCopy,
                        icon: copied ? AppIcons.uiSelected : AppIcons.uiCopy,
                        mode: .action { copy(inviteURL) }
                    )
                    GlassPill(
                        OnboardingCopy.share,
                        icon: AppIcons.uiShare,
                        mode: .action {
                            shareTarget = ShareTarget(
                                url: inviteURL, text: inviteURL.absoluteString
                            )
                        }
                    )
                    Spacer(minLength: 0)
                }
            } else if embedded {
                GlassPill(
                    OnboardingCopy.inviteGenerate,
                    icon: AppIcons.uiLink,
                    size: .md,
                    mode: .action { Task { await generate() } },
                    enabled: !generating
                )
                .fixedSize()
                .accessibilityIdentifier("invite-generate")
            } else {
                GlassSubmitButton(
                    OnboardingCopy.inviteGenerate,
                    enabled: !generating,
                    loading: generating
                ) {
                    Task { await generate() }
                }
                .accessibilityIdentifier("invite-generate")
            }
        }
        .padding(embedded ? 0 : 16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .modifier(InviteCardChrome(enabled: !embedded))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("invite-link-creator")
    }

    // MARK: - Actions

    private func generate() async {
        guard !generating else { return }
        generating = true
        defer { generating = false }
        do {
            let token = try await deps.teamInvitesApi.create(
                accountId: accountId, teamId: teamId
            )
            let instanceUrl = deps.auth.accounts.first { $0.id == accountId }?.instanceUrl
            guard let url = WebLinks.invite(instanceUrl: instanceUrl, token: token) else {
                toaster.error(FeedbackStates.Errors.title(verb: "create", thing: "the invite link"))
                return
            }
            inviteURL = url
            copied = false
            onMinted()
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "create", thing: "the invite link"),
                description: error.trpcUserMessage
            )
        }
    }

    private func copy(_ url: URL) {
        Platform.copyToPasteboard(url.absoluteString)
        copied = true
        copyFlashTask?.cancel()
        copyFlashTask = Task {
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = false }
        }
    }
}
