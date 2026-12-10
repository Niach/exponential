import Foundation
import XCTest
@testable import ExpCore

// #EXP-2668: the composer's context row, locked ×4 (TS
// `composer-context-row.test.ts`, desktop `domain::composer_context_row`,
// Android `ComposerContextRowTest`) against `composer-context-row.json`.
final class ComposerContextRowTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/composer-context-row.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
    }

    func testReplaysEveryCase() throws {
        let cases = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let row = ComposerContextRow.contextRow(ComposerContextRow.Input(
                surface: try XCTUnwrap(ComposerContextRow.Surface(rawValue: try XCTUnwrap(input["surface"] as? String)), name),
                recipient: (input["recipient"] as? String).flatMap(ComposerContextRow.Recipient.init(rawValue:)),
                multiTeam: input["multiTeam"] as? Bool ?? false,
                teamsPick: input["teamsPick"] as? Bool ?? false,
                editor: input["editor"] as? Bool ?? false,
                live: input["live"] as? Bool ?? false,
                canSteer: input["canSteer"] as? Bool ?? false,
                deviceOnline: input["deviceOnline"] as? Bool ?? false
            ))
            let expected = try XCTUnwrap(testCase["expected"] as? [String: Any], name)
            XCTAssertEqual(row.start?.rawValue, expected["start"] as? String, name)
            XCTAssertEqual(row.device.rawValue, expected["device"] as? String, name)
            XCTAssertEqual(row.account.rawValue, expected["account"] as? String, name)
        }
    }

    func testTheValuesCopyAndTestIdsAreTheFixtures() throws {
        let fixture = try fixture()
        let values = try XCTUnwrap(fixture["values"] as? [String: [Any]])
        XCTAssertEqual(values["start"]?.compactMap { $0 as? String }, ComposerContextRow.Start.allCases.map(\.rawValue))
        XCTAssertEqual(values["device"] as? [String], ComposerContextRow.Device.allCases.map(\.rawValue))
        XCTAssertEqual(values["account"] as? [String], ComposerContextRow.Account.allCases.map(\.rawValue))
        let copy = try XCTUnwrap(fixture["copy"] as? [String: String])
        XCTAssertEqual(copy["teamTitle"], ComposerContextRow.Copy.teamTitle)
        XCTAssertEqual(copy["deviceTitle"], ComposerContextRow.Copy.deviceTitle)
        XCTAssertEqual(copy["accountTitle"], ComposerContextRow.Copy.accountTitle)
        XCTAssertEqual(copy["noDevice"], ComposerContextRow.Copy.noDevice)
        XCTAssertEqual(copy["chooseDevice"], ComposerContextRow.Copy.chooseDevice)
        XCTAssertEqual(copy["chooseAccount"], ComposerContextRow.Copy.chooseAccount)
        let ids = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(ids["row"], ComposerContextRow.TestIds.row)
        XCTAssertEqual(ids["start"], ComposerContextRow.TestIds.start)
        XCTAssertEqual(ids["device"], ComposerContextRow.TestIds.device)
        XCTAssertEqual(ids["account"], ComposerContextRow.TestIds.account)
        XCTAssertEqual(fixture["searchFrom"] as? Int, ComposerContextRow.searchFrom)
    }
}
