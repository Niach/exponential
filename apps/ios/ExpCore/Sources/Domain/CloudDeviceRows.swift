import Foundation
import GRDB

// #EXP-2369 (fixtures/cloud-device.json): the cloud-device seam's data off
// the synced rows. A device IS a cloud device when a `cloud_devices` row's
// `device_row_id` names its `devices` row (never `devices.kind`); the
// caller's own is the row with their `user_id` (the shape never syncs a
// deleted one). Busy sessions count like the server scheduler: the device's
// sessions not ended and busy or in the background.
//
// #EXP-2372 (ZERO-SETUP ONBOARDING): an entry also carries its machine id,
// the starter repository (`starter_repository_id`, its synced
// `repositories` row: team + remote) and every session on the machine
// (ended ones count), so the create card can offer the first prompt
// (`CloudDevice.firstPrompt`).

public enum CloudDeviceRows {
    /// A row's id (the actions' `{id}`) with the view the surfaces read.
    public struct Entry: Equatable, Sendable {
        public let id: String
        public let view: CloudDevice.View
        /// The machine's text `device_id` (nil = not registered yet): the
        /// composer's device pick.
        public var deviceId: String? = nil
        /// `starter_repository_id` (nil = none).
        public var starterRepositoryId: String? = nil
        /// The starter repository row's team (nil = the row has not synced).
        public var starterTeamId: String? = nil
        /// The starter repository row's remote (`exp://<team>/hello`; nil =
        /// the row has not synced).
        public var starterRemote: String? = nil
        /// Every session on the machine, ended ones included.
        public var sessions: Int = 0

        public init(
            id: String, view: CloudDevice.View, deviceId: String? = nil, starterRepositoryId: String? = nil,
            starterTeamId: String? = nil, starterRemote: String? = nil, sessions: Int = 0
        ) {
            self.id = id
            self.view = view
            self.deviceId = deviceId
            self.starterRepositoryId = starterRepositoryId
            self.starterTeamId = starterTeamId
            self.starterRemote = starterRemote
            self.sessions = sessions
        }

        /// The card offers the first prompt (`CloudDevice.firstPrompt`).
        public var firstPrompt: Bool {
            CloudDevice.firstPrompt(starterRepositoryId: starterRepositoryId, sessions: sessions)
        }
    }

    public struct Snapshot: Equatable, Sendable {
        /// The caller's own (nil = none).
        public let mine: Entry?
        /// Keyed by the `devices` row id (`device_row_id`).
        public let byDeviceRow: [String: Entry]

        public static let empty = Snapshot(mine: nil, byDeviceRow: [:])
    }

    /// `rows`' views: `deviceIds` maps a `devices` row id to its text
    /// `device_id`, `busy` a `device_id` to its busy session count,
    /// `sessions` a `device_id` to all its sessions (ended included),
    /// `repositories` the starter repositories by id.
    public static func snapshot(
        rows: [CloudDeviceEntity], deviceIds: [String: String], busy: [String: Int], me: String?,
        sessions: [String: Int] = [:], repositories: [String: RepositoryEntity] = [:]
    ) -> Snapshot {
        func entry(_ row: CloudDeviceEntity) -> Entry {
            let deviceId = row.deviceRowId.flatMap { deviceIds[$0] }
            let busySessions = deviceId.flatMap { busy[$0] } ?? 0
            let starter = row.starterRepositoryId.flatMap { repositories[$0] }
            return Entry(
                id: row.id,
                view: CloudDevice.View(
                    tier: row.tier, state: row.state, queued: row.queued, step: row.step,
                    activeSeconds: row.activeSeconds, diskBytes: row.diskBytes, busySessions: busySessions,
                    periodEnd: CloudDevice.periodEnd(row.periodStart)
                ),
                deviceId: deviceId,
                starterRepositoryId: row.starterRepositoryId,
                starterTeamId: starter?.teamId,
                starterRemote: starter?.cloneUrl,
                sessions: deviceId.flatMap { sessions[$0] } ?? 0
            )
        }
        let live = rows.filter { $0.state != "deleted" }
        let mine = me.flatMap { me in live.first { $0.userId == me } }.map(entry)
        var byDeviceRow: [String: Entry] = [:]
        for row in live {
            if let rowId = row.deviceRowId { byDeviceRow[rowId] = entry(row) }
        }
        return Snapshot(mine: mine, byDeviceRow: byDeviceRow)
    }

