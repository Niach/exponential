import Foundation
import XCTest
@testable import ExpCore

// #FEED-328: leaving a team ×4, replayed against
// packages/domain-contract/fixtures/team-leave.json (TS `team-leave.test.ts`,
// desktop `domain::team_leave`, Android `TeamLeaveTest`).
final class TeamLeaveTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/team-leave.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    func testConstants() throws {
        let fixture = try fixture()
        XCTAssertEqual(fixture["landing"] as? [String: String], [
            "phone": TeamLeave.Landing.phone, "desktop": TeamLeave.Landing.desktop, "web": TeamLeave.Landing.web,
        ])
        XCTAssertEqual(fixture["failure"] as? [String: String], [
            "verb": TeamLeave.Failure.verb, "thing": TeamLeave.Failure.thing,
        ])
    }

    func testDropCases() throws {
        let cases = try XCTUnwrap(try fixture()["dropCases"] as? [[String: Any]])
        XCTAssertEqual(cases.count, 4)
        for item in cases {
            let name = try XCTUnwrap(item["name"] as? String)
            let tables = try XCTUnwrap(item["tables"] as? [[String: Any]]).map {
                TeamLeave.SyncedTable(
                    name: try XCTUnwrap($0["name"] as? String),
                    columns: try XCTUnwrap($0["columns"] as? [String])
                )
            }
            let drops = try XCTUnwrap(item["drops"] as? [[String: String]]).map {
                TeamLeave.Drop(table: try XCTUnwrap($0["table"]), column: try XCTUnwrap($0["column"]))
            }
            XCTAssertEqual(teamLeaveDrops(tables: tables), drops, name)
        }
    }
}
