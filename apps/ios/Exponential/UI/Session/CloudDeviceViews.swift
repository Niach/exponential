import ExpCore
import ExpUI
import GRDB
import SwiftUI

// #EXP-2369 (fixtures/cloud-device.json, THE CREATE CARD + THE DEVICE PAGE):
// the cloud device's surfaces, every one fed by ONE typed seam
// (`CloudDeviceSource`). Live (`liveCloudDevices`), the seam reads the synced
// `cloud_devices` rows (`CloudDeviceRows`) and the plan (`cloud.status`), and
// an action is the `cloud.*` mutation; a refusal is the failed-action toast
// with the fixture's copy. The `sg_cloud-device` specimen feeds it the
// fixture's `specimen` views.
//
//   CloudDeviceCreateCard — the FIRST card of the device-setup block: the
//                           tier rows + Create, or the four create steps
//                           (also a running device on a step), or (#EXP-2372)
//                           the first prompt: the starter repository's row
//                           and Write the first prompt, which opens THE
//                           composer on it with the cloud device picked.
//   CloudDeviceBadges     — a cloud card's status line: icon, tier, state.
//   CloudDeviceUsage      — the limit Alert (+ its buttons: Upgrade opens
//                           the pricing page, Use own account the device's
//                           add-account sign-in) and the Usage section's
//                           Meter rows, a genUI surface.
//   DeviceCardMenu        — the card's `⋯` lists `menuItems(state)` first;
//                           Reset and Delete confirm (`cloudDeviceConfirm`).

/// THE seam: the person's own cloud device, a listed device's view, and the
/// actions. The default (no `liveCloudDevices` above) has no data and
/// refuses every action.
struct CloudDeviceSource: Sendable {
    enum Action: Equatable, Sendable {
        /// `teamId` = the team the card was shown in (#EXP-2372: the
        /// starter team when the caller owns it; nil = none).
        case create(tier: String, teamId: String?)
        case suspend, restart, reset, delete

        /// A menu key (`menu[].key`).
        init?(key: String) {
            switch key {
            case "suspend": self = .suspend
            case "restart": self = .restart
            case "reset": self = .reset
            case "delete": self = .delete
            default: return nil
            }
        }

        /// The failed-action toast's title.
        var failure: String {
            let thing = CloudDevice.Copy.title.lowercased()
            switch self {
            case .create: return FeedbackStates.Errors.title(verb: "create", thing: "the \(thing)")
            case .suspend: return FeedbackStates.Errors.title(verb: "suspend", thing: "the \(thing)")
            case .restart: return FeedbackStates.Errors.title(verb: "restart", thing: "the \(thing)")
            case .reset: return FeedbackStates.Errors.title(verb: "reset", thing: "the \(thing)")
            case .delete: return FeedbackStates.Errors.title(verb: "delete", thing: "the \(thing)")
            }
        }

        /// The `cloud.<action>` mutation on a row (nil = not one).
        var api: CloudApi.Action? {
            switch self {
            case .suspend: .suspend
            case .restart: .restart
            case .reset: .reset
            case .delete: .delete
            default: nil
            }
        }
    }

    struct Unavailable: Error {}

    /// Whether the seam has data at all: a plan or a live row (no card else).
    var available: Bool
    /// The plan's tier: the create card's rows preselect it and are not
    /// pickable (nil = pickable, the specimens).
    var planTier: String?
    /// The caller has a plan (`cloud.status` entitlement): THE PLAN STEP's
    /// `entitled` (#EXP-2372).
    var entitled = false
    /// The caller's cloud device (nil = none).
    var mine: @Sendable () -> CloudDevice.View?
    /// A listed device's view by its `devices` ROW id (nil = not a cloud device).
    var view: @Sendable (String) -> CloudDevice.View?
    /// #EXP-2372: the caller's cloud device's row (its machine id, the
    /// starter repository, the session count) for the first prompt.
    var mineEntry: @Sendable () -> CloudDeviceRows.Entry? = { nil }
    var perform: @Sendable (Action) async throws -> Void
    /// Reads the plan again (`cloud.status`): the setup block and the
    /// Devices screen call it when they appear.
    var refresh: @Sendable () async -> Void = {}

    /// No data; every action fails.
    static let none = CloudDeviceSource(available: false, mine: { nil }, view: { _ in nil }, perform: { _ in throw Unavailable() })

