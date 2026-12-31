import Foundation
import os

// Mirrors apps/web/src/lib/trpc/devices.ts (EXP-403): the per-user machine
// registry. Desktops and headless `exponential` daemon servers register
// themselves and heartbeat, and the durable rows themselves reach the clients
// through the `devices` shape (EXP-481) — read them via `DeviceQueries`
// (Domain/DeviceRows.swift), never by polling.
// What is left here is what a shape cannot carry: the registry MUTATIONS, the
// owner→device command queue, and the instance-wide latest-version hint.

private struct EmptyInput: Encodable {}

private struct DeviceIdInput: Encodable {
    let deviceId: String
}

private struct RemoveSignsOut: Decodable {
    let devices: String?
}

/// #EXP-2248: `devices.modelCommand` (device-models.json `commands`).
private struct ModelCommandInput: Encodable {
    let deviceId: String
    let action: String
    let modelId: String
    /// #EXP-2302: a peer row's Download pulls from this own device (nil = omitted).
    let fromDeviceId: String?
}

/// #EXP-2302: `devices.privateModels`' answer (device-models.json STORAGE).
private struct PrivateModelsAnswer: Decodable {
    struct Device: Decodable {
        let deviceId: String
        let items: [DeviceModels.Item]
    }
    let devices: [Device]
}

private struct RenameDeviceInput: Encodable {
    let deviceId: String
    let label: String
}

/// EXP-924: `devices.setIcon` — the owner-picked display glyph. Hand-encoded
/// because the server takes `deviceIcon | null` and NOT an absent key: a reset
/// to the kind default must ride as an explicit JSON null, which the
/// synthesized encoder would drop instead.
private struct SetIconInput: Encodable {
    let deviceId: String
    let icon: String?

    enum CodingKeys: String, CodingKey {
        case deviceId, icon
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(deviceId, forKey: .deviceId)
        if let icon {
            try c.encode(icon, forKey: .icon)
        } else {
            try c.encodeNil(forKey: .icon)
        }
    }
}

/// EXP-622: `devices.setDefault` — flag/unflag the caller's default machine.
private struct SetDefaultInput: Encodable {
    let deviceId: String
    let isDefault: Bool
}

/// FEED-33: `devices.setShared` toggles ONE team in or out of the machine's
/// shared set (`{deviceId, teamId, shared}`); the pre-FEED-33 single-team
/// `teamId: string | null` form is legacy.
private struct SetSharedInput: Encodable {
    let deviceId: String
    let teamId: String
    let shared: Bool
}

/// FEED-149: `devices.dropShare` — a team OWNER drops a teammate's share of
/// a machine from that team. `id` is the devices ROW id (`SteerDevice.rowId`),
/// not the machine id: a legacy duplicate shares the machine id.
private struct DropShareInput: Encodable {
    let id: String
    let teamId: String
}

/// EXP-481: one agent's launch defaults in `devices.setLaunchDefaults` wire
/// form. Only set fields ride (synthesized encodeIfPresent) — the server
/// clamps vocabulary field-wise either way.
public struct AgentLaunchDefaultsInput: Encodable, Sendable {
    public let model: String?
    public let effort: String?
    /// EXP-1082 §6: the desktop's auto-rotate toggle, ECHOED from the synced
    /// row on every whole-object save. The server keeps no key a save
    /// omits, so a sender that omitted it would clear the toggle.
    /// Never invented here: absent stays absent, present rides verbatim.
    public let autoRotateAccounts: Bool?

    public init(
        model: String? = nil,
        effort: String? = nil,
        autoRotateAccounts: Bool? = nil
    ) {
        self.model = model
        self.effort = effort
        self.autoRotateAccounts = autoRotateAccounts
    }
}

