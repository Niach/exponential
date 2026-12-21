import Foundation

// #EXP-1617 / #EXP-1804: mirrors the people half of apps/web/src/lib/trpc/ci.ts
// (the run page and a device's CI runner section). Runs and jobs come from
// sync (the ci_runs / ci_jobs shapes); only the LOG is read on demand.

/// `ci.log`'s answer: the text from the asked offset, where to read next, and
/// whether the job's log is whole (no further reads).
public struct CiLogChunk: Decodable, Sendable, Equatable {
    public let text: String
    public let nextOffset: Int
    public let complete: Bool

    public init(text: String, nextOffset: Int, complete: Bool) {
        self.text = text
        self.nextOffset = nextOffset
        self.complete = complete
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? ""
        nextOffset = try c.decodeIfPresent(Int.self, forKey: .nextOffset) ?? 0
        complete = try c.decodeIfPresent(Bool.self, forKey: .complete) ?? false
    }

    enum CodingKeys: String, CodingKey { case text, nextOffset, complete }
}

private struct CiLogInput: Encodable {
    let jobId: String
    let offset: Int
}

private struct CiRerunInput: Encodable {
    let runId: String
    let failedOnly: Bool
}

private struct CiRunIdInput: Encodable {
    let runId: String
}

private struct CiRerunResult: Decodable {
    let runId: String
}

private struct CiSetRunnerInput: Encodable {
    let deviceId: String
    /// #EXP-2305: nil = omitted = kept (the section's edits); only the
    /// onboarding switch sends it (on = every team the owner is in).
    let enabled: Bool?
    let labels: [String]
    let slots: Int
    let timeoutMin: Int
    let memoryMaxMb: Int
    let pauseWhenBusy: Bool
}

private struct CiSetRunnerTeamsInput: Encodable {
    let deviceId: String
    let teamIds: [String]
}

/// #EXP-1617 (repo-ci.json): a repository's `ci_config`; absent keys = off / none.
public struct RepoCiConfig: Decodable, Sendable, Equatable {
    public var requiredChecks: [String]
    public var githubStatuses: Bool
    public var actionsRunners: Bool
    /// #EXP-2180: pull request runs take the repository's secrets too.
    public var pullRequestSecrets: Bool

    public init(
        requiredChecks: [String] = [], githubStatuses: Bool = false, actionsRunners: Bool = false,
        pullRequestSecrets: Bool = false
    ) {
        self.requiredChecks = requiredChecks
        self.githubStatuses = githubStatuses
        self.actionsRunners = actionsRunners
        self.pullRequestSecrets = pullRequestSecrets
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        requiredChecks = (try? c.decodeIfPresent([String].self, forKey: .requiredChecks)) ?? []
        githubStatuses = (try? c.decodeIfPresent(Bool.self, forKey: .githubStatuses)) ?? false
        actionsRunners = (try? c.decodeIfPresent(Bool.self, forKey: .actionsRunners)) ?? false
        pullRequestSecrets = (try? c.decodeIfPresent(Bool.self, forKey: .pullRequestSecrets)) ?? false
    }

    enum CodingKeys: String, CodingKey { case requiredChecks, githubStatuses, actionsRunners, pullRequestSecrets }
}

/// `ci.repoSettings`'s answer: the config + the secret NAMES (values are
/// never read back) + (#EXP-2724) `checks`, the newest run's checks of each
/// pipeline (repo-ci.json `checkSuggestions`).
public struct RepoCiSettings: Decodable, Sendable, Equatable {
    public var config: RepoCiConfig
    public var secrets: [RepoCi.Secret]
    public var checks: [String]

    public init(config: RepoCiConfig = RepoCiConfig(), secrets: [RepoCi.Secret] = [], checks: [String] = []) {
        self.config = config
        self.secrets = secrets
        self.checks = checks
    }

    private struct SecretJSON: Decodable {
        let name: String
        let updatedAt: String?
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        config = (try? c.decodeIfPresent(RepoCiConfig.self, forKey: .config)) ?? RepoCiConfig()
        secrets = (try c.decodeIfPresent([SecretJSON].self, forKey: .secrets) ?? [])
            .map { RepoCi.Secret(name: $0.name, updatedAt: $0.updatedAt ?? "") }
        checks = (try? c.decodeIfPresent([String].self, forKey: .checks)) ?? []
    }

