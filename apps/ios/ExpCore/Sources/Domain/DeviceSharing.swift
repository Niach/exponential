import Foundation

// #EXP-2305 (packages/domain-contract/fixtures/device-sharing.json, its
// `$comment` is the spec): a device's teams ×4 — Sessions, CI and Members'
// Assistants, each a compact team picker (ScopePicker's `devicePick` arm).
// TS reference packages/domain-contract/src/device-sharing.ts, replayed by
// DeviceSharingFixtureTests; every string is the fixture's `copy`.

public enum DeviceSharing {
    /// Fixture `copy`.
    public enum Copy {
        public static let section = "Teams"
        public static let sessionsLabel = "Sessions"
        public static let sessionsDescription = "Teammates in these teams can start sessions here, in the sandbox."
        public static let ciLabel = "CI"
        public static let ciDescription = "Runs these teams' pipelines and hosted repository jobs here, in the sandbox."
        public static let assistantsDescription = "Members of these teams can run their own Assistant here."
        public static let noTeams = "Join a team to share this device."
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let section = "device-teams"
        public static let sessions = "device-teams-sessions"
        public static let ci = "device-teams-ci"
        public static let assistants = "device-teams-assistants"
    }

    public enum Section: String, Sendable, Equatable { case hidden, noTeams, rows }

    public enum RowId: String, Sendable, Equatable, CaseIterable {
        case sessions, ci, assistants

        public var label: String {
            switch self {
            case .sessions: Copy.sessionsLabel
            case .ci: Copy.ciLabel
            case .assistants: MemberSpace.Copy.optIn
            }
        }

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

    /// Which state the Teams section of a device's settings renders.
    public static func section(mine: Bool, teams: Int) -> Section {
        guard mine else { return .hidden }
        return teams > 0 ? .rows : .noTeams
    }

    public struct Row: Sendable, Equatable {
        public let id: RowId
        public let disabled: Bool
        /// Replaces the row's description while disabled.
        public let description: String?
        /// `assistants`: the team ids it may pick (the others list every team).
        public let options: [String]?

        public init(id: RowId, disabled: Bool, description: String? = nil, options: [String]? = nil) {
            self.id = id
            self.disabled = disabled
            self.description = description
            self.options = options
        }
    }

    /// The pickers' team order (`orderCases`): name (case-insensitive), then id.
    public static func teamOrder<T>(_ teams: [T], id: (T) -> String, name: (T) -> String) -> [T] {
        teams.sorted { a, b in
            let x = name(a).lowercased()
            let y = name(b).lowercased()
            if x != y { return x < y }
            return id(a) < id(b)
        }
    }

    public static func teamOrder(_ teams: [ScopePicker.Team]) -> [ScopePicker.Team] {
        teamOrder(teams, id: \.id, name: \.name)
    }

    /// The section's rows, in order (`rowCases`). `assistantsDisabled` =
    /// member-space `optInRow`'s detail when disabled, else nil; `teamIds` =
    /// the viewer's teams in picker order (nil = `sharedTeamIds` as is).
    public static func rows(
        kind: String?,
        platform: String?,
        sharedTeamIds: [String],
        assistantsDisabled: String?,
        teamIds: [String]? = nil
    ) -> [Row] {
        var rows = [Row(id: .sessions, disabled: false)]
        rows.append(
            RunnerSettings.unsupported(kind: kind, platform: platform)
                ? Row(id: .ci, disabled: true, description: RunnerSettings.notices["unsupported"]?.title)
                : Row(id: .ci, disabled: false)
        )
        let shared = Set(sharedTeamIds)
        let options = teamIds.map { $0.filter(shared.contains) } ?? sharedTeamIds
        if !options.isEmpty {
            rows.append(
                assistantsDisabled.map { Row(id: .assistants, disabled: true, description: $0, options: options) }
                    ?? Row(id: .assistants, disabled: false, options: options)
            )
        }
        return rows
    }

    public enum Confirm: Sendable, Equatable {
        case share(team: String)
        case unshare(team: String)
        case optIn
    }

    /// What a picker change asks before its write, in order (removal first;
    /// `confirmCases`).
    public static func confirms(
        row: RowId,
        prev: [String],
        next: [String],
        sharedTeamIds: [String],
        sandbox: Bool,
        teams: [ScopePicker.Team]
    ) -> [Confirm] {
        let added = next.filter { !prev.contains($0) }
        let removed = prev.filter { !next.contains($0) }
        var asks: [Confirm] = []
        switch row {
        case .sessions:
            if !removed.isEmpty {
                asks.append(.unshare(team: ScopePicker.deviceLabel(teams: teams, teamIds: removed)))
            }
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

    /// Whether a session may start on a device, and sandboxed (`pickupCases`):
    /// the owner always, unsandboxed; a teammate only for a shared team.
    public static func pickup(owner: Bool, teamId: String, sharedTeamIds: [String]) -> (allowed: Bool, sandboxed: Bool) {
        if owner { return (true, false) }
        return sharedTeamIds.contains(teamId) ? (true, true) : (false, false)
    }

    /// Whether a device runs team `teamId`'s CI and eCode jobs (`dispatchCases`).
    public static func runnerServes(runnerTeamIds: [String], teamId: String) -> Bool {
        runnerTeamIds.contains(teamId)
    }
}