/// EXP-481: the whole-object `launchDefaults` payload — the device settings
/// sheet sends the full edited struct (UI edits omit `expectedUpdatedAt`
/// server-side: unconditional last-write-wins between humans).
///
/// EXP-1158: no `defaultAgent` and no account. The stored `defaultAgent` is
/// the machine's LAST USED agent, which only the DEVICE writes; the server
/// carries it forward when a save omits it. Fields ride only when set.
///
/// EXP-1196: `computerUse` = the DEVICE-level switch, a top-level key beside
/// `agents`. The sheet sends what it shows (seeded from the row, explicit once
/// toggled); nil writes no key, which the server stores as off.
/// EXP-1236: `computerUseModel` rides the same way beside it (a contract
/// `computerUseModel` alias; the server clamps unknown ones).
/// NEW-59: `computerUseDisplayId` (the work screen) is TRI-STATE: `.keep`
/// writes no key (the server carries the stored display forward), `.auto` an
/// explicit null (clears it to Auto), `.display(id)` the display's stable id
/// (#FEED-161).
/// #EXP-2524: `genuiModel` + `genuiFallback` ride like `computerUseModel`,
/// but an OMITTED key clears (the server's clamp): the sheet sends both
/// every save, the fallback even while the model is Off (nil = Off).
public struct DeviceLaunchDefaultsInput: Encodable, Sendable {
    public enum DisplayPick: Equatable, Sendable {
        case keep
        case auto
        case display(String)

        /// The sheet's draft (nil = Auto) as an explicit pick.
        public init(_ value: String?) {
            self = value.map(DisplayPick.display) ?? .auto
        }
    }

    public let agents: [String: AgentLaunchDefaultsInput]?
    public let computerUse: Bool?
    public let computerUseModel: String?
    public let computerUseDisplayId: DisplayPick
    public let genuiModel: String?
    public let genuiFallback: String?

    public init(
        agents: [String: AgentLaunchDefaultsInput]? = nil,
        computerUse: Bool? = nil,
        computerUseModel: String? = nil,
        computerUseDisplayId: DisplayPick = .keep,
        genuiModel: String? = nil,
        genuiFallback: String? = nil
    ) {
        self.agents = agents
        self.computerUse = computerUse
        self.computerUseModel = computerUseModel
        self.computerUseDisplayId = computerUseDisplayId
        self.genuiModel = genuiModel
        self.genuiFallback = genuiFallback
    }

    private enum CodingKeys: String, CodingKey {
        case agents, computerUse, computerUseModel, computerUseDisplayId, genuiModel, genuiFallback
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(agents, forKey: .agents)
        try c.encodeIfPresent(computerUse, forKey: .computerUse)
        try c.encodeIfPresent(computerUseModel, forKey: .computerUseModel)
        switch computerUseDisplayId {
        case .keep: break
        case .auto: try c.encodeNil(forKey: .computerUseDisplayId)
        case .display(let id): try c.encode(id, forKey: .computerUseDisplayId)
        }
        try c.encodeIfPresent(genuiModel, forKey: .genuiModel)
        try c.encodeIfPresent(genuiFallback, forKey: .genuiFallback)
    }
}

private struct SetLaunchDefaultsInput: Encodable {
    let deviceId: String
    let launchDefaults: DeviceLaunchDefaultsInput
}

private struct CreateCommandInput: Encodable {
    let deviceId: String
    /// `agent_login` (EXP-484: `agent` required, `switch` optional) |
    /// `agent_login_code` (EXP-765: `agent` + `code` required) |
    /// `agent_update` (EXP-1196: `agent` required — the agent CLI's own
    /// self-updater, the readiness block's Update pill).
    /// EXP-1042: this client no longer emits `worktree_remove` /
    /// `worktree_prune` — the worktree inventory is an IDE surface now, and
    /// EXP-1060 (compat round 26) retired those kinds server-side along with
    /// the `repoFullName`/`branch` keys they alone needed.
    let kind: String
    /// EXP-484: contract `codingAgent` id for `agent_login` (an id outside
    /// the contract is refused
    /// server-side — it has no remote sign-in).
    let agent: String?
    /// EXP-484: sign out first, then sign in as somebody else. `switch` is a
    /// Swift keyword, so the property is renamed and the wire key restored via
    /// CodingKeys; the server takes a real JSON boolean.
    let switchAccount: Bool?
    /// EXP-765: the authorization code the browser showed, for
    /// `agent_login_code` — the machine types it into the sign-in still
    /// waiting on its own screen. The server trims it and refuses an empty
    /// one; nil is simply omitted like the rest.
    let code: String?
    /// EXP-829 (`agent_usage_refresh`, EXP-747 C4): which login profile to
    /// re-read. EXP-862's `agent_profile_remove` names its target with it
    /// too. On `agent_login` it is the INTENDED profile (the row whose Sign in
    /// was tapped; nil = "Add account"): the machine lands the login on the
    /// profile matching its EMAIL regardless, and uses this only to tell a
    /// duplicate apart.
    let profileId: String?
    /// EXP-1533 `agent_login`: mint a one-year `claude setup-token` login for
    /// `profileId` instead of a browser login (claude only; EXP-1626: only
    /// "Persist login" / "Renew persisted login" on an existing profile —
    /// every other sign-in is the browser login). Nil is omitted.
    let longLived: Bool?
    /// EXP-1626 `agent_login_cancel` (+ `agent`): the `agent_login` row the
    /// requester walked away from — the machine stops that run. Nil is
    /// omitted.
    let loginCommandId: String?

