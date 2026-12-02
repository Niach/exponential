@testable import ExpCore
import Foundation
import XCTest

// #EXP-2305: packages/domain-contract/fixtures/device-sharing.json, every
// case list (TS `device-sharing.ts`, desktop, Android) and the copy.
final class DeviceSharingFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/device-sharing.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    private func cases(_ key: String) throws -> [Object] {
        let all = try XCTUnwrap(try fixture()[key] as? [Object], key)
        XCTAssertFalse(all.isEmpty, key)
        return all
    }

    func testTheCopy() throws {
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: String])
        let c = DeviceSharing.Copy.self
        XCTAssertEqual(copy, ["section": c.section, "caption": c.caption, "noTeams": c.noTeams])
    }

    func testSectionCases() throws {
        for c in try cases("sectionCases") {
            let got = DeviceSharing.sharingSection(
                mine: try XCTUnwrap(c["mine"] as? Bool), kind: c["kind"] as? String, teams: try XCTUnwrap(c["teams"] as? Int)
            )
            XCTAssertEqual(got.rawValue, try XCTUnwrap(c["expect"] as? String), c["name"] as? String ?? "")
        }
    }

    func testOrderCases() throws {
        for c in try cases("orderCases") {
            let teams = try XCTUnwrap(c["teams"] as? [[String: String]])
            let got = DeviceSharing.teamOrder(teams, id: { $0["id"] ?? "" }, name: { $0["name"] ?? "" }).map { $0["id"] ?? "" }
            XCTAssertEqual(got, try XCTUnwrap(c["expect"] as? [String]), c["name"] as? String ?? "")
        }
    }

    func testConfirmCases() throws {
        for c in try cases("confirmCases") {
            let got = DeviceSharing.shareConfirm(
                sharedTeamIds: try XCTUnwrap(c["sharedTeamIds"] as? [String]), sandbox: try XCTUnwrap(c["sandbox"] as? Bool),
                shared: try XCTUnwrap(c["shared"] as? Bool)
            )
            XCTAssertEqual(got.rawValue, try XCTUnwrap(c["expect"] as? String), c["name"] as? String ?? "")
        }
    }

    func testTheUnsharePrompt() {
        let copy = Prompts.UnshareDevice.copy(team: "Acme")
        XCTAssertEqual(copy.title, "Stop sharing with \"Acme\"?")
        XCTAssertEqual(copy.actions.map(\.id), ["cancel", "unshare"])
    }
}
