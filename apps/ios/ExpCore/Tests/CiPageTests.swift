import GRDB
import Foundation
import XCTest
@testable import ExpCore

// #EXP-2172: the CI page. #EXP-2453: its rules are the shared domain core's
// (`domain::ci_page`, replayed against fixtures/ci-page.json in Rust);
// `testTreesAreWebs` replays the genUI trees of fixtures/ci-page-view.json
// `runsCases` (#EXP-2665: THE runs list) node for node THROUGH the core's
// wrappers, and `testSpecimenIsTheScenario` pins the binding's mapping of
// the whole input.

private func str(_ value: Any?) -> String? { value as? String }

func ciPageInput(_ raw: [String: Any]) throws -> CiPage.Input {
    let runs = try ((raw["runs"] as? [[String: Any]]) ?? []).map { r in
        CiPage.Run(
            id: try XCTUnwrap(str(r["id"])), repositoryId: try XCTUnwrap(str(r["repositoryId"])),
            number: try XCTUnwrap(r["number"] as? Int), name: try XCTUnwrap(str(r["name"])),
            sha: str(r["sha"]) ?? "", ref: str(r["ref"]), trigger: try XCTUnwrap(str(r["trigger"])),
            state: try XCTUnwrap(str(r["state"])), pullRequestId: str(r["pullRequestId"]),
            createdByUserId: str(r["createdByUserId"]), provider: try XCTUnwrap(str(r["provider"])),
            startedAt: str(r["startedAt"]), completedAt: str(r["completedAt"]), createdAt: try XCTUnwrap(str(r["createdAt"])),
            title: str(r["title"]), mergeTrainId: str(r["mergeTrainId"]), conclusion: str(r["conclusion"])
        )
    }
    let jobs = try ((raw["jobs"] as? [[String: Any]]) ?? []).map { j in
        CiPage.Job(
            id: str(j["id"]) ?? "", runId: try XCTUnwrap(str(j["runId"])), check: str(j["check"]) ?? "",
            status: try XCTUnwrap(str(j["status"])), conclusion: str(j["conclusion"]), runsOn: (j["runsOn"] as? [String]) ?? [],
            runnerDeviceId: str(j["runnerDeviceId"]), provider: str(j["provider"]) ?? "exponential"
        )
    }
    let repos = try ((raw["repos"] as? [[String: Any]]) ?? []).map(ciPageRepo)
    let prs = try ((raw["pullRequests"] as? [[String: Any]]) ?? []).map { p in
        CiPage.Pr(
            id: try XCTUnwrap(str(p["id"])), number: try XCTUnwrap(p["number"] as? Int),
            title: str(p["title"]) ?? "", repositoryId: str(p["repositoryId"]) ?? "",
            rootSessionId: str(p["rootSessionId"]), base: str(p["base"]) ?? "", state: str(p["state"]) ?? "open",
            mergeState: str(p["mergeState"]), mergeWait: str(p["mergeWait"]), mergeHold: str(p["mergeHold"]),
            mergeNow: p["mergeNow"] as? Bool ?? false, mergeAttempts: p["mergeAttempts"] as? Int ?? 0,
            mergePosition: p["mergePosition"] as? Int, mergeTrainId: str(p["mergeTrainId"]),
            first: (p["first"] as? [String: Any]).map { PrChecks.First(by: str($0["by"])) }
        )
    }
    let users = try ((raw["users"] as? [[String: Any]]) ?? []).map {
        CiPage.User(id: try XCTUnwrap(str($0["id"])), name: try XCTUnwrap(str($0["name"])), image: str($0["image"]))
    }
    let trains = try ((raw["trains"] as? [[String: Any]]) ?? []).map { t in
        CiPage.Train(
            id: try XCTUnwrap(str(t["id"])), repositoryId: try XCTUnwrap(str(t["repositoryId"])), base: str(t["base"]) ?? "",
            baseSha: str(t["baseSha"]), units: (t["units"] as? [[String]]) ?? [], state: try XCTUnwrap(str(t["state"])),
            attempt: t["attempt"] as? Int ?? 0, bisectOf: str(t["bisectOf"]), pending: (t["pending"] as? [[[String]]]) ?? [],
            untested: t["untested"] as? Bool ?? false, testedSha: str(t["testedSha"]),
            createdAt: str(t["createdAt"]) ?? "", finishedAt: str(t["finishedAt"])
        )
    }
    let events = try ((raw["trainEvents"] as? [[String: Any]]) ?? []).map { e in
        CiPage.TrainEvent(
            id: try XCTUnwrap(str(e["id"])), repositoryId: try XCTUnwrap(str(e["repositoryId"])),
            pullRequestId: try XCTUnwrap(str(e["pullRequestId"])), mergeTrainId: str(e["mergeTrainId"]),
            kind: try XCTUnwrap(str(e["kind"])), base: str(e["base"]) ?? "", attempt: e["attempt"] as? Int ?? 0,
            reason: str(e["reason"]), checks: (e["checks"] as? [String]) ?? [], ciJobId: str(e["ciJobId"]),
            jobUrl: str(e["jobUrl"]), files: (e["files"] as? [String]) ?? [], sha: str(e["sha"]),
            byUserId: str(e["byUserId"]), createdAt: str(e["createdAt"]) ?? ""
        )
    }
    return CiPage.Input(
        runs: runs, jobs: jobs, repos: repos, pullRequests: prs, users: users, trains: trains, trainEvents: events,
        now: str(raw["now"]) ?? ""
    )
}

