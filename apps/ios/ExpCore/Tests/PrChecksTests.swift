import Foundation
import XCTest
@testable import ExpCore

// #EXP-1611: the CI UI ×4, replayed against
// packages/domain-contract/fixtures/pr-checks.json (TS `pr-checks.test.ts`,
// desktop `domain::pr_checks`, Android `PrChecksTest`): `formatDuration`,
// `checksList`, `checksSummary`, plus the copy and test ids.
final class PrChecksTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/pr-checks.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    private func string(_ value: Any?) -> String? { value as? String }

    private func checks(_ raw: Any?) throws -> [PrChecks.Check] {
        try XCTUnwrap(raw as? [[String: Any]]).map { row in
            PrChecks.Check(
                name: try XCTUnwrap(row["name"] as? String),
                status: try XCTUnwrap(row["status"] as? String),
                conclusion: string(row["conclusion"]),
                startedAt: string(row["startedAt"]),
                completedAt: string(row["completedAt"]),
                detailsUrl: string(row["detailsUrl"])
            )
        }
    }

    private func date(_ raw: Any?) throws -> Date {
        try XCTUnwrap(WireTimestamps.parse(try XCTUnwrap(raw as? String)))
    }

    private func optional(_ value: String?) -> Any { value ?? NSNull() }

    func testCopyAndTestIds() throws {
        let fixture = try fixture()
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["checks"] as? String, PrChecks.Copy.checks)
        let summary = try XCTUnwrap(copy["summary"] as? [String: String])
        XCTAssertEqual(summary["failed"], PrChecks.Copy.summaryFailed)
        XCTAssertEqual(summary["failing"], PrChecks.Copy.summaryFailing)
        XCTAssertEqual(summary["running"], PrChecks.Copy.summaryRunning)
        XCTAssertEqual(summary["passed"], PrChecks.Copy.summaryPassed)
        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds["checksMenu"], PrChecks.TestIds.checksMenu)
        XCTAssertEqual(testIds["checkRow"], PrChecks.TestIds.checkRow)
        XCTAssertEqual(testIds["first"], PrChecks.TestIds.first)
        XCTAssertEqual(copy["first"] as? String, PrChecks.firstText(nil))
        XCTAssertEqual((copy["firstBy"] as? String)?.replacingOccurrences(of: "{name}", with: "Ann"), PrChecks.firstText("Ann"))
        let held = try XCTUnwrap(copy["held"] as? [String: Any])
        XCTAssertEqual(held["runner"] as? String, PrChecks.HeldCopy.runner)
        XCTAssertEqual(held["anyRunner"] as? String, PrChecks.HeldCopy.anyRunner)
        XCTAssertEqual(held["offline"] as? String, PrChecks.HeldCopy.offline)
        XCTAssertEqual(held["why"] as? [String: String], PrChecks.HeldCopy.why)
    }

    /// #EXP-2512 HELD.
    func testHeldTextReplaysEveryCase() throws {
        for item in try cases("ciHeldText") {
            let held = try XCTUnwrap(MergeTrainTests.held(item["held"]))
            XCTAssertEqual(PrChecks.heldText(held), item["expected"] as? String)
        }
    }

    func testPrHeldReplaysEveryCase() throws {
        for item in try cases("prHeld") {
            let name = item["name"] as? String ?? "?"
            let input = try XCTUnwrap(item["input"] as? [String: Any], name)
            let runs = try XCTUnwrap(item["runs"] as? [[String: Any]], name).map {
                PrChecks.HeldRun(
                    id: $0["id"] as? String ?? "", pullRequestId: $0["pullRequestId"] as? String,
                    mergeTrainId: $0["mergeTrainId"] as? String, state: $0["state"] as? String ?? ""
                )
            }
            let jobs = try XCTUnwrap(item["jobs"] as? [[String: Any]], name).map {
                PrChecks.HeldJob(
                    runId: $0["runId"] as? String ?? "", status: $0["status"] as? String ?? "",
                    position: $0["position"] as? Int ?? 0, heldBy: $0["heldBy"] as? String,
                    heldReason: $0["heldReason"] as? String
                )
            }
            let held = PrChecks.prHeld(
                state: input["state"] as? String ?? "", pullRequestId: input["pullRequestId"] as? String ?? "",
                mergeTrainId: input["mergeTrainId"] as? String, runs: runs, jobs: jobs
            )
            XCTAssertEqual(held, MergeTrainTests.held(item["expected"]), name)
        }
    }

    func testFormatDurationReplaysEveryCase() throws {
        for item in try cases("formatDuration") {
            let ms = try XCTUnwrap(item["ms"] as? Double)
            XCTAssertEqual(PrChecks.formatDuration(ms: ms), item["expected"] as? String, "\(ms)")
        }
    }

    func testChecksListReplaysEveryCase() throws {
        for item in try cases("checksList") {
            let name = try XCTUnwrap(item["name"] as? String)
            let rows = PrChecks.checksList(try checks(item["checks"]), now: try date(item["now"]))
            let actual: [[String: Any]] = rows.map {
                [
                    "name": $0.name, "glyph": $0.glyph.rawValue, "tone": $0.tone.rawValue,
                    "duration": optional($0.duration), "url": optional($0.url),
                ]
            }
            XCTAssertEqual(actual as NSArray, try XCTUnwrap(item["expected"] as? NSArray), name)
        }
    }

    func testChecksSummaryReplaysEveryCase() throws {
        for item in try cases("checksSummary") {
            let name = try XCTUnwrap(item["name"] as? String)
            let summary = PrChecks.checksSummary(try checks(item["checks"]))
            if item["expected"] is NSNull {
                XCTAssertNil(summary, name)
                continue
            }
            let actual: [String: Any]? = summary.map {
                ["glyph": $0.glyph.rawValue, "tone": $0.tone.rawValue, "value": $0.value]
            }
            XCTAssertEqual(actual as NSDictionary?, item["expected"] as? NSDictionary, name)
        }
    }

    func testSpecimenListsEveryRow() throws {
        let specimen = try XCTUnwrap(try fixture()["specimen"] as? [String: Any])
        let rows = PrChecks.checksList(try checks(specimen["checks"]), now: try date(specimen["now"]))
        XCTAssertEqual(rows.map(\.name), ["gate", "e2e", "android", "lint", "docs"])
    }

    func testEntityDecodesTheWire() throws {
        let wire = Data("""
            {"id":"c1","team_id":"t","pull_request_id":"pr1","head_sha":"abc","name":"gate",
             "status":"completed","conclusion":"failure","required":"t",
             "started_at":"2026-11-01 12:00:00+00","completed_at":"2026-11-01 12:04:12+00",
             "details_url":"https://x","created_at":"x","updated_at":"x"}
            """.utf8)
        let row = try JSONDecoder().decode(PullRequestCheckEntity.self, from: wire)
        XCTAssertTrue(row.required)
        let check = PrChecks.Check(row)
        XCTAssertEqual(PrChecks.checkDuration(check, now: Date()), "4m 12s")
        XCTAssertEqual(PrChecks.aggregate([check]), DomainContract.prChecksStateFailure)
    }
}