    /// Capture only: the fixture's views; `starter` = the device cloned the
    /// starter repository (`specimen.starterRemote`) and ran no session yet.
    static func specimen(mine: CloudDevice.View?, devices: [String: CloudDevice.View] = [:], starter: Bool = false) -> CloudDeviceSource {
        let entry = mine.map { view in
            starter
                ? CloudDeviceRows.Entry(
                    id: "cloud", view: view, deviceId: "cloud", starterRepositoryId: "starter",
                    starterRemote: CloudDevice.Specimen.starterRemote
                )
                : CloudDeviceRows.Entry(id: "cloud", view: view)
        }
        return CloudDeviceSource(
            available: true, mine: { mine }, view: { devices[$0] }, mineEntry: { entry }, perform: { _ in throw Unavailable() }
        )
    }

    /// Runs `action`; a failure is the failed-action toast (a refusal's
    /// message = the fixture's copy).
    @MainActor
    func run(_ action: Action, toaster: Toaster) {
        Task {
            do {
                try await perform(action)
            } catch let error as TrpcError {
                toaster.error(action.failure, description: error.localizedDescription)
            } catch {
                toaster.error(action.failure)
            }
        }
    }
}

private struct CloudDeviceSourceKey: EnvironmentKey {
    static let defaultValue = CloudDeviceSource.none
}

extension EnvironmentValues {
    var cloudDeviceSource: CloudDeviceSource {
        get { self[CloudDeviceSourceKey.self] }
        set { self[CloudDeviceSourceKey.self] = newValue }
    }
}

/// The live seam's state: the synced rows' snapshot and the plan.
@MainActor
@Observable
final class CloudDeviceStore {
    private(set) var snapshot = CloudDeviceRows.Snapshot.empty
    private(set) var entitlement: CloudApi.Status.Entitlement?

    func observe(deps: AppDependencies, accountId: String) async {
        let me = deps.auth.accounts.first { $0.id == accountId }?.userId ?? deps.auth.userId
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in try CloudDeviceRows.fetch(db, me: me) }
        do {
            for try await next in observation.values(in: pool) where next != snapshot {
                snapshot = next
            }
        } catch {}
    }

    /// `cloud.status`: the plan (a failed read keeps the last answer).
    func refresh(api: CloudApi, accountId: String) async {
        guard let status = try? await api.status(accountId: accountId) else { return }
        entitlement = status.entitlement
    }

    func source(deps: AppDependencies, accountId: String) -> CloudDeviceSource {
        let snapshot = snapshot
        let api = deps.cloudApi
        return CloudDeviceSource(
            available: entitlement != nil || snapshot.mine != nil,
            planTier: entitlement?.tier ?? snapshot.mine?.view.tier ?? CloudDevice.defaultTier,
            entitled: entitlement != nil,
            mine: { snapshot.mine?.view },
            view: { snapshot.byDeviceRow[$0]?.view },
            mineEntry: { snapshot.mine },
            perform: { action in
                switch action {
                case let .create(_, teamId):
                    try await api.create(accountId: accountId, teamId: teamId)
                default:
                    guard let call = action.api, let id = snapshot.mine?.id else { throw CloudDeviceSource.Unavailable() }
                    try await api.run(call, id: id, accountId: accountId)
                }
            },
            refresh: { [weak self] in await self?.refresh(api: api, accountId: accountId) }
        )
    }
}

/// Feeds the content the live seam: the synced rows, and the plan read
/// whenever a cloud surface appears (`refresh`).
private struct LiveCloudDevices: ViewModifier {
    let accountId: String
    @Environment(AppDependencies.self) private var deps
    @State private var store = CloudDeviceStore()

    func body(content: Content) -> some View {
        content
            .environment(\.cloudDeviceSource, store.source(deps: deps, accountId: accountId))
            .task(id: accountId) { await store.observe(deps: deps, accountId: accountId) }
    }
}

extension View {
    func liveCloudDevices(accountId: String) -> some View {
        modifier(LiveCloudDevices(accountId: accountId))
    }
}

enum CloudDeviceTone {
    /// A fixture tone (`badges[].tone`) as the semantic colour.
    static func color(_ tone: String) -> Color {
        switch tone {
        case "success": DesignTokens.Semantic.green
        case "info": DesignTokens.Semantic.blue
        case "warning": DesignTokens.Semantic.yellow
        case "danger": DesignTokens.Semantic.red
        default: DesignTokens.Semantic.neutral
        }
    }
}