    enum CodingKeys: String, CodingKey { case config, secrets, checks }
}

/// #EXP-2724 `ci.runJobs`'s answer: a run's jobs in the synced `ci_jobs`
/// columns, camelCase (the entity's keys are the shape's snake_case), jsonb
/// as JSON values. Kept in memory by the run page, never written to GRDB.
struct CiRunJobsAnswer: Decodable {
    let jobs: [CiJobEntity]

    private struct Row: Decodable {
        let entity: CiJobEntity

        enum CodingKeys: String, CodingKey {
            case id, teamId, runId, key, check, position, runsOn, needs, matrix, timeoutMin, status, conclusion, reason
            case runnerDeviceId, steps, logKey, logBytes, queuedAt, startedAt, completedAt, createdAt, updatedAt
            case provider, externalId, externalUrl, heldBy, heldReason
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            entity = CiJobEntity(
                id: try c.decode(String.self, forKey: .id),
                teamId: try c.decodeIfPresent(String.self, forKey: .teamId) ?? "",
                runId: try c.decode(String.self, forKey: .runId),
                key: try c.decodeIfPresent(String.self, forKey: .key) ?? "",
                check: try c.decodeIfPresent(String.self, forKey: .check) ?? "",
                position: (try? c.decodeWireInt(forKey: .position)) ?? 0,
                runsOn: c.decodeWireJsonString(forKey: .runsOn),
                needs: c.decodeWireJsonString(forKey: .needs),
                matrix: c.decodeWireJsonString(forKey: .matrix),
                timeoutMin: (try? c.decodeWireInt(forKey: .timeoutMin)) ?? 60,
                status: try c.decodeIfPresent(String.self, forKey: .status) ?? DomainContract.prCheckStatusQueued,
                conclusion: try c.decodeIfPresent(String.self, forKey: .conclusion),
                reason: try c.decodeIfPresent(String.self, forKey: .reason),
                runnerDeviceId: try c.decodeIfPresent(String.self, forKey: .runnerDeviceId),
                steps: c.decodeWireJsonString(forKey: .steps),
                logKey: try c.decodeIfPresent(String.self, forKey: .logKey),
                logBytes: (try? c.decodeWireInt(forKey: .logBytes)) ?? 0,
                queuedAt: try c.decodeIfPresent(String.self, forKey: .queuedAt),
                startedAt: try c.decodeIfPresent(String.self, forKey: .startedAt),
                completedAt: try c.decodeIfPresent(String.self, forKey: .completedAt),
                createdAt: try c.decodeIfPresent(String.self, forKey: .createdAt) ?? "",
                updatedAt: try c.decodeIfPresent(String.self, forKey: .updatedAt) ?? "",
                provider: try c.decodeIfPresent(String.self, forKey: .provider) ?? "exponential",
                externalId: try c.decodeIfPresent(String.self, forKey: .externalId),
                externalUrl: try c.decodeIfPresent(String.self, forKey: .externalUrl),
                heldBy: try c.decodeIfPresent(String.self, forKey: .heldBy),
                heldReason: try c.decodeIfPresent(String.self, forKey: .heldReason)
            )
        }
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        jobs = (try c.decodeIfPresent([Row].self, forKey: .jobs) ?? []).map(\.entity)
    }

    enum CodingKeys: String, CodingKey { case jobs }
}

private struct CiRepoInput: Encodable {
    let repositoryId: String
}

/// Nil keys drop off the wire: only the given keys change.
private struct CiSetRepoConfigInput: Encodable {
    let repositoryId: String
    /// #EXP-2171: New › Repository's Run CI switch.
    var enabled: Bool? = nil
    let requiredChecks: [String]?
    let githubStatuses: Bool?
    let actionsRunners: Bool?
    let pullRequestSecrets: Bool?
}

private struct CiSetSecretInput: Encodable {
    let repositoryId: String
    let name: String
    let value: String
}

private struct CiDeleteSecretInput: Encodable {
    let repositoryId: String
    let name: String
}

public final class CiApi: Sendable {
    private let trpc: TrpcClient

    public init(trpc: TrpcClient) {
        self.trpc = trpc
    }

    /// `ci.log{jobId, offset}`: member-only; read from 0, then from `nextOffset`.
    public func log(accountId: String, jobId: String, offset: Int) async throws -> CiLogChunk {
        try await trpc.query(accountId: accountId, path: "ci.log", input: CiLogInput(jobId: jobId, offset: offset))
    }

