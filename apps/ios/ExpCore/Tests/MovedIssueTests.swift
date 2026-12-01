import Foundation
import XCTest
@testable import ExpCore

/// #EXP-2270: `links` and `people` of `issue-move.json` (TS `issue-move.test.ts`).
final class MovedIssueTests: XCTestCase {
    private func cases(_ key: String) throws -> [[String: Any]] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/issue-move.json")
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
        let cases = try XCTUnwrap(json[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    private func events(_ rows: Any?) throws -> [IssueEventEntity] {
        try XCTUnwrap(rows as? [[String: Any]]).enumerated().map { index, row in
            let createdAt = try XCTUnwrap(row["createdAt"] as? String)
            var payload: String?
            if let object = row["payload"] as? [String: Any] {
                payload = String(data: try JSONSerialization.data(withJSONObject: object), encoding: .utf8)
            }
            return IssueEventEntity(
                id: "e\(index)", issueId: row["issueId"] as? String ?? "i1", teamId: row["teamId"] as? String ?? "t1",
                actorUserId: nil, type: row["type"] as? String ?? "board_moved", payload: payload,
                createdAt: createdAt, updatedAt: createdAt
            )
        }
    }

    func testLinkCases() throws {
        for entry in try cases("links") {
            let id = MovedIssue.issueId(
                teamSlug: try XCTUnwrap(entry["teamSlug"] as? String),
                teamId: entry["teamId"] as? String,
                identifier: try XCTUnwrap(entry["identifier"] as? String),
                events: try events(entry["moves"])
            )
            XCTAssertEqual(id, entry["expected"] as? String, entry["name"] as? String ?? "")
        }
    }

    func testPeopleCases() throws {
        for entry in try cases("people") {
            XCTAssertEqual(
                MovedIssue.people(try events(entry["events"])), entry["expected"] as? [String: String],
                entry["name"] as? String ?? ""
            )
        }
    }
}
