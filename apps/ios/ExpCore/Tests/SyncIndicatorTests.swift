import Foundation
import XCTest
@testable import ExpCore

// #EXP-2555: `SyncIndicator` replays `packages/domain-contract/fixtures/
// sync-indicator.json` (read through `#filePath`: the test bundle carries no
// repo resources), like the TS reference, desktop and Android.
final class SyncIndicatorTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/sync-indicator.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    func testTheWindowAndCopyMatchTheFixture() throws {
        let f = try fixture()
        XCTAssertEqual((f["windowMs"] as? NSNumber)?.int64Value, SyncIndicator.windowMs)
        let copy = try XCTUnwrap(f["copy"] as? [String: String])
        XCTAssertEqual(copy["retry"], SyncIndicator.retryLabel)
        XCTAssertEqual(copy["retrying"], SyncIndicator.retryingLabel)
    }

    func testEveryFixtureCaseReplays() throws {
        let cases = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for entry in cases {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let expected = try XCTUnwrap(entry["expected"] as? [String: Any], name)
            let got = SyncIndicator.state(
                offline: input["health"] as? String == "offline",
                inFlight: input["inFlight"] as? Bool ?? false,
                sinceMs: (input["sinceMs"] as? NSNumber)?.int64Value
            )
            XCTAssertEqual(got.spinning, expected["spinning"] as? Bool, name)
            XCTAssertEqual(got.retryLabel, expected["retryLabel"] as? String, name)
        }
    }
}
