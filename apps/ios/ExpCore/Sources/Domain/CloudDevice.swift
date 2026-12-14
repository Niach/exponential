import Foundation

// #EXP-2362 (packages/domain-contract/fixtures/cloud-device.json, THE spec;
// TS reference packages/domain-contract/src/cloud-device.ts): cloud devices.
// The pure rules of the lifecycle (system events, actions and their
// refusals), the limits and the accounting, and what the device page draws,
// replayed by CloudDeviceFixtureTests; every constant and string is the
// fixture's.

public enum CloudDevice {
    public struct Tier: Equatable, Sendable {
        public let label: String
        public let vcpu: Int
        public let vcpuBurst: Int
        public let ramGb: Int
        public let diskGb: Int64
        public let activeHours: Int64
        public let sessions: Int
        public let egressMbit: Int
        public let egressMonthGb: Int64
    }

    public static let states = ["creating", "running", "suspended", "resetting", "failed", "deleted"]
    public static let tiers: [String: Tier] = [
        "s": Tier(label: "S", vcpu: 1, vcpuBurst: 2, ramGb: 2, diskGb: 10, activeHours: 60, sessions: 1, egressMbit: 50, egressMonthGb: 100),
        "m": Tier(label: "M", vcpu: 2, vcpuBurst: 4, ramGb: 4, diskGb: 25, activeHours: 200, sessions: 3, egressMbit: 100, egressMonthGb: 300),
    ]
    public static let throttleMbit = 1
    public static let idleSuspendMinutes = 10
    public static let installTokenMinutes = 15
    public static let hostLostMinutes = 3
    /// `restoreRetry.backoffMinutes`.
    public static let restoreBackoffMinutes = [10, 30, 120]
    private static let hour: Int64 = 3600
    private static let gb: Int64 = 1_000_000_000

    public static let transitions: [String: [String: String]] = [
        "creating": ["booted": "running", "failed": "failed"],
        "running": ["idle": "suspended", "hoursUsedUp": "suspended", "hostLost": "suspended", "crashed": "failed", "restoreFailed": "failed"],
        "suspended": [:],
        "resetting": ["booted": "running", "failed": "failed"],
        "failed": [:],
        "deleted": [:],
    ]
    public static let actions: [String: [String]] = [
        "wake": ["creating", "running", "suspended", "resetting"],
        "suspend": ["running"],
        "restart": ["running", "suspended", "failed"],
        "reset": ["running", "suspended", "failed"],
        "delete": ["creating", "running", "suspended", "resetting", "failed"],
    ]
    public static let actionTargets = ["suspend": "suspended", "restart": "running", "reset": "resetting", "delete": "deleted"]
    public static let bootsFrom: [String: [String]] = [
        "wake": ["suspended"],
        "restart": ["suspended", "failed"],
        "reset": ["running", "suspended", "failed"],
    ]

    public struct Refusal: Equatable, Sendable {
        public let code: String
        public let copy: String
    }

    public static let refusals: [String: Refusal] = [
        "noEntitlement": Refusal(code: "FORBIDDEN", copy: "Cloud devices need a plan"),
        "alreadyExists": Refusal(code: "CONFLICT", copy: "You already have a cloud device"),
        "hoursUsedUp": Refusal(code: "PRECONDITION_FAILED", copy: "Active hours used up · resets {date}"),
        "capacity": Refusal(code: "SERVICE_UNAVAILABLE", copy: "No room for your device right now. Try again in a few minutes."),
        "wrongOwner": Refusal(code: "FORBIDDEN", copy: "Only the device's owner can do that"),
        "notFound": Refusal(code: "NOT_FOUND", copy: "Cloud device not found"),
        "invalidState": Refusal(code: "PRECONDITION_FAILED", copy: "Not possible while the device is {state}"),
    ]
    public static let wakeTriggers = ["sessionSend", "accountLogin"]
    /// `createSteps` (key, label).
    public static let createSteps: [(key: String, label: String)] = [
        ("reserving", "Reserving"), ("booting", "Booting"), ("signingIn", "Signing in"), ("repository", "Repository"),
    ]
    /// `menu` (key, label, destructive).
    public static let menu: [(key: String, label: String, destructive: Bool)] = [
        ("suspend", "Suspend", false), ("restart", "Restart", false), ("reset", "Reset to clean image", true), ("delete", "Delete", true),
    ]

