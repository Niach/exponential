import Foundation

// #EXP-2305 (packages/domain-contract/fixtures/device-sharing.json): the
// Sharing section of a device's settings. The pure rules (TS reference
// packages/domain-contract/src/device-sharing.ts), replayed by
// DeviceSharingFixtureTests; every string is the fixture's `copy`.

public enum DeviceSharing {
    /// Fixture `copy`.
    public enum Copy {
        public static let section = "Sharing"
        public static let caption = "Teammates of a shared team can start sessions on this device, and only shared teams can. Removing a team ends its sessions on it."
        public static let noTeams = "Join a team to share this device."
    }

    public enum Section: String, Sendable, Equatable { case hidden, noTeams, teams }

    public enum Confirm: String, Sendable, Equatable { case share, unshare, none }

    /// Which state the section renders (any kind: #EXP-2309 made the
    /// desktop app shareable).
    public static func sharingSection(mine: Bool, kind: String?, teams: Int) -> Section {
        guard mine else { return .hidden }
        return teams > 0 ? .teams : .noTeams
    }

    /// The team switches' order: name (case-insensitive), then id.
    public static func teamOrder<T>(_ teams: [T], id: (T) -> String, name: (T) -> String) -> [T] {
        teams.sorted { a, b in
            let x = name(a).lowercased(), y = name(b).lowercased()
            if x != y { return x < y }
            return id(a) < id(b)
        }
    }

    public static func teamOrder(_ teams: [TeamEntity]) -> [TeamEntity] {
        teamOrder(teams, id: \.id, name: \.name)
    }

    /// The confirm a team switch asks before its write.
    public static func shareConfirm(sharedTeamIds: [String]?, sandbox: Bool?, shared: Bool) -> Confirm {
        guard shared else { return .unshare }
        return (sharedTeamIds ?? []).isEmpty && sandbox != true ? .share : .none
    }
}
