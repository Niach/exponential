import Foundation
import XCTest
@testable import ExpCore

// #EXP-2370: the weekly limit bar, locked ×4 against
// `packages/domain-contract/fixtures/weekly-usage.json`: every `cases` entry
// by name, comparing the WHOLE expected value; the copy, testIds, tones,
// thresholds, upgrade URL and stubs.
final class WeeklyUsageTests: XCTestCase {
    private func fixtureData() throws -> Data {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/weekly-usage.json")
        return try Data(contentsOf: url)
    }

    private func fixture() throws -> [String: Any] {
        try XCTUnwrap(try JSONSerialization.jsonObject(with: try fixtureData()) as? [String: Any])
    }

    private struct Input: Decodable {
        let now: String
        let utcOffsetMinutes: Int
        let feed: WeeklyUsageFeed?
    }

    private struct Case: Decodable {
        let name: String
        let input: Input
        let expected: WeeklyUsageView?
    }

    private struct Fixture: Decodable {
        let cases: [Case]
        let stubs: [String: WeeklyUsageFeed]
    }

    private static let viewKeys: Set<String> = [
        "title", "percent", "headline", "severity", "bar", "rows", "resetsAt", "resets", "blocked", "alert", "sendDisabled",
    ]

    func testReplaysEveryCase() throws {
        let decoded = try JSONDecoder().decode(Fixture.self, from: try fixtureData())
        let raw = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertEqual(decoded.cases.count, raw.count)
        XCTAssertFalse(decoded.cases.isEmpty)
        for (testCase, rawCase) in zip(decoded.cases, raw) {
            // The decoded expectation must be the WHOLE value: no key the
            // view does not carry.
            if let expected = rawCase["expected"] as? [String: Any] {
                XCTAssertEqual(Set(expected.keys), Self.viewKeys, testCase.name)
            }
            let now = try XCTUnwrap(ISO8601DateFormatter().date(from: testCase.input.now), testCase.name)
            let view = WeeklyUsage.view(
                feed: testCase.input.feed, now: now, utcOffsetMinutes: testCase.input.utcOffsetMinutes
            )
            XCTAssertEqual(view, testCase.expected, testCase.name)
        }
    }

    func testCopyTestIdsAndConstants() throws {
        let fixture = try fixture()
        XCTAssertEqual(fixture["copy"] as? [String: String], [
            "title": WeeklyUsage.Copy.title,
            "alertTitle": WeeklyUsage.Copy.alertTitle,
            "upgrade": WeeklyUsage.Copy.upgrade,
            "ownAccount": WeeklyUsage.Copy.ownAccount,
            "resets": WeeklyUsage.Copy.resets,
        ])
        XCTAssertEqual(fixture["testIds"] as? [String: String], [
            "section": WeeklyUsage.TestIds.section,
            "bar": WeeklyUsage.TestIds.bar,
            "row": WeeklyUsage.TestIds.row,
            "alert": WeeklyUsage.TestIds.alert,
        ])
        XCTAssertEqual(fixture["upgradeUrl"] as? String, WeeklyUsage.upgradeUrl)
        XCTAssertEqual(fixture["tones"] as? [String], WeeklyUsage.tones)
        XCTAssertEqual(fixture["thresholds"] as? [String: Int], [
            "warning": WeeklyUsage.warningAt, "danger": WeeklyUsage.dangerAt,
        ])
    }

    /// The DEBUG stub mirrors the fixture's presets verbatim, and stamps the
    /// figures into the current window (web `weeklyUsageStub`).
    func testStubs() throws {
        let decoded = try JSONDecoder().decode(Fixture.self, from: try fixtureData())
        XCTAssertEqual(WeeklyUsage.stubs, decoded.stubs)
        let later = try XCTUnwrap(ISO8601DateFormatter().date(from: "2027-02-10T12:00:00Z"))
        for name in decoded.stubs.keys {
            let feed = try XCTUnwrap(WeeklyUsage.stub(name, now: later), name)
            XCTAssertNotNil(WeeklyUsage.view(feed: feed, now: later, utcOffsetMinutes: 0), name)
        }
        let blocked = try XCTUnwrap(WeeklyUsage.stub("s-blocked", now: later))
        XCTAssertEqual(blocked.usage?.windowStart, "2027-02-08T08:00:00.000Z")
        XCTAssertEqual(WeeklyUsage.view(feed: blocked, now: later, utcOffsetMinutes: 0)?.blocked, true)
        XCTAssertNil(WeeklyUsage.stub("nope", now: later))
        XCTAssertNil(WeeklyUsage.stub(nil, now: later))
    }
    /// The Alert tree: the title, the detail on M only, the first action
    /// `default`, the rest `outline`, each firing `alertEvent {id}`.
    func testAlertTree() throws {
        let now = try XCTUnwrap(ISO8601DateFormatter().date(from: "2026-12-03T19:00:00Z"))
        let s = try XCTUnwrap(WeeklyUsage.view(feed: WeeklyUsage.stub("s-blocked", now: now), now: now, utcOffsetMinutes: 60)?.alert)
        let tree = WeeklyUsage.alertTree(s).compactString
        XCTAssertTrue(tree.contains(#""id":"weekly-limit-alert""#))
        XCTAssertTrue(tree.contains(#""variant":"default""#))
        XCTAssertTrue(tree.contains(#""variant":"outline""#))
        XCTAssertTrue(tree.contains(#""context":{"id":"ownAccount"}"#))
        XCTAssertFalse(tree.contains("weekly-limit-alert-detail"))
        let m = try XCTUnwrap(WeeklyUsage.view(feed: WeeklyUsage.stub("m-blocked", now: now), now: now, utcOffsetMinutes: 60)?.alert)
        let mTree = WeeklyUsage.alertTree(m).compactString
        XCTAssertTrue(mTree.contains("Resets Mon 09:00"))
        XCTAssertFalse(mTree.contains("upgrade"))
    }
}
