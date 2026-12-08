import Foundation

// Mirrors apps/web/src/lib/trpc/agents.ts (NEW-2). A team agent is a
// DEFINITION row (`agents`: name, icon, color, server-only instructions,
// triggers, its runner = device + cli + account + model), never a session.
// It runs as conversation sessions (one per member, `sessions.agent_id`);
// messaging one is `sessions.send({agentId, text})`. Member list/get, owner
// create/update/delete. The synced `agents` shape carries everything but the
// instructions (and the server's trigger bookkeeping).

/// `agents.create` (owner-only). `triggers` = the whole array, sent without
/// ids (the server mints them).
public struct AgentCreateInput: Encodable, Sendable, Equatable {
    public var teamId: String
    public var name: String
    public var icon: String?
    public var color: String?
    public var instructions: String
    public var triggers: [AgentTriggerInput]
    public var deviceId: String
    /// Contract `codingAgent` (claude/codex); nil = the device's default.
    public var cli: String?
    /// The login profile on the device; nil = its last used one.
    public var account: String?
    public var model: String?
    /// #FEED-365: the team repository its conversations start in; nil = none.
    public var repositoryId: String?

    public init(
        teamId: String,
        name: String,
        icon: String? = nil,
        color: String? = nil,
        instructions: String = "",
        triggers: [AgentTriggerInput] = [],
        deviceId: String,
        cli: String? = nil,
        account: String? = nil,
        model: String? = nil,
        repositoryId: String? = nil
    ) {
        self.teamId = teamId
        self.name = name
        self.icon = icon
        self.color = color
        self.instructions = instructions
        self.triggers = triggers
        self.deviceId = deviceId
        self.cli = cli
        self.account = account
        self.model = model
        self.repositoryId = repositoryId
    }

    enum CodingKeys: String, CodingKey {
        case teamId, name, icon, color, instructions, triggers, deviceId, cli, account, model, repositoryId
    }

    // Every nil is OMITTED (`.optional()` on the router).
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(name, forKey: .name)
        try c.encodeIfPresent(icon, forKey: .icon)
        try c.encodeIfPresent(color, forKey: .color)
        try c.encode(instructions, forKey: .instructions)
        try c.encode(triggers, forKey: .triggers)
        try c.encode(deviceId, forKey: .deviceId)
        try c.encodeIfPresent(cli, forKey: .cli)
        try c.encodeIfPresent(account, forKey: .account)
        try c.encodeIfPresent(model, forKey: .model)
        try c.encodeIfPresent(repositoryId, forKey: .repositoryId)
    }
}

/// A partial `agents.update` (owner-gated). An OMITTED field (nil) keeps the
/// row's value; `account` / `model` are clearable, so `.some(nil)` sends an
/// explicit null ("the device's last used login" / "the CLI default").
/// `triggers` is the WHOLE array or nothing.
public struct AgentPatch: Sendable, Equatable {
    public var name: String?
    public var icon: String?
    public var color: String?
    public var instructions: String?
    public var triggers: [AgentTriggerInput]?
    public var deviceId: String?
    public var cli: String?
    public var account: String??
    public var model: String??
    /// #FEED-365: the agent's repository (`.some(nil)` clears it).
    public var repositoryId: String??
    public var sortOrder: Double?
    /// #EXP-1661: the WHOLE skill list (an empty one = none) or nothing.
    public var skillIds: [String]?
    /// #EXP-1793: the WHOLE MCP server list (an empty one = none) or nothing.
    public var mcpServerIds: [String]?
    /// #EXP-1988 (`assistant.teamPicks`): the team whose picks `skillIds` /
    /// `mcpServerIds` replace (a section of Settings › Assistant); nil = the
    /// agent's own team and the teams the written ids name. Never a change
    /// on its own.
    public var pickTeamId: String?
    /// #EXP-1847: the agent's own voice keys (`.some(nil)` clears one).
    public var voice: AgentVoicePatch?

    public init(
        name: String? = nil,
        icon: String? = nil,
        color: String? = nil,
        instructions: String? = nil,
        triggers: [AgentTriggerInput]? = nil,
        deviceId: String? = nil,
        cli: String? = nil,
        account: String?? = nil,
        model: String?? = nil,
        repositoryId: String?? = nil,
        sortOrder: Double? = nil,
        skillIds: [String]? = nil,
        mcpServerIds: [String]? = nil,
        pickTeamId: String? = nil,
        voice: AgentVoicePatch? = nil
    ) {
        self.voice = voice
        self.pickTeamId = pickTeamId
        self.name = name
        self.icon = icon
        self.color = color
        self.instructions = instructions
        self.triggers = triggers
        self.deviceId = deviceId
        self.cli = cli
        self.account = account
        self.model = model
        self.repositoryId = repositoryId
        self.sortOrder = sortOrder
        self.skillIds = skillIds
        self.mcpServerIds = mcpServerIds
    }