func ciPageRepo(_ raw: [String: Any]) throws -> CiPage.Repo {
    CiPage.Repo(id: try XCTUnwrap(str(raw["id"])), fullName: try XCTUnwrap(str(raw["fullName"])), defaultBranch: str(raw["defaultBranch"]))
}

func ciRunsFilter(_ raw: Any?) throws -> CiPage.RunsFilter {
    let f = try XCTUnwrap(raw as? [String: Any])
    return CiPage.RunsFilter(
        status: try XCTUnwrap(CiPage.RunsStatus(rawValue: try XCTUnwrap(str(f["status"])))),
        repositoryId: str(f["repositoryId"]),
        branch: str(f["branch"]),
        event: try XCTUnwrap(CiPage.KindFilter(rawValue: str(f["event"]) ?? "all"))
    )
}

final class CiPageTests: XCTestCase {
    private func fixture() throws -> [String: Any] { try ciFixture("ci-page.json") }
    private func scenario() throws -> CiPage.Input { try ciPageInput(try XCTUnwrap(try fixture()["scenario"] as? [String: Any])) }

    func testSpecimenIsTheScenario() throws {
        XCTAssertEqual(CiPage.specimen, try scenario())
    }

    func testTreesAreWebs() throws {
        let scenario = try scenario()
        var empty = scenario
        empty.runs = []
        empty.jobs = []
        empty.pullRequests = []
        empty.trains = []
        empty.trainEvents = []
        let list = try XCTUnwrap(try ciFixture("ci-page-view.json")["runsCases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for c in list {
            let input = str(c["world"]) == "empty" ? empty : scenario
            // A `repositoryId` case is the repo page's Runs tab (no Repository picker).
            let state = CiPageView.State(
                filter: try ciRunsFilter(c["filter"]), phone: c["phone"] as? Bool == true, repositoryId: str(c["repositoryId"])
            )
            let expected = try XCTUnwrap(CardJSON(any: c["tree"]))
            let tree = CiPageView.ciRunsTree(input, state: state)
            XCTAssertEqual(expected, tree, c["name"] as? String ?? "")
            if expected != tree { XCTFail("\(c["name"] ?? ""): \(tree.compactString)") }
            // #EXP-2453: the screen's index draws the same tree.
            XCTAssertEqual(CiPageView.ciRunsTree(input, state: state, index: CiPage.Index()), tree, c["name"] as? String ?? "")
        }
    }

    /// ci-page.json `runsCases` through the wrapper (the rules replay in
    /// Rust): the rows' order per filter, one index across every case (each
    /// call patches what changed).
    func testRunsCasesThroughTheIndex() throws {
        let scenario = try scenario()
        let index = CiPage.Index()
        for c in try XCTUnwrap(try fixture()["runsCases"] as? [[String: Any]]) {
            let input = try (c["input"] as? [String: Any]).map(ciPageInput) ?? scenario
            let filter = try ciRunsFilter(c["filter"])
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]]).compactMap { str($0["id"]) }
            let name = c["name"] as? String ?? ""
            XCTAssertEqual(CiPage.runsSnapshot(input, filter: filter).rows.map(\.row.id), expected, name)
            XCTAssertEqual(index.runs(input, filter: filter).rows.map(\.row.id), expected, name)
        }
    }

    func testPagePath() {
        XCTAssertTrue(CiPage.isPagePath("/ci"))
        XCTAssertTrue(CiPage.isPagePath("/ci/?tab=train#x"))
        XCTAssertFalse(CiPage.isPagePath("/t/acme/ci/r12"))
        XCTAssertFalse(CiPage.isPagePath("/cid"))
        XCTAssertEqual(AppLink.classify("/ci", origin: "https://app.example.com"), .app(path: "/ci"))
    }

    func testStateEvents() {
        let state = CiPageView.State(phone: true)
        XCTAssertEqual(state.filter, .all)
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.status, payload: ["value": .string("failed")])?.filter.status, .failed)
        XCTAssertNil(CiPageView.stateAfter(state, event: CiPageView.Events.status, payload: ["value": .string("mine")]))
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.event, payload: ["value": .string("train")])?.filter.event, .train)
        let branch = CiPageView.stateAfter(state, event: CiPageView.Events.branch, payload: ["value": .string("main")])
        XCTAssertEqual(branch?.filter.branch, "main")
        let repo = CiPageView.stateAfter(branch!, event: CiPageView.Events.repository, payload: ["value": .string("repo-site")])
        XCTAssertEqual(repo?.filter.repositoryId, "repo-site")
        XCTAssertNil(repo?.filter.branch, "a new repository drops the branch")
        XCTAssertNil(CiPageView.stateAfter(repo!, event: CiPageView.Events.repository, payload: ["value": .string("all")])?.filter.repositoryId)
        XCTAssertNil(CiPageView.stateAfter(state, event: CiPageView.Events.openRun, payload: nil))
    }
}

