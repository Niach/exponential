import Foundation
import XCTest
@testable import ExpCore

// #EXP-2109: the phones' walk of the sidebar tree, replayed against
// packages/domain-contract/fixtures/sidebar-tree.json (TS
// `sidebar-tree.test.ts`, Android `SidebarTreeTest`): `teams`, `teamItems`
// and `phone`, the WHOLE expected value.
final class SidebarTreeTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/sidebar-tree.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
    }

    private func cases(_ raw: Any?) throws -> [[String: Any]] {
        let list = try XCTUnwrap(raw as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        return list
    }

    private func string(_ row: [String: Any], _ key: String) throws -> String {
        try XCTUnwrap(row[key] as? String, key)
    }

    private func sort(_ row: [String: Any]) throws -> Double {
        try XCTUnwrap((row["sortOrder"] as? NSNumber)?.doubleValue)
    }

    private func entries(_ raw: Any?) throws -> [SidebarFolders.Entry] {
        try XCTUnwrap(raw as? [[String: Any]]).map { row in
            SidebarFolders.Entry(
                id: try string(row, "id"),
                kind: try XCTUnwrap(SidebarFolders.Kind(rawValue: try string(row, "kind"))),
                targetId: row["targetId"] as? String,
                parentId: row["parentId"] as? String,
                name: row["name"] as? String,
                sortOrder: try sort(row)
            )
        }
    }

    private func items(_ raw: Any?) throws -> [SidebarTree.TeamItem] {
        try XCTUnwrap(raw as? [[String: Any]]).map { row in
            SidebarTree.TeamItem(
                id: try string(row, "id"),
                kind: try XCTUnwrap(SidebarTree.ItemKind(rawValue: try string(row, "kind")))
            )
        }
    }

    func testCopyAndTeamsMenu() throws {
        let fixture = try fixture()
        let copy = try XCTUnwrap(fixture["copy"] as? [String: String])
        typealias C = SidebarTree.Copy
        for (key, value) in [
            "teams": C.teams, "newTeam": C.newTeam, "joinTeam": C.joinTeam,
        ] {
            XCTAssertEqual(copy[key], value, key)
        }
        XCTAssertEqual(fixture["teamsMenu"] as? [String], SidebarTree.teamsMenu.map(\.rawValue))
    }

    func testTeams() throws {
        for c in try cases(try fixture()["teams"]) {
            let name = try string(c, "name")
            let teams = try XCTUnwrap(c["teams"] as? [[String: Any]]).map {
                (id: try string($0, "id"), name: try string($0, "name"), kind: try string($0, "kind"))
            }
            XCTAssertEqual(SidebarTree.teams(teams), c["expected"] as? [String], name)
        }
    }

    func testTeamItems() throws {
        for c in try cases(try fixture()["teamItems"]) {
            let name = try string(c, "name")
            let got = SidebarTree.teamItems(
                teamId: try string(c, "teamId"),
                boards: try XCTUnwrap(c["boards"] as? [[String: Any]]).map {
                    (id: try string($0, "id"), sortOrder: try sort($0))
                },
                repositories: try ((c["repositories"] as? [[String: Any]]) ?? []).map {
                    (id: try string($0, "id"), sortOrder: try sort($0), fullName: try string($0, "fullName"))
                },
                agents: try XCTUnwrap(c["agents"] as? [[String: Any]]).map {
                    SidebarTree.Agent(id: try string($0, "id"), sortOrder: try sort($0), role: try string($0, "role"))
                },
                apps: try XCTUnwrap(c["apps"] as? [[String: Any]]).map {
                    (id: try string($0, "id"), name: try string($0, "name"))
                },
                designSystems: try ((c["designSystems"] as? [[String: Any]]) ?? []).map {
                    (id: try string($0, "id"), name: try string($0, "name"))
                },
                sessions: try XCTUnwrap(c["sessions"] as? [[String: Any]]).map {
                    SidebarTree.Session(
                        id: try string($0, "id"), teamId: try string($0, "teamId"), parentId: $0["parentId"] as? String
                    )
                },
                entries: try entries(c["entries"])
            )
            let expected = try items(c["expected"])
            XCTAssertEqual(got, expected, name)
        }
    }

    func testPhoneRows() throws {
        let phone = try XCTUnwrap(try fixture()["phone"] as? [String: Any])
        for c in try cases(phone["rows"]) {
            let name = try string(c, "name")
            let teams = try XCTUnwrap(c["teams"] as? [[String: Any]]).map { team in
                SidebarTree.PhoneTeam(
                    id: try string(team, "id"), items: try items(team["items"]), entries: try entries(team["entries"]),
                    open: try XCTUnwrap(team["open"] as? Bool),
                    closedFolders: Set(try XCTUnwrap(team["closedFolders"] as? [String]))
                )
            }
            let got = SidebarTree.phoneTreeRows(teams).map { row -> [String: Any] in
                [
                    "kind": row.kind.rawValue, "id": row.id, "teamId": row.teamId, "depth": row.depth,
                    "name": row.name.map { $0 as Any } ?? NSNull(), "open": row.open, "count": row.count,
                ]
            }
            XCTAssertEqual(got as NSArray, try XCTUnwrap(c["expected"] as? NSArray), name)
        }
    }

    func testPhoneEmpty() throws {
        let phone = try XCTUnwrap(try fixture()["phone"] as? [String: Any])
        for c in try cases(phone["empty"]) {
            let teams = try XCTUnwrap(c["teams"] as? [[String: Any]]).map {
                (id: try string($0, "id"), count: try XCTUnwrap($0["count"] as? Int))
            }
            let name = try string(c, "name")
            XCTAssertEqual(SidebarTree.phoneTeamsEmpty(teams), c["expected"] as? String, name)
        }
    }

    func testTeamOpenKey() throws {
        let keys = try XCTUnwrap(try fixture()["openKeys"] as? [String: String])
        XCTAssertEqual(SidebarTree.teamOpenKey("t"), keys["team"]?.replacingOccurrences(of: "{teamId}", with: "t"))
    }

    /// #EXP-2171 `repositoryRow`: the glyph, `cases`, `cloneUrl`, `nameCases`.
    func testRepositoryRow() throws {
        let row = try XCTUnwrap(try fixture()["repositoryRow"] as? [String: Any])
        XCTAssertEqual(row["glyph"] as? String, SidebarTree.repositoryGlyph)
        XCTAssertEqual(row["github"] as? String, SidebarTree.repositoryGithubIcon)
        for c in try cases(row["cases"]) {
            let got = SidebarTree.repositoryTrailing(provider: try string(c, "provider"), checks: c["checks"] as? String)
            let gotValue: NSDictionary? = got.map {
                switch $0 {
                case let .checks(state): ["kind": "checks", "state": state]
                case .github: ["kind": "github", "state": NSNull()]
                }
            }
            let name = try string(c, "name")
            XCTAssertEqual(gotValue, c["expected"] as? NSDictionary, name)
        }
        for c in try cases(row["cloneUrl"]) {
            let got = SidebarTree.repositoryCloneUrl(provider: try string(c, "provider"), fullName: try string(c, "fullName"))
            let expected = try string(c, "expected"), name = try string(c, "name")
            XCTAssertEqual(got, expected, name)
        }
        for c in try cases(row["nameCases"]) {
            let got = SidebarTree.repositoryName(try string(c, "fullName"))
            let expected = try string(c, "expected")
            XCTAssertEqual(got, expected)
        }
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: String])
        XCTAssertEqual(copy["repository"], SidebarTree.Copy.repository)
    }

    /// #EXP-2773 `designSystemRow`: the palette glyph.
    func testDesignSystemRow() throws {
        let row = try XCTUnwrap(try fixture()["designSystemRow"] as? [String: Any])
        XCTAssertEqual(row["glyph"] as? String, SidebarTree.designSystemGlyph)
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: String])
        XCTAssertEqual(copy["designSystem"], SidebarTree.Copy.designSystem)
    }
}