    /// Nothing changed — no id-only mutation.
    public var isEmpty: Bool {
        name == nil && icon == nil && color == nil && instructions == nil && triggers == nil
            && deviceId == nil && cli == nil && account == nil && model == nil && repositoryId == nil && sortOrder == nil
            && skillIds == nil && mcpServerIds == nil && (voice?.isEmpty ?? true)
    }
}

/// Internal (not private) so the wire test can pin omit-vs-null per field.
struct UpdateAgentInput: Encodable {
    let id: String
    let patch: AgentPatch

    enum CodingKeys: String, CodingKey {
        case id, name, icon, color, instructions, triggers, triggerKinds, deviceId, cli, account, model, repositoryId, sortOrder, skillIds, mcpServerIds, pickTeamId, voice
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encodeIfPresent(patch.name, forKey: .name)
        try c.encodeIfPresent(patch.icon, forKey: .icon)
        try c.encodeIfPresent(patch.color, forKey: .color)
        try c.encodeIfPresent(patch.instructions, forKey: .instructions)
        // The whole array, an EMPTY one included ("no triggers left").
        try c.encodeIfPresent(patch.triggers, forKey: .triggers)
        // #EXP-1850: every triggers write names all four kinds (the server
        // replaces only the named ones; this build reads them all).
        if patch.triggers != nil {
            try c.encode(DomainContract.agentTriggerKindValues, forKey: .triggerKinds)
        }
        try c.encodeIfPresent(patch.deviceId, forKey: .deviceId)
        try c.encodeIfPresent(patch.cli, forKey: .cli)
        // The unwrapped inner optional is encoded even when nil — an explicit
        // null is what clears the field server-side.
        if let account = patch.account {
            try c.encode(account, forKey: .account)
        }
        if let model = patch.model {
            try c.encode(model, forKey: .model)
        }
        if let repositoryId = patch.repositoryId {
            try c.encode(repositoryId, forKey: .repositoryId)
        }
        try c.encodeIfPresent(patch.sortOrder, forKey: .sortOrder)
        try c.encodeIfPresent(patch.skillIds, forKey: .skillIds)
        try c.encodeIfPresent(patch.mcpServerIds, forKey: .mcpServerIds)
        // Only beside a pick it scopes.
        if patch.skillIds != nil || patch.mcpServerIds != nil {
            try c.encodeIfPresent(patch.pickTeamId, forKey: .pickTeamId)
        }
        if let voice = patch.voice, !voice.isEmpty { try c.encode(voice, forKey: .voice) }
    }
}

/// `agents.get` / `create` / `update`: the definition row, as far as a
/// client reads it off tRPC (the rest syncs over the `agents` shape).
public struct AgentDetails: Decodable, Sendable, Equatable {
    public let id: String
    /// Server-only markdown (never on the shape).
    public let instructions: String
    /// S-3: contract `agentRole`; absent (an older server) = `agent`.
    public let role: String
    /// #FEED-365: server-only like `instructions`; nil = none.
    public let repositoryId: String?

    public init(
        id: String, instructions: String, role: String = DomainContract.agentRoleAgent, repositoryId: String? = nil
    ) {
        self.id = id
        self.instructions = instructions
        self.role = role
        self.repositoryId = repositoryId
    }

    public var isAssistant: Bool { role == DomainContract.agentRoleAssistant }

    enum CodingKeys: String, CodingKey {
        case id, instructions, role, repositoryId
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        instructions = try c.decodeIfPresent(String.self, forKey: .instructions) ?? ""
        let role = try c.decodeIfPresent(String.self, forKey: .role) ?? ""
        self.role = role.isEmpty ? DomainContract.agentRoleAgent : role
        repositoryId = try c.decodeIfPresent(String.self, forKey: .repositoryId)
    }
}

private struct AgentResult: Decodable {
    let agent: AgentDetails
}

/// S-3 `agents.ensureAssistant`: the caller's Assistant, or null while they
/// have no device to run it on.
struct EnsureAssistantResult: Decodable {
    let agent: AgentDetails?
}

/// #EXP-1987 (agent-settings.json `assistant`): a screen with a current team
/// sends it (switch off: that team's Assistant, created on first use; on: a
/// membership check only); a screen with no team (the account Settings ›
/// Assistant page, account-level links) sends none (`{}` on the wire).
struct EnsureAssistantInput: Encodable {
    var teamId: String?
}

private struct AgentIdInput: Encodable {
    let id: String
}

/// #EXP-1717 `agents.setCoordinator`: the team's ONE coordinator; a nil
/// `agentId` (an explicit JSON null) clears it. Owner-only server-side.
struct SetCoordinatorInput: Encodable {
    let teamId: String
    let agentId: String?

