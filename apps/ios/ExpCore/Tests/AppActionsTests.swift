import Foundation
import XCTest
@testable import ExpCore

// VAPP-120: typed host actions, replayed ×4 against
// packages/domain-contract/fixtures/app-actions.json (TS `app-actions.test.ts`,
// desktop `domain::app_actions`, Android `AppActionsTest`): `parseCases`,
// `grantCases`, `grantableCases`, `declaredCases`, `consentCases`, VAPP-158
// `ownerOnlyCases`, FEED-301 `failureCases`, #VAPP-342 `sealedWrites`, plus the list, the owner-only list, the tool map
// and the copy.
final class AppActionsTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/app-actions.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    func testListToolsAndCopyMatchTheFixture() throws {
        let fixture = try fixture()
        XCTAssertEqual(fixture["prefix"] as? String, AppActions.prefix)
        XCTAssertEqual(fixture["functions"] as? [String], AppActions.all)
        let tools = try XCTUnwrap(fixture["tools"] as? [String: [String: Any]])
        XCTAssertEqual(Set(tools.keys), Set(AppActions.all))
        for (name, target) in tools {
            let parsed = try XCTUnwrap(AppActions.parseActionName(name), name)
            XCTAssertEqual(parsed.tool, target["tool"] as? String, name)
            XCTAssertEqual(parsed.op, target["op"] as? String, name)
        }
        let copy = try XCTUnwrap(fixture["copy"] as? [String: String])
        XCTAssertEqual(copy["title"], AppActions.Copy.title)
        XCTAssertEqual(copy["hint"], AppActions.Copy.hint)
        XCTAssertEqual(copy["none"], AppActions.Copy.none)
        XCTAssertEqual(copy["granted"], AppActions.Copy.granted)
        XCTAssertEqual(copy["always"], AppActions.Copy.always)
        XCTAssertEqual(fixture["grantRole"] as? String, AppActions.grantRole)
        XCTAssertEqual(Set(try XCTUnwrap(fixture["destructiveWords"] as? [String])), AppActions.destructiveWords)
        XCTAssertEqual(try XCTUnwrap(fixture["destructiveArgs"] as? [String: [String]]), AppActions.destructiveArgs)
        XCTAssertEqual(Set(try XCTUnwrap(fixture["ownerActions"] as? [String])), AppActions.ownerActions)
        XCTAssertEqual(try XCTUnwrap(fixture["aliases"] as? [String: String]), AppActions.aliases)
        // EXP-1657: an alias is never offered and parses to its new name's target.
        for (old, new) in AppActions.aliases {
            XCTAssertFalse(AppActions.all.contains(old), old)
            XCTAssertTrue(AppActions.all.contains(new), new)
            XCTAssertEqual(AppActions.parseActionName(old), AppActions.parseActionName(new), old)
        }
    }

    func testOwnerOnlyCases() throws {
        for item in try cases("ownerOnlyCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            XCTAssertEqual(AppActions.actionOwnerOnly(name), try XCTUnwrap(item["expected"] as? Bool), name)
        }
        // An owner-only action is never destructive: it asks with the plain card.
        for name in AppActions.ownerActions {
            XCTAssertNotNil(AppActions.parseActionName(name), name)
            XCTAssertFalse(AppActions.callDestructive(name, args: [:]), name)
            XCTAssertFalse(AppActions.actionGrantable(name), name)
        }
    }

    func testParseCases() throws {
        for item in try cases("parseCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            let parsed = AppActions.parseActionName(name)
            if let expected = item["expected"] as? [String: Any] {
                XCTAssertEqual(parsed?.tool, expected["tool"] as? String, name)
                XCTAssertEqual(parsed?.op, expected["op"] as? String, name)
            } else {
                XCTAssertNil(parsed, name)
            }
        }
    }

    func testGrantCases() throws {
        for item in try cases("grantCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            let granted = try XCTUnwrap(item["granted"] as? [String])
            let args = (item["args"] as? [String: Any] ?? [:]).compactMapValues { CardJSON(any: $0) }
            XCTAssertEqual(AppActions.grantAllows(granted, name, args: args), try XCTUnwrap(item["expected"] as? Bool), "\(granted) \(name)")
        }
    }

    func testGrantableCases() throws {
        for item in try cases("grantableCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            XCTAssertEqual(AppActions.actionGrantable(name), try XCTUnwrap(item["expected"] as? Bool), name)
        }
    }

    func testCanGrantCases() throws {
        for item in try cases("canGrantCases") {
            let role = try XCTUnwrap(item["role"] as? String)
            XCTAssertEqual(AppActions.canGrantActions(role), try XCTUnwrap(item["expected"] as? Bool), role)
        }
        XCTAssertFalse(AppActions.canGrantActions(nil))
    }

    func testDeclaredCases() throws {
        for item in try cases("declaredCases") {
            let functions = try XCTUnwrap(item["functions"] as? [String])
            XCTAssertEqual(AppActions.declaredActions(functions), try XCTUnwrap(item["expected"] as? [String]), "\(functions)")
        }
    }

    /// The fixture's args in their written key order: `JSONSerialization`
    /// drops the order, so the expected compact JSON's own top-level key
    /// order restores it (every case's args are flat-keyed objects).
    private func ordered(_ args: [String: Any], like expected: String?) -> [(key: String, value: CardJSON)] {
        let keys = args.keys.sorted { a, b in
            let text = expected ?? ""
            let ia = text.range(of: "\"\(a)\":")?.lowerBound ?? text.endIndex
            let ib = text.range(of: "\"\(b)\":")?.lowerBound ?? text.endIndex
            return ia == ib ? a < b : ia < ib
        }
        return keys.map { (key: $0, value: CardJSON(any: args[$0]) ?? .null) }
    }

    func testConsentCases() throws {
        for item in try cases("consentCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            let args = try XCTUnwrap(item["args"] as? [String: Any])
            guard let expected = item["expected"] as? [String: Any] else {
                XCTAssertNil(AppActions.actionConsent(name, args: ordered(args, like: nil)), name)
                continue
            }
            let expectedArgs = expected["args"] as? String
            let consent = try XCTUnwrap(AppActions.actionConsent(name, args: ordered(args, like: expectedArgs)), name)
            XCTAssertEqual(consent.tool, expected["tool"] as? String, name)
            XCTAssertEqual(consent.title, expected["title"] as? String, name)
            XCTAssertEqual(consent.destructive, expected["destructive"] as? Bool, name)
            XCTAssertEqual(consent.args, expectedArgs, name)
            // The unordered (host) form says the same, keys sorted.
            let unordered = try XCTUnwrap(AppActions.actionConsent(name, args: args.compactMapValues { CardJSON(any: $0) }))
            XCTAssertEqual(unordered.title, consent.title, name)
            XCTAssertEqual(unordered.destructive, consent.destructive, name)
            XCTAssertEqual(
                unordered.args.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? NSDictionary },
                expectedArgs.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? NSDictionary },
                name
            )
        }
    }

    // FEED-301: a failed MCP answer is the failed-action toast, never a value.
    func testFailureCases() throws {
        let failure = try XCTUnwrap(try fixture()["failure"] as? [String: Any])
        XCTAssertEqual(failure["runVerb"] as? String, AppActions.FailureCopy.runVerb)
        XCTAssertEqual(failure["fallback"] as? String, AppActions.FailureCopy.fallback)
        for item in try cases("failureCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            let args = try XCTUnwrap(item["args"] as? [String: Any]).compactMapValues { CardJSON(any: $0) }
            let got = AppActions.actionFailure(name, args: args, result: CardJSON(any: item["result"]) ?? .null)
            guard let expected = item["expected"] as? [String: String] else {
                XCTAssertNil(got, name)
                continue
            }
            XCTAssertEqual(got, AppActions.ActionFailure(verb: expected["verb"] ?? "", thing: expected["thing"] ?? "", description: expected["description"] ?? ""), name)
        }
    }

    func testTheNamesOpWinsOverAForgedOpInTheArgs() {
        // Review of #1222: a granted `exponential_issues_get` can never run a delete.
        let get = AppActions.parseActionName("exponential_issues_get")
        XCTAssertEqual(
            AppActions.arguments(["op": "delete", "id": "APP-5"], op: get?.op) { $0 },
            ["op": "get", "id": "APP-5"]
        )
        XCTAssertEqual(AppActions.arguments(["id": "APP-5"], op: get?.op) { $0 }, ["id": "APP-5", "op": "get"])
        let send = AppActions.parseActionName("exponential_sessions_send")
        XCTAssertNil(send?.op)
        XCTAssertEqual(AppActions.arguments(["text": "hi"], op: send?.op) { $0 }, ["text": "hi"])
        XCTAssertEqual(
            AppActions.arguments(["op": CardJSON.string("delete")], op: "get") { CardJSON.string($0) },
            ["op": CardJSON.string("get")]
        )
    }

    func testActionTitle() {
        XCTAssertEqual(AppActions.actionTitle("exponential_issues_update_status"), "Set issue status")
        XCTAssertEqual(AppActions.actionTitle("exponential_sessions_send"), "Send to session")
        XCTAssertEqual(AppActions.actionTitle("harness_toast"), "harness_toast")
    }

    func testConsentPromptKeepsTheGenericActionsWithTheTitle() throws {
        let consent = try XCTUnwrap(AppActions.actionConsent("exponential_issues_delete", args: [(key: "id", value: .string("APP-5"))]))
        let prompt = Prompts.exponentialUiConsent(tool: consent.tool, destructive: consent.destructive, title: consent.title)
        let generic = Prompts.exponentialUiConsent(tool: consent.tool, destructive: true)
        XCTAssertEqual(prompt.title, "Allow this surface to delete issue APP-5?")
        XCTAssertEqual(prompt.actions, generic.actions)
        XCTAssertEqual(prompt.focus, generic.focus)
        XCTAssertEqual(prompt.body, generic.body)
        XCTAssertEqual(Prompts.exponentialUiConsent(tool: "harness_mcp", destructive: false, title: nil), Prompts.exponentialUiConsent(tool: "harness_mcp", destructive: false))
    }

    private func json(_ value: Any?) -> [String: CardJSON] {
        guard case let .object(object)? = CardJSON(any: value) else {
            XCTFail("not an object: \(value ?? "nil")")
            return [:]
        }
        return object
    }

    /// #VAPP-342 `sealedWrites`: the lists, `sealsCases`, `mergeCases`, `answerCases`, `sealedWriteCases`.
    func testSealedWrites() throws {
        let fixture = try XCTUnwrap(try fixture()["sealedWrites"] as? [String: Any])
        XCTAssertEqual(fixture["functions"] as? [String], AppActions.SealedWrites.functions)
        XCTAssertEqual(fixture["unsealed"] as? [String], AppActions.SealedWrites.unsealed)
        XCTAssertEqual(fixture["keys"] as? [String], AppActions.SealedWrites.keys)
        let seals = try XCTUnwrap(fixture["sealsCases"] as? [[String: Any]])
        XCTAssertFalse(seals.isEmpty)
        for c in seals {
            let name = try XCTUnwrap(c["name"] as? String)
            XCTAssertEqual(AppActions.callSeals(name, args: json(c["args"])), c["expected"] as? Bool, "\(name) \(c["args"] ?? "")")
        }
        let merges = try XCTUnwrap(fixture["mergeCases"] as? [[String: Any]])
        XCTAssertFalse(merges.isEmpty)
        for c in merges {
            XCTAssertEqual(
                AppActions.sealedCallArgs(json(c["args"]), sealed: json(c["sealed"])),
                json(c["expected"]),
                c["id"] as? String ?? ""
            )
        }
        let answers = try XCTUnwrap(fixture["answerCases"] as? [[String: Any]])
        XCTAssertFalse(answers.isEmpty)
        for c in answers {
            XCTAssertEqual(
                AppActions.sealedAnswerArg(
                    json(c["answer"]), messageId: try XCTUnwrap(c["messageId"] as? String),
                    sealedCard: try XCTUnwrap(CardJSON(any: c["sealedCard"]))
                ),
                json(c["expected"]),
                c["id"] as? String ?? ""
            )
        }
        let writes = try XCTUnwrap(fixture["sealedWriteCases"] as? [[String: Any]])
        XCTAssertFalse(writes.isEmpty)
        for c in writes {
            let got = AppActions.sealedWrites(calls: c["calls"] as? [String] ?? [], ops: c["ops"] as? [String] ?? [])
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]])
            XCTAssertEqual(got.map(\.name), expected.map { $0["name"] as? String ?? "" }, c["id"] as? String ?? "")
            XCTAssertEqual(got.map(\.sealed), expected.map { $0["sealed"] as? Bool ?? false }, c["id"] as? String ?? "")
        }
    }
}