// MARK: - The create card

/// The device-setup block's first card (`createCard(state, step,
/// firstPrompt)`): `create` = the tier rows and the primary Create,
/// `progress` = the bar over the four steps with the device-readiness marks,
/// `firstPrompt` (#EXP-2372) = the starter repository's row and the primary
/// Write the first prompt, `none` = no card.
struct CloudDeviceCreateCard: View {
    /// The team the card is shown in: `cloud.create {teamId}` (#EXP-2372;
    /// nil = no starter repository).
    var teamId: String? = nil
    /// That team's slug: the starter remote before its repository row synced.
    var teamSlug: String? = nil
    /// Write the first prompt: the host opens THE composer with this seed
    /// (the starter team, repository and the cloud device). nil = inert
    /// (the specimens).
    var onFirstPrompt: ((AgentComposerSeed) -> Void)? = nil

    @Environment(\.cloudDeviceSource) private var source
    @Environment(\.toaster) private var toaster
    /// The picked tier (nil = `defaultTier`).
    @State private var tier: String?

    var body: some View {
        card.task { await source.refresh() }
    }

    @ViewBuilder
    private var card: some View {
        let view = source.mine()
        let entry = source.mineEntry()
        if source.available {
            switch CloudDevice.createCard(state: view?.state, step: view?.step, firstPrompt: entry?.firstPrompt ?? false) {
            case "create":
                chrome { createContent }
            case "progress":
                if let view {
                    chrome { progressContent(view) }
                }
            case "firstPrompt":
                if let entry {
                    chrome { firstPromptContent(entry) }
                }
            default:
                EmptyView()
            }
        }
    }

    /// The section's chrome: the title row, then the content. #EXP-2502 (one
    /// card level): a plain section of its host's card (the team-setup step
    /// card, the Add device sheet), never a card of its own. The tier rows
    /// are radio controls, so they keep their outline.
    private func chrome(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                AppIcon(AppIcons.uiCloud, size: AppIcon.Size.medium)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(CloudDevice.Copy.title)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                Spacer(minLength: 8)
            }
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cloud-device-card")
    }

    private var createContent: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(CloudDevice.tierRows(selected: source.planTier ?? tier), id: \.key) { row in
                Button { tier = row.key } label: {
                    HStack(spacing: 10) {
                        Text(row.label)
                            .font(.expSubheadline.weight(.semibold))
                            .foregroundStyle(.ink)
                        Text(row.spec)
                            .font(.expSubheadline)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                            .lineLimit(1)
                        Spacer(minLength: 8)
                        if row.selected {
                            AppIcon(AppIcons.uiCheck, size: AppIcon.Size.small)
                                .foregroundStyle(.ink)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .contentShape(Rectangle())
                    .glassRow(isActive: row.selected)
                }
                .buttonStyle(.plain)
                .allowsHitTesting(source.planTier == nil)
                .accessibilityAddTraits(row.selected ? .isSelected : [])
                .accessibilityIdentifier("cloud-device-tier-\(row.key)")
            }
            GlassPill(CloudDevice.Copy.create, size: .sm, mode: .action {
                source.run(.create(tier: source.planTier ?? tier ?? CloudDevice.defaultTier, teamId: teamId), toaster: toaster)
            }, primary: true)
            .fixedSize()
            .padding(.top, 2)
            .accessibilityIdentifier("cloud-device-create")
        }
    }

    /// #EXP-2372: ONE row for the starter repository (its remote) and the
    /// primary that opens THE composer on it with the cloud device picked.
    private func firstPromptContent(_ entry: CloudDeviceRows.Entry) -> some View {
        let remote = entry.starterRemote ?? teamSlug.map { CloudDevice.starterRemote(teamSlug: $0) } ?? ""
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                AppIcon(AppIcons.uiRepository, size: AppIcon.Size.small)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(remote)
                    .font(.expSubheadline)
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
            }
            // #EXP-2502: a plain row of the card, no box of its own.
            .padding(.vertical, 4)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("cloud-device-starter")
            GlassPill(CloudDevice.Copy.firstPrompt, size: .sm, mode: .action {
                onFirstPrompt?(AgentComposerSeed(
                    deviceId: entry.deviceId,
                    teamId: entry.starterTeamId ?? teamId,
                    repositoryId: entry.starterRepositoryId
                ))
            }, primary: true)
            .fixedSize()
            .padding(.top, 2)
            .accessibilityIdentifier("cloud-device-first-prompt")
        }
    }

    private func progressContent(_ view: CloudDevice.View) -> some View {
        let progress = CloudDevice.createProgress(state: view.state, step: view.step, queued: view.queued)
        return VStack(alignment: .leading, spacing: 0) {
            AgentUsageTrack(percent: progress.value * 100, severity: .normal)
                .padding(.vertical, 6)
            ForEach(progress.steps, id: \.key) { step in
                HStack(spacing: 8) {
                    mark(step.status)
                        .frame(width: 16, height: 16)
                    Text(step.label)
                        .font(.expSubheadline)
                        .foregroundStyle(.ink(step.status == "pending" ? TextOpacity.tertiary : TextOpacity.primary))
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    if let detail = step.detail {
                        Text(detail)
                            .font(.expCaption)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                            .lineLimit(1)
                    }
                }
                .padding(.vertical, 6)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("cloud-device-step-\(step.key)")
            }
        }
    }

    /// The device-readiness marks: done = check, running = the spinner,
    /// pending = the dashed circle, error = the error mark.
    @ViewBuilder
    private func mark(_ status: String) -> some View {
        switch status {
        case "done":
            AppIcon(AppIcons.uiCheck, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.green)
        case "running":
            InlineSpinner()
        case "error":
            AppIcon(AppIcons.uiError, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.red)
        default:
            AppIcon(AppIcons.ciQueued, size: AppIcon.Size.small)
                .foregroundStyle(.ink(TextOpacity.tertiary))
        }
    }
}