    enum CodingKeys: String, CodingKey {
        case teamId, agentId
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(agentId, forKey: .agentId)
    }
}

/// #EXP-1735 `agents.lead`: the team's lead Assistant (another member's
/// Assistant, never in the viewer's synced agents), or null.
public struct TeamLead: Decodable, Equatable, Sendable {
    public let agentId: String
    public let userId: String
}

struct TeamLeadResult: Decodable {
    let lead: TeamLead?
}

/// #EXP-1735 `agents.setLeadAssistant`: the member whose Assistant leads
/// the team; a nil `userId` (an explicit JSON null) clears it. Owner-only
/// server-side.
struct SetLeadAssistantInput: Encodable {
    let teamId: String
    let userId: String?

    enum CodingKeys: String, CodingKey {
        case teamId, userId
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encode(userId, forKey: .userId)
    }
}

/// #EXP-2593 `teams.getRotationAccounts`: the team's rotation accounts
/// (agent login names; empty = any login).
struct RotationAccountsResult: Decodable {
    let rotationAccounts: [String]
}

/// #EXP-2593 `teams.update {teamId, rotationAccounts}`: owner-only.
struct SetRotationAccountsInput: Encodable {
    let teamId: String
    let rotationAccounts: [String]
}

public final class AgentsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// The agent's server-only instructions, for its settings page.
    public func get(accountId: String, id: String) async throws -> AgentDetails {
        let result: AgentResult = try await trpc.query(
            accountId: accountId, path: "agents.get", input: AgentIdInput(id: id)
        )
        return result.agent
    }

    /// S-3 / #EXP-1987: the caller's Assistant, created on first use (on
    /// their newest own desktop); nil = they have no device yet
    /// (`AgentSettings.AssistantCopy.noDevice`). `teamId` = the screen's
    /// current team (called once per account + team per app run); nil = a
    /// screen with no team (once per account). The row itself arrives over
    /// the agents shape, in a team or in their personal team.
    @discardableResult
    public func ensureAssistant(accountId: String, teamId: String?) async throws -> AgentDetails? {
        let result: EnsureAssistantResult = try await trpc.mutation(
            accountId: accountId, path: "agents.ensureAssistant", input: EnsureAssistantInput(teamId: teamId)
        )
        return result.agent
    }

    /// Owner-gated create; answers the new definition (its id).
    @discardableResult
    public func create(accountId: String, _ input: AgentCreateInput) async throws -> AgentDetails {
        let result: AgentResult = try await trpc.mutation(
            accountId: accountId, path: "agents.create", input: input
        )
        return result.agent
    }

    public func update(accountId: String, id: String, patch: AgentPatch) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "agents.update", input: UpdateAgentInput(id: id, patch: patch)
        )
    }

    /// #EXP-1717 (agent-settings.json `coordinator`): set the team's
    /// coordinator (nil = none); the previous one goes back to `agent` in the
    /// same write. The row change arrives over the agents shape.
    public func setCoordinator(accountId: String, teamId: String, agentId: String?) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "agents.setCoordinator",
            input: SetCoordinatorInput(teamId: teamId, agentId: agentId)
        )
    }

    /// #EXP-1735 (agent-settings.json `lead`): the team's lead Assistant
    /// (its agent and member), or nil = none.
    public func lead(accountId: String, teamId: String) async throws -> TeamLead? {
        let result: TeamLeadResult = try await trpc.query(
            accountId: accountId, path: "agents.lead", input: TeamIdInput(teamId: teamId)
        )
        return result.lead
    }

    /// #EXP-1735: make `userId`'s Assistant the team's lead (nil = none); a
    /// lead pick sends the team's coordinator back to `agent` in the same
    /// write.
    public func setLeadAssistant(accountId: String, teamId: String, userId: String?) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "agents.setLeadAssistant",
            input: SetLeadAssistantInput(teamId: teamId, userId: userId)
        )
    }

    /// #EXP-2593 (agent-settings.json `rotationAccounts`): the logins the
    /// team's runs may rotate onto (server-only, read by members).
    public func rotationAccounts(accountId: String, teamId: String) async throws -> [String] {
        let result: RotationAccountsResult = try await trpc.query(
            accountId: accountId, path: "teams.getRotationAccounts", input: TeamIdInput(teamId: teamId)
        )
        return result.rotationAccounts
    }

    /// #EXP-2593: replace the team's rotation accounts (owners only).
    public func setRotationAccounts(accountId: String, teamId: String, names: [String]) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "teams.update",
            input: SetRotationAccountsInput(teamId: teamId, rotationAccounts: names)
        )
    }

    /// Deletes the definition and, by cascade, every conversation with it.
    public func delete(accountId: String, id: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "agents.delete", input: AgentIdInput(id: id)
        )
    }
}
