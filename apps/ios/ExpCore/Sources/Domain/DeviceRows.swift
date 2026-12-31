import Foundation
import GRDB

// EXP-481: the synced `devices` / `device_worktrees` rows (shapes 17/18) as
// UI-facing values. The devices row is SERVER-AUTHORITATIVE machine state;
// online-ness is a pure client-side derivation from `last_seen_at` freshness
// (devices heartbeat ~30s), so the mapping here replaces the old
// `devices.list` poll as the machines/pickers source.

// MARK: - DeviceLiveness

public enum DeviceLiveness {
    /// Whether a devices row reads "online": `last_seen_at` within the
    /// contract window of `now`. FAIL-CLOSED, unlike session liveness — an
    /// unparseable timestamp claims an unstartable machine is startable, so
    /// nil parses read offline. A negative age (client clock behind the
    /// server stamp) clamps to online.
    public static func isOnline(lastSeenAt: String?, now: Date = Date()) -> Bool {
        guard let lastSeenAt, let seen = WireTimestamps.parse(lastSeenAt) else {
            return false
        }
        let age = now.timeIntervalSince(seen)
        if age < 0 { return true }
        return age * 1000 < Double(DomainContract.deviceOnlineWindowMs)
    }

    /// A synced row: #EXP-2873 a device whose sign-in was ended is offline
    /// whatever its heartbeat says, nothing runs on it.
    public static func isOnline(_ device: DeviceEntity, now: Date = Date()) -> Bool {
        !device.signedOut && isOnline(lastSeenAt: device.lastSeenAt, now: now)
    }
}

// MARK: - DeviceFreshness

public enum DeviceFreshness {
    /// EXP-656: may presence derived from the synced `devices` rows be
    /// rendered at all? Only when OUR OWN devices shape completed a poll
    /// within the contract window — after a suspension the rows still carry
    /// the pre-sleep `last_seen_at`, and a machine that was online the whole
    /// time renders "Paused" until the shape catches up.
    ///
    /// A stale cursor can only produce a false OFFLINE (`last_seen_at` only
    /// moves forward), so an ONLINE verdict stays trustworthy either way and
    /// callers only need this to decide whether an offline one is knowledge or
    /// ignorance. Never polled (nil) is exactly as untrustworthy as stale.
    public static func isTrustworthy(
        devicesPolledAt: Date?,
        now: Date = Date(),
        window: TimeInterval = Double(DomainContract.deviceOnlineWindowMs) / 1000
    ) -> Bool {
        guard let devicesPolledAt else { return false }
        let age = now.timeIntervalSince(devicesPolledAt)
        // A poll stamped in the future is clock skew, not staleness.
        if age < 0 { return true }
        return age < window
    }
}

// MARK: - SteerDevice mapping

public extension SteerDevice {
    /// A synced devices row as the `SteerDevice` every machines/picker
    /// surface renders — the sync-fed replacement for a `devices.list` entry.
    /// `owner` attribution mirrors the tRPC shape: set ONLY when the row is
    /// not the caller's own (name from the synced users shape — a sharing
    /// owner is always a teammate, hence inside it; fall back to the id).
    init(entity: DeviceEntity, now: Date = Date(), currentUserId: String?, ownerName: String? = nil) {
        let mine = currentUserId != nil && entity.userId == currentUserId
        self.init(
            deviceId: entity.deviceId,
            deviceLabel: entity.label,
            // EXP-849: every advertised AGENT list drops the ids this build
            // has no agent for (a daemon below the floor still names `pi`).
            // NULL stays nil: an absent advertisement means "an older sender
            // that runs claude", an empty one "nothing runnable", and
            // collapsing the two would relax the start gate.
            // #EXP-2746: a phone's list keeps its `local` agent (and only it).
            agents: Self.decodeAgentArray(entity.agents, kind: entity.kind),
            unauthedAgents: Self.decodeAgentArray(entity.unauthedAgents) ?? [],
            // EXP-749: every build above the floor reports its ACP set, so a
            // NULL column is a stale row that can start nothing.
            acpAgents: Self.decodeAgentArray(entity.acpAgents) ?? [],
            caps: Self.decodeStringArray(entity.caps) ?? [],
            kind: entity.kind,
            // EXP-924: carried verbatim; the kind fallback lives in the ONE
            // resolver (`DeviceIconDisplay`), not in the mapping.
            icon: entity.icon,
            platform: entity.platform,
            online: DeviceLiveness.isOnline(entity, now: now),
            signedOut: entity.signedOut,
            lastSeenAt: entity.lastSeenAt,
            registered: true,
            version: entity.version,
            updateRequested: entity.updateRequestedAt != nil,
            updateBlocked: entity.updateRequestedAt != nil && entity.activeSessions > 0,
            sharedTeamIds: entity.sharedTeamIds,
            assistantTeamIds: entity.assistantTeamIds,
            runnerTeamIds: entity.runnerTeamIds,
            sandbox: entity.sandbox,
            sandboxHosts: entity.sandboxHosts,
            owner: mine ? nil : DeviceOwner(id: entity.userId, name: ownerName ?? entity.userId),
            // EXP-622: a default belongs to the row's OWNER — never surface a
            // teammate's shared server as the caller's default.
            isDefault: mine && entity.isDefault,
            // EXP-484: read-only agent status the machine reported. Undecodable
            // JSON degrades to nil (the section simply doesn't render) rather
            // than dropping the whole machine.
            agentAccounts: Self.decodeAgentAccounts(entity.agentAccounts),
            agentUsage: Self.decodeAgentUsage(entity.agentUsage),
            agentUsageAt: entity.agentUsageAt,
            launchDefaults: Self.decodeLaunchDefaults(entity.launchDefaults),
            // EXP-1196: NULL (an older build) and undecodable JSON both read
            // as "no report" — the readiness block simply doesn't render.
            doctor: DeviceDoctor.decode(json: entity.doctor),
            rowId: entity.id,
            runner: RunnerSettings.Settings(json: entity.runner),
            models: DeviceModels.Report.decode(json: entity.models)
        )
    }

