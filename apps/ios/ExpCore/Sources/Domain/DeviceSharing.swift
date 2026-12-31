import Foundation

// #EXP-2305 (packages/domain-contract/fixtures/device-sharing.json, its
// `$comment` = the spec): a device's Teams ×4: Sessions (`shared_team_ids`),
// CI (`runner_team_ids`) and Members' Assistants (`assistant_team_ids`), each
// ONE multiple genUI Select. TS reference
// packages/domain-contract/src/device-sharing.ts, replayed by
// DeviceSharingFixtureTests; every string is the fixture's `copy`.

public enum DeviceSharing {
    /// Fixture `copy`.
    public enum Copy {
        public static let section = "Teams"
        public static let sessionsLabel = "Sessions"
        public static let sessionsDescription = "Teammates in these teams can start sessions here, in the sandbox."
        public static let ciLabel = "CI"
        public static let ciDescription = "Runs these teams' pipelines and hosted repository jobs here."
        public static let assistantsDescription = "Members of these teams can run their own Assistant here."
        public static let noTeams = "Join a team to share this device."
        public static let none = "No teams"
        public static let all = "All teams"
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let section = "device-teams"
        public static let sessions = "device-teams-sessions"
        public static let ci = "device-teams-ci"
        public static let assistants = "device-teams-assistants"
    }

    /// Which state the Teams section renders (`sectionCases`).
    public enum Section: String, Sendable, Equatable { case hidden, noTeams, rows }

    public enum RowId: String, Sendable, Equatable, CaseIterable {
        case sessions, ci, assistants

        /// The row's label (also the Select's accessible name and sheet title).
        public var label: String {
            switch self {
            case .sessions: Copy.sessionsLabel
            case .ci: Copy.ciLabel
            case .assistants: MemberSpace.Copy.optIn
            }
        }

        /// The row's description while enabled.
        public var description: String {
            switch self {
            case .sessions: Copy.sessionsDescription
            case .ci: Copy.ciDescription
            case .assistants: Copy.assistantsDescription
            }
        }

        public var testId: String {
            switch self {
            case .sessions: TestIds.sessions
            case .ci: TestIds.ci
            case .assistants: TestIds.assistants
            }
        }
    }

    public struct Team: Sendable, Equatable {
        public let id: String
        public let name: String
        /// The team's picture url; nil = initials.
        public let image: String?

        public init(id: String, name: String, image: String? = nil) {
            self.id = id
            self.name = name
            self.image = image
        }
    }

    public struct Row: Sendable, Equatable {
        public let id: RowId
        public let disabled: Bool
        /// Replaces the row's description while disabled.
        public let description: String?
        /// `assistants`: the team ids it may pick (the others offer every team).
        public let options: [String]?

        public init(id: RowId, disabled: Bool, description: String? = nil, options: [String]? = nil) {
            self.id = id
            self.disabled = disabled
            self.description = description
            self.options = options
        }
    }

    public static func section(mine: Bool, teams: Int) -> Section {
        guard mine else { return .hidden }
        return teams > 0 ? .rows : .noTeams
    }

    /// The section's rows, in order (`rowCases`). `assistantsDisabled` =
    /// member-space `optInRow`'s detail when disabled, else nil; `teamIds` =
    /// the viewer's team order (nil = `sharedTeamIds` as is).
    public static func rows(
        kind: String?,
        platform: String?,
        sharedTeamIds: [String],
        runnerTeamIds: [String] = [],
        assistantsDisabled: String?,
        teamIds: [String]? = nil
    ) -> [Row] {
        var rows = [Row(id: .sessions, disabled: false)]
        // phone-runner.json: a phone runs no CI and hosts no member spaces.
        if kind == "phone" { return rows }
        if RunnerSettings.unsupported(kind: kind, platform: platform) && runnerTeamIds.isEmpty {
            rows.append(Row(id: .ci, disabled: true, description: RunnerSettings.notices["unsupported"]?.title))
        } else {
            rows.append(Row(id: .ci, disabled: false))
        }
        let shared = Set(sharedTeamIds)
        let options = teamIds.map { $0.filter(shared.contains) } ?? sharedTeamIds
        if !options.isEmpty {
            rows.append(assistantsDisabled.map { Row(id: .assistants, disabled: true, description: $0, options: options) }
                ?? Row(id: .assistants, disabled: false, options: options))
        }
        return rows
    }