    public struct Badge: Equatable, Sendable {
        public let label: String
        public let tone: String
    }

    public static let badges: [String: Badge] = [
        "creating": Badge(label: "Creating", tone: "info"),
        "queued": Badge(label: "Queued", tone: "info"),
        "running": Badge(label: "Running", tone: "success"),
        "suspended": Badge(label: "Suspended", tone: "neutral"),
        "resetting": Badge(label: "Resetting", tone: "info"),
        "failed": Badge(label: "Failed", tone: "danger"),
    ]
    public static let kindIcons = ["desktop": "monitor", "server": "server", "cloud": "cloud", "phone": "smartphone"]

    /// Fixture `copy`.
    public enum Copy {
        public static let title = "Cloud device"
        public static let usage = "Usage"
        public static let activeHours = "Active hours"
        public static let disk = "Disk"
        public static let sessions = "Sessions"
        public static let hoursValue = "{used} of {limit} h"
        public static let diskValue = "{used} of {limit} GB"
        public static let sessionsValue = "{used} of {limit}"
        public static let hoursUsedUp = "Active hours used up · resets {date}"
        public static let upgrade = "Upgrade to M"
        public static let ownAccount = "Use own account"
        public static let queued = "Queued"
        public static let resetTitle = "Reset to clean image?"
        public static let resetBody = "The disk is replaced with a new one. Nothing on it is kept; hosted repositories clone again."
        public static let resetConfirm = "Reset"
        public static let deleteTitle = "Delete cloud device?"
        public static let deleteBody = "The device, its disk and its backups are deleted."
        public static let deleteConfirm = "Delete"
        public static let create = "Create cloud device"
        public static let tierSpec = "{vcpu} vCPU · {ramGb} GB · {diskGb} GB"
        public static let firstPrompt = "Write the first prompt"
    }

    /// Fixture `starter` (#EXP-2372): the hosted repository a cloud device clones first.
    public enum Starter {
        public static let name = "hello"
        public static let defaultBranch = "main"
        public static let remote = "exp://{team}/hello"
    }

    public static let defaultTier = "s"
    /// The tiers in order (S then M).
    public static let tierKeys = ["s", "m"]

    private static func tier(_ key: String) -> Tier { tiers[key] ?? tiers["s"]! }

    /// RFC 3339 or the Postgres text the shapes deliver
    /// (`2026-11-29 17:59:18.729658+00`): `WireTimestamps`.
    private static func parse(_ iso: String) -> Date {
        WireTimestamps.parse(iso) ?? Date(timeIntervalSince1970: 0)
    }

    private static var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    /// A system event's next state (nil = ignored).
    public static func transition(state: String, event: String) -> String? { transitions[state]?[event] }

    /// After the `failures`-th failed restore of a host-lost device: retry
    /// after `afterMinutes`, or (nil) the device fails.
    public struct RestoreVerdict: Equatable, Sendable {
        public let verdict: String
        public let afterMinutes: Int?
    }

    /// `failures` below 1 counts as the first.
    public static func restoreRetry(failures: Int) -> RestoreVerdict {
        let index = max(failures, 1) - 1
        guard index < restoreBackoffMinutes.count else { return RestoreVerdict(verdict: "failed", afterMinutes: nil) }
        return RestoreVerdict(verdict: "retry", afterMinutes: restoreBackoffMinutes[index])
    }

    public struct ActionInput: Sendable {
        public let action: String
        public let caller: String
        public let state: String?
        public let entitled: Bool
        public let hoursLeft: Bool
        public let capacity: Bool
        public let periodEnd: String

        public init(action: String, caller: String, state: String?, entitled: Bool, hoursLeft: Bool, capacity: Bool, periodEnd: String) {
            self.action = action
            self.caller = caller
            self.state = state
            self.entitled = entitled
            self.hoursLeft = hoursLeft
            self.capacity = capacity
            self.periodEnd = periodEnd
        }
    }

    public enum ActionResult: Equatable, Sendable {
        case ok(state: String, queued: Bool)
        case refused(refusal: String, code: String, message: String)
    }

