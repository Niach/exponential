import Foundation
import XCTest
@testable import ExpCore

// #EXP-2974: the issue page's chat chip, locked ×4 against
// `packages/domain-contract/fixtures/issue-signal.json` (the phones mirror
// `issueChatAsk` only).
final class IssueSignalTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/issue-signal.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func kind(_ raw: Any?, _ name: String) throws -> NeedsYou.Kind {
        try XCTUnwrap(NeedsYou.Kind(rawValue: raw as? String ?? ""), name)
    }

    func testReplaysEveryChatCase() throws {
        let cases = try XCTUnwrap(try fixture()["chatCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = testCase["name"] as? String ?? ""
            let waiting = try XCTUnwrap(testCase["waiting"] as? [[String: Any]], name).map { row in
                IssueSignal.Waiting(
                    messageId: try XCTUnwrap(row["messageId"] as? String, name),
                    kind: try kind(row["kind"], name),
                    rootId: try XCTUnwrap(row["rootId"] as? String, name)
                )
            }
            let expected = try (testCase["expected"] as? [String: Any]).map { raw in
                IssueSignal.ChatAsk(
                    kind: try kind(raw["kind"], name),
                    label: try XCTUnwrap(raw["label"] as? String, name),
                    messageId: try XCTUnwrap(raw["messageId"] as? String, name)
                )
            }
            XCTAssertEqual(
                IssueSignal.issueChatAsk(
                    waiting,
                    rootId: try XCTUnwrap(testCase["rootId"] as? String, name),
                    title: try XCTUnwrap(testCase["title"] as? String, name)
                ),
                expected, name
            )
        }
    }

    func testCopy() throws {
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: String])
        XCTAssertEqual(copy["question"], IssueSignal.Copy.question)
        XCTAssertEqual(copy["plan"], IssueSignal.Copy.plan)
        XCTAssertEqual(copy["separator"], IssueSignal.Copy.separator)
    }
}
