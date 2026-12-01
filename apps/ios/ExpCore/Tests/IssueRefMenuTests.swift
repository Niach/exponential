import Foundation
import XCTest
@testable import ExpCore

// #EXP-2278: the `#` menu's arrangement over every member team, locked ×4
// (TS `issue-ref-menu.test.ts`, Android `IssueRefMenuTest`, desktop
// `domain::issue_ref_menu`) against the ONE contract fixture.
final class IssueRefMenuTests: XCTestCase {
    private struct Fixture: Decodable {
        let teams: [FixtureTeam]
        let cases: [FixtureCase]
    }

    private struct FixtureTeam: Decodable {
        let id: String
        let name: String
    }

    private struct FixtureCase: Decodable {
        let name: String
        let query: String
        let teamId: String?
        let limit: Int
        let ranked: [FixtureRow]
        let expected: [FixtureEntry]
    }

    private struct FixtureRow: Decodable {
        let id: String
        let identifier: String
        let teamId: String
    }

    private struct FixtureEntry: Decodable, Equatable {
        let id: String
        let badge: String?
    }

    /// The committed contract fixture, read through `#filePath` because the
    /// unit-test bundle carries no repo resources.
    private func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/issue-ref-menu.json")
        return try JSONDecoder().decode(Fixture.self, from: try Data(contentsOf: url))
    }

    func testContractFixtureCases() throws {
        let fixture = try fixture()
        XCTAssertFalse(fixture.cases.isEmpty, "the issue-ref-menu fixture must not be empty")
        let teams = fixture.teams.map { IssueRefMenu.Team(id: $0.id, name: $0.name) }
        for testCase in fixture.cases {
            let arranged = IssueRefMenu.arrange(
                testCase.ranked,
                query: testCase.query,
                teamId: testCase.teamId,
                teams: teams,
                limit: testCase.limit,
                identifier: \.identifier,
                rowTeamId: \.teamId
            )
            XCTAssertEqual(
                arranged.map { FixtureEntry(id: $0.row.id, badge: $0.badge) },
                testCase.expected,
                testCase.name
            )
        }
    }
}
