import ExpCore
internal import ExponentialUIPrimitives
import ExpPush
import ExpUI
import GRDB
import SwiftUI

// #EXP-1815 (notification-delivery.json SETTINGS): Settings › Notifications,
// pushed off the account page (the phone's Personal settings). The groups are
// `settingsRows` over the account's teams and agents: Sessions (Personal
// Assistant, Temporary sessions), then Team agents (one per team agent, the
// team's name as detail only with more than one team). Each switch writes the
// WHOLE `sourcePrefs` after `toggleSourcePref` (optimistic; a refusal reverts
// and toasts, feedback-states.json). Existing glass rows only.
// #EXP-2549: under them the EMAIL card exactly as web
// (`email-notifications-card.tsx`) and the IDE: one group of the digest
// switch, the per-type switches and Messages from teammates' agents, then
// Delivery (Hourly | Daily digest) and, daily, Send time. #EXP-2973 (EMAIL
// UNAVAILABLE): without a mail transport Messages from teammates' agents stays
// and ONE group says so over the folded setup details and saved preferences. The page renders in
// filter mode inside the settings search.
@MainActor
@Observable
final class NotificationSettingsModel {
    let accountId: String
    /// nil until `notifications.emailPrefs` landed.
    var prefs: NotificationDelivery.SourcePrefs?
    /// #EXP-2549: the email card's prefs (nil until loaded).
    var email: NotificationEmailPrefs?
    var loadFailed = false
    var teams: [NotificationDelivery.SettingsTeam] = []
    var agents: [NotificationDelivery.SettingsAgent] = []
    /// Last write wins: only the newest write may revert.
    @ObservationIgnored private var saveSeq = 0
    @ObservationIgnored private var emailSeq = 0

    init(accountId: String, prefs: NotificationDelivery.SourcePrefs? = nil, email: NotificationEmailPrefs? = nil) {
        self.accountId = accountId
        self.prefs = prefs
        self.email = email
    }

    var groups: [NotificationDelivery.SettingsGroup] {
        NotificationDelivery.settingsRows(teams: teams, agents: agents)
    }

    func isOn(_ key: String) -> Bool {
        NotificationDelivery.sourceAllowed(prefs ?? .init(), key)
    }

    func load(deps: AppDependencies) async {
        loadFailed = false
        do {
            let loaded = try await deps.notificationsApi.emailPrefs(accountId: accountId)
            let stored = loaded.sourcePrefs
            prefs = NotificationDelivery.SourcePrefs(
                assistant: stored?.assistant, temporary: stored?.temporary, agents: stored?.agents
            )
            email = loaded
        } catch {
            loadFailed = true
        }
    }

    func observe(deps: AppDependencies) async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            (
                try TeamEntity.fetchAll(db).map { NotificationDelivery.SettingsTeam(id: $0.id, name: $0.name) },
                try SessionQueries.agents(db: db, teamId: nil).map {
                    NotificationDelivery.SettingsAgent(id: $0.id, teamId: $0.teamId, name: $0.name, role: $0.role)
                }
            )
        }
        do {
            for try await (teams, agents) in observation.values(in: pool) {
                self.teams = teams
                self.agents = agents
            }
        } catch {}
    }

    func toggle(_ key: String, on: Bool, deps: AppDependencies, toaster: Toaster) {
        guard let previous = prefs else { return }
        let next = NotificationDelivery.toggleSourcePref(previous, key: key, on: on)
        prefs = next
        saveSeq += 1
        let seq = saveSeq
        let accountId = accountId
        Task {
            do {
                try await deps.notificationsApi.updateSourcePrefs(
                    accountId: accountId,
                    NotificationSourcePrefs(assistant: next.assistant, temporary: next.temporary, agents: next.agents)
                )
            } catch {
                if seq == saveSeq { prefs = previous }
                toaster.error(
                    FeedbackStates.Errors.title(verb: "update", thing: "notification settings"),
                    description: error.trpcUserMessage
                )
            }
        }
    }

    /// One email-card write: optimistic, a refusal reverts and toasts.
    func updateEmail(
        _ input: UpdateEmailPrefsInput,
        apply: (inout NotificationEmailPrefs) -> Void,
        deps: AppDependencies,
        toaster: Toaster
    ) {
        guard let previous = email else { return }
        var next = previous
        apply(&next)
        email = next
        emailSeq += 1
        let seq = emailSeq
        let accountId = accountId
        Task {
            do {
                try await deps.notificationsApi.updateEmailPrefs(accountId: accountId, input)
            } catch {
                if seq == emailSeq { email = previous }
                toaster.error(
                    FeedbackStates.Errors.title(verb: "update", thing: "notification settings"),
                    description: error.trpcUserMessage
                )
            }
        }
    }
}