// MARK: - The plan step

/// #EXP-2372 THE PLAN STEP (cloud-device.json `planCases`): the seam for
/// #EXP-2286's Creem trial in the onboarding flow, shown only when a trial is
/// offered to a person without a plan. Nothing offers one yet
/// (`trialOffered` false on every platform), so it draws nothing.
struct CloudPlanStep: View {
    @Environment(\.cloudDeviceSource) private var source
    /// #EXP-2286 turns this on.
    static let trialOffered = false

    var body: some View {
        if CloudDevice.planStep(entitled: source.entitled, trialOffered: Self.trialOffered) {
            // #EXP-2286: the trial offer draws here.
            EmptyView()
        }
    }
}

// MARK: - The device card's pieces

/// A cloud card's status line under the header (which already wears the
/// kind's `cloud` icon and the version): the tier and the state badge.
struct CloudDeviceBadges: View {
    let view: CloudDevice.View
    /// #EXP-2873: the device is signed out, said in place of its state.
    var signedOut = false

    var body: some View {
        HStack(spacing: 6) {
            DeviceTag(CloudDevice.tiers[view.tier]?.label ?? view.tier.uppercased())
            if let line = DevicesList.signedOutLine(signedOut: signedOut, mine: true) {
                DeviceSignedOutLine(line)
            } else if let badge = CloudDevice.stateBadge(state: view.state, queued: view.queued) {
                CloudStateBadge(badge: badge)
            }
        }
    }
}

/// THE state badge (`stateBadge`): the tone dot + its label, the card's
/// status line and, in every device list, a cloud device that is not
/// running (`devicePresence`) in place of the live dot or `Offline`.
struct CloudStateBadge: View {
    let badge: CloudDevice.Badge

    var body: some View {
        HStack(spacing: 5) {
            Circle()
                .fill(CloudDeviceTone.color(badge.tone))
                .frame(width: 6, height: 6)
            Text(badge.label)
        }
        .font(.expCaption)
        .foregroundStyle(.ink(TextOpacity.tertiary))
        .accessibilityIdentifier("cloud-device-state")
    }
}

extension CloudDeviceSource {
    /// #EXP-2369 (PRESENCE IN LISTS, `devicePresence`): a listed device by
    /// its cloud state; a device that is not a cloud device (or whose row is
    /// not synced) keeps the heartbeat. `rowId` = its `devices` row.
    func presence(rowId: String?, online: Bool) -> CloudDevice.Presence {
        let cloud = rowId.flatMap { view($0) }
        return CloudDevice.devicePresence(online: online, cloud: cloud.map { (state: $0.state, queued: $0.queued) })
    }

    func presence(_ device: SteerDevice) -> CloudDevice.Presence {
        // #EXP-2873: signed out = offline, whatever its cloud state.
        presence(rowId: device.signedOut ? nil : device.rowId, online: device.isOnline)
    }
}