    /// The row's genUI Select node props (`selectCases`, the TS
    /// `deviceTeamsSelect`). `options` = the team ids it offers (nil = every team).
    public static func select(row: RowId, teams: [Team], teamIds: [String], options: [String]? = nil, disabled: Bool) -> CardJSON {
        let offered = options.map { ids in teams.filter { ids.contains($0.id) } } ?? teams
        let picked = Set(teamIds)
        var props: [String: CardJSON] = [
            "triggerVariant": .string("button"),
            "name": .string(row.rawValue),
            "label": .string(row.label),
            "title": .string(row.label),
            "placeholder": .string(Copy.none),
            "multiple": .bool(true),
            "value": .string(offered.filter { picked.contains($0.id) }.map(\.id).joined(separator: ",")),
            "countLabel": .string(names(offered.filter { picked.contains($0.id) }.map(\.name))),
            "options": .array(offered.map {
                .object(["label": .string($0.name), "value": .string($0.id), "image": .string($0.image ?? "")])
            }),
        ]
        if offered.count > 1 { props["presets"] = .array([.object(["label": .string(Copy.all)])]) }
        if disabled { props["disabled"] = .bool(true) }
        return .object(props)
    }

    /// The Select's `change {value}` (a comma list) as the row's new set, in
    /// option order (`changeCases`).
    public static func change(teams: [Team], value: String) -> [String] {
        change(teams: teams, value: value.split(separator: ",").map(String.init))
    }

    /// The same for a list.
    public static func change(teams: [Team], value: [String]) -> [String] {
        let picked = Set(value.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty })
        return teams.filter { picked.contains($0.id) }.map(\.id)
    }

    /// What the trigger reads for a set (`labelCases`): No teams, a name,
    /// All teams, the names.
    public static func label(teams: [Team], teamIds: [String]) -> String {
        let picked = change(teams: teams, value: teamIds)
        if picked.isEmpty { return Copy.none }
        if picked.count == 1 { return teams.first { $0.id == picked[0] }?.name ?? Copy.none }
        if picked.count == teams.count { return Copy.all }
        return names(teams.filter { picked.contains($0.id) }.map(\.name))
    }

    /// The longest text of several names (`namesMax`).
    public static let namesMax = 18

    /// Several picked teams by name (`namesCases`): every name while they fit
    /// `namesMax`, else the first and the number of the others.
    public static func names(_ names: [String]) -> String {
        guard let first = names.first, names.count > 1 else { return names.first ?? "" }
        let all = names.joined(separator: ", ")
        if all.unicodeScalars.count <= namesMax { return all }
        let rest = " +\(names.count - 1)"
        return SettingsDialog.clipText(first, max: namesMax - rest.count) + rest
    }

    /// One confirm a picker change asks before its write.
    public enum Confirm: Sendable, Equatable {
        /// prompts.json `unshare-device` ({team} = the removed teams' label).
        case unshare(team: String)
        /// device-sandbox.json `copy.share*` ({team} = the first added team).
        case share(team: String)
        /// member-space.json `copy.optIn*`.
        case optIn
    }

    /// What a change asks, in order (removal first; `confirmCases`).
    public static func confirm(row: RowId, prev: [String], next: [String], sharedTeamIds: [String], sandbox: Bool, teams: [Team]) -> [Confirm] {
        let added = next.filter { !prev.contains($0) }
        let removed = prev.filter { !next.contains($0) }
        var asks: [Confirm] = []
        switch row {
        case .sessions:
            if !removed.isEmpty { asks.append(.unshare(team: label(teams: teams, teamIds: removed))) }
            if !added.isEmpty, sharedTeamIds.isEmpty, !sandbox {
                asks.append(.share(team: teams.first { added.contains($0.id) }?.name ?? ""))
            }
        case .assistants:
            if !added.isEmpty { asks.append(.optIn) }
        case .ci:
            break
        }
        return asks
    }

    /// The confirm's card.
    public static func prompt(_ confirm: Confirm) -> PromptCopy {
        switch confirm {
        case let .unshare(team): Prompts.UnshareDevice.copy(team: team)
        case let .share(team): DeviceSandbox.sharePrompt(team: team)
        case .optIn: MemberSpace.optInPrompt()
        }
    }

    /// The confirm's accepting answer (its prompt's action id).
    public static func answer(_ confirm: Confirm) -> String {
        switch confirm {
        case .unshare: "unshare"
        case .share: "share"
        case .optIn: "allow"
        }
    }

    /// Whether a session may start on a device, and sandboxed (`pickupCases`):
    /// the owner is never restricted on their own device.
    public static func pickup(owner: Bool, teamId: String, sharedTeamIds: [String]) -> (allowed: Bool, sandboxed: Bool) {
        if owner { return (true, false) }
        return sharedTeamIds.contains(teamId) ? (true, true) : (false, false)
    }

    /// Whether a device runs team `teamId`'s CI and eCode jobs (`dispatchCases`).
    public static func runnerServes(runnerTeamIds: [String], teamId: String) -> Bool {
        runnerTeamIds.contains(teamId)
    }
}
