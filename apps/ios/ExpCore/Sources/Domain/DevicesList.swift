import Foundation

/// A-16 / EXP-1560: the Devices page card — which group a device sits in,
/// whether it says "No account", which logins wear the attention badge (and
/// what their panel says), which account's panel is open, the update line its `⋯` menu leads with, and how
/// many account icons show. Pure, and byte-locked by
/// `packages/domain-contract/fixtures/devices-list.json` (`cases`), which
/// every mirror replays (`cases`, `accountIcons`, `accountPanelCases`): the TS reference
/// `domain-contract/src/devices-list.ts` (`deviceListRow`), desktop `ui::machines` (`device_attention`), Android
/// `domain/DevicesList.kt`. The fixture's `$comment` holds the rules.
public enum DevicesList {
    /// The fixture's `copy`, byte-identical ×4.
    public enum Copy {
        public static let mine = "My devices"
        public static let team = "Team devices"
        public static let offline = "Offline"
        public static let noAccount = "No account"
        public static let checking = "Checking…"
        public static let addAccount = "Add account"
        public static let updateAvailable = "Update available · v{version}"
        public static let updateQueued = "Update queued: restarts within 10 minutes."
        public static let needsRelogin = "{label} · Needs re-login"
        public static let signedOut = "{label} · Signed out"
        public static let update = "Update"
        public static let signIn = "Sign in"
        /// EXP-1627: the sign-in dialog's title and its ONE muted waiting
        /// line ({device} = the device label, {agent} = the agent label).
        public static let signInTitle = "Sign in"
        public static let signInWaiting = "Waiting for {device} to publish the {agent} sign-in link…"
        public static let limitReached = "{label} · Limit reached"
        public static let deviceActions = "Device actions"
        public static let settings = "Device settings"
        public static let removeFromTeam = "Remove from this team"
        public static let moreAccounts = "More accounts"
        public static let longLivedRefused = "A long-lived login needs a Claude account on this machine."
        /// EXP-1626 PERSIST LOGIN: the account panel's option on an existing
        /// signed-in claude login (`persistLogin` without a token,
        /// `renewPersistedLogin` with one; the account panel only, no renewal
        /// reminder), the sign-in sheet's one muted line in that mode, and
        /// the panel's persisted line.
        public static let persistLogin = "Persist login"
        public static let renewPersistedLogin = "Renew persisted login"
        public static let persistNote = "Persist login keeps this account's runs signed in for 1 year, even if its browser login expires."
        public static let persistedBrowser = "Persisted · usage from the browser login"
        public static let persistedToken = "Persisted · browser login expired, weekly usage only"

        /// `copy.status`: the account panel's warning-tone status line.
        public static func status(_ status: LoginStatus) -> String {
            switch status {
            case .needsRelogin: "Needs re-login"
            case .signedOut: "Signed out"
            case .limit: "Limit reached"
            }
        }
    }

    /// #EXP-2126: the device page's URL (Copy link).
    public static func link(base: String, deviceId: String) -> String {
        "\(base.hasSuffix("/") ? String(base.dropLast()) : base)/devices/\(deviceId)"
    }

    /// #EXP-2519 (`fixture.dangerZone`): the device settings page's Danger
    /// zone, ×4: the band, the row's muted sentence, its destructive button.
    public enum DangerZone {
        public static let band = "Danger zone"
        public static let text = "Remove this device until someone signs in on it again."
        public static let button = "Remove device"
    }

    /// EXP-1560: the card grid's geometry (`fixture.card`), ×4.
    public enum Card {
        public static let minWidth: CGFloat = 320
        public static let gap: CGFloat = 12
        public static let padding: CGFloat = 12
        public static let iconSize: CGFloat = 28
        public static let markSize: CGFloat = 16
        public static let maxAccountIcons = 5
        /// #EXP-1643: the device's own icon leading the card's top row.
        public static let deviceIconSize: CGFloat = 20
        /// #EXP-1643: above and below the account panel's hairline.
        public static let panelGap: CGFloat = 12
    }