    private static func refuse(_ refusal: String, _ input: ActionInput) -> ActionResult {
        let spec = refusals[refusal]!
        let message = spec.copy
            .replacingOccurrences(of: "{date}", with: resetsLabel(input.periodEnd))
            .replacingOccurrences(of: "{state}", with: input.state ?? "")
        return .refused(refusal: refusal, code: spec.code, message: message)
    }

    /// What an action does to a member's cloud device: its next state or THE refusal.
    public static func cloudAction(_ input: ActionInput) -> ActionResult {
        let action = input.action
        if action == "create" {
            if !input.entitled { return refuse("noEntitlement", input) }
            if let state = input.state, state != "deleted" { return refuse("alreadyExists", input) }
            if !input.hoursLeft { return refuse("hoursUsedUp", input) }
            return .ok(state: "creating", queued: !input.capacity)
        }
        guard let state = input.state, state != "deleted" else { return refuse("notFound", input) }
        if action != "wake" && input.caller != "owner" { return refuse("wrongOwner", input) }
        if !(actions[action]?.contains(state) ?? false) { return refuse("invalidState", input) }
        if ["wake", "restart", "reset"].contains(action) {
            if !input.entitled { return refuse("noEntitlement", input) }
            if !input.hoursLeft { return refuse("hoursUsedUp", input) }
            if !input.capacity && (bootsFrom[action]?.contains(state) ?? false) { return refuse("capacity", input) }
        }
        let next = action == "wake" ? (state == "suspended" ? "running" : state) : actionTargets[action]!
        return .ok(state: next, queued: false)
    }

    /// Whether a trigger wakes a suspended device (a session send, an account sign-in).
    public static func wakes(_ trigger: String) -> Bool { wakeTriggers.contains(trigger) }

    public static func hoursUsedUp(tier key: String, activeSeconds: Int64) -> Bool {
        activeSeconds >= tier(key).activeHours * hour
    }

    /// Why a running device suspends now (nil = it keeps running).
    public static func suspendDue(
        state: String, tier key: String, busySessions: Int, lastActiveAt: String, now: String, activeSeconds: Int64
    ) -> String? {
        if state != "running" || busySessions > 0 { return nil }
        if hoursUsedUp(tier: key, activeSeconds: activeSeconds) { return "hoursUsedUp" }
        let idle = parse(now).timeIntervalSince(parse(lastActiveAt))
        return idle >= Double(idleSuspendMinutes * 60) ? "idle" : nil
    }

    /// A session start: `start` now or `queue` in the device queue.
    public static func sessionStart(tier key: String, busySessions: Int) -> String {
        busySessions < tier(key).sessions ? "start" : "queue"
    }

    public struct Span: Sendable {
        public let state: String
        public let from: String
        public let to: String?

        public init(state: String, from: String, to: String?) {
            self.state = state
            self.from = from
            self.to = to
        }
    }

    private static func millis(_ iso: String) -> Int64 { Int64((parse(iso).timeIntervalSince1970 * 1000).rounded()) }

    /// Whole seconds in `running` within [periodStart, now].
    public static func activeSeconds(spans: [Span], periodStart: String, now: String) -> Int64 {
        let start = millis(periodStart)
        let end = millis(now)
        var ms: Int64 = 0
        for span in spans where span.state == "running" {
            let from = max(millis(span.from), start)
            let to = min(span.to.map(millis) ?? end, end)
            if to > from { ms += to - from }
        }
        return ms / 1000
    }

    /// The period's end: one calendar month later in UTC, the day clamped.
    public static func periodEnd(_ periodStart: String) -> String {
        let start = parse(periodStart)
        let end = utc.date(byAdding: .month, value: 1, to: start) ?? start
        return ISO8601DateFormatter().string(from: end)
    }