    enum CodingKeys: String, CodingKey {
        case deviceId, kind, agent, code, profileId, longLived, loginCommandId
        case switchAccount = "switch"
    }
}

/// EXP-481: `devices.createCommand`'s result — the id the issuing UI polls.
public struct CreatedDeviceCommand: Decodable, Sendable {
    public let id: String

    public init(id: String) {
        self.id = id
    }
}

private struct GetCommandInput: Encodable {
    let commandId: String
}

/// EXP-481: one queued owner→device command (`devices.getCommand`). The
/// issuing sheet polls `status` (`pending` → `done` | `failed`) and renders
/// `result` — the device-reported message — on failure (and as the prune
/// summary on success).
public struct DeviceCommand: Decodable, Sendable {
    public let id: String
    public let kind: String
    public let status: String
    public let result: String?
    public let completedAt: String?

    public init(id: String, kind: String, status: String, result: String?, completedAt: String?) {
        self.id = id
        self.kind = kind
        self.status = status
        self.result = result
        self.completedAt = completedAt
    }

    public var isPending: Bool { status == "pending" }
    public var isFailed: Bool { status == "failed" }
}

// #EXP-2231 (device-sandbox.json): the sandbox and its allowed hosts.
private struct SetSandboxInput: Encodable {
    let deviceId: String
    let sandbox: Bool
    /// A team owner's row of the machine; the owner's own call sends none.
    let id: String?
}

private struct SetSandboxHostsInput: Encodable {
    let deviceId: String
    let hosts: [String]
}

// #EXP-2161 (member-space.json): members' Assistants on a shared device.
private struct SetAssistantTeamInput: Encodable {
    let deviceId: String
    let teamId: String
    let allowed: Bool
}

private struct SpaceRequestInput: Encodable {
    let deviceId: String
    let teamId: String
}

private struct SpaceIdInput: Encodable { let spaceId: String }
private struct RowIdInput: Encodable { let id: String }

/// `memberSpaces.request`: the space's own device id (the Assistant's now).
public struct MemberSpaceRequested: Decodable, Sendable {
    public let spaceId: String
    public let deviceId: String
}

/// `memberSpaces.forDevice`: one member with a space on a device.
public struct MemberSpaceMember: Decodable, Equatable, Sendable, Identifiable {
    public let spaceId: String
    public let userId: String
    public let name: String
    public let teamId: String?
    public var id: String { spaceId }

    public init(spaceId: String, userId: String, name: String, teamId: String?) {
        self.spaceId = spaceId
        self.userId = userId
        self.name = name
        self.teamId = teamId
    }
}

private struct MemberSpaceMembers: Decodable { let members: [MemberSpaceMember] }

/// `memberSpaces.mine`: the caller's own space, if any.
public struct MemberSpaceMine: Decodable, Sendable {
    public struct Space: Decodable, Sendable {
        public let spaceId: String
        public let deviceId: String
        /// `starting` | `waiting` | `ready`.
        public let status: String
    }
    public let space: Space?
}

/// #EXP-2243: `devices.latestVersions`' last answer per account, for the app
/// run: a Devices page draws it at once and reads the server again only
/// once it is older than `maxAge`.
public final class LatestVersionsCache: Sendable {
    /// How long an answer stands in for a read.
    public static let maxAge: TimeInterval = 600