    /// An ISO-8601 stamp, with or without fractional seconds.
    public static func parseIso(_ value: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: value) ?? ISO8601DateFormatter().date(from: value)
    }

    /// EXP-1560 `deviceCardColumns`: grid columns for a section `width` wide.
    public static func columns(width: CGFloat) -> Int {
        max(1, Int(((width + Card.gap) / (Card.minWidth + Card.gap)).rounded(.down)))
    }

    /// EXP-1560 `deviceCardAccountIcons`: how many account icons a card
    /// shows, and whether the `⋯` "More accounts" button follows them.
    public struct AccountIcons: Equatable, Sendable {
        public let visible: Int
        public let more: Bool
    }

    public static func accountIcons(count: Int, expanded: Bool) -> AccountIcons {
        if expanded || count <= Card.maxAccountIcons {
            return AccountIcons(visible: count, more: false)
        }
        return AccountIcons(visible: Card.maxAccountIcons - 1, more: true)
    }

    /// #EXP-1643 `openDeviceAccount` (`accountPanelCases`): the login a card's
    /// panel shows. `remembered`, per device on this client: `.none` = this
    /// device was never touched here, `.some(nil)` = closed by hand, a key =
    /// the login opened last. A remembered login that is gone counts as
    /// untouched: the only login when there is exactly one, else nothing.
    public static func openDeviceAccount(loginKeys: [String], remembered: String??) -> String? {
        if case .some(.none) = remembered { return nil }
        if case let .some(.some(key)) = remembered, loginKeys.contains(key) { return key }
        return loginKeys.count == 1 ? loginKeys[0] : nil
    }

    /// EXP-1560 `limitHit`: a FRESH usage window at ≥ 100% (fresh = not
    /// flagged stale and fetched within `AgentUsagePresentation.freshWindow`).
    public static func limitHit(_ usage: AgentUsage?, now: Date = Date()) -> Bool {
        guard let usage, usage.stale != true,
              AgentUsagePresentation.isFresh(fetchedAt: usage.fetchedAt, now: now) else { return false }
        return (usage.windows ?? []).contains { ($0.percent ?? 0) >= 100 }
    }

    /// One login PROFILE the device reported. An agent with no profile adds
    /// nothing (a CLI installed but never signed in is not an item).
    public struct Login: Equatable, Sendable {
        public let agent: String
        public let profileId: String
        /// `AgentAccountsRows.loginLabel` — the email, else the plan, else
        /// the fallback.
        public let label: String
        public let health: AgentAccountHealth
        /// EXP-1560: a fresh usage window at ≥ 100% (`limitHit(_:now:)`).
        public let limitHit: Bool
        /// EXP-1600: when the profile's long-lived claude login ends (ISO);
        /// nil = it holds none.
        public let tokenExpiresAt: String?

        public init(
            agent: String,
            profileId: String,
            label: String,
            health: AgentAccountHealth,
            limitHit: Bool = false,
            tokenExpiresAt: String? = nil
        ) {
            self.agent = agent
            self.profileId = profileId
            self.label = label
            self.health = health
            self.limitHit = limitHit
            self.tokenExpiresAt = tokenExpiresAt
        }

        /// A login sub-row, as the Devices page derives it.
        public init(_ row: AgentProfileUsageRow, now: Date = Date()) {
            self.init(
                agent: row.agent,
                profileId: row.profileId,
                label: AgentAccountsRows.loginLabel(row),
                health: row.health,
                limitHit: DevicesList.limitHit(row.usage, now: now),
                tokenExpiresAt: row.tokenExpiresAt
            )
        }
    }

    public struct Input: Equatable, Sendable {
        public let online: Bool
        /// The caller's own machine (not a teammate's shared server).
        public let mine: Bool
        /// A headless CLI server: the only kind that acts on an update
        /// request (a desktop app updates itself).
        public let server: Bool
        public let registered: Bool
        /// The client's own version compare said the device is behind `latest`.
        public let outdated: Bool
        public let latest: String?
        public let updateQueued: Bool
        /// The machine sent its accounts at least once.
        public let accountsReported: Bool
        public let logins: [Login]
        /// EXP-1600: the clock the renewal reminder reads.
        public let now: Date

        public init(
            online: Bool,
            mine: Bool,
            server: Bool,
            registered: Bool,
            outdated: Bool,
            latest: String?,
            updateQueued: Bool,
            accountsReported: Bool,
            logins: [Login],
            now: Date = Date()
        ) {
            self.online = online
            self.mine = mine
            self.server = server
            self.registered = registered
            self.outdated = outdated
            self.latest = latest
            self.updateQueued = updateQueued
            self.accountsReported = accountsReported
            self.logins = logins
            self.now = now
        }
    }

    public enum Group: String, Equatable, Sendable {
        case online
        case offline
    }

    public enum ItemKind: String, Equatable, Sendable {
        case login
        case update
        case updateQueued = "update_queued"
    }

    /// EXP-1560: a login item's panel status line (`copy.status`).
    public enum LoginStatus: String, Equatable, Sendable {
        case needsRelogin = "needs_relogin"
        case signedOut = "signed_out"
        case limit
    }

    public enum ItemAction: String, Equatable, Sendable {
        case signIn = "sign_in"
        case update
    }

    /// One attention item: a login's badge (+ its panel's status line) or
    /// the update line the card's `⋯` menu leads with.
    public struct AttentionItem: Equatable, Sendable, Identifiable {
        public let kind: ItemKind
        /// Login items only.
        public let agent: String?
        public let profileId: String?
        public let text: String
        public let action: ItemAction?
        /// Login items only (EXP-1560).
        public let status: LoginStatus?

        public var id: String {
            "\(kind.rawValue):\(agent ?? ""):\(profileId ?? "")"
        }

        public init(
            kind: ItemKind,
            agent: String? = nil,
            profileId: String? = nil,
            text: String,
            action: ItemAction?,
            status: LoginStatus? = nil
        ) {
            self.kind = kind
            self.agent = agent
            self.profileId = profileId
            self.text = text
            self.action = action
            self.status = status
        }
    }

    public struct Row: Equatable, Sendable {
        public let group: Group
        public let noAccount: Bool
        public let attention: [AttentionItem]
    }

    /// `deviceListRow`: dead credentials first, then signed-out logins, then
    /// every other login at its limit (never an action), then the update line
    /// (own devices only). EXP-1626: a persisted login is never an item (no
    /// renewal reminder).
    public static func row(_ input: Input) -> Row {
        var attention: [AttentionItem] = []
        let canSignIn = input.mine && input.online
        let templates: [(AgentAccountHealth, String, LoginStatus)] = [
            (.needsRelogin, Copy.needsRelogin, .needsRelogin),
            (.signedOut, Copy.signedOut, .signedOut),
        ]
        for (health, template, status) in templates {
            for login in input.logins where login.health == health {
                attention.append(AttentionItem(
                    kind: .login,
                    agent: login.agent,
                    profileId: login.profileId,
                    text: template.replacingOccurrences(of: "{label}", with: login.label),
                    action: canSignIn ? .signIn : nil,
                    status: status
                ))
            }
        }
        for login in input.logins
        where login.limitHit && login.health != .needsRelogin && login.health != .signedOut {
            attention.append(AttentionItem(
                kind: .login,
                agent: login.agent,
                profileId: login.profileId,
                text: Copy.limitReached.replacingOccurrences(of: "{label}", with: login.label),
                action: nil,
                status: .limit
            ))
        }
        if input.mine {
            if input.updateQueued {
                attention.append(AttentionItem(
                    kind: .updateQueued, text: Copy.updateQueued, action: nil
                ))
            } else if input.outdated, let latest = input.latest, !latest.isEmpty {
                attention.append(AttentionItem(
                    kind: .update,
                    text: Copy.updateAvailable.replacingOccurrences(of: "{version}", with: latest),
                    action: input.server && input.online && input.registered ? .update : nil
                ))
            }
        }
        return Row(
            group: input.online ? .online : .offline,
            noAccount: input.accountsReported && input.logins.isEmpty,
            attention: attention
        )
    }

    // MARK: - #EXP-2582: the Saturated badge and the Lanes section (`fixture.saturated`, `fixture.lanes`)

    /// A genUI Badge's text, variant and (optional) icon.
    public struct Badge: Equatable, Sendable {
        public let text: String
        public let variant: String
        public let icon: String?

        public init(text: String, variant: String, icon: String? = nil) {
            self.text = text
            self.variant = variant
            self.icon = icon
        }
    }

    /// #EXP-2873 (`fixture.signedOut`): a device whose sign-in was ended, ×4.
    public enum SignedOut {
        public static let own = "Sign in again"
        public static let team = "Signed out"
        /// The sign-in page's line when the server ended this app's session.
        public static let session = "Your session expired. Please sign in again."
        public static let title = "This device was signed out"
        public static let server = "Run this on the device to sign in again:"
        public static let app = "Open Exponential on the device and sign in again."
        public static let cloud = "Reset signs it in again, but everything on its disk is lost."
        public static let command = "exponential login --instance {origin}"
    }

    /// The status line of a signed-out device (nil = the usual line).
    public static func signedOutLine(signedOut: Bool, mine: Bool) -> String? {
        guard signedOut else { return nil }
        return mine ? SignedOut.own : SignedOut.team
    }

    public struct SignedOutAlert: Equatable, Sendable {
        public let title: String
        public let body: String
        /// To run on the device, with a copy button.
        public let command: String?
    }

    /// The alert where the viewer's own device opens, by its kind (`cloud` =
    /// a cloud device).
    public static func signedOutAlert(kind: String, origin: String) -> SignedOutAlert {
        if kind == "server" {
            return SignedOutAlert(
                title: SignedOut.title, body: SignedOut.server,
                command: SignedOut.command.replacingOccurrences(of: "{origin}", with: origin)
            )
        }
        return SignedOutAlert(title: SignedOut.title, body: kind == "cloud" ? SignedOut.cloud : SignedOut.app, command: nil)
    }

    /// `fixture.saturated`, ×4.
    public enum Saturated {
        public static let doctorKey = "saturated"
        public static let label = "Saturated"
        public static let variant = "destructive"
        public static let icon = "triangle-alert"
    }

    /// The card's Saturated badge: an online device whose doctor carries the `saturated` row.
    public static func saturatedBadge(online: Bool, doctorKeys: [String]) -> Badge? {
        guard online, doctorKeys.contains(Saturated.doctorKey) else { return nil }
        return Badge(text: Saturated.label, variant: Saturated.variant, icon: Saturated.icon)
    }

    /// `fixture.lanes`, ×4.
    public enum Lanes {
        public static let title = "Lanes"
        public static let running = "Running"
        public static let waiting = "waiting {duration}"
        public static let free = "Free"
        public static let runningIcon = "cpu"
        public static let waitingIcon = "hourglass"
        public static let freeIcons: [String: String] = [
            "ios": "smartphone", "android": "smartphone", "heavy": "cpu", "light": "cpu",
        ]
    }

    /// One row of the Lanes section.
    public struct LaneRow: Equatable, Sendable, Identifiable {
        public let id: Int
        public let title: String
        public let subtitle: String
        public let icon: String
        public let meta: String?
        public let badge: Badge?
    }

    /// `{s}s` under a minute, `{m}m` under an hour, else `{h}h` (+ ` {m}m`).
    public static func laneDuration(_ interval: TimeInterval) -> String {
        let seconds = max(0, Int(interval.rounded(.down)))
        if seconds < 60 { return "\(seconds)s" }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m" }
        let rest = minutes % 60
        return rest > 0 ? "\(minutes / 60)h \(rest)m" : "\(minutes / 60)h"
    }

    /// 1st, 2nd, 3rd, 4th … 11th, 12th, 13th, 21st.
    public static func laneOrdinal(_ n: Int) -> String {
        if (11...13).contains(n % 100) { return "\(n)th" }
        switch n % 10 {
        case 1: return "\(n)st"
        case 2: return "\(n)nd"
        case 3: return "\(n)rd"
        default: return "\(n)th"
        }
    }

    /// The Lanes section's rows (jobs in the device's order, then the free classes) and its count.
    public static func laneRows(_ lanes: [DeviceDoctor.Lane]?, now: Date) -> (count: Int, rows: [LaneRow]) {
        guard let lanes else { return (0, []) }
        func elapsed(_ entry: DeviceDoctor.Lane) -> String {
            laneDuration(now.timeIntervalSince(entry.since.flatMap(parseIso) ?? now))
        }
        let jobs = lanes.filter { $0.state != "free" }
        let free = lanes.filter { $0.state == "free" }
        let rows = (jobs + free).enumerated().map { index, entry -> LaneRow in
            switch entry.state {
            case "running":
                return LaneRow(
                    id: index, title: entry.laneClass, subtitle: entry.owner ?? "", icon: Lanes.runningIcon,
                    meta: elapsed(entry), badge: Badge(text: Lanes.running, variant: "secondary")
                )
            case "waiting":
                return LaneRow(
                    id: index, title: entry.laneClass, subtitle: entry.owner ?? "", icon: Lanes.waitingIcon,
                    meta: Lanes.waiting.replacingOccurrences(of: "{duration}", with: elapsed(entry)),
                    badge: Badge(text: laneOrdinal(entry.place ?? 1), variant: "outline")
                )
            default:
                return LaneRow(
                    id: index, title: entry.laneClass, subtitle: Lanes.free,
                    icon: Lanes.freeIcons[entry.laneClass] ?? Lanes.runningIcon, meta: nil, badge: nil
                )
            }
        }
        return (jobs.count, rows)
    }

    /// The Lanes section as THE genUI tree: one Section (title, count) of
    /// Rows (title, subtitle, icon, meta, the trailing Badge).
    public static func lanesTree(count: Int, rows: [LaneRow]) -> CardJSON {
        func node(_ id: String, _ component: String, _ props: [String: CardJSON], children: [CardJSON]? = nil, slots: [String: CardJSON]? = nil) -> CardJSON {
            var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
            if let children { out["children"] = .array(children) }
            if let slots { out["slots"] = .object(slots) }
            return .object(out)
        }
        let section = "device-lanes"
        return node(section, "Section", ["title": .string(Lanes.title), "count": .number(Double(count))], children: rows.map { row in
            let id = "\(section)-row-\(row.id)"
            var props: [String: CardJSON] = ["title": .string(row.title), "subtitle": .string(row.subtitle), "icon": .string(row.icon)]
            if let meta = row.meta { props["meta"] = .string(meta) }
            let slots = row.badge.map { badge in
                ["trailing": node("\(id)-badge", "Badge", ["text": .string(badge.text), "variant": .string(badge.variant)])]
            }
            return node(id, "Row", props, slots: slots)
        })
    }
}
