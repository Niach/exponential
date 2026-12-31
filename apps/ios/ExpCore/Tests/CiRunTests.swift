import Foundation
import XCTest
@testable import ExpCore

// #EXP-1617 / #EXP-1804: the CI run page and the runner section. #EXP-2453:
// their rules are the shared domain core's (`domain::ci_run`, replayed against
// fixtures/ci-run.json and runner-settings.json in Rust); what stays here is
// the Swift that is left (`runStatus` for the repo page, the log tail, the
// entities, the specimens) and `CiRunViewTests`, which replays the genUI trees
// (fixtures/ci-run-view.json) THROUGH the core's wrappers.

func ciFixture(_ name: String) throws -> [String: Any] {
    let url = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()          // ExpCore/Tests/
        .deletingLastPathComponent()          // ExpCore/
        .deletingLastPathComponent()          // apps/ios/
        .deletingLastPathComponent()          // apps/
        .deletingLastPathComponent()          // the repo root
        .appendingPathComponent("packages/domain-contract/fixtures/\(name)")
    let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
    return try XCTUnwrap(json as? [String: Any])
}

func ciString(_ value: Any?) -> String? { value as? String }

func ciDate(_ raw: Any?) throws -> Date {
    try XCTUnwrap(WireTimestamps.parse(try XCTUnwrap(raw as? String)))
}

func ciJob(_ raw: [String: Any]) throws -> CiRun.Job {
    CiRun.Job(
        id: ciString(raw["id"]) ?? "",
        check: ciString(raw["check"]) ?? "",
        position: (raw["position"] as? NSNumber)?.intValue ?? 0,
        status: try XCTUnwrap(ciString(raw["status"])),
        conclusion: ciString(raw["conclusion"]),
        reason: ciString(raw["reason"]),
        runnerLabel: ciString(raw["runnerLabel"]),
        startedAt: ciString(raw["startedAt"]),
        completedAt: ciString(raw["completedAt"]),
        steps: try ((raw["steps"] as? [[String: Any]]) ?? []).map(ciStep),
        key: ciString(raw["key"]),
        needs: raw["needs"] as? [String] ?? []
    )
}

func ciStep(_ raw: [String: Any]) throws -> CiRun.Step {
    CiRun.Step(
        name: try XCTUnwrap(ciString(raw["name"])),
        status: try XCTUnwrap(ciString(raw["status"])),
        conclusion: ciString(raw["conclusion"]),
        startedAt: (raw["startedAt"] as? NSNumber)?.doubleValue,
        completedAt: (raw["completedAt"] as? NSNumber)?.doubleValue
    )
}

func ciRunModel(_ raw: [String: Any]) throws -> CiRun.Run {
    CiRun.Run(
        id: try XCTUnwrap(ciString(raw["id"])),
        number: try XCTUnwrap(raw["number"] as? NSNumber).intValue,
        name: try XCTUnwrap(ciString(raw["name"])),
        state: try XCTUnwrap(ciString(raw["state"])),
        error: ciString(raw["error"]),
        sha: try XCTUnwrap(ciString(raw["sha"])),
        startedAt: ciString(raw["startedAt"]),
        completedAt: ciString(raw["completedAt"]),
        ref: ciString(raw["ref"]),
        provider: ciString(raw["provider"]) ?? "exponential",
        externalUrl: ciString(raw["externalUrl"]),
        externalAccess: ciString(raw["externalAccess"]),
        title: ciString(raw["title"]),
        createdAt: ciString(raw["createdAt"]),
        conclusion: ciString(raw["conclusion"])
    )
}

func ciPullRequest(_ raw: Any?) throws -> CiRun.PullRequest? {
    guard let pr = raw as? [String: Any] else { return nil }
    return CiRun.PullRequest(number: try XCTUnwrap(pr["number"] as? Int), base: try XCTUnwrap(ciString(pr["base"])))
}

