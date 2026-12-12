import Foundation
import XCTest
@testable import ExpCore

// #EXP-2254: the ScopePicker model, locked ×4 (TS `scope-picker.test.ts`,
// Android `ScopePickerTest`, desktop `tests/scope_picker.rs`) against
// `scope-picker.json`; a case's input is merged over `world`.
final class ScopePickerTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/scope-picker.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any])
    }

    private func cases(_ json: [String: Any], _ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(json[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    private func merged(_ json: [String: Any], _ testCase: [String: Any]) throws -> [String: Any] {
        var out = try XCTUnwrap(json["world"] as? [String: Any])
        for (key, value) in try XCTUnwrap(testCase["input"] as? [String: Any]) { out[key] = value }
        return out
    }

    private func str(_ dict: [String: Any]?, _ key: String) -> String? { dict?[key] as? String }

    private func world(_ input: [String: Any]) throws -> ScopePicker.World {
        let teams = try XCTUnwrap(input["teams"] as? [[String: Any]]).map {
            ScopePicker.Team(id: $0["id"] as! String, name: $0["name"] as! String, lastActivityAt: $0["lastActivityAt"] as? String)
        }
        let boards = try XCTUnwrap(input["boards"] as? [[String: Any]]).map {
            ScopePicker.Board(
                id: $0["id"] as! String, teamId: $0["teamId"] as! String, name: $0["name"] as! String,
                prefix: $0["prefix"] as! String, sortOrder: ($0["sortOrder"] as! NSNumber).doubleValue,
                icon: $0["icon"] as? String, repositoryId: $0["repositoryId"] as? String, color: $0["color"] as? String
            )
        }
        let repositories = ((input["repositories"] as? [[String: Any]]) ?? []).map {
            ScopePicker.Repository(id: $0["id"] as! String, teamId: $0["teamId"] as! String, fullName: $0["fullName"] as! String)
        }
        let issues = ((input["issues"] as? [[String: Any]]) ?? []).map {
            ScopePicker.Issue(identifier: $0["identifier"] as! String, boardId: $0["boardId"] as! String)
        }
        return ScopePicker.World(teams: teams, boards: boards, repositories: repositories, issues: issues)
    }

    private func mode(_ input: [String: Any]) -> ScopePicker.Mode {
        (input["mode"] as? String) == "teamBoard" ? .teamBoard : .team
    }

    private func multi(_ input: [String: Any]) -> Bool { (input["multi"] as? Bool) ?? false }

    private func entries(_ value: Any?) -> [ScopePicker.Entry] {
        ((value as? [[String: Any]]) ?? []).map { ScopePicker.Entry(teamId: $0["teamId"] as! String, boardId: $0["boardId"] as? String) }
    }

    private func any(_ value: String?) -> Any { value.map { $0 as Any } ?? NSNull() }
    private func any(_ value: [String]?) -> Any { value.map { $0 as Any } ?? NSNull() }

    private func dict(_ value: ScopePicker.Default) -> NSDictionary {
        ["teamId": any(value.teamId), "boardId": any(value.boardId), "teamIds": any(value.teamIds), "reason": any(value.reason)]
    }

    private func dict(_ option: ScopePicker.Option) -> NSDictionary {
        [
            "id": option.id, "team": option.team, "board": any(option.board), "label": option.label,
            "prefix": any(option.prefix), "icon": any(option.icon), "hint": any(option.hint),
        ]
    }

    private func dict(_ entry: ScopePicker.Entry) -> NSDictionary {
        ["teamId": entry.teamId, "boardId": any(entry.boardId)]
    }

    func testConstantsMatchTheFixture() throws {
        let json = try fixture()
        let copy = try XCTUnwrap(json["copy"] as? [String: String])
        XCTAssertEqual(copy["suggested"], ScopePicker.Copy.suggested)
        XCTAssertEqual(copy["teams"], ScopePicker.Copy.teams)
        XCTAssertEqual(copy["all"], ScopePicker.Copy.all)
        XCTAssertEqual(copy["more"], ScopePicker.Copy.more)
        XCTAssertEqual(copy["pair"], ScopePicker.Copy.pair)
        XCTAssertEqual(copy["chooseTeam"], ScopePicker.Copy.chooseTeam)
        XCTAssertEqual(copy["chooseBoard"], ScopePicker.Copy.chooseBoard)
        XCTAssertEqual(json["recentMax"] as? Int, ScopePicker.recentMax)
        let storage = try XCTUnwrap(json["storage"] as? [String: Any])
        XCTAssertEqual(storage["key"] as? String, ScopePicker.storageKey)
        let legacy = try XCTUnwrap(storage["legacy"] as? [String: Any])
        XCTAssertTrue(legacy["ios"] is NSNull, "#EXP-2709: iOS seeds its recents from no legacy key")
        XCTAssertEqual(ScopePicker.recentKey(account: "acc1", surface: "share"), "scope-recent:v1:acc1:share")
        let hints = try XCTUnwrap(json["reasonHints"] as? [String: Any])
        XCTAssertEqual(Set(hints.keys), Set(ScopePicker.reasonHints.keys))
        for (reason, hint) in ScopePicker.reasonHints {
            XCTAssertEqual(hints[reason] as? String, hint, reason)
        }
        let testIds = try XCTUnwrap(json["testIds"] as? [String: String])
        XCTAssertEqual(testIds["pill"], ScopePicker.TestIds.pill)
        XCTAssertEqual(testIds["option"], ScopePicker.TestIds.option("{id}"))
        XCTAssertEqual(testIds["section"], ScopePicker.TestIds.section("{id}"))
    }

    func testReplaysEveryResolveCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "resolveCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try merged(json, testCase)
            let context = input["context"] as? [String: Any]
            let cues = input["cues"] as? [String: Any]
            let got = ScopePicker.resolveDefault(
                world: try world(input),
                mode: mode(input),
                multi: multi(input),
                context: ScopePicker.Context(
                    boardId: str(context, "boardId"), teamId: str(context, "teamId"), teamIds: context?["teamIds"] as? [String]
                ),
                cues: ScopePicker.Cues(
                    issueRefs: (cues?["issueRefs"] as? [String]) ?? [], repositoryId: str(cues, "repositoryId"), url: str(cues, "url")
                ),
                recents: entries(input["recents"])
            )
            XCTAssertEqual(dict(got), try XCTUnwrap(testCase["expected"] as? NSDictionary), name)
        }
    }

    func testReplaysEveryOptionCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "optionCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try merged(json, testCase)
            let resolved = (input["resolved"] as? [String: Any]).map {
                ScopePicker.Default(
                    teamId: $0["teamId"] as? String, boardId: $0["boardId"] as? String,
                    teamIds: $0["teamIds"] as? [String], reason: $0["reason"] as? String
                )
            }
            let got = ScopePicker.options(
                world: try world(input),
                mode: mode(input),
                multi: multi(input),
                recents: entries(input["recents"]),
                resolved: resolved,
                query: (input["query"] as? String) ?? ""
            )
            let gotArray: NSArray = got.map { section -> NSDictionary in
                ["id": section.id, "title": section.title, "options": section.options.map { dict($0) } as NSArray]
            } as NSArray
            XCTAssertEqual(gotArray, try XCTUnwrap(testCase["expected"] as? NSArray), name)
        }
    }

    func testReplaysEveryPillCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "pillCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try merged(json, testCase)
            let value = try XCTUnwrap(input["value"] as? [String: Any])
            let got = ScopePicker.pillLabel(
                world: try world(input),
                mode: mode(input),
                value: ScopePicker.Value(teamId: str(value, "teamId"), boardId: str(value, "boardId"), teamIds: value["teamIds"] as? [String]),
                multi: multi(input)
            )
            XCTAssertEqual(got, testCase["expected"] as? String, name)
        }
    }

    // #EXP-2668: New issue's board chip label (`chip.cases`).
    func testReplaysEveryChipCase() throws {
        let json = try fixture()
        let chip = try XCTUnwrap(json["chip"] as? [String: Any])
        XCTAssertEqual(chip["testId"] as? String, ScopePicker.chipTestId)
        for testCase in try cases(chip, "cases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try merged(json, testCase)
            let value = try XCTUnwrap(input["value"] as? [String: Any])
            let got = ScopePicker.chipLabel(
                world: try world(input),
                value: ScopePicker.Value(teamId: str(value, "teamId"), boardId: str(value, "boardId"), teamIds: value["teamIds"] as? [String])
            )
            XCTAssertEqual(got, testCase["expected"] as? String, name)
        }
    }

    func testReplaysEveryRecordCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "recordCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let entry = try XCTUnwrap(input["entry"] as? [String: Any])
            let got = ScopePicker.recordUse(
                entries(input["recents"]),
                ScopePicker.Entry(teamId: entry["teamId"] as! String, boardId: entry["boardId"] as? String)
            )
            XCTAssertEqual(got.map { dict($0) } as NSArray, try XCTUnwrap(testCase["expected"] as? NSArray), name)
        }
    }
    private func scopeDefault(_ value: Any?) throws -> ScopePicker.Default {
        let d = try XCTUnwrap(value as? [String: Any])
        return ScopePicker.Default(
            teamId: d["teamId"] as? String, boardId: d["boardId"] as? String,
            teamIds: d["teamIds"] as? [String], reason: d["reason"] as? String
        )
    }

    func testFlashMatchesTheFixture() throws {
        let flash = try XCTUnwrap(try fixture()["flash"] as? [String: Any])
        XCTAssertEqual(flash["durationMs"] as? Int, ScopePicker.flashMs)
    }

    func testReplaysEveryTextCueCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "textCueCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let got = ScopePicker.textCues(try XCTUnwrap(testCase["input"] as? String))
            let expected = try XCTUnwrap(testCase["expected"] as? [String: Any])
            XCTAssertEqual(got.issueRefs, expected["issueRefs"] as? [String], name)
            XCTAssertEqual(got.url, expected["url"] as? String, name)
        }
    }

    func testReplaysEveryRepositoryCueCase() throws {
        let json = try fixture()
        let repositories = try world(try XCTUnwrap(json["world"] as? [String: Any])).repositories
        for testCase in try cases(json, "repositoryCueCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = ScopePicker.repositoryCue(
                picked: input["picked"] as? String,
                deviceRepositories: (input["deviceRepositories"] as? [String]) ?? [],
                repositories: repositories
            )
            XCTAssertEqual(got, testCase["expected"] as? String, name)
        }
    }

    func testReplaysEveryFollowCase() throws {
        let json = try fixture()
        for testCase in try cases(json, "followCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let expected = try XCTUnwrap(testCase["expected"] as? [String: Any])
            let got = ScopePicker.follow(
                opened: try scopeDefault(input["opened"]), held: try scopeDefault(input["held"]),
                fresh: try scopeDefault(input["fresh"]), picked: (input["picked"] as? Bool) ?? false
            )
            XCTAssertEqual(dict(got.scope), try XCTUnwrap(expected["scope"] as? NSDictionary), name)
            XCTAssertEqual(got.flash, expected["flash"] as? Bool, name)
        }
    }

    // #EXP-2321: the multi arm (`multiPick`); a case's input is merged over `world`.

    private func multiPick() throws -> (json: [String: Any], multi: [String: Any]) {
        let json = try fixture()
        return (json, try XCTUnwrap(json["multiPick"] as? [String: Any]))
    }

    private func teamIds(_ value: Any?) -> [String]? { value as? [String] }

    func testMultiConstantsMatchTheFixture() throws {
        let multi = try multiPick().multi
        let copy = try XCTUnwrap(multi["copy"] as? [String: String])
        XCTAssertEqual(copy, ["all": ScopePicker.MultiCopy.all, "only": ScopePicker.MultiCopy.only, "done": ScopePicker.MultiCopy.done])
        let testIds = try XCTUnwrap(multi["testIds"] as? [String: String])
        XCTAssertEqual(
            testIds,
            ["all": ScopePicker.MultiTestIds.all, "only": ScopePicker.MultiTestIds.only, "done": ScopePicker.MultiTestIds.done]
        )
    }

    func testReplaysEveryMultiToggleCase() throws {
        let (json, multi) = try multiPick()
        for testCase in try cases(multi, "toggleCases") {
            let input = try merged(json, testCase)
            let got = ScopePicker.multiToggle(
                teams: try world(input).teams,
                teamIds: teamIds(input["teamIds"]),
                toggle: try XCTUnwrap(str(input, "toggle")),
                locked: str(input, "locked")
            )
            XCTAssertEqual(got, teamIds(testCase["expected"]), testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryMultiShortcutCase() throws {
        let (json, multi) = try multiPick()
        for testCase in try cases(multi, "shortcutCases") {
            let input = try merged(json, testCase)
            let got = ScopePicker.multiShortcuts(
                teams: try world(input).teams, teamIds: teamIds(input["teamIds"]), current: str(input, "current")
            ).map {
                NSDictionary(dictionary: [
                    "id": $0.id, "label": $0.label, "enabled": $0.enabled, "active": $0.active, "teamIds": any($0.teamIds),
                ])
            }
            let expected = try XCTUnwrap(testCase["expected"] as? [[String: Any]]).map { NSDictionary(dictionary: $0) }
            XCTAssertEqual(got, expected, testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryMultiKeyCase() throws {
        let multi = try multiPick().multi
        for testCase in try cases(multi, "keyCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = ScopePicker.multiKey(key: try XCTUnwrap(str(input, "key")), query: try XCTUnwrap(str(input, "query")))
            XCTAssertEqual(got?.rawValue, testCase["expected"] as? String, testCase["name"] as? String ?? "")
        }
    }

    func testReplaysEveryMultiNamesCase() throws {
        let (json, multi) = try multiPick()
        for testCase in try cases(multi, "namesCases") {
            let input = try merged(json, testCase)
            let got = ScopePicker.multiNames(teams: try world(input).teams, teamIds: teamIds(input["teamIds"]))
            XCTAssertEqual(got, try XCTUnwrap(testCase["expected"] as? [String]), testCase["name"] as? String ?? "")
        }
    }

    // #EXP-2625: the popup as THE genUI Select (`select`); a case's input is merged over `world`.

    private func scopeValue(_ value: Any?) -> ScopePicker.Value {
        let dict = value as? [String: Any]
        return ScopePicker.Value(teamId: str(dict, "teamId"), boardId: str(dict, "boardId"), teamIds: teamIds(dict?["teamIds"]))
    }

    func testSelectCopyMatchesTheFixture() throws {
        let select = try XCTUnwrap(try fixture()["select"] as? [String: Any])
        XCTAssertEqual(
            try XCTUnwrap(select["copy"] as? [String: String]),
            [
                "onlyTeam": ScopePicker.SelectCopy.onlyTeam, "onlyThis": ScopePicker.SelectCopy.onlyThis,
                "count": ScopePicker.SelectCopy.count, "board": ScopePicker.SelectCopy.board,
                "moveTitle": ScopePicker.SelectCopy.moveTitle, "createTitle": ScopePicker.SelectCopy.createTitle,
            ]
        )
    }

    func testReplaysEverySelectNodeCase() throws {
        let json = try fixture()
        let select = try XCTUnwrap(json["select"] as? [String: Any])
        for testCase in try cases(select, "nodeCases") {
            let name = testCase["name"] as? String ?? ""
            let input = try merged(json, testCase)
            let got = ScopePicker.selectProps(
                world: try world(input), mode: mode(input), multi: multi(input), value: scopeValue(input["value"]),
                current: str(input, "current"), images: (input["images"] as? [String: String]) ?? [:],
                reason: str(input, "reason"), title: str(input, "title")
            )
            if let expected = testCase["expected"] {
                XCTAssertEqual(got, CardJSON(any: expected), name)
            } else {
                XCTAssertEqual(got.objectValue?["value"], .string(try XCTUnwrap(testCase["expected_value"] as? String)), name)
            }
        }
    }

    func testReplaysEverySelectChangeCase() throws {
        let json = try fixture()
        let select = try XCTUnwrap(json["select"] as? [String: Any])
        for testCase in try cases(select, "changeCases") {
            let input = try merged(json, testCase)
            let got = ScopePicker.selectChange(
                world: try world(input), mode: mode(input), multi: multi(input),
                value: try XCTUnwrap(str(input, "value")), locked: str(input, "locked")
            )
            XCTAssertEqual(got, scopeValue(testCase["expected"]), testCase["name"] as? String ?? "")
        }
    }
}