// #EXP-2172: the synced rows as the page's input.
final class CiPageRowsTests: XCTestCase {
    func testFetchRowsReadsTheShapes() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("ci-page-rows-\(UUID().uuidString).sqlite")
        let pool = try DatabasePool(path: url.path)
        try DatabaseManager.runMigrations(on: pool)
        try pool.write { db in
            try CiRunEntity(
                id: "g1", teamId: "t", repositoryId: "repo", number: 7, name: "build", ref: "main", state: "failure",
                createdByUserId: "u-me", completedAt: "2026-11-27T10:00:00.000Z", createdAt: "2026-11-27T09:00:00.000Z",
                updatedAt: "x", provider: "github", title: "Pricing page copy"
            ).save(db)
            try UserEntity(id: "u-me", name: "Mara Lind", email: "mara@example.com", image: nil, createdAt: "x", updatedAt: "x").save(db)
            try CiJobEntity(
                id: "j1", teamId: "t", runId: "g1", check: "build", runsOn: "[\"linux\"]", status: "completed",
                conclusion: "failure", createdAt: "x", updatedAt: "x", provider: "github"
            ).save(db)
        }
        let now = try XCTUnwrap(WireTimestamps.parse("2026-11-28T09:00:00.000Z"))
        let input = try pool.read { db in try CiPage.fetchRows(db, now: now) }
        XCTAssertEqual(input.runs.map(\.provider), ["github"])
        XCTAssertEqual(input.runs.first?.title, "Pricing page copy")
        XCTAssertEqual(input.users, [CiPage.User(id: "u-me", name: "Mara Lind", image: nil)])
        XCTAssertEqual(input.jobs.first?.runsOn, ["linux"])
        // #EXP-2665: a finished run runs no job: no CI badge.
        XCTAssertEqual(CiPage.runningJobs(runs: input.runs, jobs: input.jobs), NavBadges.Value(count: 0, tone: .muted))
    }

    // #EXP-2722: ci-page.json's window, pinned.
    func testRecentDaysIsTheFixtures() throws {
        let limits = try XCTUnwrap(try ciFixture("ci-page.json")["limits"] as? [String: Any])
        XCTAssertEqual(limits["recentDays"] as? Int, CiPage.recentDays)
    }

    /// #EXP-2722: many finished runs with completed jobs (98k on prod ran
    /// Android out of heap). The page reads only its window's runs and their
    /// jobs; the badge only the running jobs of the pending runs.
    func testNeverReadsEveryJob() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("ci-page-window-\(UUID().uuidString).sqlite")
        let pool = try DatabasePool(path: url.path)
        try DatabaseManager.runMigrations(on: pool)
        try pool.write { db in
            func run(_ id: String, state: String, startedAt: String?, createdAt: String) throws {
                try CiRunEntity(
                    id: id, teamId: "t", repositoryId: "repo", number: 1, name: "ci", state: state,
                    startedAt: startedAt, createdAt: createdAt, updatedAt: "x"
                ).save(db)
            }
            func job(_ id: String, run: String, status: String) throws {
                try CiJobEntity(id: id, teamId: "t", runId: run, check: id, status: status, createdAt: "x", updatedAt: "x").save(db)
            }
            for n in 0 ..< 200 {
                try run("old\(n)", state: "success", startedAt: "2026-10-01 10:00:00+00", createdAt: "2026-10-01 09:59:00+00")
                for k in 0 ..< 5 { try job("old\(n)-\(k)", run: "old\(n)", status: "completed") }
            }
            try run("recent", state: "failure", startedAt: nil, createdAt: "2026-12-10T08:00:00.000Z")
            try job("recent-1", run: "recent", status: "completed")
            try run("live", state: "pending", startedAt: "2026-09-01T00:00:00Z", createdAt: "2026-09-01T00:00:00Z")
            try job("live-1", run: "live", status: "in_progress")
            try job("live-2", run: "live", status: "queued")
            try job("live-3", run: "live", status: "completed")
        }
        let now = try XCTUnwrap(WireTimestamps.parse("2026-12-11T12:00:00.000Z"))
        let input = try pool.read { db in try CiPage.fetchRows(db, now: now) }
        XCTAssertEqual(Set(input.runs.map(\.id)), ["recent", "live"])
        XCTAssertEqual(Set(input.jobs.map(\.id)), ["recent-1", "live-1", "live-2", "live-3"])

        var jobReads: [String] = []
        let badge = try pool.read { db -> NavBadges.Value in
            db.trace { event in
                let sql = event.expandedDescription
                if sql.hasPrefix("SELECT"), sql.contains("FROM \"ci_jobs\"") { jobReads.append(sql) }
            }
            defer { db.trace(options: [], nil) }
            return try CiPage.badgeRows(db)
        }
        XCTAssertEqual(badge, NavBadges.Value(count: 1, tone: .muted))
        XCTAssertFalse(jobReads.isEmpty)
        for sql in jobReads { XCTAssertTrue(sql.contains("'in_progress'"), "the badge reads every job: \(sql)") }
    }
}