    /// `ci.rerun{runId, failedOnly}`: the run the page opens (ours: a new
    /// run; #EXP-2172 a GitHub run: the same run, a new attempt).
    public func rerun(accountId: String, runId: String, failedOnly: Bool) async throws -> String {
        let result: CiRerunResult = try await trpc.mutation(
            accountId: accountId, path: "ci.rerun", input: CiRerunInput(runId: runId, failedOnly: failedOnly)
        )
        return result.runId
    }

    /// #EXP-2724 `ci.runJobs{runId}` (members): a finished run's jobs, read
    /// once by its page (the ci-jobs shape keeps only open + recent ones).
    public func runJobs(accountId: String, runId: String) async throws -> [CiJobEntity] {
        let answer: CiRunJobsAnswer = try await trpc.query(accountId: accountId, path: "ci.runJobs", input: CiRunIdInput(runId: runId))
        return answer.jobs
    }

    /// `ci.cancel{runId}` (ours or, #EXP-2172, a GitHub run).
    public func cancel(accountId: String, runId: String) async throws {
        try await trpc.mutationVoid(accountId: accountId, path: "ci.cancel", input: CiRunIdInput(runId: runId))
    }

    /// `ci.setRunner{deviceId, enabled, labels, slots, timeoutMin, memoryMaxMb,
    /// pauseWhenBusy}`: the WHOLE
    /// settings object, the device owner only (`deviceId` = the steer id).
    /// #EXP-2305: `sendsEnabled` false leaves `enabled` out (the teams are
    /// `setRunnerTeams`'), so a settings edit never touches the runner teams.
    public func setRunner(
        accountId: String, deviceId: String, settings: RunnerSettings.Settings, sendsEnabled: Bool = true
    ) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "ci.setRunner",
            input: CiSetRunnerInput(
                deviceId: deviceId, enabled: sendsEnabled ? settings.enabled : nil, labels: settings.labels,
                slots: settings.slots, timeoutMin: settings.timeoutMin,
                memoryMaxMb: settings.memoryMaxMb, pauseWhenBusy: settings.pauseWhenBusy
            )
        )
    }

    /// #EXP-2305 (device-sharing.json `ci`): `ci.setRunnerTeams{deviceId,
    /// teamIds}`, the WHOLE set of teams whose CI and hosted repositories'
    /// jobs run on the owner's device (empty = none; the server refuses a
    /// non-empty set on an unsupported platform).
    public func setRunnerTeams(accountId: String, deviceId: String, teamIds: [String]) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "ci.setRunnerTeams",
            input: CiSetRunnerTeamsInput(deviceId: deviceId, teamIds: teamIds)
        )
    }

    /// `ci.repoSettings{repositoryId}`: the repo's CI config + secret names (members).
    public func repoSettings(accountId: String, repositoryId: String) async throws -> RepoCiSettings {
        try await trpc.query(accountId: accountId, path: "ci.repoSettings", input: CiRepoInput(repositoryId: repositoryId))
    }

    /// `ci.setRepoConfig`: only the non-nil keys change (the repo's managers).
    public func setRepoConfig(
        accountId: String,
        repositoryId: String,
        enabled: Bool? = nil,
        requiredChecks: [String]? = nil,
        githubStatuses: Bool? = nil,
        actionsRunners: Bool? = nil,
        pullRequestSecrets: Bool? = nil
    ) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "ci.setRepoConfig",
            input: CiSetRepoConfigInput(
                repositoryId: repositoryId, enabled: enabled, requiredChecks: requiredChecks,
                githubStatuses: githubStatuses, actionsRunners: actionsRunners,
                pullRequestSecrets: pullRequestSecrets
            )
        )
    }

    /// `ci.setSecret{repositoryId, name, value}` (creates or replaces).
    public func setSecret(accountId: String, repositoryId: String, name: String, value: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "ci.setSecret",
            input: CiSetSecretInput(repositoryId: repositoryId, name: name, value: value)
        )
    }

    /// `ci.deleteSecret{repositoryId, name}`.
    public func deleteSecret(accountId: String, repositoryId: String, name: String) async throws {
        try await trpc.mutationVoid(
            accountId: accountId, path: "ci.deleteSecret",
            input: CiDeleteSecretInput(repositoryId: repositoryId, name: name)
        )
    }
}
