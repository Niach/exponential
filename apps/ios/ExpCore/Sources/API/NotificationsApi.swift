import Foundation

// Mirrors apps/web/src/lib/trpc/notifications.ts — inbox mark-read.
private struct NotificationIdInput: Encodable {
    let id: String
}

/// #VAPP-357: one action of an app's own notification; `value` = what the
/// member typed (a text action only).
struct NotificationRunActionInput: Encodable, Equatable {
    let id: String
    let action: Int
    let value: String?
}

private struct NotificationIssueInput: Encodable {
    let issueId: String
}

private struct EmptyInput: Encodable {}

private struct EmptyResult: Decodable {}

public final class NotificationsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    public func markRead(accountId: String, id: String) async throws {
        let _: EmptyResult = try await trpc.mutation(
            accountId: accountId,
            path: "notifications.markRead",
            input: NotificationIdInput(id: id)
        )
    }

    /// #VAPP-357 (notification-actions.json APP ACTIONS): the server runs the
    /// app's action at `action` as this account's member, once, and marks the
    /// row read.
    public func runAction(accountId: String, id: String, action: Int, value: String?) async throws {
        let _: EmptyResult = try await trpc.mutation(
            accountId: accountId,
            path: "notifications.runAction",
            input: NotificationRunActionInput(id: id, action: action, value: value)
        )
    }

    /// Opening an issue clears its inbox entries (EXP-92) — the read-on-open
    /// safety net for push taps and universal links that skip the inbox.
    public func markReadByIssue(accountId: String, issueId: String) async throws {
        let _: EmptyResult = try await trpc.mutation(
            accountId: accountId,
            path: "notifications.markReadByIssue",
            input: NotificationIssueInput(issueId: issueId)
        )
    }

    /// #EXP-1815: the member's notification prefs (the source switches).
    public func emailPrefs(accountId: String) async throws -> NotificationEmailPrefs {
        try await trpc.query(accountId: accountId, path: "notifications.emailPrefs")
    }

    /// #EXP-1815: writes the WHOLE source-switch object (after `toggleSourcePref`).
    public func updateSourcePrefs(accountId: String, _ prefs: NotificationSourcePrefs) async throws {
        let _: NotificationEmailPrefs = try await trpc.mutation(
            accountId: accountId,
            path: "notifications.updateEmailPrefs",
            input: UpdateSourcePrefsInput(sourcePrefs: prefs)
        )
    }

    /// #EXP-2549: the email card's writes (one field per call, like web).
    public func updateEmailPrefs(accountId: String, _ input: UpdateEmailPrefsInput) async throws {
        let _: NotificationEmailPrefs = try await trpc.mutation(
            accountId: accountId,
            path: "notifications.updateEmailPrefs",
            input: input
        )
    }

    /// EXP-1373: `teamId` = only that team's rows (the phone inbox shows ONE
    /// active team); nil = every team (the input-less call).
    public func markAllRead(accountId: String, teamId: String? = nil) async throws {
        if let teamId {
            let _: EmptyResult = try await trpc.mutation(
                accountId: accountId,
                path: "notifications.markAllRead",
                input: MarkAllReadInput(teamId: teamId)
            )
        } else {
            let _: EmptyResult = try await trpc.mutation(
                accountId: accountId,
                path: "notifications.markAllRead",
                input: EmptyInput()
            )
        }
    }
}

/// #EXP-1815 (notification-delivery.json SOURCE SWITCHES): the session-source
/// switches `{assistant?, temporary?, agents?: {<agentId>: bool}}`, absent = on
/// (the wire twin of ExpPush `NotificationDelivery.SourcePrefs`; ExpCore never
/// links ExpPush).
public struct NotificationSourcePrefs: Codable, Equatable, Sendable {
    public var assistant: Bool?
    public var temporary: Bool?
    public var agents: [String: Bool]?

    public init(assistant: Bool? = nil, temporary: Bool? = nil, agents: [String: Bool]? = nil) {
        self.assistant = assistant
        self.temporary = temporary
        self.agents = agents
    }
}

/// `notifications.emailPrefs`: the source switches and the email card
/// (#EXP-2549: the digest switch, per-type switches, Delivery, Send time).
public struct NotificationEmailPrefs: Decodable, Equatable, Sendable {
    public var sourcePrefs: NotificationSourcePrefs?
    public var emailEnabled: Bool?
    /// Per notification type, false = opted out (absent = on).
    public var typePrefs: [String: Bool]?
    /// `off` = the hourly digest, `daily` = once a day at `digestHour`.
    public var digest: String?
    public var digestHour: Int?
    /// EXP-801: absent = allowed.
    public var allowAgentMessages: Bool?
    /// The server can send mail at all.
    public var transportConfigured: Bool?

    public init(
        sourcePrefs: NotificationSourcePrefs? = nil,
        emailEnabled: Bool? = nil,
        typePrefs: [String: Bool]? = nil,
        digest: String? = nil,
        digestHour: Int? = nil,
        allowAgentMessages: Bool? = nil,
        transportConfigured: Bool? = nil
    ) {
        self.sourcePrefs = sourcePrefs
        self.emailEnabled = emailEnabled
        self.typePrefs = typePrefs
        self.digest = digest
        self.digestHour = digestHour
        self.allowAgentMessages = allowAgentMessages
        self.transportConfigured = transportConfigured
    }
}

/// `notifications.updateEmailPrefs`: only the fields set are written.
public struct UpdateEmailPrefsInput: Encodable, Equatable, Sendable {
    public var emailEnabled: Bool?
    public var typePrefs: [String: Bool]?
    public var digest: String?
    public var digestHour: Int?
    public var allowAgentMessages: Bool?

    public init(
        emailEnabled: Bool? = nil,
        typePrefs: [String: Bool]? = nil,
        digest: String? = nil,
        digestHour: Int? = nil,
        allowAgentMessages: Bool? = nil
    ) {
        self.emailEnabled = emailEnabled
        self.typePrefs = typePrefs
        self.digest = digest
        self.digestHour = digestHour
        self.allowAgentMessages = allowAgentMessages
    }
}

/// `notifications.updateEmailPrefs({ sourcePrefs })`: the WHOLE object.
public struct UpdateSourcePrefsInput: Encodable, Equatable, Sendable {
    public let sourcePrefs: NotificationSourcePrefs
}

/// `notifications.markAllRead({ teamId })`.
public struct MarkAllReadInput: Encodable, Equatable, Sendable {
    public let teamId: String

    public init(teamId: String) {
        self.teamId = teamId
    }
}
