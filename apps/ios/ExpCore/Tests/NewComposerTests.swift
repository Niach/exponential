import Foundation
import XCTest
@testable import ExpCore

// #EXP-2696: THE New composer, locked ×4 (TS `new-composer.test.ts`) against
// `packages/domain-contract/fixtures/new-composer.json` — every case's WHOLE
// expected value. Read through `#filePath`: the unit-test bundle carries no
// repo resources.
final class NewComposerTests: XCTestCase {
    private struct Agent: AgentRoleOrdered {
        let agentId: String
        let agentName: String
        let agentRole: String?
        let agentOwnerId: String?
        let agentSortOrder: Double
    }

    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/new-composer.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    func testConstants() throws {
        let fixture = try fixture()
        let copy = try XCTUnwrap(fixture["copy"] as? [String: String])
        let mine: [String: String] = [
            "issue": NewComposer.Copy.issue, "createIssue": NewComposer.Copy.createIssue,
            "create": NewComposer.Copy.create, "allTeams": NewComposer.Copy.allTeams,
            "teams": NewComposer.Copy.teams, "teamsCount": NewComposer.Copy.teamsCount,
            "more": NewComposer.Copy.more, "expand": NewComposer.Copy.expand,
            "collapse": NewComposer.Copy.collapse, "close": NewComposer.Copy.close,
            "discard": NewComposer.Copy.discard, "draftSaved": NewComposer.Copy.draftSaved,
            "reopen": NewComposer.Copy.reopen, "titlePlaceholder": NewComposer.Copy.titlePlaceholder,
            "descriptionPlaceholder": NewComposer.Copy.descriptionPlaceholder,
            "agentPlaceholder": NewComposer.Copy.agentPlaceholder,
            "devicePlaceholder": NewComposer.Copy.devicePlaceholder,
        ]
        XCTAssertEqual(copy, mine)
        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds, [
            "root": NewComposer.TestIds.root, "tabs": NewComposer.TestIds.tabs,
            "more": NewComposer.TestIds.more, "teamFilter": NewComposer.TestIds.teamFilter,
            "expand": NewComposer.TestIds.expand, "close": NewComposer.TestIds.close,
            "title": NewComposer.TestIds.title, "field": NewComposer.TestIds.field,
            "bottomRow": NewComposer.TestIds.bottomRow, "plus": NewComposer.TestIds.plus,
            "action": NewComposer.TestIds.action, "dot": NewComposer.TestIds.dot,
        ])
        let presentation = try XCTUnwrap(fixture["presentation"] as? [String: Double])
        XCTAssertEqual(presentation, [
            "floatingWidth": NewComposer.Presentation.floatingWidth,
            "expandedWidth": NewComposer.Presentation.expandedWidth,
            "topOffset": NewComposer.Presentation.topOffset,
        ])
        XCTAssertEqual(fixture["motion"] as? [String: Int], [
            "switchMs": NewComposer.switchMs, "presentMs": NewComposer.presentMs,
        ])
        let tabs = try XCTUnwrap(fixture["tabs"] as? [String: Any])
        XCTAssertEqual(tabs["maxVisible"] as? [String: Int], [
            "wide": NewComposer.maxVisible(.wide), "phone": NewComposer.maxVisible(.phone),
        ])
        let row = try XCTUnwrap(fixture["bottomRow"] as? [String: [String]])
        XCTAssertEqual(row, [
            "issue": NewComposer.issueFields.map(\.rawValue),
            "agent": NewComposer.agentFields.map(\.rawValue),
            "device": NewComposer.deviceFields.map(\.rawValue),
        ])
        XCTAssertEqual((fixture["teamFilter"] as? [String: String])?["allValue"], NewComposer.allTeamsValue)
    }

    private func tabJSON(_ tab: NewComposer.Tab) -> [String: AnyHashable] {
        ["value": tab.value, "kind": tab.kind.rawValue, "label": tab.label, "separatorBefore": tab.separatorBefore]
    }

    private func tabsJSON(_ raw: Any?) throws -> [[String: AnyHashable]] {
        try XCTUnwrap(raw as? [[String: Any]]).map { tab in
            [
                "value": try XCTUnwrap(tab["value"] as? String),
                "kind": try XCTUnwrap(tab["kind"] as? String),
                "label": try XCTUnwrap(tab["label"] as? String),
                "separatorBefore": try XCTUnwrap(tab["separatorBefore"] as? Bool),
            ]
        }
    }

    func testTabs() throws {
        for entry in try cases("tabsCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let agents = try XCTUnwrap(input["agents"] as? [[String: Any]], name).map { row in
                Agent(
                    agentId: row["id"] as? String ?? "",
                    agentName: row["name"] as? String ?? "",
                    agentRole: row["role"] as? String,
                    agentOwnerId: row["ownerId"] as? String,
                    agentSortOrder: (row["sortOrder"] as? NSNumber)?.doubleValue ?? 0
                )
            }
            let devices = try XCTUnwrap(input["devices"] as? [[String: Any]], name).map { row in
                NewComposer.Device(
                    id: row["id"] as? String ?? "",
                    name: row["name"] as? String ?? "",
                    online: row["online"] as? Bool ?? false,
                    coding: row["coding"] as? Bool ?? false
                )
            }
            let formFactor = try XCTUnwrap(NewComposer.FormFactor(rawValue: input["formFactor"] as? String ?? ""), name)
            let got = NewComposer.composerTabs(
                agents: agents, me: input["me"] as? String, devices: devices,
                picked: input["picked"] as? String, formFactor: formFactor
            )
            let expected = try XCTUnwrap(entry["expected"] as? [String: Any], name)
            XCTAssertEqual(got.visible.map(tabJSON), try tabsJSON(expected["visible"]), name)
            XCTAssertEqual(got.overflow.map(tabJSON), try tabsJSON(expected["overflow"]), name)
            XCTAssertEqual(got.selected, expected["selected"] as? String, name)
        }
    }

    func testBottomRow() throws {
        for entry in try cases("bottomRowCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let kind = try XCTUnwrap(NewComposer.TabKind(rawValue: input["kind"] as? String ?? ""), name)
            let got = NewComposer.composerBottomRow(
                kind: kind, assistant: input["assistant"] as? Bool ?? false, pinsModel: input["pinsModel"] as? Bool ?? false
            )
            let expected = try XCTUnwrap(entry["expected"] as? [String: Any], name)
            let fields = try XCTUnwrap(expected["fields"] as? [[String: String]], name)
            XCTAssertEqual(got.fields.map { ["id": $0.id.rawValue, "mode": $0.mode.rawValue] }, fields, name)
            XCTAssertEqual(got.action.rawValue, expected["action"] as? String, name)
        }
    }

    private func filter(_ raw: Any?) -> NewComposer.TeamFilter? {
        if raw as? String == NewComposer.allTeamsValue { return .all }
        return (raw as? [String]).map(NewComposer.TeamFilter.teams)
    }

    func testTeamFilterPick() throws {
        for entry in try cases("teamFilterCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let got = NewComposer.teamFilterPick(
                try XCTUnwrap(filter(input["current"]), name),
                pick: try XCTUnwrap(input["pick"] as? String, name),
                teamIds: try XCTUnwrap(input["teamIds"] as? [String], name)
            )
            XCTAssertEqual(got, try XCTUnwrap(filter(entry["expected"]), name), name)
        }
    }

    func testTeamFilterLabel() throws {
        for entry in try cases("teamLabelCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let teams = try XCTUnwrap(input["teams"] as? [[String: String]], name).map { (id: $0["id"] ?? "", name: $0["name"] ?? "") }
            XCTAssertEqual(
                NewComposer.teamFilterLabel(try XCTUnwrap(filter(input["current"]), name), teams: teams),
                entry["expected"] as? String,
                name
            )
        }
    }

    // #EXP-2782: the filter shows only on the issue and device tabs, with
    // more than one team.
    func testTeamFilterShown() throws {
        let entries = try cases("teamFilterShownCases")
        XCTAssertFalse(entries.isEmpty)
        for entry in entries {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            XCTAssertEqual(
                NewComposer.teamFilterShown(
                    kind: try XCTUnwrap(NewComposer.TabKind(rawValue: input["kind"] as? String ?? ""), name),
                    teamCount: try XCTUnwrap(input["teamCount"] as? Int, name)
                ),
                try XCTUnwrap(entry["expected"] as? Bool, name),
                name
            )
        }
    }

    func testDismiss() throws {
        for entry in try cases("dismissCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let got = NewComposer.composerDismiss(
                how: try XCTUnwrap(NewComposer.Dismiss(rawValue: input["how"] as? String ?? ""), name),
                hasContent: try XCTUnwrap(input["hasContent"] as? Bool, name)
            )
            let expected = try XCTUnwrap(entry["expected"] as? [String: Bool], name)
            XCTAssertEqual(["keep": got.keep, "toast": got.toast], expected, name)
        }
    }

    func testContent() throws {
        for entry in try cases("contentCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            XCTAssertEqual(
                NewComposer.composerHasContent(
                    text: try XCTUnwrap(input["text"] as? String, name),
                    title: input["title"] as? String,
                    attachmentIds: input["attachmentIds"] as? [String]
                ),
                try XCTUnwrap(entry["expected"] as? Bool, name),
                name
            )
        }
    }

    func testPresentation() throws {
        for entry in try cases("presentationCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            XCTAssertEqual(
                NewComposer.composerPresentation(
                    try XCTUnwrap(NewComposer.FormFactor(rawValue: input["formFactor"] as? String ?? ""), name),
                    expanded: try XCTUnwrap(input["expanded"] as? Bool, name),
                    host: try XCTUnwrap(NewComposer.Host(rawValue: input["host"] as? String ?? ""), name),
                    kind: try XCTUnwrap(NewComposer.TabKind(rawValue: input["kind"] as? String ?? ""), name)
                ).rawValue,
                entry["expected"] as? String,
                name
            )
        }
    }
}