    private static func decodeStringArray(_ json: String?) -> [String]? {
        guard let json else { return nil }
        return try? JSONDecoder().decode([String].self, from: Data(json.utf8))
    }

    /// An advertised agent list with the retired ids dropped (EXP-849).
    private static func decodeAgentArray(_ json: String?) -> [String]? {
        decodeStringArray(json)?.filter(AgentUsagePresentation.isContractAgent)
    }

    /// #EXP-2746 (web `kindAgents`): a phone advertises only `localAgent`;
    /// every other kind only contract coding agents.
    private static func decodeAgentArray(_ json: String?, kind: String?) -> [String]? {
        guard kind == PhoneRunnerSpec.kind else { return decodeAgentArray(json) }
        return decodeStringArray(json)?.filter { DomainContract.localAgentValues.contains($0) }
    }

    /// EXP-849: a retired agent's stored defaults (and a `defaultAgent`
    /// naming one) drop here, so no picker can seed itself off an agent this
    /// build cannot run.
    private static func decodeLaunchDefaults(_ json: String?) -> DeviceLaunchDefaults? {
        guard let json,
              let decoded = try? JSONDecoder().decode(DeviceLaunchDefaults.self, from: Data(json.utf8))
        else { return nil }
        let defaultAgent = decoded.defaultAgent.flatMap {
            AgentUsagePresentation.isContractAgent($0) ? $0 : nil
        }
        return DeviceLaunchDefaults(
            defaultAgent: defaultAgent,
            agents: decoded.agents?.filter { AgentUsagePresentation.isContractAgent($0.key) },
            computerUse: decoded.computerUse,
            computerUseModel: decoded.computerUseModel,
            computerUseDisplayId: decoded.computerUseDisplayId,
            genuiModel: decoded.genuiModel,
            genuiFallback: decoded.genuiFallback
        )
    }

    /// EXP-849: keys this build has no agent for are dropped once, here, for
    /// every reader of the row. One malformed ENTRY drops alone
    /// (`FailableAgentAccount`) instead of blanking every agent's status.
    private static func decodeAgentAccounts(_ json: String?) -> [String: AgentAccount]? {
        guard let json else { return nil }
        return (try? JSONDecoder().decode([String: FailableAgentAccount].self, from: Data(json.utf8)))?
            .compactMapValues(\.value)
            .filter { AgentUsagePresentation.isContractAgent($0.key) }
    }

    private static func decodeAgentUsage(_ json: String?) -> [String: AgentUsage]? {
        guard let json else { return nil }
        return (try? JSONDecoder().decode([String: FailableAgentUsage].self, from: Data(json.utf8)))?
            .compactMapValues(\.value)
            .filter { AgentUsagePresentation.isContractAgent($0.key) }
    }
}

/// An account entry that never throws: a malformed one is dropped instead of
/// blanking the whole `agent_accounts` map (the `FailableUsageWindow` shape).
private struct FailableAgentAccount: Decodable {
    let value: AgentAccount?

    init(from decoder: Decoder) throws {
        value = try? AgentAccount(from: decoder)
    }
}

/// Same for one agent's usage report in `agent_usage`.
private struct FailableAgentUsage: Decodable {
    let value: AgentUsage?

    init(from decoder: Decoder) throws {
        value = try? AgentUsage(from: decoder)
    }
}

// MARK: - DeviceQueries

/// One-shot reads over the synced device rows — the sync-fed replacement for
/// the old `devices.list` start-target poll (same output shape, no network).
/// Own rows always; teammates' shared server rows only when scoped to their
/// team.
public enum DeviceQueries {
    public static func devices(
        db: DatabaseManager,
        accountId: String,
        teamId: String?,
        userId: String?,
        now: Date = Date()
    ) async -> [SteerDevice] {
        guard let pool = try? db.pool(forAccountId: accountId) else { return [] }
        let rows = (try? await pool.read { db in try DeviceEntity.fetchAll(db) }) ?? []
        let users = (try? await pool.read { db in try UserEntity.fetchAll(db) }) ?? []
        return compose(rows: rows, users: users, teamId: teamId, userId: userId, now: now)
    }

