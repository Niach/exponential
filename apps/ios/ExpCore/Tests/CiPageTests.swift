import GRDB
import Foundation
import XCTest
@testable import ExpCore

// #EXP-2172: the CI page. #EXP-2453: its rules are the shared domain core's
// (`domain::ci_page`, replayed against fixtures/ci-page.json in Rust);
// `testTreesAreWebs` replays the genUI trees of fixtures/ci-page-view.json
// node for node THROUGH the core's wrappers, and `testSpecimenIsTheScenario`
// pins the binding's mapping of the whole input.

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
            title: str(r["title"]), mergeTrainId: str(r["mergeTrainId"])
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
            mergePosition: p["mergePosition"] as? Int, mergeTrainId: str(p["mergeTrainId"])
        )
    }
    let sessions = try ((raw["sessions"] as? [[String: Any]]) ?? []).map {
        CiPage.Session(id: try XCTUnwrap(str($0["id"])), userId: try XCTUnwrap(str($0["userId"])))
    }
    let runners = try ((raw["runners"] as? [[String: Any]]) ?? []).map { r in
        CiPage.Runner(
            id: try XCTUnwrap(str(r["id"])), label: try XCTUnwrap(str(r["label"])), platform: str(r["platform"]),
            labels: (r["labels"] as? [String]) ?? [], slots: try XCTUnwrap(r["slots"] as? Int), lastSeenAt: str(r["lastSeenAt"])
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
        runs: runs, jobs: jobs, repos: repos, pullRequests: prs, sessions: sessions, runners: runners, users: users,
        trains: trains, trainEvents: events,
        viewerId: try XCTUnwrap(str(raw["viewerId"])), now: str(raw["now"]) ?? "",
        utcOffsetMinutes: raw["utcOffsetMinutes"] as? Int ?? 0
    )
}

func ciPageRepo(_ raw: [String: Any]) throws -> CiPage.Repo {
    CiPage.Repo(id: try XCTUnwrap(str(raw["id"])), fullName: try XCTUnwrap(str(raw["fullName"])), defaultBranch: str(raw["defaultBranch"]))
}

func ciPageFlake(_ raw: [String: Any]) throws -> CiPage.Flake {
    CiPage.Flake(
        repositoryId: try XCTUnwrap(str(raw["repositoryId"])), name: try XCTUnwrap(str(raw["name"])),
        flakes: try XCTUnwrap(raw["flakes"] as? Int), lastSeenAt: try XCTUnwrap(str(raw["lastSeenAt"]))
    )
}

func ciPageFilter(_ raw: Any?) throws -> CiPage.RunFilter {
    let f = try XCTUnwrap(raw as? [String: Any])
    return CiPage.RunFilter(
        status: try XCTUnwrap(CiPage.Filter(rawValue: try XCTUnwrap(str(f["status"])))),
        repositoryId: str(f["repositoryId"]),
        source: str(f["source"]).flatMap(CiPage.Source.init(rawValue:))
    )
}

final class CiPageTests: XCTestCase {
    private func fixture() throws -> [String: Any] { try ciFixture("ci-page.json") }
    private func scenario() throws -> CiPage.Input { try ciPageInput(try XCTUnwrap(try fixture()["scenario"] as? [String: Any])) }

    func testSpecimenIsTheScenario() throws {
        XCTAssertEqual(CiPage.specimen, try scenario())
        // #EXP-2580: the specimens' flake registry.
        let flakes = try XCTUnwrap(try fixture()["specimenFlakes"] as? [[String: Any]]).map(ciPageFlake)
        XCTAssertEqual(CiPage.specimenFlakes, flakes)
    }

