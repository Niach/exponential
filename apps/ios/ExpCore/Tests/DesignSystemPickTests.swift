import Foundation
import XCTest
@testable import ExpCore

// #EXP-2772: the New composer's Design pick ×4 (TS `composerPick`), replaying
// EVERY `composerPick.pickCases` entry of fixtures/design-systems.json plus
// its copy and none value.
final class DesignSystemPickTests: XCTestCase {
    private func block() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/design-systems.json")
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
        return try XCTUnwrap(json["composerPick"] as? [String: Any])
    }

    func testCopyAndNoneValueAreTheFixtures() throws {
        let block = try block()
        XCTAssertEqual(block["noneValue"] as? String, DesignSystemPick.noneValue)
        let copy = try XCTUnwrap(block["copy"] as? [String: String])
        XCTAssertEqual(copy, ["title": DesignSystemPick.Copy.title, "none": DesignSystemPick.Copy.none])
    }

    func testComposerPickReplaysEveryPickCase() throws {
        let cases = try XCTUnwrap(try block()["pickCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let systems = try XCTUnwrap(c["systems"] as? [[String: Any]], name).map {
                DesignSystemPick.System(
                    id: $0["id"] as? String ?? "", name: $0["name"] as? String ?? "",
                    publishedVersion: $0["publishedVersion"] as? Int ?? 0
                )
            }
            let repository: DesignSystemPick.RepositoryOverride? = (c["repository"] as? [String: Any]).map { r in
                switch r["state"] as? String {
                case "none": .noSystem
                case "pinned": .pinned(designSystemId: r["designSystemId"] as? String ?? "", version: r["version"] as? Int ?? 0)
                default: .inherit
                }
            }
            let pick = DesignSystemPick.composerPick(
                systems: systems, teamDefault: c["teamDefault"] as? String, repository: repository,
                picked: c["picked"] as? String
            )
            let want = try XCTUnwrap(c["expected"] as? [String: Any], name)
            XCTAssertEqual(pick.visible, want["visible"] as? Bool, name)
            XCTAssertEqual(
                pick.options.map { ["value": $0.value, "label": $0.label] },
                want["options"] as? [[String: String]], name
            )
            XCTAssertEqual(pick.defaultValue, want["default"] as? String, name)
            XCTAssertEqual(pick.value, want["value"] as? String, name)
            XCTAssertEqual(pick.label, want["label"] as? String, name)
            XCTAssertEqual(pick.send, want["send"] as? String, name)
        }
    }
}
