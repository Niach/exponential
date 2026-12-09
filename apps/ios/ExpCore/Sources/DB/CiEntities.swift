import Foundation
import GRDB

// MARK: - CiRun / CiJob (#EXP-1617 / #EXP-1804)

// eCode's own CI: the synced `ci_runs` + `ci_jobs` rows (shapes `ci-runs` /
// `ci-jobs`, member-only by team), mirroring the shape allowlists
// `CI_RUN_COLUMNS` / `CI_JOB_COLUMNS`. jsonb columns are stored as their JSON
// text; logs never sync (tRPC `ci.log`). Every non-PK field decodes
// permissively: a required field absent on the wire drops the row forever.

extension CiRunEntity {
    /// The run page's pure input.
    public var run: CiRun.Run {
        CiRun.Run(
            id: id, number: number, name: name, state: state, error: error, sha: sha, startedAt: startedAt,
            completedAt: completedAt, ref: ref, provider: provider, externalUrl: externalUrl, externalAccess: externalAccess,
            title: title, createdAt: createdAt.isEmpty ? nil : createdAt
        )
    }
}

extension CiJobEntity {
    /// The synced steps; anything unreadable = none.
    public var parsedSteps: [CiRun.Step] {
        guard let steps, let data = steps.data(using: .utf8),
              let array = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]]
        else { return [] }
        return array.compactMap { o in
            guard let name = o["name"] as? String else { return nil }
            return CiRun.Step(
                name: name,
                status: (o["status"] as? String) ?? DomainContract.prCheckStatusQueued,
                conclusion: o["conclusion"] as? String,
                startedAt: (o["startedAt"] as? NSNumber)?.doubleValue,
                completedAt: (o["completedAt"] as? NSNumber)?.doubleValue
            )
        }
    }

    /// The run page's pure input; `runnerLabel` = the runner device's label.
    public func job(runnerLabel: String?) -> CiRun.Job {
        CiRun.Job(
            id: id, check: check, position: position, status: status, conclusion: conclusion, reason: reason,
            runnerLabel: runnerLabel, startedAt: startedAt, completedAt: completedAt, steps: parsedSteps,
            key: key.isEmpty ? nil : key, needs: needsKeys
        )
    }

    /// #EXP-2665: `needs` (JSON text) as the keys it waits for; anything
    /// unreadable = none.
    public var needsKeys: [String] {
        guard let needs, let data = needs.data(using: .utf8) else { return [] }
        return ((try? JSONSerialization.jsonObject(with: data)) as? [String]) ?? []
    }
}

// MARK: - MergeTrain / MergeTrainEvent (#EXP-2214)

// The merge queue's synced rows (shapes `merge-trains` / `merge-train-events`,
// member-only by team), mirroring `MERGE_TRAIN_COLUMNS` (heads, run_ref,
// conflicts and error stay server-only) / `MERGE_TRAIN_EVENT_COLUMNS`. jsonb
// columns are stored as their JSON text; every non-PK field decodes
// permissively.

extension MergeTrainEntity {
    /// The page's pure input; anything unreadable = none.
    public var pageTrain: CiPage.Train {
        func decode<T: Decodable>(_ text: String?, as _: T.Type) -> T? {
            guard let data = text?.data(using: .utf8) else { return nil }
            return try? JSONDecoder().decode(T.self, from: data)
        }
        return CiPage.Train(
            id: id, repositoryId: repositoryId, base: base, baseSha: baseSha,
            units: decode(units, as: [[String]].self) ?? [], state: state, attempt: attempt, bisectOf: bisectOf,
            pending: decode(pending, as: [[[String]]].self) ?? [], untested: untested, testedSha: testedSha,
            createdAt: createdAt, finishedAt: finishedAt
        )
    }
}

extension MergeTrainEventEntity {
    public var pageEvent: CiPage.TrainEvent {
        func strings(_ text: String?) -> [String] {
            guard let data = text?.data(using: .utf8) else { return [] }
            return ((try? JSONSerialization.jsonObject(with: data)) as? [String]) ?? []
        }
        return CiPage.TrainEvent(
            id: id, repositoryId: repositoryId, pullRequestId: pullRequestId, mergeTrainId: mergeTrainId, kind: kind,
            base: base, attempt: attempt, reason: reason, checks: strings(checks), ciJobId: ciJobId, jobUrl: jobUrl,
            files: strings(files), sha: sha, byUserId: byUserId, createdAt: createdAt
        )
    }
}

// MARK: - The CI page's input (#EXP-2172, ci-page.json DATA)