    private let entries = OSAllocatedUnfairLock<[String: Entry]>(initialState: [:])

    private struct Entry: Sendable {
        let versions: LatestVersions
        let at: Date
    }

    public init() {}

    /// The last answer, whatever its age.
    public func value(accountId: String) -> LatestVersions? {
        entries.withLock { $0[accountId]?.versions }
    }

    /// The last answer while it is younger than `maxAge`.
    public func fresh(accountId: String, maxAge: TimeInterval = LatestVersionsCache.maxAge, now: Date = Date()) -> LatestVersions? {
        entries.withLock { entries in
            guard let entry = entries[accountId] else { return nil }
            let age = now.timeIntervalSince(entry.at)
            return age >= 0 && age < maxAge ? entry.versions : nil
        }
    }

    public func store(_ versions: LatestVersions, accountId: String, now: Date = Date()) {
        entries.withLock { $0[accountId] = Entry(versions: versions, at: now) }
    }
}

public final class DevicesApi: Sendable {
    private let trpc: TrpcClient
    /// #EXP-2243: `latestVersions`' answers.
    public let latestVersionsCache = LatestVersionsCache()

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// EXP-420: the instance's latest client versions per channel
    /// (`devices.latestVersions` query) — instance config, not machine state,
    /// so it rides tRPC while the machines themselves stream off the devices
    /// shape. Gates the Update affordance on an actually-newer build; either
    /// channel is nil when the server doesn't know. #EXP-2243: an answer
    /// younger than `LatestVersionsCache.maxAge` stands in for the read.
    public func latestVersions(accountId: String) async throws -> LatestVersions {
        if let fresh = latestVersionsCache.fresh(accountId: accountId) { return fresh }
        let versions: LatestVersions = try await trpc.query(accountId: accountId, path: "devices.latestVersions")
        latestVersionsCache.store(versions, accountId: accountId)
        return versions
    }