    /// The snapshot read off the local database.
    public static func fetch(_ db: Database, me: String?) throws -> Snapshot {
        let rows = try CloudDeviceEntity.fetchAll(db)
        let starterIds = rows.compactMap(\.starterRepositoryId)
        let starters: [RepositoryEntity] = try starterIds.isEmpty ? [] : RepositoryEntity.filter(keys: starterIds).fetchAll(db)
        let repositories = Dictionary(starters.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let rowIds = rows.compactMap(\.deviceRowId)
        guard !rowIds.isEmpty else { return snapshot(rows: rows, deviceIds: [:], busy: [:], me: me, repositories: repositories) }
        let devices = try DeviceEntity.filter(keys: rowIds).fetchAll(db)
        let deviceIds = Dictionary(devices.map { ($0.id, $0.deviceId) }, uniquingKeysWith: { a, _ in a })
        guard !deviceIds.isEmpty else { return snapshot(rows: rows, deviceIds: [:], busy: [:], me: me, repositories: repositories) }
        let placeholders = deviceIds.values.map { _ in "?" }.joined(separator: ",")
        let counts = try Row.fetchAll(db, sql: """
            SELECT device_id, COUNT(*) AS n FROM sessions
            WHERE status != 'ended' AND (busy OR background) AND device_id IN (\(placeholders))
            GROUP BY device_id
            """, arguments: StatementArguments(Array(deviceIds.values)))
        let busy = Dictionary(counts.map { ($0["device_id"] as String, $0["n"] as Int) }, uniquingKeysWith: { a, _ in a })
        // #EXP-2372: every session on the machine, ended ones included.
        let all = try Row.fetchAll(db, sql: """
            SELECT device_id, COUNT(*) AS n FROM sessions
            WHERE device_id IN (\(placeholders))
            GROUP BY device_id
            """, arguments: StatementArguments(Array(deviceIds.values)))
        let sessions = Dictionary(all.map { ($0["device_id"] as String, $0["n"] as Int) }, uniquingKeysWith: { a, _ in a })
        return snapshot(rows: rows, deviceIds: deviceIds, busy: busy, me: me, sessions: sessions, repositories: repositories)
    }

    // MARK: - Presence (#EXP-2466/#EXP-2473)

    /// A listed device's cloud state.
    public struct State: Equatable, Sendable {
        public let state: String
        public let queued: Bool

        public init(state: String, queued: Bool) {
            self.state = state
            self.queued = queued
        }
    }

    /// The cloud states by the `devices` ROW id they name (deleted dropped).
    public static func states(_ rows: [CloudDeviceEntity]) -> [String: State] {
        var out: [String: State] = [:]
        for row in rows where row.state != "deleted" {
            if let rowId = row.deviceRowId { out[rowId] = State(state: row.state, queued: row.queued) }
        }
        return out
    }

    /// The states read off the local database.
    public static func fetchStates(_ db: Database) throws -> [String: State] {
        states(try CloudDeviceEntity.fetchAll(db))
    }

    /// cloud-device.json `devicePresence` for a listed device: not a cloud
    /// device (or its row is not synced) = the heartbeat. `pickable` = a
    /// device picker offers it, the composers may send to it (a send wakes a
    /// suspended one) and the move rule's `online`.
    public static func presence(_ device: SteerDevice, states: [String: State]) -> CloudDevice.Presence {
        // #EXP-2873: signed out = offline, whatever its cloud state.
        let cloud = device.signedOut ? nil : device.rowId.flatMap { states[$0] }
        return CloudDevice.devicePresence(online: device.isOnline, cloud: cloud.map { (state: $0.state, queued: $0.queued) })
    }
}