extension PullRequestEntity {
    public var pagePr: CiPage.Pr {
        CiPage.Pr(
            id: id, number: number, title: title ?? "", repositoryId: repositoryId, rootSessionId: rootSessionId,
            base: base, state: state, mergeState: mergeState.isEmpty ? nil : mergeState, mergeWait: mergeWait,
            mergeHold: mergeHold, mergeNow: mergeNow, mergeAttempts: mergeAttempts, mergePosition: mergePosition,
            mergeTrainId: mergeTrainId
        )
    }
}

extension RepositoryEntity {
    /// #EXP-2214: a push to its default branch (the override, else GitHub's)
    /// is a release run.
    public var pageRepo: CiPage.Repo {
        CiPage.Repo(id: id, fullName: fullName, defaultBranch: defaultBranchOverride ?? defaultBranch)
    }
}

extension CiPage {
    /// The page's synced input, every member team at once: runs, jobs, pull
    /// requests, root sessions (their starters), the runs' authors (users),
    /// the runner devices (runner enabled, never a member space), the
    /// repositories (#EXP-2214: names and default branches) and the merge
    /// queue's trains and history. `now` and `utcOffsetMinutes` are the
    /// caller's.
    public static func fetchRows(_ db: Database, viewerId: String) throws -> Input {
        let runs = try CiRunEntity.fetchAll(db)
        let jobs = try CiJobEntity.fetchAll(db)
        let prs = try PullRequestEntity.fetchAll(db)
        let roots = Set(prs.compactMap(\.rootSessionId))
        let sessions = roots.isEmpty ? [] : try SessionEntity.filter(keys: Array(roots)).fetchAll(db)
        let devices = try DeviceEntity.fetchAll(db)
        // The queue's members' starters are authors too (Testing now).
        let authors = Set(runs.compactMap(\.createdByUserId) + sessions.map(\.userId))
        let users = authors.isEmpty ? [] : try UserEntity.filter(keys: Array(authors)).fetchAll(db)
        return Input(
            runs: runs.map(\.pageRun),
            jobs: jobs.map(\.pageJob),
            repos: try RepositoryEntity.fetchAll(db).map(\.pageRepo),
            pullRequests: prs.map(\.pagePr),
            sessions: sessions.filter { $0.rootId == $0.id }.map { Session(id: $0.id, userId: $0.userId) },
            runners: devices.compactMap { device in
                let settings = RunnerSettings.Settings(json: device.runner)
                guard settings.enabled, device.spaceHostId == nil else { return nil }
                return Runner(
                    id: device.id, label: device.label.isEmpty ? device.deviceId : device.label, platform: device.platform,
                    labels: settings.labels, slots: settings.slots, lastSeenAt: device.lastSeenAt
                )
            },
            users: users.map { User(id: $0.id, name: ($0.name ?? "").isEmpty ? $0.email : $0.name ?? "", image: $0.image) },
            trains: try MergeTrainEntity.fetchAll(db).map(\.pageTrain),
            trainEvents: try MergeTrainEventEntity.fetchAll(db).map(\.pageEvent),
            viewerId: viewerId,
            now: ""
        )
    }
}

extension CiRunEntity {
    public var pageRun: CiPage.Run {
        CiPage.Run(
            id: id, repositoryId: repositoryId, number: number, name: name, sha: sha, ref: ref, trigger: trigger,
            state: state, pullRequestId: pullRequestId, createdByUserId: createdByUserId, provider: provider,
            startedAt: startedAt, completedAt: completedAt, createdAt: createdAt, title: title, mergeTrainId: mergeTrainId
        )
    }
}

extension CiJobEntity {
    /// `runs_on` (JSON text) as labels; anything unreadable = none.
    public var runsOnLabels: [String] {
        guard let runsOn, let data = runsOn.data(using: .utf8) else { return [] }
        return ((try? JSONSerialization.jsonObject(with: data)) as? [String]) ?? []
    }

    public var pageJob: CiPage.Job {
        CiPage.Job(
            id: id, runId: runId, check: check, status: status, conclusion: conclusion, runsOn: runsOnLabels,
            runnerDeviceId: runnerDeviceId, provider: provider
        )
    }
}

extension CiPage {
    /// nav-badges.json destination `ci` live (the iPad sidebar's CI row, the
    /// phones' More entry): #EXP-2665 the running jobs (`ciRunningJobs`)
    /// over the synced pending runs and their jobs.
    public static func badgeObservation() -> ValueObservation<ValueReducers.Fetch<NavBadges.Value>> {
        ValueObservation.tracking { db in
            let runs = try CiRunEntity.filter(Column("state") == "pending").fetchAll(db)
            let jobs = runs.isEmpty ? [] : try CiJobEntity.filter(runs.map(\.id).contains(Column("run_id"))).fetchAll(db)
            return runningJobs(runs: runs.map(\.pageRun), jobs: jobs.map(\.pageJob))
        }
    }
}
