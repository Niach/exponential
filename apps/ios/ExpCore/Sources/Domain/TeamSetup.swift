import Foundation

// #EXP-2277 (packages/domain-contract/fixtures/team-setup.json): the pure
// rules of the ONE first-run / new-team / join flow (TS reference
// packages/domain-contract/src/team-setup.ts), replayed by
// TeamSetupFixtureTests; every string is the fixture's `copy`.

public enum TeamSetup {
    public enum Entry: String, Sendable, Equatable, CaseIterable {
        case first, newTeam, join
    }

    public enum Step: String, Sendable, Equatable, CaseIterable {
        case welcome, team, board, people, devices, done, join
    }

    /// Fixture `frame`, `maxSuggestions`, `teamImage`.
    public static let maxWidth = 560
    public static let phonePadding = 16
    public static let maxSuggestions = 8
    public static let markSize = 40

    /// Fixture `testIds`.
    public enum TestId {
        public static let frame = "team-setup"
        public static let stepper = "team-setup-stepper"
        public static let advance = "onboarding-advance"
        public static let skip = "team-setup-skip"
        public static let back = "team-setup-back"
        public static let close = "team-setup-close"
    }

    /// Fixture `copy`, verbatim.
    public enum Copy {
        public static let progress = "Step {n} of {total}"
        public static let skip = "Skip for now"
        public static let continueLabel = "Continue"
        public static let back = "Back"
        public static let close = "Close"
        public static let signedIn = "Signed in as {email}"
        public static let signOut = "Sign out"

        public static func stepLabel(_ step: Step) -> String {
            switch step {
            case .team: "Team"
            case .board: "Board"
            case .people: "People"
            case .devices: "Devices"
            case .join: "Join"
            case .welcome, .done: ""
            }
        }

        public enum Welcome {
            public static let title = "Welcome to Exponential"
            public static let create = "Create a team"
            public static let createHint = "Your own boards, devices and agents"
            public static let join = "Join a team"
            public static let joinHint = "Paste an invite link"
        }

        public enum Team {
            public static let title = "Create a team"
            public static let newTitle = "New team"
            public static let name = "Team name"
            public static let namePlaceholder = "e.g. Acme Inc"
            public static let image = "Team image"
            public static let copyFrom = "Use my devices and repositories from {team}"
            public static let copyFromHint = "Repositories are linked, devices are pre-selected"
            public static let create = "Create team"
        }

        public enum Board {
            public static let title = "Create your first board"
            public static let subtitle = "Boards hold your issues. Connect a GitHub repository to code on them. Everything can be changed later."
            public static let repo = "Code"
            public static let repoUse = "Use {repository}"
            public static let repoHosted = "New repository on Exponential"
            public static let repoGithub = "Link a GitHub repository"
            public static let repoNone = "No code yet"
            public static let create = "Create board"
        }

        public enum People {
            public static let title = "Invite your teammates"
            public static let subtitle = "Teammates share boards, reviews and the inbox. You can also invite people later from team settings."
            public static let emails = "Invite by email"
            public static let emailsPlaceholder = "name@company.com"
            public static let suggestions = "From your other teams"
            public static let link = "Invite link"
            public static let generate = "Generate invite link"
            public static let copy = "Copy link"
            public static let copied = "Copied"
            public static let sendOne = "Send 1 invite"
            public static let sendMany = "Send {n} invites"
        }

        public enum Devices {
            public static let title = "Set up your devices"
            public static let shareTitle = "Share your devices with {team}"
            public static let yours = "Your devices"
            public static let none = "No devices yet. Sign in on the desktop app or a server and it shows up here."
            public static let sandboxTitle = "Teammates run sandboxed"
            public static let sandboxBody = "Their sessions see only their worktree and the public internet. Change it per device in Devices."
            public static let shareOne = "Share 1 device"
            public static let shareMany = "Share {n} devices"
        }

