import Foundation
import GRDB

// #EXP-2369 (fixtures/cloud-device.json): the cloud-device seam's data off
// the synced rows. A device IS a cloud device when a `cloud_devices` row's
// `device_row_id` names its `devices` row (never `devices.kind`); the
// caller's own is the row with their `user_id` (the shape never syncs a
// deleted one). Busy sessions count like the server scheduler: the device's
// sessions not ended and busy or in the background.

public enum CloudDeviceRows {
    /// A row's id (the actions' `{id}`) with the view the surfaces read.
    public struct Entry: Equatable, Sendable {
        public let id: String
        public let view: CloudDevice.View
    }

    public struct Snapshot: Equatable, Sendable {
        /// The caller's own (nil = none).
        public let mine: Entry?
        /// Keyed by the `devices` row id (`device_row_id`).
        public let byDeviceRow: [String: Entry]

        public static let empty = Snapshot(mine: nil, byDeviceRow: [:])
    }

    /// `rows`' views: `deviceIds` maps a `devices` row id to its text
    /// `device_id`, `busy` a `device_id` to its busy session count.
    public static func snapshot(
        rows: [CloudDeviceEntity], deviceIds: [String: String], busy: [String: Int], me: String?
    ) -> Snapshot {
        func entry(_ row: CloudDeviceEntity) -> Entry {
            let busySessions = row.deviceRowId.flatMap { deviceIds[$0] }.flatMap { busy[$0] } ?? 0
            return Entry(id: row.id, view: CloudDevice.View(
                tier: row.tier, state: row.state, queued: row.queued, step: row.step,
                activeSeconds: row.activeSeconds, diskBytes: row.diskBytes, busySessions: busySessions,
                periodEnd: CloudDevice.periodEnd(row.periodStart)
            ))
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
        let rowIds = rows.compactMap(\.deviceRowId)
        guard !rowIds.isEmpty else { return snapshot(rows: rows, deviceIds: [:], busy: [:], me: me) }
        let devices = try DeviceEntity.filter(keys: rowIds).fetchAll(db)
        let deviceIds = Dictionary(devices.map { ($0.id, $0.deviceId) }, uniquingKeysWith: { a, _ in a })
        guard !deviceIds.isEmpty else { return snapshot(rows: rows, deviceIds: [:], busy: [:], me: me) }
        let counts = try Row.fetchAll(db, sql: """
            SELECT device_id, COUNT(*) AS n FROM sessions
            WHERE status != 'ended' AND (busy OR background) AND device_id IN (\(deviceIds.values.map { _ in "?" }.joined(separator: ",")))
            GROUP BY device_id
            """, arguments: StatementArguments(Array(deviceIds.values)))
        let busy = Dictionary(counts.map { ($0["device_id"] as String, $0["n"] as Int) }, uniquingKeysWith: { a, _ in a })
        return snapshot(rows: rows, deviceIds: deviceIds, busy: busy, me: me)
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
        let cloud = device.rowId.flatMap { states[$0] }
        return CloudDevice.devicePresence(online: device.isOnline, cloud: cloud.map { (state: $0.state, queued: $0.queued) })
    }
}