    /// The machines a remote start can reach right now — pre-filtered to
    /// online, like the tRPC helper it replaces (pickers additionally drop
    /// nothing-runnable machines themselves, EXP-409).
    public static func onlineStartTargets(
        db: DatabaseManager,
        accountId: String,
        teamId: String?,
        userId: String?,
        now: Date = Date()
    ) async -> [SteerDevice] {
        // #EXP-2466: a cloud device counts by `devicePresence(...).pickable`
        // (a suspended one is a target: the send wakes it).
        let cloud = await cloudStates(db: db, accountId: accountId)
        return await devices(db: db, accountId: accountId, teamId: teamId, userId: userId, now: now)
            .filter { CloudDeviceRows.presence($0, states: cloud).pickable }
    }

    /// #EXP-2466: the synced cloud devices' states (`CloudDeviceRows.presence`).
    public static func cloudStates(db: DatabaseManager, accountId: String) async -> [String: CloudDeviceRows.State] {
        guard let pool = try? db.pool(forAccountId: accountId) else { return [:] }
        return (try? await pool.read { db in try CloudDeviceRows.fetchStates(db) }) ?? [:]
    }

    /// EXP-1169: the join rule's one input. After a `teamInvites.accept`, a
    /// caller with NO own machine gets the device setup step; one who owns
    /// any keeps today's flow. Local rows only, never the network: the
    /// pipeline restart that follows a join leaves the persisted rows alone.
    public static func ownsDevice(
        db: DatabaseManager,
        accountId: String,
        userId: String?
    ) async -> Bool {
        guard let pool = try? db.pool(forAccountId: accountId) else { return false }
        let rows = (try? await pool.read { db in try DeviceEntity.fetchAll(db) }) ?? []
        return ownsDevice(rows: rows, userId: userId)
    }

    /// Pure form of `ownsDevice`: the same `isMine` the device setup block
    /// lists, so the rule and the list can never disagree.
    public static func ownsDevice(rows: [DeviceEntity], userId: String?) -> Bool {
        compose(rows: rows, users: [], teamId: nil, userId: userId).contains(where: \.isMine)
    }

    /// Pure composition (unit-testable): own rows first, then teammates' rows
    /// shared with [teamId] — the `devices.list` grouping the surfaces
    /// already render. Within each group online machines lead, sorted by
    /// label so heartbeats can't reorder them (EXP-623); offline rows don't
    /// beat, so last-seen desc is stable there.
    public static func compose(
        rows: [DeviceEntity],
        users: [UserEntity],
        teamId: String?,
        userId: String?,
        now: Date = Date()
    ) -> [SteerDevice] {
        compose(
            rows: rows, users: users, teamIds: teamId.map { [$0] } ?? [],
            userId: userId, now: now
        )
    }

    /// EXP-1186: the Devices tab is cross-team — own rows, then teammates'
    /// servers shared with ANY of `teamIds` (the caller's member teams). A
    /// server shared with several of them is one row, listed once.
    public static func compose(
        rows: [DeviceEntity],
        users: [UserEntity],
        teamIds: Set<String>,
        userId: String?,
        now: Date = Date()
    ) -> [SteerDevice] {
        // #EXP-2161: a member space is never a device (`listed`).
        let rows = DeviceEntity.listed(rows)
        // users.name is nullable — flatten so the lookup yields String?.
        let nameById: [String: String] = Dictionary(
            users.compactMap { user in user.name.map { (user.id, $0) } },
            uniquingKeysWith: { a, _ in a }
        )
        func mapped(_ entity: DeviceEntity) -> SteerDevice {
            SteerDevice(
                entity: entity, now: now, currentUserId: userId,
                ownerName: nameById[entity.userId]
            )
        }
        func stableOrder(_ a: DeviceEntity, _ b: DeviceEntity) -> Bool {
            let aOnline = DeviceLiveness.isOnline(a, now: now)
            let bOnline = DeviceLiveness.isOnline(b, now: now)
            if aOnline != bOnline { return aOnline }
            if !aOnline, a.lastSeenAt != b.lastSeenAt {
                // ISO stamps order lexicographically — desc = most recent first.
                return (a.lastSeenAt ?? "") > (b.lastSeenAt ?? "")
            }
            let aLabel = a.label.lowercased()
            let bLabel = b.label.lowercased()
            if aLabel != bLabel { return aLabel < bLabel }
            return a.deviceId < b.deviceId
        }
        let own = rows
            .filter { userId != nil && $0.userId == userId }
            .sorted(by: stableOrder)
        let shared = rows
            .filter { row in
                guard row.userId != userId, !teamIds.isEmpty else { return false }
                // FEED-33: shared with several teams — one of these among them.
                // #EXP-2305: any kind (a desktop app shares too, web
                // `composeDeviceList`).
                return row.sharedTeamIds.contains(where: teamIds.contains)
            }
            .sorted(by: stableOrder)
        // #EXP-2305 (device-sharing.json `pickupCases`): every own machine,
        // whatever it is shared with (the owner is never restricted on their
        // own devices).
        return own.map(mapped) + shared.map(mapped)
    }
}
