import Foundation

// #EXP-2746 (fixtures/phone-runner.json): the calls a phone that runs
// sessions makes, as a desktop or the CLI daemon does: its `devices` row
// (register + heartbeat) and the session lifecycle of a turn (claim,
// consume, report, reply). The host (`PhoneRunnerHost`) drives them; a fake
// stands in for it in the tests.

/// One `devices.doctor` item (device-doctor.json); the phone sends one.
public struct PhoneDoctorItem: Codable, Equatable, Sendable {
    public let key: String
    public let group: String
    public let label: String
    public let state: String
    public let detail: String

    public init(key: String, group: String, label: String, state: String, detail: String) {
        self.key = key
        self.group = group
        self.label = label
        self.state = state
        self.detail = detail
    }
}

/// `devices.doctor`: when it was read, and its items.
public struct PhoneDoctor: Codable, Equatable, Sendable {
    public let checkedAt: String
    public let items: [PhoneDoctorItem]

    public init(checkedAt: String, items: [PhoneDoctorItem]) {
        self.checkedAt = checkedAt
        self.items = items
    }
}

/// `devices.register`'s input for the phone (phone-runner.json REGISTER).
public struct PhoneRegisterInput: Encodable, Equatable, Sendable {
    public let deviceId: String
    public let label: String
    public let kind: String
    public let platform: String
    public let agents: [String]
    public let caps: [String]
    public let version: String
    public let launch: Bool
    public let doctor: PhoneDoctor
    /// `models_report(...)` as JSON (an object on the wire).
    public let models: WireJSON?

    public init(
        deviceId: String, label: String, kind: String, platform: String, agents: [String], caps: [String],
        version: String, launch: Bool, doctor: PhoneDoctor, models: WireJSON?
    ) {
        self.deviceId = deviceId
        self.label = label
        self.kind = kind
        self.platform = platform
        self.agents = agents
        self.caps = caps
        self.version = version
        self.launch = launch
        self.doctor = doctor
        self.models = models
    }
}

/// `devices.heartbeat`'s input: `defaultsSyncedAt` rides as an explicit
/// null (a phone has no launch defaults to converge to).
public struct PhoneHeartbeatInput: Encodable, Equatable, Sendable {
    public let deviceId: String
    public let activeSessions: Int
    public let liveSessionIds: [String]
    public let doctor: PhoneDoctor
    public let models: WireJSON?

    public init(deviceId: String, activeSessions: Int, liveSessionIds: [String], doctor: PhoneDoctor, models: WireJSON?) {
        self.deviceId = deviceId
        self.activeSessions = activeSessions
        self.liveSessionIds = liveSessionIds
        self.doctor = doctor
        self.models = models
    }

    private enum CodingKeys: String, CodingKey {
        case deviceId, activeSessions, defaultsSyncedAt, liveSessionIds, doctor, models
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(deviceId, forKey: .deviceId)
        try c.encode(activeSessions, forKey: .activeSessions)
        try c.encodeNil(forKey: .defaultsSyncedAt)
        try c.encode(liveSessionIds, forKey: .liveSessionIds)
        try c.encode(doctor, forKey: .doctor)
        try c.encodeIfPresent(models, forKey: .models)
    }
}

/// `sessions.report` as a phone sends it (status + busy only).
public struct PhoneReportInput: Encodable, Equatable, Sendable {
    public let sessionId: String
    public let deviceId: String
    public let status: String
    public let busy: Bool

    public init(sessionId: String, deviceId: String, status: String, busy: Bool) {
        self.sessionId = sessionId
        self.deviceId = deviceId
        self.status = status
        self.busy = busy
    }
}

/// The server half of the phone runner (a fake in the tests).
public protocol PhoneRunnerServer: Sendable {
    func register(accountId: String, _ input: PhoneRegisterInput) async throws
    func heartbeat(accountId: String, _ input: PhoneHeartbeatInput) async throws
    func claim(accountId: String, sessionId: String, deviceId: String) async throws
    func consume(accountId: String, sessionId: String, messageIds: [String]) async throws
    func report(accountId: String, _ input: PhoneReportInput) async throws
    /// `body` is already sealed to the tree (or clear in a clear tree).
    func reply(accountId: String, sessionId: String, body: String) async throws
}

private struct PhoneClaimInput: Encodable {
    let sessionId: String
    let deviceId: String
}

private struct PhoneConsumeInput: Encodable {
    let sessionId: String
    let messageIds: [String]
}

private struct PhoneReplyInput: Encodable {
    let sessionId: String
    let body: String
}

public final class PhoneRunnerApi: PhoneRunnerServer {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    public func register(accountId: String, _ input: PhoneRegisterInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "devices.register", input: input)
    }

    public func heartbeat(accountId: String, _ input: PhoneHeartbeatInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "devices.heartbeat", input: input)
    }

    public func claim(accountId: String, sessionId: String, deviceId: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "sessions.claim", input: PhoneClaimInput(sessionId: sessionId, deviceId: deviceId)
        )
    }

    public func consume(accountId: String, sessionId: String, messageIds: [String]) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "sessions.consume", input: PhoneConsumeInput(sessionId: sessionId, messageIds: messageIds)
        )
    }

    public func report(accountId: String, _ input: PhoneReportInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "sessions.report", input: input)
    }

    public func reply(accountId: String, sessionId: String, body: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "sessions.reply", input: PhoneReplyInput(sessionId: sessionId, body: body)
        )
    }
}
