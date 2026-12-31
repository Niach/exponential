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
            title: title, createdAt: createdAt.isEmpty ? nil : createdAt, conclusion: conclusion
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
            mergeTrainId: mergeTrainId, first: checksFirstAt.map { _ in PrChecks.First(by: checksFirstBy) }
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
    /// requests, the runs' authors (users), the repositories (#EXP-2214:
    /// names and default branches) and the merge queue's trains and
    /// history. `now` is the caller's.
    ///
    /// #EXP-2722: only the runs the list can show (`windowRuns`) and their
    /// jobs, through SQL: never the whole `ci_jobs` table (98k rows on prod
    /// ran Android out of heap).
    public static func fetchRows(_ db: Database, now: Date = Date()) throws -> Input {
        let runs = try windowRuns(now: now).fetchAll(db)
        let jobs = runs.isEmpty ? [] : try CiJobEntity.filter(runs.map(\.id).contains(Column("run_id"))).fetchAll(db)
        let prs = try PullRequestEntity.fetchAll(db)
        let authors = Set(runs.compactMap(\.createdByUserId))
        let users = authors.isEmpty ? [] : try UserEntity.filter(keys: Array(authors)).fetchAll(db)
        return Input(
            runs: runs.map(\.pageRun),
            jobs: jobs.map(\.pageJob),
            repos: try RepositoryEntity.fetchAll(db).map(\.pageRepo),
            pullRequests: prs.map(\.pagePr),
            users: users.map { User(id: $0.id, name: ($0.name ?? "").isEmpty ? $0.email : $0.name ?? "", image: $0.image) },
            trains: try MergeTrainEntity.fetchAll(db).map(\.pageTrain),
            trainEvents: try MergeTrainEventEntity.fetchAll(db).map(\.pageEvent),
            now: ""
        )
    }
}

extension CiPage {
    /// ci-page.json `limits.recentDays` (pinned by `CiPageRowsTests`).
    static let recentDays = 14

    /// #EXP-2722: a superset of the runs list's window (`runsInWindow`):
    /// every pending run, and any run started (else created) on or after the
    /// day before `now - recentDays`. Both wire forms (`yyyy-MM-dd HH…`,
    /// `yyyy-MM-ddTHH…`) start with the date, so a date prefix compares
    /// right; the core still cuts the window to the millisecond.
    static func windowRuns(now: Date) -> QueryInterfaceRequest<CiRunEntity> {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let since = now.addingTimeInterval(-Double(recentDays + 1) * 86_400)
        let day = calendar.dateComponents([.year, .month, .day], from: since)
        let floor = String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
        return CiRunEntity.filter(sql: "state = 'pending' OR COALESCE(NULLIF(started_at, ''), created_at) >= ?", arguments: [floor])
    }
}

extension CiRunEntity {
    public var pageRun: CiPage.Run {
        CiPage.Run(
            id: id, repositoryId: repositoryId, number: number, name: name, sha: sha, ref: ref, trigger: trigger,
            state: state, pullRequestId: pullRequestId, createdByUserId: createdByUserId, provider: provider,
            startedAt: startedAt, completedAt: completedAt, createdAt: createdAt, title: title, mergeTrainId: mergeTrainId,
            conclusion: conclusion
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
    /// over the synced pending runs and their jobs. #EXP-2722: SQL reads
    /// only the `in_progress` jobs of the pending runs (indexed `run_id`).
    public static func badgeObservation() -> ValueObservation<ValueReducers.Fetch<NavBadges.Value>> {
        ValueObservation.tracking { db in try badgeRows(db) }
    }

    /// The badge's one read: the pending runs and their running jobs.
    public static func badgeRows(_ db: Database) throws -> NavBadges.Value {
        let runs = try CiRunEntity.filter(Column("state") == "pending").fetchAll(db)
        let jobs = runs.isEmpty ? [] : try CiJobEntity
            .filter(Column("status") == "in_progress" && runs.map(\.id).contains(Column("run_id")))
            .fetchAll(db)
        return runningJobs(runs: runs.map(\.pageRun), jobs: jobs.map(\.pageJob))
    }
}