        public enum Done {
            public static let title = "{team} is ready"
            public static let setUp = "Set up"
            public static let next = "Next in Getting started"
            public static let open = "Open {team}"
            public static let board = "Board {prefix}"
            public static let invitesOne = "1 invite sent"
            public static let invitesMany = "{n} invites sent"
            public static let devicesOne = "{device} shared"
            public static let devicesMany = "{n} devices shared"
            public static let sandboxed = "Sandboxed"
            public static let joined = "Joined {team}"
        }

        public enum Join {
            public static let title = "Join {team}"
            public static let invitedBy = "{inviter} invited you"
            public static let accept = "Join {team}"
            public static let expired = "This invite has expired"
            public static let used = "This invite has already been used"
            public static let link = "Invite link"
            public static let linkPlaceholder = "Paste an invite link"
        }

        /// `Step {n} of {total} · {label}` (the phones' collapsed Stepper).
        public static func progress(entry: Entry, step: Step) -> String? {
            let steps = stepperSteps(entry)
            guard let index = steps.firstIndex(of: step) else { return nil }
            let head = Prompts.fill(progress, ["n": String(index + 1), "total": String(steps.count)])
            return "\(head) · \(stepLabel(step))"
        }

        public static func fill(_ template: String, team: String) -> String {
            Prompts.fill(template, ["team": team])
        }
    }

    // MARK: - Entries and steps

    public enum EntryOrNone: Equatable, Sendable {
        case entry(Entry)
        case none
    }

    /// Which flow the onboarding cover runs (`none` = open the team).
    public static func entry(pendingInvite: Bool, hasTeam: Bool, ownsTeam: Bool, onboarded: Bool) -> EntryOrNone {
        if pendingInvite { return .entry(.join) }
        if !hasTeam { return .entry(.first) }
        if onboarded { return .none }
        return .entry(ownsTeam ? .first : .join)
    }

    public static func steps(_ entry: Entry) -> [Step] {
        switch entry {
        case .first: [.welcome, .team, .board, .people, .devices, .done]
        case .newTeam: [.team, .board, .people, .devices, .done]
        case .join: [.join, .devices, .done]
        }
    }

    public static func stepperSteps(_ entry: Entry) -> [Step] {
        switch entry {
        case .first, .newTeam: [.team, .board, .people, .devices]
        case .join: [.join, .devices]
        }
    }

    public static let skippable: [Step] = [.board, .people, .devices]

    public static func isSkippable(_ step: Step) -> Bool { skippable.contains(step) }

    /// The step a wizard opened on an existing team starts at.
    public static func resumeStep(_ entry: Entry, hasBoard: Bool, hasPeople: Bool, hasDevices: Bool) -> Step {
        let done: [Step: Bool] = [.board: hasBoard, .people: hasPeople, .devices: hasDevices]
        let all = steps(entry)
        let anchor: Step = entry == .join ? .join : .team
        guard let index = all.firstIndex(of: anchor) else { return .done }
        return all[(index + 1)...].first { $0 != .done && done[$0] != true } ?? .done
    }

    // MARK: - Team step

    /// The muted URL tail under the name field.
    public static func slugPreview(_ name: String) -> String {
        var slug = ""
        var pendingDash = false
        for scalar in name.lowercased().unicodeScalars {
            if ("a"..."z").contains(scalar) || ("0"..."9").contains(scalar) {
                if pendingDash, !slug.isEmpty { slug.append("-") }
                pendingDash = false
                slug.unicodeScalars.append(scalar)
            } else {
                pendingDash = true
            }
        }
        return slug.isEmpty ? "team" : slug
    }

    /// Whether a new team offers the copy-from switch.
    public static func offersCopyFrom(linkedRepositories: Int, sharedDevices: Int) -> Bool {
        linkedRepositories > 0 || sharedDevices > 0
    }

    // MARK: - People step

