import Foundation
import XCTest
@testable import ExpCore

// #EXP-1732 THE session screen, locked ×4 against
// `packages/domain-contract/fixtures/session-screen.json`: every case, the
// WHOLE expected value. Read through `#filePath`: the unit-test bundle
// carries no repo resources.
final class SessionScreenTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/session-screen.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let cases = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(cases.isEmpty, key)
        return cases
    }

    private func string(_ raw: Any?) -> String? { raw as? String }

    private func json(_ screen: SessionScreen.Screen) -> NSDictionary {
        [
            "tabs": screen.tabs.map { entry -> [String: Any] in
                [
                    "id": entry.id.rawValue, "label": entry.label, "count": entry.count.map { $0 as Any } ?? NSNull(),
                    "disabled": entry.disabled,
                ]
            },
            "active": screen.active.rawValue,
            "settings": screen.settings,
            "details": screen.details,
            "open": screen.open.map { $0.rawValue as Any } ?? NSNull(),
            "layout": screen.layout.rawValue,
        ] as NSDictionary
    }

    func testConstantsMatchTheFixture() throws {
        let f = try fixture()
        let copy = try XCTUnwrap(f["copy"] as? [String: Any])
        XCTAssertEqual(copy["tabs"] as? [String: String], SessionScreen.Copy.tabs)
        XCTAssertEqual(copy["settings"] as? String, SessionScreen.Copy.settings)
        XCTAssertEqual(copy["back"] as? String, SessionScreen.Copy.back)
        let menu = try XCTUnwrap(copy["menu"] as? [String: Any])
        XCTAssertEqual(menu["linkIssue"] as? String, SessionScreen.Copy.Menu.linkIssue)
        XCTAssertEqual(menu["publish"] as? String, SessionScreen.Copy.Menu.publish)
        XCTAssertEqual(menu["compact"] as? String, SessionScreen.Copy.Menu.compact)
        XCTAssertEqual(menu["newConversation"] as? String, SessionScreen.Copy.Menu.newConversation)
        XCTAssertEqual(menu["details"] as? String, SessionScreen.Copy.Menu.details)
        let details = SessionScreen.Copy.Details.self
        XCTAssertEqual(copy["details"] as? [String: String], [
            "title": details.title, "section": details.section, "device": details.device, "model": details.model,
            "account": details.account, "branch": details.branch, "pullRequest": details.pullRequest,
            "issues": details.issues, "noDevice": details.noDevice,
        ])
        XCTAssertEqual(menu["settings"] as? [String: String], SessionScreen.Copy.Menu.settings)
        XCTAssertEqual(menu["export"] as? String, SessionScreen.Copy.Menu.export)
        XCTAssertEqual(menu["delete"] as? [String: String], SessionScreen.Copy.Menu.delete)
        XCTAssertEqual(f["menuIcons"] as? [String: String], SessionScreen.menuIcons)
        XCTAssertEqual(f["menuSends"] as? [String: String], SessionScreen.menuSends)
        XCTAssertEqual(copy["separator"] as? String, SessionScreen.Copy.separator)
        XCTAssertEqual(copy["linkIssue"] as? String, SessionScreen.Copy.linkIssue)
        XCTAssertEqual(copy["status"] as? [String: String], [
            "needsInput": SessionScreen.Copy.Status.needsInput, "working": SessionScreen.Copy.Status.working,
            "queued": SessionScreen.Copy.Status.queued, "done": SessionScreen.Copy.Status.done,
            "idle": SessionScreen.Copy.Status.idle,
        ])
        // #NEW-49: an idle tree whose root waits.
        XCTAssertEqual(copy["waiting"] as? String, SessionScreen.Copy.waiting)
        XCTAssertEqual(f["testIds"] as? [String: String], [
            "tabs": SessionScreen.TestIds.tabs,
            "beside": SessionScreen.TestIds.beside, "pane": SessionScreen.TestIds.pane,
            "issues": SessionScreen.TestIds.issues, "sessions": SessionScreen.TestIds.sessions,
            "menu": SessionScreen.TestIds.menu, "details": SessionScreen.TestIds.details,
        ])
        let kinds = try XCTUnwrap(f["kinds"] as? [String: [String: Any]])
        XCTAssertEqual(Set(kinds.keys), Set(SessionScreen.Kind.allCases.map(\.rawValue)))
        for (name, raw) in kinds {
            let spec = try XCTUnwrap(SessionScreen.Kind(rawValue: name).flatMap { SessionScreen.kinds[$0] }, name)
            XCTAssertEqual(raw["tabs"] as? [String], spec.tabs.map(\.rawValue), name)
            XCTAssertEqual(raw["settings"] as? Bool, spec.settings, name)
            XCTAssertEqual(raw["wideChatTab"] as? Bool, spec.wideChatTab, name)
            XCTAssertEqual(raw["wideDefault"] as? String, spec.wideDefault.rawValue, name)
            XCTAssertEqual(raw["details"] as? Bool, spec.details, name)
            XCTAssertEqual(raw["besideTab"] as? String, spec.besideTab?.rawValue, name)
        }
        XCTAssertEqual(f["counted"] as? [String], SessionScreen.counted.map(\.rawValue))
        XCTAssertEqual(f["legacyTabs"] as? [String: String], SessionScreen.legacyTabs)
        let beside = try XCTUnwrap(f["beside"] as? [String: NSNumber])
        XCTAssertEqual(beside["breakpoint"]?.doubleValue, SessionScreen.Beside.breakpoint)
        XCTAssertEqual(beside["chat"]?.doubleValue, SessionScreen.Beside.chat)
        XCTAssertEqual(beside["pane"]?.doubleValue, SessionScreen.Beside.pane)
        XCTAssertEqual(beside["chatMinWidth"]?.doubleValue, SessionScreen.Beside.chatMinWidth)
    }

    func testReplaysEveryCase() throws {
        for testCase in try cases("cases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let counts = try XCTUnwrap(input["counts"] as? [String: Int], name)
            let screen = SessionScreen.screen(
                kind: try XCTUnwrap(string(input["kind"]), name),
                wide: try XCTUnwrap(input["wide"] as? Bool, name),
                requested: string(input["requested"]),
                open: string(input["open"]),
                counts: SessionScreen.Counts(
                    issues: counts["issues"] ?? 0, sessions: counts["sessions"] ?? 0, results: counts["results"] ?? 0
                ),
                blank: input["blank"] as? Bool ?? false
            )
            let expected = try XCTUnwrap(testCase["expected"] as? NSDictionary, name)
            XCTAssertEqual(json(screen), expected, name)
        }
    }

    func testReplaysEveryMenuCase() throws {
        for testCase in try cases("menuCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let entries = SessionScreen.menu(
                kind: try XCTUnwrap(string(input["kind"]), name),
                phone: try XCTUnwrap(input["phone"] as? Bool, name),
                member: try XCTUnwrap(input["member"] as? Bool, name),
                linkIssue: try XCTUnwrap(input["linkIssue"] as? Bool, name),
                settings: try XCTUnwrap(input["settings"] as? Bool, name),
                publish: try XCTUnwrap(input["publish"] as? Bool, name),
                export: try XCTUnwrap(input["export"] as? Bool, name),
                delete: try XCTUnwrap(input["delete"] as? Bool, name)
            )
            let expected = try XCTUnwrap(testCase["expected"] as? [String], name)
            XCTAssertEqual(entries.map(\.rawValue), expected, name)
        }
    }

    // #EXP-2295: THE session details page's rows, the whole list.
    func testReplaysEveryDetailsCase() throws {
        for testCase in try cases("detailsCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let pull = (input["pullRequest"] as? [String: Any]).map { raw in
                (number: (raw["number"] as? Int) ?? 0, state: string(raw["state"]))
            }
            let rows = SessionScreen.detailsRows(
                device: string(input["device"]), model: string(input["model"]), effort: string(input["effort"]),
                account: string(input["account"]), branch: string(input["branch"]), pullRequest: pull
            )
            let expected = try XCTUnwrap(testCase["expected"] as? [[String: String]], name)
            XCTAssertEqual(
                rows.map { ["id": $0.id.rawValue, "label": $0.label, "value": $0.value] }, expected, name
            )
        }
    }

    func testReplaysEveryKindCase() throws {
        for testCase in try cases("kindCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let kind = SessionScreen.kind(
                agentId: string(input["agentId"]),
                appId: string(input["appId"]),
                assistant: try XCTUnwrap(input["assistant"] as? Bool, name)
            )
            XCTAssertEqual(kind.rawValue, string(testCase["expected"]), name)
        }
    }

    func testReplaysEverySubtitleCase() throws {
        for testCase in try cases("subtitleCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let subtitle = SessionScreen.subtitle(
                status: string(input["status"]), device: string(input["device"]), trigger: string(input["trigger"])
            )
            XCTAssertEqual(subtitle, string(testCase["expected"]), name)
        }
    }

    func testReplaysEveryStatusCase() throws {
        for testCase in try cases("statusCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [[String: Any]], name)
            let sessions = try input.map { raw in
                SessionScreen.StatusInput(
                    id: string(raw["id"]) ?? "",
                    status: try XCTUnwrap(string(raw["status"]), name),
                    busy: try XCTUnwrap(raw["busy"] as? Bool, name),
                    needsInput: try XCTUnwrap(raw["needsInput"] as? Bool, name),
                    blocked: string(raw["blocked"]),
                    resumed: (raw["resumed"] as? Bool) ?? false,
                    device: string(raw["device"]),
                    root: try XCTUnwrap(raw["root"] as? Bool, name)
                )
            }
            let asks = try self.asks(testCase["asks"], name)
            XCTAssertEqual(SessionScreen.status(sessions, asks: asks), string(testCase["expected"]), name)
        }
    }

    // #FEED-257: the needs-input line leads to THE waiting item.
    func testReplaysEveryWaitingCase() throws {
        let all = try cases("waitingCases")
        XCTAssertFalse(all.isEmpty)
        for testCase in all {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["sessions"] as? [[String: Any]], name)
            let sessions = try input.map { raw in
                SessionScreen.StatusInput(
                    id: try XCTUnwrap(string(raw["id"]), name),
                    status: try XCTUnwrap(string(raw["status"]), name),
                    busy: false,
                    needsInput: try XCTUnwrap(raw["needsInput"] as? Bool, name),
                    blocked: string(raw["blocked"]),
                    resumed: (raw["resumed"] as? Bool) ?? false,
                    device: string(raw["device"]),
                    root: try XCTUnwrap(raw["root"] as? Bool, name)
                )
            }
            let expected = try (testCase["expected"] as? [String: Any]).map { raw in
                SessionScreen.Waiting(
                    open: try XCTUnwrap(SessionScreen.Waiting.Open(rawValue: try XCTUnwrap(string(raw["open"]), name)), name),
                    id: try XCTUnwrap(string(raw["id"]), name)
                )
            }
            XCTAssertEqual(SessionScreen.waiting(sessions, asks: try asks(testCase["asks"], name)), expected, name)
        }
    }

    // #FEED-263: `wallStatusCases`.
    func testReplaysEveryWallStatusCase() throws {
        let all = try cases("wallStatusCases")
        XCTAssertFalse(all.isEmpty)
        for testCase in all {
            let name = string(testCase["name"]) ?? ""
            let sessions = try XCTUnwrap(testCase["sessions"] as? [[String: Any]], name).map { raw in
                SessionScreen.StatusInput(
                    id: try XCTUnwrap(string(raw["id"]), name),
                    status: try XCTUnwrap(string(raw["status"]), name),
                    busy: false,
                    needsInput: try XCTUnwrap(raw["needsInput"] as? Bool, name),
                    blocked: string(raw["blocked"]),
                    resumed: (raw["resumed"] as? Bool) ?? false,
                    device: string(raw["device"]),
                    root: try XCTUnwrap(raw["root"] as? Bool, name)
                )
            }
            let expected = try (testCase["expected"] as? [String: Any]).map { raw in
                SessionScreen.Wall(
                    id: try XCTUnwrap(string(raw["id"]), name),
                    kind: try XCTUnwrap(string(raw["kind"]), name),
                    text: try XCTUnwrap(string(raw["text"]), name)
                )
            }
            XCTAssertEqual(SessionScreen.wall(sessions), expected, name)
        }
    }

    private func asks(_ value: Any?, _ name: String) throws -> [SessionScreen.Ask] {
        try ((value as? [[String: Any]]) ?? []).map { raw in
            SessionScreen.Ask(
                id: try XCTUnwrap(string(raw["id"]), name),
                sessionId: try XCTUnwrap(string(raw["sessionId"]), name),
                kind: try XCTUnwrap(SessionScreen.Ask.Kind(rawValue: try XCTUnwrap(string(raw["kind"]), name)), name)
            )
        }
    }

    /// #NEW-49: `waitingStatusCases` — the tree's word with the root's
    /// `sessionWaiting` (an idle tree reads "waiting on …").
    func testReplaysEveryWaitingStatusCase() throws {
        for testCase in try cases("waitingStatusCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let sessions = try XCTUnwrap(input["sessions"] as? [[String: Any]], name).map { raw in
                SessionScreen.StatusInput(
                    status: try XCTUnwrap(string(raw["status"]), name),
                    busy: try XCTUnwrap(raw["busy"] as? Bool, name),
                    needsInput: try XCTUnwrap(raw["needsInput"] as? Bool, name),
                    blocked: string(raw["blocked"]),
                    resumed: (raw["resumed"] as? Bool) ?? false,
                    device: string(raw["device"]),
                    root: try XCTUnwrap(raw["root"] as? Bool, name)
                )
            }
            XCTAssertEqual(
                SessionScreen.status(sessions, waitingOn: string(input["waiting"])), string(testCase["expected"]), name
            )
        }
    }
}
