import Foundation
import XCTest
@testable import ExpCore

// #EXP-2668: the composer's context row, locked ×4 (TS
// `composer-context-row.test.ts`) against
// `packages/domain-contract/fixtures/composer-context-row.json`: every case's
// WHOLE expected value (#EXP-2746: `local` = no account, a JSON null). Read
// through `#filePath`: the unit-test bundle carries no repo resources.
final class ComposerContextRowTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/composer-context-row.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    func testConstants() throws {
        let fixture = try fixture()
        XCTAssertEqual(fixture["copy"] as? [String: String], [
            "teamTitle": ComposerContextRow.Copy.teamTitle,
            "deviceTitle": ComposerContextRow.Copy.deviceTitle,
            "accountTitle": ComposerContextRow.Copy.accountTitle,
            "noDevice": ComposerContextRow.Copy.noDevice,
            "chooseDevice": ComposerContextRow.Copy.chooseDevice,
            "chooseAccount": ComposerContextRow.Copy.chooseAccount,
            "designTitle": ComposerContextRow.Copy.designTitle,
        ])
        XCTAssertEqual(fixture["testIds"] as? [String: String], [
            "row": ComposerContextRow.TestIds.row,
            "start": ComposerContextRow.TestIds.start,
            "device": ComposerContextRow.TestIds.device,
            "account": ComposerContextRow.TestIds.account,
            "design": ComposerContextRow.TestIds.design,
        ])
        XCTAssertEqual(fixture["searchFrom"] as? Int, ComposerContextRow.searchFrom)
        let values = try XCTUnwrap(fixture["values"] as? [String: [Any]])
        XCTAssertEqual(Self.strings(values["start"]), ComposerContextRow.Start.allCases.map(\.rawValue))
        XCTAssertEqual(Self.strings(values["device"]), ComposerContextRow.Device.allCases.map(\.rawValue))
        XCTAssertEqual(Self.strings(values["account"]), ComposerContextRow.Account.allCases.map(\.rawValue))
        // A null value = "no value": the start and (#EXP-2746) the account.
        XCTAssertTrue(values["start"]?.contains { $0 is NSNull } == true)
        XCTAssertTrue(values["account"]?.contains { $0 is NSNull } == true)
    }

    func testCases() throws {
        let cases = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        var locals = 0
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let input = try XCTUnwrap(item["input"] as? [String: Any], name)
            let expected = try XCTUnwrap(item["expected"] as? [String: Any], name)
            let surface = try XCTUnwrap((input["surface"] as? String).flatMap(ComposerContextRow.Surface.init), name)
            let parsed = ComposerContextRow.Input(
                surface: surface,
                recipient: (input["recipient"] as? String).flatMap(ComposerContextRow.Recipient.init),
                multiTeam: input["multiTeam"] as? Bool ?? false,
                teamsPick: input["teamsPick"] as? Bool ?? false,
                editor: input["editor"] as? Bool ?? false,
                live: input["live"] as? Bool ?? false,
                canSteer: input["canSteer"] as? Bool ?? false,
                deviceOnline: input["deviceOnline"] as? Bool ?? false,
                local: input["local"] as? Bool ?? false
            )
            if parsed.local { locals += 1 }
            let row = ComposerContextRow.contextRow(parsed)
            XCTAssertEqual(row.start?.rawValue, expected["start"] as? String, name)
            XCTAssertEqual(row.device.rawValue, expected["device"] as? String, name)
            XCTAssertEqual(row.account?.rawValue, expected["account"] as? String, name)
            // A JSON null is "no value", never a missing key.
            XCTAssertTrue(expected.keys.contains("account"), name)
            XCTAssertTrue(expected.keys.contains("start"), name)
        }
        XCTAssertGreaterThanOrEqual(locals, 2, "the #EXP-2746 phone cases")
    }

    private static func strings(_ values: [Any]?) -> [String] {
        (values ?? []).compactMap { $0 as? String }
    }
}