/// #EXP-2549: the email card's rows (web `email-notifications-card.tsx`
/// TYPE_ROWS, the IDE's `notifications_prefs.rs`).
enum EmailNotificationsCopy {
    struct TypeRow: Identifiable {
        let type: String
        let label: String
        let hint: String
        var id: String { type }
    }

    static let emailLabel = "Email notifications"
    static let emailHint = "Notifications still unread are bundled into one digest email."
    static let typeRows: [TypeRow] = [
        TypeRow(type: "issue_created", label: "New feedback", hint: "A new issue is filed in your team via the feedback widget."),
        TypeRow(type: "issue_assigned", label: "Assigned to you", hint: "Someone assigns an issue to you."),
        TypeRow(type: "issue_comment", label: "Comments", hint: "New comments on issues you're subscribed to."),
        TypeRow(type: "issue_mention", label: "Mentions", hint: "Someone @mentions you in a description or comment."),
        TypeRow(type: "issue_status_changed", label: "Status changes", hint: "An issue you're subscribed to changes status."),
        TypeRow(type: "pr_opened", label: "Pull request opened", hint: "A PR is opened for an issue you follow."),
        TypeRow(type: "pr_merged", label: "Pull request merged", hint: "A PR for an issue you follow is merged."),
        TypeRow(type: "reporter_reply", label: "Reporter replies", hint: "A widget reporter answered on an issue in your teams."),
        TypeRow(type: "session_blocked", label: "Blocked sessions", hint: "One of your coding sessions hits a rate limit."),
        TypeRow(type: "agent_signed_out", label: "Signed-out agents", hint: "One of your devices loses an agent login."),
    ]
    static let agentMessagesLabel = "Messages from teammates' agents"
    static let agentMessagesHint = "Let other members' agents send you a notification over MCP. Your own agents can always reach you."
    static let deliveryLabel = "Delivery"
    static let deliveryHint = "How often the digest goes out."
    static let digests: [(value: String, label: String)] = [("off", "Hourly digest"), ("daily", "Daily digest")]
    static let sendTimeLabel = "Send time"
    static let sendTimeHint = "Full hours only, in your timezone."
}

