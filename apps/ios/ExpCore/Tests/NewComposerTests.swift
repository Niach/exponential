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
            "issue": NewComposer.Copy.issue, "agent": NewComposer.Copy.agent, "device": NewComposer.Copy.device,
            "createIssue": NewComposer.Copy.createIssue,
            "create": NewComposer.Copy.create, "allTeams": NewComposer.Copy.allTeams,
            "teams": NewComposer.Copy.teams, "teamsCount": NewComposer.Copy.teamsCount,
            "more": NewComposer.Copy.more, "expand": NewComposer.Copy.expand,
            "collapse": NewComposer.Copy.collapse, "close": NewComposer.Copy.close,
            "discard": NewComposer.Copy.discard, "draftSaved": NewComposer.Copy.draftSaved,
            "reopen": NewComposer.Copy.reopen, "titlePlaceholder": NewComposer.Copy.titlePlaceholder,
            "descriptionPlaceholder": NewComposer.Copy.descriptionPlaceholder,
            "agentPlaceholder": NewComposer.Copy.agentPlaceholder,
            "devicePlaceholder": NewComposer.Copy.devicePlaceholder,
            "unavailable": NewComposer.Copy.unavailable,
            "agentUnavailable": NewComposer.Copy.agentUnavailable,
            "deviceUnavailable": NewComposer.Copy.deviceUnavailable,
            "deviceOffline": NewComposer.Copy.deviceOffline,
            "deviceNoAgent": NewComposer.Copy.deviceNoAgent,
        ]
        XCTAssertEqual(copy, mine)
        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds, [
            "root": NewComposer.TestIds.root, "tabs": NewComposer.TestIds.tabs,
            "agentPlace": NewComposer.TestIds.agentPlace, "devicePlace": NewComposer.TestIds.devicePlace,
            "more": NewComposer.TestIds.more, "teamFilter": NewComposer.TestIds.teamFilter,
            "expand": NewComposer.TestIds.expand, "close": NewComposer.TestIds.close,
            "title": NewComposer.TestIds.title, "field": NewComposer.TestIds.field,
            "bottomRow": NewComposer.TestIds.bottomRow, "plus": NewComposer.TestIds.plus,
            "action": NewComposer.TestIds.action,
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
            let got = NewComposer.composerTabs(
                agents: agents, me: input["me"] as? String, devices: devices,
                picked: input["picked"] as? String, pickedName: input["pickedName"] as? String,
                agentsLoaded: input["agentsLoaded"] as? Bool ?? true, devicesLoaded: input["devicesLoaded"] as? Bool ?? true
            )
            let expected = try XCTUnwrap(entry["expected"] as? [String: Any], name)
            XCTAssertEqual(Set(expected.keys), ["tabs", "selected", "state", "notice"], name)
            XCTAssertEqual(got.tabs.map(tabJSON), try tabsJSON(expected["tabs"]), name)
            XCTAssertEqual(got.selected, expected["selected"] as? String, name)
            XCTAssertEqual(got.state.rawValue, expected["state"] as? String, name)
            XCTAssertEqual(got.notice, expected["notice"] as? String, name)
        }
    }

    // #EXP-2974: the top row over the tabs, the whole expected row.
    func testRow() throws {
        for entry in try cases("rowCases") {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let tabs = try XCTUnwrap(input["tabs"] as? [[String: Any]], name).map { tab in
                NewComposer.Tab(
                    value: tab["value"] as? String ?? "",
                    kind: try XCTUnwrap(NewComposer.TabKind(rawValue: tab["kind"] as? String ?? ""), name),
                    label: tab["label"] as? String ?? "",
                    separatorBefore: tab["separatorBefore"] as? Bool ?? false
                )
            }
            let got = NewComposer.composerRow(
                tabs: tabs,
                selected: try XCTUnwrap(input["selected"] as? String, name),
                state: try (input["state"] as? String).map { try XCTUnwrap(NewComposer.TargetState(rawValue: $0), name) } ?? .ready,
                formFactor: try XCTUnwrap(NewComposer.FormFactor(rawValue: input["formFactor"] as? String ?? ""), name),
                fits: try XCTUnwrap(input["fits"] as? Bool, name)
            )
            let json: [String: Any] = [
                "grouped": got.grouped,
                "places": got.places.map { place in
                    [
                        "value": place.value ?? NSNull(), "kind": place.kind.rawValue, "label": place.label,
                        "separatorBefore": place.separatorBefore, "selected": place.selected, "menu": place.menu ?? NSNull(),
                    ] as [String: Any]
                },
            ]
            let expected = try XCTUnwrap(entry["expected"] as? [String: Any], name)
            XCTAssertTrue(NSDictionary(dictionary: json).isEqual(to: expected), "\(name): \(json)")
        }
    }

    // #EXP-2974 (`$comment` WIDTHS).
    func testPickerWidths() {
        XCTAssertEqual(NewComposer.pickerWidths(natural: [90, 80], room: 200), [90, 80])
        XCTAssertEqual(NewComposer.pickerWidths(natural: [90, 300], room: 200), [90, 110])
        XCTAssertEqual(NewComposer.pickerWidths(natural: [300, 60], room: 200), [140, 60])
        XCTAssertEqual(NewComposer.pickerWidths(natural: [300, 260], room: 200), [100, 100])
        XCTAssertEqual(NewComposer.pickerWidths(natural: [300], room: 200), [200])
        XCTAssertEqual(NewComposer.pickerWidths(natural: [], room: 200), [])
    }

    // #EXP-2974: the pick's rules only the fixture's `$comment` states.

    private static let builder = Agent(agentId: "b", agentName: "Builder", agentRole: nil, agentOwnerId: "u2", agentSortOrder: 1)
    private static let release = Agent(agentId: "r", agentName: "Release", agentRole: nil, agentOwnerId: "u2", agentSortOrder: 2)
    private static let assistant = Agent(agentId: "a", agentName: "Assistant", agentRole: "assistant", agentOwnerId: "u1", agentSortOrder: 0)

    /// One pass of the client: what shows, then `follow`.
    private func pass(
        _ pick: inout NewComposer.Pick, agents: [Agent], devices: [NewComposer.Device]? = [], seeked: String? = nil,
        agentsLoaded: Bool = true, content: Bool = false
    ) -> NewComposer.Tabs {
        func tabs() -> NewComposer.Tabs {
            pick.tabs(
                agents: agents, me: "u1", devices: devices ?? [], seekedDevice: seeked,
                agentsLoaded: agentsLoaded, devicesLoaded: devices != nil
            )
        }
        pick.follow(tabs(), agentsLoaded: agentsLoaded, hasContent: content)
        return tabs()
    }

    func testTheShownDefaultBecomesThePickOnceThereIsContent() {
        var pick = NewComposer.Pick()
        XCTAssertEqual(pass(&pick, agents: [Self.builder, Self.release]).selected, "agent:b")
        XCTAssertNil(pick.value)
        // Nothing written: the default may still move.
        XCTAssertEqual(pass(&pick, agents: [Self.release]).selected, "agent:r")
        // Never before the lists are in.
        _ = pass(&pick, agents: [], agentsLoaded: false, content: true)
        XCTAssertNil(pick.value)
        XCTAssertEqual(pass(&pick, agents: [Self.release], content: true).selected, "agent:r")
        XCTAssertEqual(pick, NewComposer.Pick("agent:r", name: "Release"))
        XCTAssertEqual(pass(&pick, agents: [Self.assistant, Self.builder, Self.release], content: true).selected, "agent:r")
        // Gone: it stays, by its name, and is held.
        let gone = pass(&pick, agents: [Self.assistant], content: true)
        XCTAssertEqual(gone.selected, "agent:r")
        XCTAssertEqual(gone.state, .missing)
        XCTAssertEqual(gone.notice, "Release is not available.")
    }

    func testAPlayButtonsDeviceBecomesThePickOnceItResolves() {
        let mint = NewComposer.Device(id: "m", name: "mint", online: true, coding: true)
        let book = NewComposer.Device(id: "b", name: "MacBook", online: true, coding: true)
        var pick = NewComposer.Pick(seeking: true)
        // The device list is on its way: Send is held, content changes nothing.
        XCTAssertEqual(pass(&pick, agents: [Self.assistant], devices: nil, content: true).state, .loading)
        XCTAssertNil(pick.value)
        XCTAssertEqual(pass(&pick, agents: [Self.assistant], devices: [mint, book], seeked: "m", content: true).selected, "device:m")
        XCTAssertEqual(pick, NewComposer.Pick("device:m", name: "mint"))
        // It goes offline: another device never takes its place.
        let off = NewComposer.Device(id: "m", name: "mint", online: false, coding: true)
        let gone = pass(&pick, agents: [Self.assistant], devices: [off, book], seeked: "b", content: true)
        XCTAssertEqual(gone.selected, "device:m")
        XCTAssertEqual(gone.notice, "mint is offline.")
        XCTAssertEqual(pass(&pick, agents: [Self.assistant], devices: [mint, book], content: true).state, .ready)
        // No device at all: the default, for good, once the agents are in.
        var none = NewComposer.Pick(seeking: true)
        XCTAssertEqual(pass(&none, agents: [], devices: [], agentsLoaded: false, content: true).state, .loading)
        XCTAssertNil(none.value)
        XCTAssertEqual(pass(&none, agents: [Self.assistant], devices: []).selected, "agent:a")
        XCTAssertEqual(pass(&none, agents: [Self.assistant], devices: [mint], seeked: "m").selected, "agent:a")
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
