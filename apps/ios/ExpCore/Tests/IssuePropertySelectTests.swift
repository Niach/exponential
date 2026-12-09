import Foundation
import XCTest
@testable import ExpCore

// #EXP-2628: Status, Priority and Estimate as THE genUI Select, locked ×4
// (TS `issue-property-select.test.ts`, Android `IssuePropertySelectTest`,
// desktop `domain::issue_property_select`) against `issue-property-select.json`.
final class IssuePropertySelectTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/issue-property-select.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    func testConstantsMatchTheFixture() throws {
        let json = try fixture()
        XCTAssertEqual(
            json["copy"] as? [String: String],
            [
                "status": IssuePropertySelect.Copy.status, "priority": IssuePropertySelect.Copy.priority,
                "estimate": IssuePropertySelect.Copy.estimate, "noEstimate": IssuePropertySelect.Copy.noEstimate,
                "doNothing": IssuePropertySelect.Copy.doNothing,
            ]
        )
        XCTAssertEqual((json["colors"] as? [String: String])?["neutral"], IssuePropertySelect.neutral)
        let builtin = try XCTUnwrap(json["builtinColors"] as? [String: [String: String]])
        XCTAssertEqual(builtin["status"], IssuePropertySelect.statusColors)
        XCTAssertEqual(builtin["priority"], IssuePropertySelect.priorityColors)
        // Every builtin anchor has its tone.
        for status in IssueStatus.allCases { XCTAssertNotNil(IssuePropertySelect.statusColors[status.rawValue], status.rawValue) }
        XCTAssertEqual(
            IssuePropertySelect.priorities.map(\.value),
            IssuePriority.displayOrder.map(\.rawValue)
        )
    }

    func testReplaysEveryStatusCase() throws {
        for testCase in try cases("statusCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let statuses = try XCTUnwrap(input["statuses"] as? [[String: Any]]).map {
                IssuePropertySelect.Status(
                    id: $0["id"] as! String, name: $0["name"] as! String, icon: $0["icon"] as! String,
                    color: $0["color"] as? String, builtinKey: $0["builtinKey"] as? String
                )
            }
            let got = IssuePropertySelect.statusProps(
                statuses: statuses, value: input["value"] as? String,
                none: input["none"] as? Bool ?? false, title: input["title"] as? String
            )
            XCTAssertEqual(got, CardJSON(any: try XCTUnwrap(testCase["expected"])), testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryPriorityCase() throws {
        for testCase in try cases("priorityCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = IssuePropertySelect.priorityProps(value: input["value"] as? String, title: input["title"] as? String)
            XCTAssertEqual(got, CardJSON(any: try XCTUnwrap(testCase["expected"])), testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryEstimateCase() throws {
        for testCase in try cases("estimateCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = IssuePropertySelect.estimateProps(
                scale: try XCTUnwrap(input["scale"] as? String),
                value: (input["value"] as? NSNumber)?.intValue,
                title: input["title"] as? String
            )
            XCTAssertEqual(got, CardJSON(any: try XCTUnwrap(testCase["expected"])), testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryEstimateChangeCase() throws {
        for testCase in try cases("estimateChangeCases") {
            let value = try XCTUnwrap(testCase["value"] as? String)
            XCTAssertEqual(IssuePropertySelect.estimateChange(value), (testCase["expected"] as? NSNumber)?.intValue, value)
        }
    }
}