    private static let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]

    /// `{date}` of the reset: `MMM d`, English, UTC.
    public static func resetsLabel(_ date: String) -> String {
        let parts = utc.dateComponents([.month, .day], from: parse(date))
        return "\(months[(parts.month ?? 1) - 1]) \(parts.day ?? 1)"
    }

    /// The VM's egress limit now (Mbit/s).
    public static func egressMbit(tier key: String, bytes: Int64) -> Int {
        let t = tier(key)
        return bytes >= t.egressMonthGb * gb ? throttleMbit : t.egressMbit
    }

    /// Tenths, floored: one decimal below 10, whole from 10.
    private static func amount(_ tenths: Int64) -> String {
        tenths < 100 && tenths % 10 != 0 ? "\(tenths / 10).\(tenths % 10)" : "\(tenths / 10)"
    }

    public struct UsageRow: Equatable, Sendable {
        public let key: String
        public let label: String
        public let value: String
        public let fraction: Double
        public let tone: String
    }

    private static func row(_ key: String, _ label: String, _ value: String, used: Double, limit: Double) -> UsageRow {
        let fraction = (min(1, used / limit) * 100).rounded() / 100
        let tone = fraction >= 1 ? "danger" : fraction >= 0.8 ? "warning" : "neutral"
        return UsageRow(key: key, label: label, value: value, fraction: fraction, tone: tone)
    }

    private static func fill(_ template: String, _ used: String, _ limit: CustomStringConvertible) -> String {
        template.replacingOccurrences(of: "{used}", with: used).replacingOccurrences(of: "{limit}", with: limit.description)
    }

    /// The device page's Usage rows: Active hours, Disk, Sessions.
    public static func usageRows(tier key: String, activeSeconds: Int64, diskBytes: Int64, busySessions: Int) -> [UsageRow] {
        let t = tier(key)
        return [
            row("activeHours", Copy.activeHours, fill(Copy.hoursValue, amount(activeSeconds / 360), t.activeHours),
                used: Double(activeSeconds), limit: Double(t.activeHours * hour)),
            row("disk", Copy.disk, fill(Copy.diskValue, amount(diskBytes / 100_000_000), t.diskGb),
                used: Double(diskBytes), limit: Double(t.diskGb * gb)),
            row("sessions", Copy.sessions, fill(Copy.sessionsValue, "\(busySessions)", t.sessions),
                used: Double(busySessions), limit: Double(t.sessions)),
        ]
    }

    public struct AlertAction: Equatable, Sendable {
        public let key: String
        public let label: String
    }

    public struct LimitAlert: Equatable, Sendable {
        public let title: String
        public let actions: [AlertAction]
    }

    /// The inline Alert once the period's hours are used up (nil = none).
    public static func limitAlert(tier key: String, activeSeconds: Int64, periodEnd: String) -> LimitAlert? {
        guard hoursUsedUp(tier: key, activeSeconds: activeSeconds) else { return nil }
        let own = AlertAction(key: "ownAccount", label: Copy.ownAccount)
        let actions = key == "s" ? [AlertAction(key: "upgrade", label: Copy.upgrade), own] : [own]
        return LimitAlert(title: Copy.hoursUsedUp.replacingOccurrences(of: "{date}", with: resetsLabel(periodEnd)), actions: actions)
    }

    /// The header's state badge (nil = none).
    public static func stateBadge(state: String, queued: Bool) -> Badge? {
        if state == "deleted" { return nil }
        return badges[state == "creating" && queued ? "queued" : state]
    }

    public struct SessionAlert: Equatable, Sendable {
        /// `cloud` | `weekly` | nil (none).
        public let alert: String?
        public let sendDisabled: Bool

        public init(alert: String?, sendDisabled: Bool) {
            self.alert = alert
            self.sendDisabled = sendDisabled
        }
    }

    /// At a session (`sessionAlertCases`): which inline Alert the Dock band
    /// over the composer draws (the cloud one wins) and whether Send is
    /// disabled. `cloud` nil = not a cloud device.
    public static func sessionAlert(
        cloud: (tier: String, activeSeconds: Int64, periodEnd: String)?, weeklyAlert: Bool
    ) -> SessionAlert {
        let isCloud = cloud.map { limitAlert(tier: $0.tier, activeSeconds: $0.activeSeconds, periodEnd: $0.periodEnd) != nil } ?? false
        let alert: String? = isCloud ? "cloud" : weeklyAlert ? "weekly" : nil
        return SessionAlert(alert: alert, sendDisabled: alert != nil)
    }

    public struct Presence: Equatable, Sendable {
        /// Draw the live dot.
        public let online: Bool
        public let muted: Bool
        public let badge: Badge?
        /// A device picker offers it (#EXP-2473: a send wakes a suspended
        /// one); the move rule's `online` for a cloud device.
        public let pickable: Bool

        public init(online: Bool, muted: Bool, badge: Badge?, pickable: Bool) {
            self.online = online
            self.muted = muted
            self.badge = badge
            self.pickable = pickable
        }
    }

    /// A device row in a list (`presenceCases`): a cloud device that is not
    /// running shows its state badge, never online or offline. `cloud` nil =
    /// not a cloud device (or its row is not synced).
    public static func devicePresence(online: Bool, cloud: (state: String, queued: Bool)?) -> Presence {
        guard let cloud, cloud.state != "running" else {
            return Presence(online: online, muted: !online, badge: nil, pickable: online)
        }
        return Presence(
            online: false, muted: false, badge: stateBadge(state: cloud.state, queued: cloud.queued),
            pickable: actions["wake"]?.contains(cloud.state) ?? false
        )
    }

    public struct ProgressStep: Equatable, Sendable {
        public let key: String
        public let label: String
        public let status: String
        public let detail: String?
    }

    public struct CreateProgress: Equatable, Sendable {
        public let value: Double
        public let steps: [ProgressStep]
    }

    /// The create (and reset) card's steps.
    public static func createProgress(state: String, step: String?, queued: Bool) -> CreateProgress {
        // A running device on a step (signing in, cloning the starter
        // repository) shows that step; without one it is all done.
        let at = state == "running" && step == nil ? createSteps.count : (createSteps.firstIndex { $0.key == step } ?? 0)
        let steps = createSteps.enumerated().map { i, s in
            let status = i < at ? "done" : i > at ? "pending" : state == "failed" ? "error" : "running"
            return ProgressStep(key: s.key, label: s.label, status: status, detail: i == at && s.key == "reserving" && queued ? Copy.queued : nil)
        }
        return CreateProgress(value: Double(at) / Double(createSteps.count), steps: steps)
    }

    public struct MenuItem: Equatable, Sendable {
        public let key: String
        public let label: String
        public let destructive: Bool
        public let enabled: Bool
    }

    /// The gear menu, each item enabled where its action is allowed.
    public static func menuItems(state: String) -> [MenuItem] {
        if state == "deleted" { return [] }
        return menu.map { MenuItem(key: $0.key, label: $0.label, destructive: $0.destructive, enabled: actions[$0.key]?.contains(state) ?? false) }
    }

    /// A device's default icon by kind (no icon picked).
    public static func kindIcon(_ kind: String) -> String { kindIcons[kind] ?? kindIcons["desktop"]! }

    public struct TierRow: Equatable, Sendable {
        public let key: String
        public let label: String
        public let spec: String
        public let selected: Bool
    }

    /// The create card's tier rows: S then M, the picked one (else `defaultTier`) selected.
    public static func tierRows(selected: String?) -> [TierRow] {
        let pick = selected ?? defaultTier
        return tierKeys.map { key in
            let t = tier(key)
            let spec = Copy.tierSpec
                .replacingOccurrences(of: "{vcpu}", with: "\(t.vcpu)")
                .replacingOccurrences(of: "{ramGb}", with: "\(t.ramGb)")
                .replacingOccurrences(of: "{diskGb}", with: "\(t.diskGb)")
            return TierRow(key: key, label: t.label, spec: spec, selected: key == pick)
        }
    }

    /// Which card the device-setup block shows: `create`, `progress`,
    /// `firstPrompt` (= `firstPrompt(...)`, #EXP-2372) or `none`.
    public static func createCard(state: String?, step: String?, firstPrompt: Bool = false) -> String {
        guard let state, state != "deleted" else { return "create" }
        if state == "creating" || state == "resetting" { return "progress" }
        if (state == "failed" || state == "running") && step != nil { return "progress" }
        if (state == "running" || state == "suspended") && firstPrompt { return "firstPrompt" }
        return "none"
    }

    // ── #EXP-2372: zero-setup onboarding ──

    /// The card offers the first prompt: a starter repository and no session
    /// on the device yet (ended ones count).
    public static func firstPrompt(starterRepositoryId: String?, sessions: Int) -> Bool {
        starterRepositoryId != nil && sessions == 0
    }

    /// The create step after a boot (`booted`), the guest's register
    /// (`registered`), its clone (`cloned`); server-only, replayed here.
    public static func nextStep(step: String?, event: String, starterTeam: Bool) -> String? {
        switch event {
        case "booted": return step == "reserving" || step == "booting" ? "signingIn" : step
        case "registered": return step == "signingIn" ? (starterTeam ? "repository" : nil) : step
        default: return step == "repository" ? nil : step
        }
    }

    /// The starter repository's remote in a team.
    public static func starterRemote(teamSlug: String) -> String {
        Starter.remote.replacingOccurrences(of: "{team}", with: teamSlug)
    }

    /// The onboarding's plan step (#EXP-2286's Creem trial): shown only when a
    /// trial is offered to a person without a plan; nothing offers one yet.
    public static func planStep(entitled: Bool, trialOffered: Bool) -> Bool { trialOffered && !entitled }

    /// A sign-in can be queued: online, or a suspended cloud device (the
    /// `agent_login` queue wakes it).
    public static func loginReachable(online: Bool, cloudState: String?) -> Bool {
        online || cloudState == "suspended"
    }

    /// THE seam's record (#EXP-2369): what every cloud-device surface reads.
    public struct View: Equatable, Sendable {
        public let tier: String
        public let state: String
        public let queued: Bool
        public let step: String?
        public let activeSeconds: Int64
        public let diskBytes: Int64
        public let busySessions: Int
        public let periodEnd: String

        public init(tier: String, state: String, queued: Bool, step: String?, activeSeconds: Int64, diskBytes: Int64, busySessions: Int, periodEnd: String) {
            self.tier = tier
            self.state = state
            self.queued = queued
            self.step = step
            self.activeSeconds = activeSeconds
            self.diskBytes = diskBytes
            self.busySessions = busySessions
            self.periodEnd = periodEnd
        }
    }

    /// Fixture `specimen`: the views the specimens draw.
    public enum Specimen {
        public static let create: View? = nil
        public static let progress = View(tier: "s", state: "creating", queued: false, step: "signingIn", activeSeconds: 0, diskBytes: 0, busySessions: 0, periodEnd: "2027-01-03T00:00:00Z")
        public static let queued = View(tier: "s", state: "creating", queued: true, step: "reserving", activeSeconds: 0, diskBytes: 0, busySessions: 0, periodEnd: "2027-01-03T00:00:00Z")
        public static let page = View(tier: "s", state: "running", queued: false, step: nil, activeSeconds: 44640, diskBytes: 3_100_000_000, busySessions: 1, periodEnd: "2027-01-03T00:00:00Z")
        public static let limit = View(tier: "s", state: "suspended", queued: false, step: nil, activeSeconds: 216_000, diskBytes: 3_100_000_000, busySessions: 0, periodEnd: "2027-01-03T00:00:00Z")
        public static let cloning = View(tier: "s", state: "running", queued: false, step: "repository", activeSeconds: 120, diskBytes: 0, busySessions: 0, periodEnd: "2027-01-03T00:00:00Z")
        public static let firstPrompt = View(tier: "s", state: "running", queued: false, step: nil, activeSeconds: 180, diskBytes: 1_200_000_000, busySessions: 0, periodEnd: "2027-01-03T00:00:00Z")
        /// The starter repository's remote the `firstPrompt` card shows.
        public static let starterRemote = "exp://acme/hello"
        public static let all: [String: View?] = [
            "create": create, "progress": progress, "queued": queued, "page": page, "limit": limit,
            "cloning": cloning, "firstPrompt": firstPrompt,
        ]
    }
}

extension CloudDevice.LimitAlert {
    /// #EXP-2369 (AT A SESSION): this Alert in THE inline Alert slot over the
    /// composer, drawn by the weekly Alert's own tree (`WeeklyUsage.alertTree`
    /// with `testId` `cloud-device-limit`): the same keys (`upgrade`,
    /// `ownAccount`), the same buttons.
    public var composerAlert: WeeklyAlert {
        WeeklyAlert(
            title: title,
            detail: nil,
            actions: actions.compactMap { action in
                WeeklyAlertAction.Id(rawValue: action.key).map { WeeklyAlertAction(id: $0, label: action.label) }
            }
        )
    }
}