/// The limit Alert with its buttons, then the Usage section (a Meter per
/// `usageRows` row): THE genUI components.
struct CloudDeviceUsage: View {
    let view: CloudDevice.View
    /// `ownAccount` = THIS device's add-account sign-in (the Accounts row's
    /// `+`): the person signs their own subscription into it. Specimens: inert.
    var onOwnAccount: () -> Void = {}

    static let alertEvent = "cloud-device-alert"
    /// The limit Alert's testId, here and in the session's composer slot.
    static let limitTestId = "cloud-device-limit"

    var body: some View {
        CiSurface(surfaceId: "cloud-device-usage", tree: Self.tree(view)) { name, context, _ in
            guard name == Self.alertEvent, case let .string(key)? = context?["action"] else { return }
            // The weekly bar's decision (#3931): `upgrade` opens the pricing
            // page, `ownAccount` the device's sign-in; neither is a toast.
            switch key {
            case "upgrade":
                if let url = URL(string: WeeklyUsage.upgradeUrl) { UIApplication.shared.open(url) }
            case "ownAccount":
                onOwnAccount()
            default:
                break
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cloud-device-usage")
    }

    private static func node(
        _ id: String, _ component: String, _ props: [String: CardJSON], children: [CardJSON]? = nil, on: [String: CardJSON]? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
        if let children { out["children"] = .array(children) }
        if let on { out["on"] = .object(on) }
        return .object(out)
    }

    static func tree(_ view: CloudDevice.View) -> CardJSON {
        var children: [CardJSON] = []
        if let alert = CloudDevice.limitAlert(tier: view.tier, activeSeconds: view.activeSeconds, periodEnd: view.periodEnd) {
            children.append(node(limitTestId, "Alert", ["type": .string("warning"), "title": .string(alert.title)]))
            children.append(node("cloud-device-limit-actions", "Toolbar", [:], children: alert.actions.enumerated().map { i, action in
                node("cloud-device-limit-\(action.key)", "Button", [
                    "label": .string(action.label), "size": .string("sm"), "variant": .string(i == 0 ? "default" : "outline"),
                ], on: ["press": .object(["event": .object([
                    "name": .string(alertEvent), "context": .object(["action": .string(action.key)]),
                ])])])
            }))
        }
        let rows = CloudDevice.usageRows(tier: view.tier, activeSeconds: view.activeSeconds, diskBytes: view.diskBytes, busySessions: view.busySessions)
        children.append(node("cloud-device-usage-section", "Section", ["title": .string(CloudDevice.Copy.usage)], children: rows.map { row in
            node("cloud-device-usage-\(row.key)", "Meter", [
                "label": .string(row.label),
                "value": .string(row.value),
                "max": .number(1),
                "segments": .array([.object(["value": .number(row.fraction), "tone": .string(row.tone)])]),
            ])
        }))
        return node("cloud-device-usage", "Stack", ["direction": .string("vertical"), "gap": .string("md")], children: children)
    }
}

/// A Reset or Delete waiting on its confirm.
struct CloudDeviceConfirm: Identifiable {
    let action: String
    var id: String { action }
}

extension CloudDevice.MenuItem {
    /// The menu's glyph by concept.
    var icon: String {
        switch key {
        case "suspend": AppIcons.runPause
        case "restart": AppIcons.uiRefresh
        case "reset": AppIcons.runResume
        default: AppIcons.uiDelete
        }
    }
}

extension View {
    /// The destructive confirm of Reset and Delete (`copy.reset*`, `copy.delete*`).
    func cloudDeviceConfirm(_ item: Binding<CloudDeviceConfirm?>, run: @escaping (String) -> Void) -> some View {
        background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(item: item) { confirm in
                    let reset = confirm.action == "reset"
                    let copy = CloudDevice.Copy.self
                    return GlassAlert(
                        title: reset ? copy.resetTitle : copy.deleteTitle,
                        message: reset ? copy.resetBody : copy.deleteBody,
                        actions: [
                            GlassAlertAction("Cancel", role: .outline, isDefault: true, isCancel: true, id: "cancel") {},
                            GlassAlertAction(reset ? copy.resetConfirm : copy.deleteConfirm, role: .destructive, id: confirm.action) {
                                run(confirm.action)
                            },
                        ]
                    )
                }
        )
    }
}
