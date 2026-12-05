import Foundation

// Mirrors apps/web/src/lib/trpc/cloud.ts (#EXP-2363, fixtures/cloud-device.json):
// the member's cloud device. The row itself syncs (the `cloud_devices` shape,
// `CloudDeviceEntity`); this is its actions and the one server-only read the
// create card needs (the plan). A refusal is a tRPC error whose message is
// the fixture's copy (`TrpcError.localizedDescription`).

/// `teamId` nil is omitted (synthesized `encodeIfPresent`).
private struct CloudCreateInput: Encodable {
    let teamId: String?
}

private struct CloudIdInput: Encodable {
    let id: String
}

public final class CloudApi: Sendable {
    /// `cloud.status`: the caller's plan (nil = none) and the period's hours.
    public struct Status: Decodable, Equatable, Sendable {
        public struct Entitlement: Decodable, Equatable, Sendable {
            public let tier: String
            public let source: String
            public let endsAt: String?

            public init(tier: String, source: String, endsAt: String? = nil) {
                self.tier = tier
                self.source = source
                self.endsAt = endsAt
            }
        }

        public let entitlement: Entitlement?
        public let periodEnd: String?
        public let activeSeconds: Int64?
        public let hoursUsedUp: Bool?

        public init(entitlement: Entitlement?, periodEnd: String? = nil, activeSeconds: Int64? = nil, hoursUsedUp: Bool? = nil) {
            self.entitlement = entitlement
            self.periodEnd = periodEnd
            self.activeSeconds = activeSeconds
            self.hoursUsedUp = hoursUsedUp
        }
    }

    /// The id-taking actions (`cloud.<action>`).
    public enum Action: String, Sendable {
        case suspend, restart, reset, delete
    }

    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    public func status(accountId: String) async throws -> Status {
        try await trpc.query(accountId: accountId, path: "cloud.status")
    }

    /// `cloud.create {teamId}`: the tier is the plan's; `teamId` = the team
    /// the create card was shown in (#EXP-2372: its owner gets the starter
    /// repository `exp://<team>/hello` cloned on the device; nil = none).
    public func create(accountId: String, teamId: String?) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "cloud.create", input: CloudCreateInput(teamId: teamId))
    }

    /// `cloud.suspend|restart|reset|delete` on the `cloud_devices` row `id`.
    public func run(_ action: Action, id: String, accountId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "cloud.\(action.rawValue)", input: CloudIdInput(id: id))
    }
}