    private static func validEmail(_ email: String) -> Bool {
        let forbidden: (Character) -> Bool = { $0.isWhitespace || $0 == "@" || $0 == "," || $0 == ";" }
        let parts = email.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, !parts[0].contains(where: forbidden) else { return false }
        let domain = parts[1]
        guard !domain.contains(where: forbidden) else { return false }
        // `[^…]+\.[^…]+`: some dot with text on both sides.
        return domain.indices.contains { i in
            domain[i] == "." && i > domain.startIndex && domain.index(after: i) < domain.endIndex
        }
    }

    /// Typed or pasted text → new chips (lowercased, valid, unique).
    public static func parseInviteEmails(_ input: String, existing: [String] = []) -> [String] {
        var seen = Set(existing.map { $0.lowercased() })
        var out: [String] = []
        let tokens = input.split(whereSeparator: { $0.isWhitespace || $0 == "," || $0 == ";" })
        for raw in tokens {
            let email = raw.lowercased()
            guard !email.isEmpty, validEmail(email), !seen.contains(email) else { continue }
            seen.insert(email)
            out.append(email)
        }
        return out
    }

    /// The primary button of a step.
    public static func primaryLabel(_ step: Step, count: Int) -> String {
        switch step {
        case .team: return Copy.Team.create
        case .board: return Copy.Board.create
        case .people:
            if count == 0 { return Copy.continueLabel }
            return count == 1 ? Copy.People.sendOne : Prompts.fill(Copy.People.sendMany, ["n": String(count)])
        case .devices:
            if count == 0 { return Copy.continueLabel }
            return count == 1 ? Copy.Devices.shareOne : Prompts.fill(Copy.Devices.shareMany, ["n": String(count)])
        default: return Copy.continueLabel
        }
    }

    /// The people step's buttons (`peopleNavCases`, #EXP-2973).
    public struct PeopleNav: Equatable, Sendable {
        public let primary: String?
        public let skip: Bool

        public init(primary: String?, skip: Bool) {
            self.primary = primary
            self.skip = skip
        }
    }

    /// The empty form only skips; a copied link counts as inviting, so it
    /// just continues.
    public static func peopleNav(count: Int, linkCopied: Bool) -> PeopleNav {
        if count == 0, !linkCopied { return PeopleNav(primary: nil, skip: true) }
        return PeopleNav(primary: primaryLabel(.people, count: count), skip: count > 0)
    }

    // MARK: - Devices step

    public struct Device: Equatable, Sendable {
        public let deviceId: String
        public let label: String
        public let kind: String
        public let platform: String?
        public let online: Bool
        public let sharedTeamIds: [String]
        public let sandbox: Bool
        public let sandboxDecided: Bool
        /// The daemon's sandbox probe reads ok.
        public let sandboxReady: Bool

        public init(
            deviceId: String, label: String, kind: String, platform: String?, online: Bool,
            sharedTeamIds: [String], sandbox: Bool, sandboxDecided: Bool, sandboxReady: Bool
        ) {
            self.deviceId = deviceId
            self.label = label
            self.kind = kind
            self.platform = platform
            self.online = online
            self.sharedTeamIds = sharedTeamIds
            self.sandbox = sandbox
            self.sandboxDecided = sandboxDecided
            self.sandboxReady = sandboxReady
        }
    }

    public struct DeviceRow: Equatable, Sendable {
        public let deviceId: String
        public let checked: Bool
        public let badge: DeviceSandbox.Badge?

        public init(deviceId: String, checked: Bool, badge: DeviceSandbox.Badge?) {
            self.deviceId = deviceId
            self.checked = checked
            self.badge = badge
        }
    }