struct NotificationSettingsPage: View {
    let accountId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.toaster) private var toaster
    @Environment(\.settingsFilter) private var settingsFilter
    @State private var model: NotificationSettingsModel
    @State private var setupOpen = false
    @State private var savedOpen = false

    init(accountId: String) {
        self.accountId = accountId
        _model = State(initialValue: NotificationSettingsModel(accountId: accountId))
    }

    var body: some View {
        SettingsPageScaffold(
            title: SettingsNav.page("notifications")?.label ?? "Notifications",
            description: SettingsDialog.pageHead("notifications").description,
            spacing: 20
        ) {
            if model.prefs != nil {
                ForEach(model.groups) { group in
                    VStack(alignment: .leading, spacing: 0) {
                        GlassSectionBand(group.band)
                        VStack(spacing: 0) {
                            ForEach(group.rows) { row in
                                GlassToggleRow(
                                    row.label,
                                    description: row.detail,
                                    isOn: Binding(
                                        get: { model.isOn(row.key) },
                                        set: { model.toggle(row.key, on: $0, deps: deps, toaster: toaster) }
                                    )
                                )
                                .padding(.horizontal, 16)
                                .padding(.vertical, 12)
                                .accessibilityIdentifier("source-\(row.key)")
                            }
                        }
                        .glassSection()
                    }
                    .settingsBand(spacing: 20)
                }
                if let email = model.email {
                    emailCard(email)
                }
            } else if model.loadFailed {
                VStack(spacing: 12) {
                    Text(FeedbackStates.Errors.title(verb: "load", thing: "notification settings"))
                        .font(.expSubheadline)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    GlassPill(FeedbackStates.Errors.retry, icon: AppIcons.uiRefresh, mode: .action {
                        Task { await model.load(deps: deps) }
                    })
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
                .glassSection()
                .settingsChrome()
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    GlassSectionBand(NotificationDelivery.Copy.sessionsBand)
                    SkeletonRows(rows: 2, rowHeight: 22, dot: false, dividers: false)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                        .glassSection()
                }
                .settingsChrome()
            }
        }
        .tint(DesignTokens.Palette.primary)
        .task(id: accountId) { await model.load(deps: deps) }
        .task(id: accountId) { await model.observe(deps: deps) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings-notifications-page")
    }

    // MARK: - Email (#EXP-2549)

    @ViewBuilder
    private func emailCard(_ email: NotificationEmailPrefs) -> some View {
        if email.transportConfigured ?? true {
            VStack(spacing: 0) {
                emailRows(email, transport: true)
                GlassDivider()
                agentMessagesRow(email)
            }
            .glassSection()
            .settingsBand(spacing: 20)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("settings-email-notifications")

            VStack(spacing: 0) {
                digestRows(email, transport: true)
            }
            .glassSection()
            .settingsBand(spacing: 20)
        } else {
            agentMessagesRow(email)
                .glassSection()
                .settingsBand(spacing: 20)
            emailUnavailable(email)
        }
    }

    /// notification-delivery.json EMAIL UNAVAILABLE.
    private func emailUnavailable(_ email: NotificationEmailPrefs) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(NotificationDelivery.Copy.emailUnavailable)
                        .font(.expBody)
                        .foregroundStyle(.white)
                    Text(NotificationDelivery.Copy.emailUnavailableHint)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                GlassDivider()
                emailDisclosure(NotificationDelivery.Copy.emailSetup, id: "email-setup-details", isExpanded: $setupOpen)
                if setupOpen {
                    Text(NotificationDelivery.Copy.emailSetupBody)
                        .font(.expSubheadline)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .padding(.horizontal, 16)
                        .padding(.bottom, 12)
                }
                GlassDivider()
                emailDisclosure(NotificationDelivery.Copy.emailSaved, id: "email-saved-preferences", isExpanded: $savedOpen)
            }
            .settingsChrome()
            // A settings search looks into the folded rows too.
            if savedOpen || settingsFilter != nil {
                GlassDivider()
                emailRows(email, transport: false)
                GlassDivider()
                digestRows(email, transport: false)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassSection()
        .settingsBand(spacing: 20)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings-email-unavailable")
    }

    private func emailDisclosure(_ title: String, id: String, isExpanded: Binding<Bool>) -> some View {
        DisclosureHeader(isExpanded: isExpanded) {
            Text(title)
                .font(.expSubheadline.weight(.medium))
                .foregroundStyle(.white)
                .frame(minHeight: 48)
        }
        .primitiveTokens(PrimitiveTokens(mutedForeground: .white.opacity(TextOpacity.tertiary)))
        .padding(.horizontal, 16)
        .accessibilityIdentifier(id)
    }

    @ViewBuilder
    private func emailRows(_ email: NotificationEmailPrefs, transport: Bool) -> some View {
        let typePrefs = email.typePrefs ?? [:]
        emailToggle(EmailNotificationsCopy.emailLabel, hint: EmailNotificationsCopy.emailHint, id: "email-enabled", isOn: email.emailEnabled ?? false) { next in
            model.updateEmail(UpdateEmailPrefsInput(emailEnabled: next), apply: { $0.emailEnabled = next }, deps: deps, toaster: toaster)
        }
        .disabled(!transport)
        ForEach(EmailNotificationsCopy.typeRows) { row in
            GlassDivider()
            emailToggle(row.label, hint: row.hint, id: "type-\(row.type)", isOn: typePrefs[row.type] != false) { next in
                var merged = model.email?.typePrefs ?? [:]
                merged[row.type] = next
                model.updateEmail(UpdateEmailPrefsInput(typePrefs: merged), apply: { $0.typePrefs = merged }, deps: deps, toaster: toaster)
            }
            .disabled(!transport)
        }
    }

    /// EXP-801: a BLOCK, live whatever the email transport says.
    private func agentMessagesRow(_ email: NotificationEmailPrefs) -> some View {
        emailToggle(
            EmailNotificationsCopy.agentMessagesLabel,
            hint: EmailNotificationsCopy.agentMessagesHint,
            id: "allow-agent-messages",
            isOn: email.allowAgentMessages != false
        ) { next in
            model.updateEmail(UpdateEmailPrefsInput(allowAgentMessages: next), apply: { $0.allowAgentMessages = next }, deps: deps, toaster: toaster)
        }
    }

    @ViewBuilder
    private func digestRows(_ email: NotificationEmailPrefs, transport: Bool) -> some View {
        let digestDisabled = !transport || !(email.emailEnabled ?? false)
        let digest = email.digest ?? "off"
        let hour = email.digestHour ?? 9
        GlassPicker(
            items: EmailNotificationsCopy.digests.map { PickerItem(value: $0.value, label: $0.label) },
            mode: .single,
            value: [digest],
            onChange: { picked in
                guard let next = picked.first, next != model.email?.digest else { return }
                model.updateEmail(UpdateEmailPrefsInput(digest: next), apply: { $0.digest = next }, deps: deps, toaster: toaster)
            },
            title: EmailNotificationsCopy.deliveryLabel,
            disabled: digestDisabled
        ) {
            GlassPickerRowLabel(
                EmailNotificationsCopy.deliveryLabel,
                value: EmailNotificationsCopy.digests.first { $0.value == digest }?.label ?? EmailNotificationsCopy.digests[0].label,
                enabled: !digestDisabled,
                subtitle: EmailNotificationsCopy.deliveryHint
            )
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .contentShape(Rectangle())
        }
        .accessibilityIdentifier("email-digest")
        if digest == "daily" {
            GlassDivider()
            GlassPicker(
                items: (0..<24).map { PickerItem(value: $0, label: "\($0):00") },
                mode: .single,
                value: [hour],
                onChange: { picked in
                    guard let next = picked.first, next != model.email?.digestHour else { return }
                    model.updateEmail(UpdateEmailPrefsInput(digestHour: next), apply: { $0.digestHour = next }, deps: deps, toaster: toaster)
                },
                title: EmailNotificationsCopy.sendTimeLabel,
                disabled: digestDisabled
            ) {
                GlassPickerRowLabel(
                    EmailNotificationsCopy.sendTimeLabel,
                    value: "\(hour):00",
                    enabled: !digestDisabled,
                    subtitle: EmailNotificationsCopy.sendTimeHint
                )
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
            }
            .accessibilityIdentifier("email-digest-hour")
        }
    }

    private func emailToggle(_ label: String, hint: String, id: String, isOn: Bool, set: @escaping (Bool) -> Void) -> some View {
        GlassToggleRow(label, description: hint, isOn: Binding(get: { isOn }, set: set))
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .accessibilityIdentifier(id)
    }
}