final class CiRunTests: XCTestCase {
    private func cases(_ file: String, _ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try ciFixture(file)[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    /// #EXP-2439: the jobs filter's copy and threshold (the views read them).
    func testJobFilter() throws {
        let fixture = try ciFixture("ci-run.json")
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["filterJobs"] as? String, CiRun.Copy.filterJobs)
        XCTAssertEqual(copy["noJobMatches"] as? String, CiRun.Copy.noJobMatches)
        XCTAssertEqual(fixture["jobFilterAbove"] as? Int, CiRun.jobFilterAbove)
    }

    func testRunStatus() throws {
        for item in try cases("ci-run.json", "runStatus") {
            let jobs = try XCTUnwrap(item["jobs"] as? [[String: Any]]).map { ($0["status"] as! String, ciString($0["conclusion"])) }
            // #EXP-2724: a case may carry the run's stored `conclusion`.
            let (status, tone) = CiRun.runStatus(
                state: try XCTUnwrap(ciString(item["state"])), jobs: jobs, conclusion: ciString(item["conclusion"])
            )
            XCTAssertEqual(["status": status.rawValue, "tone": tone] as NSDictionary, item["expected"] as? NSDictionary, "\(item["name"] ?? "")")
        }
    }

    func testSpecimenMatchesTheFixture() throws {
        let specimen = try XCTUnwrap(try ciFixture("ci-run.json")["specimen"] as? [String: Any])
        XCTAssertEqual(try ciRunModel(try XCTUnwrap(specimen["run"] as? [String: Any])), CiRun.specimenRun)
        XCTAssertEqual(ciString(specimen["repository"]), CiRun.specimenRepository)
        XCTAssertEqual(try ciPullRequest(specimen["pullRequest"]), CiRun.specimenPullRequest)
        XCTAssertEqual(ciString(specimen["author"]), CiRun.specimenAuthor)
        XCTAssertEqual(try XCTUnwrap(specimen["jobs"] as? [[String: Any]]).map(ciJob), CiRun.specimenJobs)
        XCTAssertEqual(ciString(specimen["selected"]), CiRun.specimenSelected)
        XCTAssertEqual(ciString(specimen["log"]), CiRun.specimenLog)
        XCTAssertEqual(ciString(specimen["now"]), CiRun.specimenNow)
        // The specimen selects its failing job; its log holds one error line.
        XCTAssertEqual(CiRun.defaultJob(CiRun.specimenJobs, requested: nil), CiRun.specimenSelected)
        XCTAssertEqual(CiRun.logView(CiRun.specimenLog).highlight.count, 1)
    }

    func testLogTailDropsLateChunks() {
        let tail = CiRun.LogTail(jobId: "j1")
        let first = tail.appending(jobId: "j1", readFrom: 0, text: "a\n", nextOffset: 2, complete: false)
        XCTAssertEqual(first.text, "a\n")
        XCTAssertEqual(first.appending(jobId: "j1", readFrom: 0, text: "a\n", nextOffset: 2, complete: false), first)
        XCTAssertEqual(first.appending(jobId: "j2", readFrom: 2, text: "x", nextOffset: 3, complete: true), first)
        let done = first.appending(jobId: "j1", readFrom: 2, text: "b", nextOffset: 3, complete: true)
        XCTAssertEqual(done.text, "a\nb")
        XCTAssertTrue(done.complete)
        XCTAssertTrue(done.loaded)
    }

    func testRunLinks() {
        XCTAssertEqual(CiRun.parsePath("/t/acme/ci/r12?job=j2#x")?.runId, "r12")
        XCTAssertEqual(CiRun.parsePath("/t/acme/ci/r12")?.team, "acme")
        XCTAssertNil(CiRun.parsePath("/t/acme/ci"))
        XCTAssertNil(CiRun.parsePath("/t/acme/issues/r12"))
        XCTAssertEqual(CiRun.jobParam("/t/acme/ci/r12?x=1&job=j2#h"), "j2")
        XCTAssertNil(CiRun.jobParam("/t/acme/ci/r12?job="))
        XCTAssertNil(CiRun.jobParam("/t/acme/ci/r12"))
        XCTAssertTrue(CiRun.isRunLink("https://app.example.com/t/acme/ci/r12?job=j2", origin: "https://app.example.com"))
        XCTAssertFalse(CiRun.isRunLink("https://github.com/t/acme/ci/r12", origin: "https://app.example.com"))
    }

    func testEntitiesDecodeTheWire() throws {
        let job = try JSONDecoder().decode(CiJobEntity.self, from: Data("""
            {"id":"j1","team_id":"t","run_id":"r1","key":"test","check":"test (linux)","position":"1",
             "runs_on":["linux"],"needs":[],"matrix":{},"timeout_min":"60","status":"completed","conclusion":"failure",
             "reason":null,"runner_device_id":"d1","log_bytes":"12",
             "steps":[{"name":"Checkout","status":"completed","conclusion":"success","startedAt":1000,"completedAt":5000}],
             "created_at":"x","updated_at":"x"}
            """.utf8))
        XCTAssertEqual(job.position, 1)
        XCTAssertEqual(job.parsedSteps, [CiRun.Step(name: "Checkout", status: "completed", conclusion: "success", startedAt: 1000, completedAt: 5000)])
        XCTAssertEqual(job.job(runnerLabel: "mint").runnerLabel, "mint")
        let run = try JSONDecoder().decode(CiRunEntity.self, from: Data("""
            {"id":"r1","team_id":"t","repository_id":"repo","number":"12","name":"ci","sha":"abc","trigger":"push",
             "state":"failure","created_at":"x","updated_at":"x"}
            """.utf8))
        XCTAssertEqual(run.run.number, 12)
        let device = try JSONDecoder().decode(DeviceEntity.self, from: Data("""
            {"id":"d1","user_id":"u","device_id":"dev","label":"mint","runner":{"enabled":true,"labels":["gpu"],"slots":2,"timeoutMin":60,"memoryMaxMb":8192,"pauseWhenBusy":true}}
            """.utf8))
        XCTAssertEqual(RunnerSettings.Settings(json: device.runner), RunnerSettings.specimenSettings)
        // An older row without the #EXP-2193 fields takes the defaults.
        let old = RunnerSettings.Settings(json: #"{"enabled":true,"labels":[],"slots":1,"timeoutMin":30}"#)
        XCTAssertEqual(old.memoryMaxMb, 8192)
        XCTAssertTrue(old.pauseWhenBusy)
    }

    // MARK: - runner-settings.json

    // #EXP-2175: the device-setup block's runner switches (`onboarding`):
    // kept because the wrapper hands the core `runnerEnabled` as a `runner`
    // object of its own.
    func testRunnerOnboardingRows() throws {
        let onboarding = try XCTUnwrap(try ciFixture("runner-settings.json")["onboarding"] as? [String: Any])
        XCTAssertEqual(onboarding["label"] as? String, RunnerSettings.Onboarding.label)
        let items = try XCTUnwrap(onboarding["cases"] as? [[String: Any]])
        XCTAssertFalse(items.isEmpty)
        for item in items {
            let devices = try XCTUnwrap(item["devices"] as? [[String: Any]]).map { raw in
                RunnerSettings.Onboarding.Device(
                    id: try XCTUnwrap(ciString(raw["id"])), label: try XCTUnwrap(ciString(raw["label"])),
                    kind: ciString(raw["kind"]), platform: ciString(raw["platform"]),
                    caps: (raw["caps"] as? [String]) ?? [],
                    runnerEnabled: ((raw["runner"] as? [String: Any])?["enabled"] as? Bool) ?? false
                )
            }
            let rows = RunnerSettings.runnerOnboardingRows(devices).map { row -> [String: Any] in
                ["deviceId": row.deviceId, "title": row.title, "notice": row.notice ?? NSNull(), "checked": row.checked, "disabled": row.disabled]
            }
            XCTAssertEqual(rows as NSArray, item["expected"] as? NSArray, "\(item["name"] ?? "")")
        }
    }

    func testRunnerSpecimenMatchesTheFixture() throws {
        let specimen = try XCTUnwrap(try ciFixture("runner-settings.json")["specimen"] as? [String: Any])
        XCTAssertEqual(ciString(specimen["client"]), RunnerSettings.specimenClient)
        let device = try XCTUnwrap(specimen["device"] as? [String: Any])
        XCTAssertEqual(ciString(device["id"]), RunnerSettings.specimenDeviceId)
        XCTAssertEqual(ciString(device["kind"]), RunnerSettings.specimenKind)
        XCTAssertEqual(ciString(device["platform"]), RunnerSettings.specimenPlatform)
        XCTAssertEqual(device["caps"] as? [String], RunnerSettings.specimenCaps)
        // #EXP-2816: the unsupported device drawn under it = the one muted line.
        let unsupported = try XCTUnwrap(specimen["unsupported"] as? [String: Any])
        XCTAssertEqual(ciString(unsupported["kind"]), RunnerSettings.specimenUnsupportedKind)
        XCTAssertEqual(ciString(unsupported["platform"]), RunnerSettings.specimenUnsupportedPlatform)
        let line = CiRunView.runnerSectionTree(
            client: "ios", caps: RunnerSettings.specimenCaps, kind: RunnerSettings.specimenUnsupportedKind,
            platform: RunnerSettings.specimenUnsupportedPlatform, settings: .defaults, owner: true, refused: false
        )
        XCTAssertEqual(line, .object(["id": .string("runner-settings"), "component": .string("Text"), "props": .object(["text": .string("CI is only available on Linux."), "variant": .string("muted")])]))
        let runner = try JSONSerialization.data(withJSONObject: try XCTUnwrap(device["runner"]))
        XCTAssertEqual(RunnerSettings.Settings(json: String(data: runner, encoding: .utf8)), RunnerSettings.specimenSettings)
        // Unreadable JSON and NULL both take the fixture's defaults.
        XCTAssertEqual(RunnerSettings.Settings(json: "{"), .defaults)
        XCTAssertEqual(RunnerSettings.Settings(json: nil), RunnerSettings.Settings(enabled: false, labels: [], slots: 1, timeoutMin: 60))
    }
}

// #EXP-1804: `CiRunView` builds the SAME genUI trees as web
// `apps/web/src/lib/ci-run-view.ts`: fixtures/ci-run-view.json holds them,
// replayed node for node (ids, props, slots, events, child order).
final class CiRunViewTests: XCTestCase {
    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try ciFixture("ci-run-view.json")[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    private func settings(_ raw: Any?) throws -> RunnerSettings.Settings {
        let data = try JSONSerialization.data(withJSONObject: try XCTUnwrap(raw as? [String: Any]))
        return RunnerSettings.Settings(json: String(data: data, encoding: .utf8))
    }

    /// The first differing path, for a readable failure.
    private func diff(_ a: CardJSON, _ b: CardJSON, _ path: String = "") -> String? {
        switch (a, b) {
        case let (.object(x), .object(y)):
            for key in Set(x.keys).union(y.keys).sorted() {
                guard let l = x[key] else { return "\(path)/\(key): missing" }
                guard let r = y[key] else { return "\(path)/\(key): unexpected" }
                if let d = diff(l, r, "\(path)/\(key)") { return d }
            }
            return nil
        case let (.array(x), .array(y)):
            if x.count != y.count { return "\(path): \(x.count) vs \(y.count) items" }
            for (i, pair) in zip(x, y).enumerated() { if let d = diff(pair.0, pair.1, "\(path)/\(i)") { return d } }
            return nil
        default:
            return a == b ? nil : "\(path): \(a.compactString) vs \(b.compactString)"
        }
    }

    private func model(_ raw: [String: Any]) throws -> CiRunView.Model {
        CiRunView.Model(
            run: try ciRunModel(try XCTUnwrap(raw["run"] as? [String: Any])),
            repository: ciString(raw["repository"]),
            pullRequest: try ciPullRequest(raw["pullRequest"]),
            author: ciString(raw["author"]),
            jobs: try XCTUnwrap(raw["jobs"] as? [[String: Any]]).map(ciJob),
            context: try (raw["context"] as? [String: Any]).map(runContext),
            first: (raw["first"] as? [String: Any]).map { PrChecks.First(by: ciString($0["by"])) },
            mayFirst: raw["mayFirst"] as? Bool ?? false
        )
    }

    /// #EXP-2214: the model's `context` (ci-page.json `runContext`).
    private func runContext(_ raw: [String: Any]) throws -> CiPage.RunContext {
        CiPage.RunContext(
            kind: try XCTUnwrap(CiPage.RunKind(rawValue: try XCTUnwrap(ciString(raw["kind"])))),
            badge: try XCTUnwrap(ciString(raw["badge"])),
            title: ciString(raw["title"]),
            caption: ciString(raw["caption"]),
            outcome: try ((raw["outcome"] as? [[String: Any]]) ?? []).map { o in
                CiPage.RunOutcome(
                    pullRequestId: try XCTUnwrap(ciString(o["pullRequestId"])), identifier: try XCTUnwrap(ciString(o["identifier"])),
                    title: try XCTUnwrap(ciString(o["title"])), text: try XCTUnwrap(ciString(o["text"])),
                    glyph: try XCTUnwrap(ciString(o["glyph"])), tone: try XCTUnwrap(ciString(o["tone"])), jobId: ciString(o["jobId"])
                )
            }
        )
    }

    /// #EXP-2665 `detailCases` (the JobGraph wide, the selected job's
    /// LogView, no Fix); they supersede the old `ciRun` cases.
    func testRunPageTreesAreWebs() throws {
        for item in try cases("detailCases") {
            let tree = CiRunView.ciRunTree(
                try model(try XCTUnwrap(item["model"] as? [String: Any])),
                selected: ciString(item["selected"]),
                log: ciString(item["log"]),
                now: try ciDate(item["now"]),
                phone: try XCTUnwrap(item["phone"] as? Bool),
                busy: ciString(item["busy"]).flatMap(CiRunView.Busy.init(rawValue:)),
                jobOpen: item["jobOpen"] as? Bool ?? false,
                filter: item["filter"] as? String ?? "",
                anchor: item["anchor"] as? String
            )
            let expected = try XCTUnwrap(CardJSON(any: item["tree"]))
            XCTAssertNil(diff(expected, tree), item["name"] as? String ?? "")
        }
    }

    func testQueueSpecimenIsTheFixtureCase() throws {
        let item = try XCTUnwrap(try cases("detailCases").first { ($0["name"] as? String)?.hasPrefix("#EXP-2665 #EXP-2214 a merge queue run") == true })
        XCTAssertEqual(CiRunView.queueSpecimenModel, try model(try XCTUnwrap(item["model"] as? [String: Any])))
        XCTAssertEqual(CiRunView.queueSpecimenSelected, ciString(item["selected"]))
        XCTAssertEqual(CiRunView.queueSpecimenLog, ciString(item["log"]))
        XCTAssertEqual(CiRunView.queueSpecimenNow, ciString(item["now"]))
        XCTAssertEqual(CiRunView.ciRunTitle(CiRunView.queueSpecimenModel), "Testing #210")
    }

    func testHeaderAndTitle() throws {
        let item = try XCTUnwrap(try cases("detailCases").first)
        let m = try model(try XCTUnwrap(item["model"] as? [String: Any]))
        let header = CiRunView.ciRunHeader(m)
        XCTAssertEqual(header.title, "ci #12")
        XCTAssertEqual(header.subtitle, "acme/engine")
        XCTAssertEqual(CiRunView.ciRunTitle(m), "Mirror prunes deleted branches")
        XCTAssertEqual(CiRunView.specimenModel.run, CiRun.specimenRun)
    }

    func testRunnerSectionTreesAreWebs() throws {
        for item in try cases("runner") {
            let tree = CiRunView.runnerSectionTree(
                client: try XCTUnwrap(ciString(item["client"])),
                caps: try XCTUnwrap(item["caps"] as? [String]),
                kind: ciString(item["kind"]),
                platform: ciString(item["platform"]),
                settings: try settings(item["settings"]),
                owner: try XCTUnwrap(item["owner"] as? Bool),
                refused: try XCTUnwrap(item["refused"] as? Bool)
            )
            let expected = try XCTUnwrap(CardJSON(any: item["tree"]))
            XCTAssertNil(diff(expected, tree), item["name"] as? String ?? "")
        }
    }

    func testRunnerChangeEventsWriteWhatWebWrites() throws {
        for item in try cases("after") {
            let payload = try XCTUnwrap(CardJSON(any: item["payload"])).objectValue
            let (next, refused) = CiRunView.runnerSettingsAfter(
                try settings(item["current"]), event: try XCTUnwrap(ciString(item["event"])), payload: payload
            )
            let name = "\(item["event"] ?? "") \(item["payload"] ?? "")"
            let expected = item["settings"] is NSNull || item["settings"] == nil ? nil : try settings(item["settings"])
            XCTAssertEqual(next, expected, name)
            XCTAssertEqual(refused, item["refused"] as? Bool, name)
        }
    }
}