    /// The devices step's rows. `ticked` = the person's current choice (nil =
    /// the defaults: shared with this team, or with the copy-from source).
    public static func deviceRows(teamId: String, sourceTeamId: String?, devices: [Device], ticked: [String]? = nil) -> [DeviceRow] {
        devices
            .filter { $0.kind == "server" }
            .sorted { a, b in
                if a.online != b.online { return a.online }
                return a.label.lowercased().localizedCompare(b.label.lowercased()) == .orderedAscending
            }
            .map { d in
                let checked = ticked.map { $0.contains(d.deviceId) }
                    ?? (d.sharedTeamIds.contains(teamId) || (sourceTeamId.map { d.sharedTeamIds.contains($0) } ?? false))
                let after = DeviceSandbox.afterShare(decided: d.sandboxDecided, sandbox: d.sandbox, adds: checked)
                let badge = DeviceSandbox.badge(
                    shared: checked,
                    sandbox: after.sandbox,
                    available: DeviceSandbox.available(platform: d.platform, doctor: d.sandboxReady ? "ok" : nil)
                )
                return DeviceRow(deviceId: d.deviceId, checked: checked, badge: badge?.badge)
            }
    }

    // MARK: - Done step

    public struct Result: Equatable, Sendable {
        public struct Board: Equatable, Sendable {
            public let prefix: String
            public let repository: String?
            public init(prefix: String, repository: String?) {
                self.prefix = prefix
                self.repository = repository
            }
        }

        public struct SharedDevice: Equatable, Sendable {
            public let label: String
            public let badge: DeviceSandbox.Badge?
            public init(label: String, badge: DeviceSandbox.Badge?) {
                self.label = label
                self.badge = badge
            }
        }

        public var team: String
        public var board: Board?
        public var invites: Int
        public var devices: [SharedDevice]

        public init(team: String, board: Board? = nil, invites: Int = 0, devices: [SharedDevice] = []) {
            self.team = team
            self.board = board
            self.invites = invites
            self.devices = devices
        }
    }

    public struct DoneRow: Equatable, Sendable {
        public let title: String
        public let subtitle: String?
        public init(title: String, subtitle: String?) {
            self.title = title
            self.subtitle = subtitle
        }
    }

    /// The done step's `Set up` rows.
    public static func doneRows(_ entry: Entry, _ result: Result) -> [DoneRow] {
        let c = Copy.Done.self
        var rows: [DoneRow] = []
        if entry == .join { rows.append(DoneRow(title: Copy.fill(c.joined, team: result.team), subtitle: nil)) }
        if let board = result.board {
            rows.append(DoneRow(title: Prompts.fill(c.board, ["prefix": board.prefix]), subtitle: board.repository))
        }
        if result.invites > 0 {
            rows.append(DoneRow(
                title: result.invites == 1 ? c.invitesOne : Prompts.fill(c.invitesMany, ["n": String(result.invites)]),
                subtitle: nil
            ))
        }
        if result.devices.count == 1, let d = result.devices.first {
            rows.append(DoneRow(title: Prompts.fill(c.devicesOne, ["device": d.label]), subtitle: d.badge == .sandboxed ? c.sandboxed : nil))
        } else if result.devices.count > 1 {
            rows.append(DoneRow(title: Prompts.fill(c.devicesMany, ["n": String(result.devices.count)]), subtitle: nil))
        }
        return rows
    }
}

public extension TeamSetup.Device {
    /// A synced machine as the devices step reads it: `sandbox_decided_at` is
    /// server-only, so "never decided" = no team shared yet and the sandbox
    /// off (`DeviceSandbox.shareNeedsConfirm`).
    init(_ device: SteerDevice) {
        self.init(
            deviceId: device.deviceId,
            label: device.deviceLabel,
            kind: device.kind ?? "desktop",
            platform: device.platform,
            online: device.isOnline,
            sharedTeamIds: device.sharedTeamIds,
            sandbox: device.sandbox,
            sandboxDecided: !DeviceSandbox.shareNeedsConfirm(sharedTeamIds: device.sharedTeamIds, sandbox: device.sandbox, shared: true),
            sandboxReady: DeviceSandbox.doctorState(device.doctor) == "ok"
        )
    }
}