    /// Rename a registered machine. The REGISTRY label is authoritative, so
    /// the new name shows immediately whether the machine is online or not.
    public func rename(accountId: String, deviceId: String, label: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.rename",
            input: RenameDeviceInput(deviceId: deviceId, label: label)
        )
    }

    /// EXP-924: pick a machine's display glyph from the DEVICE icon set
    /// (contract `deviceIcon`); nil resets it to the kind default. Like the
    /// rename, the registry row is authoritative and the result arrives back
    /// through the devices shape, so it works while the machine is offline.
    public func setIcon(accountId: String, deviceId: String, icon: String?) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.setIcon",
            input: SetIconInput(deviceId: deviceId, icon: icon)
        )
    }

    /// EXP-622: make this machine the caller's default — the row every device
    /// picker prefills. The server clears the flag on their other machines in
    /// the same transaction, so the result arrives through the devices shape.
    public func setDefault(accountId: String, deviceId: String, isDefault: Bool) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.setDefault",
            input: SetDefaultInput(deviceId: deviceId, isDefault: isDefault)
        )
    }

    /// #EXP-2248: queue a model action (`download | retry | remove |
    /// activate`) on one of the caller's own devices; the device runs it and
    /// re-reports `models` through the devices shape.
    /// #EXP-2302: `fromDeviceId` = a peer row's source (another own device).
    public func modelCommand(
        accountId: String, deviceId: String, action: String, modelId: String, fromDeviceId: String? = nil
    ) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.modelCommand",
            input: ModelCommandInput(deviceId: deviceId, action: action, modelId: modelId, fromDeviceId: fromDeviceId)
        )
    }

    /// #EXP-2302 (device-models.json STORAGE): owner-only, input-less: the
    /// private `ui` items of the CALLER's devices, which `devices.models` no
    /// longer syncs; deviceId → items.
    public func privateModels(accountId: String) async throws -> [String: [DeviceModels.Item]] {
        let answer: PrivateModelsAnswer = try await trpc.query(accountId: accountId, path: "devices.privateModels")
        var out: [String: [DeviceModels.Item]] = [:]
        for device in answer.devices { out[device.deviceId] = device.items }
        return out
    }

    /// `devices.removeSignsOut`: the other listed devices a Remove signs out,
    /// in words; nil = none.
    public func removeSignsOut(accountId: String, deviceId: String) async throws -> String? {
        let answer: RemoveSignsOut = try await trpc.query(
            accountId: accountId, path: "devices.removeSignsOut", input: DeviceIdInput(deviceId: deviceId)
        )
        return answer.devices
    }

    /// Forget a machine — drops the registry row only. A still-running daemon
    /// re-registers itself on its next heartbeat, and a live relay connection
    /// is untouched.
    public func remove(accountId: String, deviceId: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.remove",
            input: DeviceIdInput(deviceId: deviceId)
        )
    }

    /// Ask a daemon server to self-update: the flag rides its next heartbeat,
    /// and the row's `updateRequested` stays true until the daemon
    /// re-registers after acting on it (whether or not a newer build existed).
    public func requestUpdate(accountId: String, deviceId: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.requestUpdate",
            input: DeviceIdInput(deviceId: deviceId)
        )
    }

    /// EXP-481/FEED-33: share / unshare one of the caller's SERVER machines
    /// with ONE team; the other teams in its set are untouched. Sharing is
    /// the consent that lets that team's members remote-start on the box;
    /// removing a team ends its hosted runs server-side.
    public func setShared(accountId: String, deviceId: String, teamId: String, shared: Bool) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.setShared",
            input: SetSharedInput(deviceId: deviceId, teamId: teamId, shared: shared)
        )
    }

    /// #EXP-2231: the device's owner turns the sandbox on or off; a team
    /// owner (`id` = their sharing row) only on.
    public func setSandbox(accountId: String, deviceId: String, sandbox: Bool, id: String? = nil) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "devices.setSandbox",
            input: SetSandboxInput(deviceId: deviceId, sandbox: sandbox, id: id)
        )
    }

    /// #EXP-2231: the owner's allowed `host:port` list (stored normalised).
    public func setSandboxHosts(accountId: String, deviceId: String, hosts: [String]) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "devices.setSandboxHosts",
            input: SetSandboxHostsInput(deviceId: deviceId, hosts: hosts)
        )
    }

    /// #EXP-2161: the device's owner opts one shared team in or out of
    /// members' Assistants (PRECONDITION_FAILED with the doctor's detail).
    public func setAssistantTeam(accountId: String, deviceId: String, teamId: String, allowed: Bool) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "devices.setAssistantTeam",
            input: SetAssistantTeamInput(deviceId: deviceId, teamId: teamId, allowed: allowed)
        )
    }

    /// #EXP-2161: a team OWNER switches members' Assistants off on a
    /// teammate's device (the row id).
    public func dropAssistantTeam(accountId: String, id: String, teamId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "devices.dropAssistantTeam", input: DropShareInput(id: id, teamId: teamId))
    }

    /// #EXP-2161: run the caller's Assistant on a team device (the HOST's
    /// device id), picked through `teamId`.
    public func requestMemberSpace(accountId: String, deviceId: String, teamId: String) async throws -> MemberSpaceRequested {
        try await trpc.mutation(accountId: accountId, path: "memberSpaces.request", input: SpaceRequestInput(deviceId: deviceId, teamId: teamId))
    }

    /// #EXP-2161: the members with a space on a device (its row id).
    public func memberSpaces(accountId: String, rowId: String) async throws -> [MemberSpaceMember] {
        let answer: MemberSpaceMembers = try await trpc.query(accountId: accountId, path: "memberSpaces.forDevice", input: RowIdInput(id: rowId))
        return answer.members
    }

    /// #EXP-2161: the device owner's, or a team owner's, Remove.
    public func removeMemberSpace(accountId: String, spaceId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "memberSpaces.remove", input: SpaceIdInput(spaceId: spaceId))
    }

    /// #EXP-2161: the caller's own space and whether it waits for approval.
    public func myMemberSpace(accountId: String) async throws -> MemberSpaceMine {
        try await trpc.query(accountId: accountId, path: "memberSpaces.mine")
    }

    /// FEED-149: a team owner removes a TEAMMATE'S machine from one team —
    /// drops that team from the row's shared set (non-owners are FORBIDDEN).
    /// Sessions teammates started on it end server-side; the row leaves the
    /// list through the devices shape.
    public func dropShare(accountId: String, id: String, teamId: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.dropShare",
            input: DropShareInput(id: id, teamId: teamId)
        )
    }

    /// EXP-481: edit a machine's SERVER-AUTHORITATIVE launch defaults —
    /// applies immediately server-side (an offline machine converges on its
    /// next heartbeat, so this needs no online gate).
    public func setLaunchDefaults(
        accountId: String,
        deviceId: String,
        launchDefaults: DeviceLaunchDefaultsInput
    ) async throws {
        try await trpc.mutationVoid(
            accountId: accountId,
            path: "devices.setLaunchDefaults",
            input: SetLaunchDefaultsInput(deviceId: deviceId, launchDefaults: launchDefaults)
        )
    }

    /// EXP-481: queue a command for the device (owner-only). Runs on its next
    /// heartbeat — immediately when online (relay nudge), on return when
    /// offline.
    /// EXP-1042: the app sends only the `agent_login*` kinds. It no longer
    /// emits `worktree_remove` / `worktree_prune` (the inventory left the
    /// phone for the IDE); EXP-1060 (compat round 26) retired those kinds
    /// server-side along with their `repoFullName`/`branch` keys.
    /// EXP-484: `agent_login` needs `agent` (and optionally `switchAccount`) —
    /// the device runs the agent's own sign-in and completes the command early
    /// with the URL/code as its `result`.
    /// EXP-765: `agent_login_code` needs `agent` + `code` — the way BACK from
    /// that link, typed into the sign-in still waiting on the machine.
    /// EXP-1533: `agent_login` + `longLived` (claude + `profileId`) = the
    /// same sign-in flow minting a one-year login on that profile.
    /// EXP-1626: `agent_login_cancel` + `agent` + `loginCommandId` stops a
    /// sign-in whose sheet closed before it landed.
    public func createCommand(
        accountId: String,
        deviceId: String,
        kind: String,
        agent: String? = nil,
        switchAccount: Bool? = nil,
        code: String? = nil,
        profileId: String? = nil,
        longLived: Bool? = nil,
        loginCommandId: String? = nil
    ) async throws -> CreatedDeviceCommand {
        try await trpc.mutation(
            accountId: accountId,
            path: "devices.createCommand",
            input: CreateCommandInput(
                deviceId: deviceId, kind: kind, agent: agent, switchAccount: switchAccount,
                code: code, profileId: profileId, longLived: longLived == true ? true : nil,
                loginCommandId: loginCommandId
            )
        )
    }

    /// EXP-1626: the kind a closed sign-in sheet queues for its login.
    public static let agentLoginCancelKind = "agent_login_cancel"

    /// EXP-1196: the readiness block's remote Update pill — queue
    /// `agent_update {agent}`; the machine runs that agent CLI's own
    /// self-updater and its next doctor report shows the result.
    @discardableResult
    public func requestAgentUpdate(
        accountId: String,
        deviceId: String,
        agent: String
    ) async throws -> CreatedDeviceCommand {
        try await createCommand(
            accountId: accountId, deviceId: deviceId, kind: Self.agentUpdateKind, agent: agent
        )
    }

    public static let agentUpdateKind = "agent_update"

    /// EXP-1111/1169: mint the one-time `EXP_INSTALL_TOKEN` the device-setup
    /// card puts into its install command (one live token per user; a remint
    /// revokes the earlier one). Rate limited server-side: callers treat every
    /// failure as "no token" and show the plain command.
    public func createInstallToken(accountId: String) async throws -> CliInstallToken {
        try await trpc.mutation(
            accountId: accountId,
            path: "devices.createInstallToken",
            input: EmptyInput()
        )
    }

    /// EXP-481: the issuing UI's poll target while a command is in flight
    /// (the material outcome also lands via the device_worktrees shape when
    /// the device re-reports).
    public func getCommand(accountId: String, commandId: String) async throws -> DeviceCommand {
        try await trpc.query(
            accountId: accountId,
            path: "devices.getCommand",
            input: GetCommandInput(commandId: commandId)
        )
    }
}