    func testTreesAreWebs() throws {
        let scenario = try scenario()
        var empty = scenario
        empty.runs = []
        empty.jobs = []
        empty.pullRequests = []
        empty.runners = []
        empty.trains = []
        empty.trainEvents = []
        // #EXP-2247: `quiet` = nothing live in the merge queue.
        var quiet = scenario
        quiet.trains = scenario.trains.filter { $0.finishedAt != nil }
        quiet.pullRequests = scenario.pullRequests.map { pr in
            pr.state != "open" ? pr : CiPage.Pr(
                id: pr.id, number: pr.number, title: pr.title, repositoryId: pr.repositoryId, rootSessionId: pr.rootSessionId,
                base: pr.base, state: pr.state, mergeState: nil, mergeWait: nil, mergeHold: nil, mergeNow: pr.mergeNow,
                mergeAttempts: pr.mergeAttempts, mergePosition: pr.mergePosition, mergeTrainId: pr.mergeTrainId
            )
        }
        quiet.trainEvents = scenario.trainEvents.filter { $0.kind == "landed" }
        let view = try ciFixture("ci-page-view.json")
        let list = try XCTUnwrap(view["cases"] as? [[String: Any]])
        // #EXP-2580: `flakeCases` = the same inputs plus the flake registry.
        let flakeList = try XCTUnwrap(view["flakeCases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        XCTAssertFalse(flakeList.isEmpty)
        for c in list + flakeList {
            var input = switch str(c["world"]) {
            case "empty": empty
            case "quiet": quiet
            default: scenario
            }
            if let flakes = c["flakes"] as? [[String: Any]] { input.flakes = try flakes.map(ciPageFlake) }
            // A `repositoryId` case is the repo page's Runs tab (#EXP-2214: with its `tab`).
            let tree: CardJSON
            if let repositoryId = str(c["repositoryId"]) {
                tree = CiPageView.ciRepoRunsTree(
                    input, repositoryId: repositoryId, tab: str(c["tab"]).flatMap(CiPage.Tab.init(rawValue:)) ?? .overview,
                    phone: c["phone"] as? Bool == true
                )
            } else { tree = CiPageView.ciPageTree(input, state: CiPageView.State(
                tab: try XCTUnwrap(CiPage.Tab(rawValue: try XCTUnwrap(str(c["tab"])))),
                filter: try ciPageFilter(c["filter"]),
                kind: str(c["kind"]).flatMap(CiPage.KindFilter.init(rawValue:)) ?? .all,
                phone: c["phone"] as? Bool == true
            )) }
            let expected = try XCTUnwrap(CardJSON(any: c["tree"]))
            XCTAssertEqual(expected, tree, c["name"] as? String ?? "")
            if expected != tree { XCTFail("\(c["name"] ?? ""): \(tree.compactString)") }
        }
    }

    /// #EXP-2580 (ci-page.json `flakeCases`): the Flaky checks rows.
    func testFlakeRows() throws {
        let scenario = try scenario()
        let list = try XCTUnwrap(try fixture()["flakeCases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for c in list {
            var input = scenario
            input.flakes = try XCTUnwrap(c["flakes"] as? [[String: Any]]).map(ciPageFlake)
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]]).map { r in
                CiPage.FlakeRow(
                    id: try XCTUnwrap(str(r["id"])), title: try XCTUnwrap(str(r["title"])), repo: str(r["repo"]),
                    badge: try XCTUnwrap(str(r["badge"])), lastSeenAt: try XCTUnwrap(str(r["lastSeenAt"]))
                )
            }
            XCTAssertEqual(CiPage.flakeRows(input, repositoryId: str(c["repositoryId"])), expected, c["name"] as? String ?? "")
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
        XCTAssertEqual(state.tab, .overview, "the overview opens first")
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.tab, payload: ["value": .string("train")])?.tab, .train)
        XCTAssertNil(CiPageView.stateAfter(state, event: CiPageView.Events.tab, payload: ["value": .string("releases")]))
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.kind, payload: ["value": .string("pull_request")])?.kind, .pullRequest)
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.status, payload: ["value": .string("mine")])?.filter.status, .mine)
        let repo = CiPageView.stateAfter(state, event: CiPageView.Events.repository, payload: ["value": .string("repo-site")])
        XCTAssertEqual(repo?.filter.repositoryId, "repo-site")
        XCTAssertNil(CiPageView.stateAfter(repo!, event: CiPageView.Events.repository, payload: ["value": .string("all")])?.filter.repositoryId)
        XCTAssertNil(CiPageView.stateAfter(state, event: CiPageView.Events.openRun, payload: nil))
        XCTAssertNil(CiPageView.stateAfter(state, event: CiPageView.Events.queueMenu, payload: ["value": .string("hold")]))
        XCTAssertEqual(CiPageView.stateAfter(state, event: CiPageView.Events.runners, payload: nil)?.tab, .runners)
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
            try db.execute(sql: """
                INSERT INTO "devices" ("id", "user_id", "device_id", "label", "runner")
                VALUES ('d1', 'u', 'mint-id', '', '{"enabled":true,"labels":["gpu"],"slots":2}'),
                       ('d2', 'u', 'mac', 'Mac', NULL)
                """)
        }
        let input = try pool.read { db in try CiPage.fetchRows(db, viewerId: "u-me") }
        XCTAssertEqual(input.runs.map(\.provider), ["github"])
        XCTAssertEqual(input.runs.first?.title, "Pricing page copy")
        XCTAssertEqual(input.users, [CiPage.User(id: "u-me", name: "Mara Lind", image: nil)])
        XCTAssertEqual(input.jobs.first?.runsOn, ["linux"])
        XCTAssertEqual(input.runners.map(\.label), ["mint-id"])
        XCTAssertEqual(input.runners.first?.slots, 2)
        XCTAssertEqual(CiPage.ciBadge(input), NavBadges.Value(count: 1, tone: .attention))
    }
}
