import Foundation
import XCTest
@testable import ExpCore

// #EXP-2549: the settings dialog ×4, locked (TS `settings-dialog.test.ts`,
// Android `SettingsDialogTest`, desktop `domain::settings_dialog`) against
// fixtures/settings-nav.json `dialog`: `dialogCases`, `linkCases`,
// `searchCases`, `headCases`.
final class SettingsDialogTests: XCTestCase {
    private func dialog() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/settings-nav.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        let root = try XCTUnwrap(json as? [String: Any])
        return try XCTUnwrap(root["dialog"] as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(try dialog()[key] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    private func device(_ any: Any?) -> SettingsDialog.Device? {
        guard let map = any as? [String: Any], let id = map["id"] as? String, let name = map["name"] as? String else { return nil }
        return SettingsDialog.Device(id: id, name: name)
    }

    private func viewer(_ c: [String: Any]) throws -> SettingsDialog.Viewer {
        let name = c["name"] as? String ?? "?"
        return SettingsDialog.Viewer(
            platform: try XCTUnwrap(SettingsDialog.Platform(rawValue: try XCTUnwrap(c["platform"] as? String, name)), name),
            isOwner: c["role"] as? String == "owner",
            isCloud: c["cloud"] as? Bool ?? false,
            device: device(c["device"]),
            devices: (c["devices"] as? [Any] ?? []).compactMap(device),
            teams: c["teams"] as? [String] ?? []
        )
    }

    func testDialogCases() throws {
        for c in try cases("dialogCases") {
            let name = c["name"] as? String ?? "?"
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]], name).map {
                SettingsDialog.Group(id: $0["id"] as? String ?? "", label: $0["label"] as? String, items: $0["items"] as? [String] ?? [])
            }
            XCTAssertEqual(SettingsDialog.groups(try viewer(c)), expected, name)
        }
    }

    func testLinkCases() throws {
        for c in try cases("linkCases") {
            let name = c["name"] as? String ?? "?"
            let platform = try XCTUnwrap(SettingsDialog.Platform(rawValue: c["platform"] as? String ?? ""), name)
            let got = SettingsDialog.linkTarget(
                try XCTUnwrap(c["path"] as? String, name),
                platform: platform,
                isOwner: c["role"] as? String == "owner",
                isCloud: c["cloud"] as? Bool ?? false,
                currentTeam: c["currentTeam"] as? String,
                thisDevice: c["thisDevice"] as? String
            )
            if let e = c["expected"] as? [String: Any] {
                XCTAssertEqual(got, SettingsDialog.Target(page: e["page"] as? String, team: e["team"] as? String, sub: e["sub"] as? String), name)
            } else {
                XCTAssertNil(got, name)
            }
        }
        XCTAssertNil(SettingsDialog.linkTarget("/t/acme/boards/x", platform: .ios, isOwner: true, isCloud: false, currentTeam: nil))
    }

    func testSearchCases() throws {
        for c in try cases("searchCases") {
            let name = c["name"] as? String ?? "?"
            let got = SettingsDialog.search(c["query"] as? String ?? "", viewer: try viewer(c))
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]], name)
            XCTAssertEqual(got.map(\.page), expected.map { $0["page"] as? String ?? "" }, name)
            XCTAssertEqual(got.map { $0.rows.map(\.label) }, expected.map { $0["rows"] as? [String] ?? [] }, name)
            let view = SettingsDialog.searchView(query: c["query"] as? String ?? "", viewer: try viewer(c))
            if let v = c["view"] as? [String: Any] {
                let sections = (v["sections"] as? [[String: Any]] ?? []).map {
                    SettingsDialog.SearchSection(
                        page: $0["page"] as? String ?? "",
                        title: $0["title"] as? String ?? "",
                        action: $0["action"] as? String ?? "",
                        id: $0["id"] as? String ?? "",
                        render: $0["render"] as? String ?? ""
                    )
                }
                XCTAssertEqual(view, SettingsDialog.SearchView(
                    title: v["title"] as? String ?? "",
                    caption: v["caption"] as? String ?? "",
                    sections: sections,
                    empty: v["empty"] as? String
                ), name)
            } else {
                XCTAssertNil(view, name)
            }
        }
    }

    func testHeadCases() throws {
        for c in try cases("headCases") {
            let name = c["name"] as? String ?? "?"
            let e = try XCTUnwrap(c["expected"] as? [String: Any], name)
            let got = SettingsDialog.pageHead(
                try XCTUnwrap(c["page"] as? String, name),
                team: c["team"] as? String,
                device: c["device"] as? String,
                deviceName: c["deviceName"] as? String
            )
            XCTAssertEqual(got, SettingsDialog.Head(
                title: e["title"] as? String ?? "",
                description: e["description"] as? String ?? "",
                scope: e["scope"] as? String,
                icon: e["icon"] as? String,
                heading: e["heading"] as? String
            ), name)
        }
    }

    func testSearchHeadCountsRowsAndPages() {
        XCTAssertEqual(
            SettingsDialog.searchHead(" digest ", rows: 3, pages: 2),
            SettingsDialog.Head(title: "Results for “digest”", description: "3 settings on 2 pages")
        )
        XCTAssertEqual(SettingsDialog.searchHead("x", rows: 1, pages: 1).caption, "1 setting on 1 page")
        XCTAssertEqual(SettingsDialog.searchEmpty(" zz "), "No settings match “zz”")
    }
}
