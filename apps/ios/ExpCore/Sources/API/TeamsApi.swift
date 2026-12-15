import Foundation

public struct GetDefaultResult: Decodable, Sendable {
    // Nullable: teams.getDefault never creates (EXP-188) — a fresh signup
    // (or an owner who deleted their last team) resolves to nil.
    public let team: TeamResult?

    public init(team: TeamResult?) {
        self.team = team
    }
}

public struct CreateTeamResult: Decodable, Sendable {
    public let team: TeamResult
    /// #EXP-2277: the source team's GitHub repositories `copyFromTeamId`
    /// linked (0 without it; nil from an older server).
    public let linkedRepositories: Int?

    public init(team: TeamResult, linkedRepositories: Int? = nil) {
        self.team = team
        self.linkedRepositories = linkedRepositories
    }
}

/// #EXP-2277 (team-setup.json PEOPLE): `teams.setupPeople`, members of the
/// caller's other teams who are not in (or invited to) this one.
public struct SetupPerson: Decodable, Sendable, Equatable, Identifiable {
    public let userId: String
    public let name: String
    public let email: String
    public let image: String?
    public let teams: [String]
    public var id: String { userId }

    public init(userId: String, name: String, email: String, image: String? = nil, teams: [String]) {
        self.userId = userId
        self.name = name
        self.email = email
        self.image = image
        self.teams = teams
    }
}

private struct SetupPeopleResult: Decodable {
    let people: [SetupPerson]
}

public struct TeamResult: Decodable, Sendable {
    public let id: String
    public let name: String
    public let slug: String

    public init(id: String, name: String, slug: String) {
        self.id = id
        self.name = name
        self.slug = slug
    }
}

public struct CreateTeamInput: Encodable, Sendable {
    public let name: String
    public var iconUrl: String?
    /// #EXP-2277: link that team's GitHub repositories to the new one.
    public var copyFromTeamId: String?

    public init(name: String, iconUrl: String? = nil, copyFromTeamId: String? = nil) {
        self.name = name
        self.iconUrl = iconUrl
        self.copyFromTeamId = copyFromTeamId
    }
}

public struct DeleteTeamInput: Encodable, Sendable {
    public let teamId: String

    public init(teamId: String) {
        self.teamId = teamId
    }
}

public struct DeleteBoardInput: Encodable, Sendable {
    public let boardId: String

    public init(boardId: String) {
        self.boardId = boardId
    }
}

public struct TeamIdInput: Encodable, Sendable {
    public let teamId: String

    public init(teamId: String) {
        self.teamId = teamId
    }
}

/// `teams.update`: owner-only, every field optional (nil = unchanged).
public struct UpdateTeamInput: Encodable, Sendable {
    public let teamId: String
    public var name: String?
    /// #EXP-2767 (renames.json): the team's URL slug; the old one stays an alias.
    public var slug: String?
    /// EXP-1105: yolo mode.
    public var yoloMode: Bool?
    /// #EXP-1709 (merge-train.json MODE): contract teamMergeMode.
    public var mergeMode: String?
    /// EXP-1025: the team prompt (raw markdown; "" = none).
    public var agentPrompt: String?
    /// VAPP-201: the team time zone. nil = unchanged, `.some(nil)` = clear
    /// it (sent as JSON null: each device's own zone).
    public var timeZone: String??
    /// #EXP-1645: the team image. nil = unchanged, `.some(nil)` = remove it
    /// (sent as JSON null); a new image goes through the upload route.
    public var iconUrl: String??

    public init(
        teamId: String,
        name: String? = nil,
        yoloMode: Bool? = nil,
        agentPrompt: String? = nil,
        timeZone: String?? = nil,
        iconUrl: String?? = nil,
        mergeMode: String? = nil,
        slug: String? = nil
    ) {
        self.teamId = teamId
        self.slug = slug
        self.mergeMode = mergeMode
        self.name = name
        self.yoloMode = yoloMode
        self.agentPrompt = agentPrompt
        self.timeZone = timeZone
        self.iconUrl = iconUrl
    }

    private enum CodingKeys: String, CodingKey {
        case teamId, name, slug, yoloMode, mergeMode, agentPrompt, timeZone, iconUrl
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(teamId, forKey: .teamId)
        try c.encodeIfPresent(name, forKey: .name)
        try c.encodeIfPresent(slug, forKey: .slug)
        try c.encodeIfPresent(yoloMode, forKey: .yoloMode)
        try c.encodeIfPresent(mergeMode, forKey: .mergeMode)
        try c.encodeIfPresent(agentPrompt, forKey: .agentPrompt)
        if let timeZone {
            if let timeZone { try c.encode(timeZone, forKey: .timeZone) } else { try c.encodeNil(forKey: .timeZone) }
        }
        if let iconUrl {
            if let iconUrl { try c.encode(iconUrl, forKey: .iconUrl) } else { try c.encodeNil(forKey: .iconUrl) }
        }
    }
}

/// `teams.getAgentPrompt`: the server-only team prompt (not on the shape).
public struct TeamAgentPromptResult: Decodable, Sendable {
    public let agentPrompt: String

    public init(agentPrompt: String) {
        self.agentPrompt = agentPrompt
    }
}

public final class TeamsApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// The NON-CREATING default-team resolver (EXP-188, replaced
    /// `teams.ensureDefault`): the user's oldest non-feedback membership team,
    /// or nil when they have none. An input-less tRPC query, so it goes over
    /// GET like the other reads.
    public func getDefault(accountId: String) async throws -> TeamResult? {
        let result: GetDefaultResult = try await trpc.query(accountId: accountId, path: "teams.getDefault")
        return result.team
    }

    public func create(accountId: String, name: String, iconUrl: String? = nil) async throws -> TeamResult {
        try await create(accountId: accountId, CreateTeamInput(name: name, iconUrl: iconUrl)).team
    }

    /// #EXP-2277: the team setup flow's create (`copyFromTeamId`).
    public func create(accountId: String, _ input: CreateTeamInput) async throws -> CreateTeamResult {
        try await trpc.mutation(accountId: accountId, path: "teams.create", input: input)
    }

    /// #EXP-2277: the people step's suggestions.
    public func setupPeople(accountId: String, teamId: String) async throws -> [SetupPerson] {
        let result: SetupPeopleResult = try await trpc.query(accountId: accountId, path: "teams.setupPeople", input: TeamIdInput(teamId: teamId))
        return result.people
    }

    /// Owner-only `teams.update` (General: Name, Yolo mode, Team prompt).
    /// The synced team row echoes name + yolo mode back.
    public func update(accountId: String, _ input: UpdateTeamInput) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "teams.update", input: input)
    }

    /// Member-readable `teams.getAgentPrompt` — the ONE read path of the
    /// team prompt.
    public func agentPrompt(accountId: String, teamId: String) async throws -> String {
        let result: TeamAgentPromptResult = try await trpc.query(
            accountId: accountId,
            path: "teams.getAgentPrompt",
            input: TeamIdInput(teamId: teamId)
        )
        return result.agentPrompt
    }

    public func delete(accountId: String, teamId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "teams.delete", input: DeleteTeamInput(teamId: teamId))
    }

    public func deleteBoard(accountId: String, boardId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "boards.delete", input: DeleteBoardInput(boardId: boardId))
    }
}
