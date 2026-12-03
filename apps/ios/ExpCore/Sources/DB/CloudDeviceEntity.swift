import Foundation
import GRDB

// MARK: - Cloud device (#EXP-2363)

// The member's cloud device (the cloud-devices shape, fixtures/cloud-device.json):
// the owner's row and rows whose device is shared with one of the member's
// teams; a deleted one never syncs. Mirrors the shape allowlist
// `CLOUD_DEVICE_COLUMNS` (`host_id`, `flags`, `vm_state` and the
// `shared_team_ids` mirror stay server-side). `device_row_id` = its `devices`
// row once registered. Every non-PK field decodes permissively; bigint
// counters arrive as Postgres text.
public struct CloudDeviceEntity: FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable {
    public static let databaseTableName = "cloud_devices"

    public let id: String
    public let userId: String
    public let deviceRowId: String?
    /// `s` | `m` (cloud-device.json `tiers`).
    public let tier: String
    /// creating | running | suspended | resetting | failed | deleted.
    public let state: String
    /// No host has room yet (the card says Queued).
    public let queued: Bool
    public let step: String?
    public let imageVersion: String?
    public let periodStart: String
    public let activeSeconds: Int64
    public let egressBytes: Int64
    public let diskBytes: Int64
    public let lastActiveAt: String?
    public let createdAt: String
    public let updatedAt: String

    public init(
        id: String, userId: String, deviceRowId: String? = nil, tier: String = "s", state: String = "creating",
        queued: Bool = false, step: String? = nil, imageVersion: String? = nil, periodStart: String = "",
        activeSeconds: Int64 = 0, egressBytes: Int64 = 0, diskBytes: Int64 = 0, lastActiveAt: String? = nil,
        createdAt: String = "", updatedAt: String = ""
    ) {
        self.id = id
        self.userId = userId
        self.deviceRowId = deviceRowId
        self.tier = tier
        self.state = state
        self.queued = queued
        self.step = step
        self.imageVersion = imageVersion
        self.periodStart = periodStart
        self.activeSeconds = activeSeconds
        self.egressBytes = egressBytes
        self.diskBytes = diskBytes
        self.lastActiveAt = lastActiveAt
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case id, tier, state, queued, step
        case userId = "user_id"
        case deviceRowId = "device_row_id"
        case imageVersion = "image_version"
        case periodStart = "period_start"
        case activeSeconds = "active_seconds"
        case egressBytes = "egress_bytes"
        case diskBytes = "disk_bytes"
        case lastActiveAt = "last_active_at"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }
}

extension CloudDeviceEntity: Codable {
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        userId = try c.decodeIfPresent(String.self, forKey: .userId) ?? ""
        deviceRowId = try c.decodeIfPresent(String.self, forKey: .deviceRowId)
        tier = try c.decodeIfPresent(String.self, forKey: .tier) ?? "s"
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "creating"
        queued = c.decodeWireBool(forKey: .queued, default: false)
        step = try c.decodeIfPresent(String.self, forKey: .step)
        imageVersion = try c.decodeIfPresent(String.self, forKey: .imageVersion)
        periodStart = try c.decodeIfPresent(String.self, forKey: .periodStart) ?? ""
        activeSeconds = Int64((try? c.decodeWireInt(forKey: .activeSeconds)) ?? 0)
        egressBytes = Int64((try? c.decodeWireInt(forKey: .egressBytes)) ?? 0)
        diskBytes = Int64((try? c.decodeWireInt(forKey: .diskBytes)) ?? 0)
        lastActiveAt = try c.decodeIfPresent(String.self, forKey: .lastActiveAt)
        createdAt = try c.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
        updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? ""
    }
}
