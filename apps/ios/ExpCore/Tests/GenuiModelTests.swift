import Foundation
import XCTest
@testable import ExpCore

// #EXP-2524: the genUI model block of a device, replayed against
// packages/domain-contract/fixtures/genui-model.json `cases`, `clampCases`
// and `signedInCases` (TS `genui-model.test.ts`, desktop
// `domain::genui_model`, Android `GenuiModelTest`); the Swift copy is locked
// to the fixture's.

final class GenuiModelTests: XCTestCase {
    private func any(_ value: String?) -> Any { value ?? NSNull() }

    private func choices(_ options: [GenuiModel.Choice]) -> [[String: Any]] {
        options.map { ["value": $0.value, "label": $0.label, "disabled": $0.disabled, "description": any($0.description)] }
    }

    private func json(_ view: GenuiModel.View) -> Any {
        let notice: Any = view.notice.map { ["type": $0.type, "title": $0.title, "message": $0.message] } ?? NSNull()
        let fallback: Any = view.fallback.map { f -> Any in
            [
                "title": f.title, "subtitle": f.subtitle, "value": f.value, "disabled": f.disabled,
                "options": choices(f.options),
            ]
        } ?? NSNull()
        return [
            "title": view.title, "icon": view.icon, "notice": notice,
            "model": [
                "label": view.model.label, "value": view.model.value, "disabled": view.model.disabled,
                "options": choices(view.model.options),
            ] as [String: Any],
            "fallback": fallback,
        ] as [String: Any]
    }

    /// Both sides through JSONSerialization, so numbers and nulls compare alike.
    private func canonical(_ value: Any) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: ["v": value], options: [.sortedKeys])
        return String(decoding: data, as: UTF8.self)
    }

    private func settings(_ raw: Any?) -> GenuiModel.Settings {
        let raw = raw as? [String: Any] ?? [:]
        return GenuiModel.Settings(genuiModel: raw["genuiModel"] as? String, genuiFallback: raw["genuiFallback"] as? String)
    }

    func testCasesReplay() throws {
        let fixture = try ciFixture("genui-model.json")
        let cases = try XCTUnwrap(fixture["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = testCase["name"] as? String ?? "?"
            let ctxRaw = try XCTUnwrap(testCase["ctx"] as? [String: Any], name)
            var models: DeviceModels.Report?
            if let raw = ctxRaw["models"], !(raw is NSNull) {
                models = try JSONDecoder().decode(DeviceModels.Report.self, from: JSONSerialization.data(withJSONObject: raw))
            }
            let peers = try fixturePeers(ctxRaw)
            let ctx = GenuiModel.Context(
                settings: settings(ctxRaw["settings"]),
                models: models,
                claudeSignedIn: ctxRaw["claudeSignedIn"] as? Bool ?? false,
                local: ctxRaw["local"] as? Bool ?? false,
                owner: ctxRaw["owner"] as? Bool ?? false,
                online: ctxRaw["online"] as? Bool ?? false,
                capable: ctxRaw["capable"] as? Bool ?? false,
                device: ctxRaw["device"] as? String ?? "",
                peers: peers
            )
            let got = try canonical(json(GenuiModel.view(ctx)))
            let want = try canonical(testCase["expect"] ?? NSNull())
            XCTAssertEqual(got, want, name)
        }
    }

    func testClampCasesReplay() throws {
        let fixture = try ciFixture("genui-model.json")
        let cases = try XCTUnwrap(fixture["clampCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = testCase["name"] as? String ?? "?"
            XCTAssertEqual(GenuiModel.clamp(settings(testCase["input"])), settings(testCase["expect"]), name)
        }
    }

    func testSignedInCasesReplay() throws {
        let fixture = try ciFixture("genui-model.json")
        let cases = try XCTUnwrap(fixture["signedInCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = testCase["name"] as? String ?? "?"
            var accounts: [String: AgentAccount]?
            if let raw = testCase["agentAccounts"], !(raw is NSNull) {
                accounts = try JSONDecoder().decode(
                    [String: AgentAccount].self, from: JSONSerialization.data(withJSONObject: raw)
                )
            }
            XCTAssertEqual(GenuiModel.claudeSignedIn(accounts), testCase["expect"] as? Bool, name)
        }
    }

    func testConstantsMatchFixture() throws {
        let fixture = try ciFixture("genui-model.json")
        XCTAssertEqual(fixture["cap"] as? String, GenuiModel.cap)
        XCTAssertEqual(fixture["icon"] as? String, GenuiModel.icon)
        XCTAssertEqual(fixture["off"] as? String, GenuiModel.off)
        XCTAssertEqual(fixture["localPrefix"] as? String, GenuiModel.localPrefix)
        XCTAssertEqual(fixture["fallbackDefault"] as? String, GenuiModel.fallbackDefault)
        XCTAssertEqual(fixture["localDefault"] as? String, GenuiModel.localDefault)
        XCTAssertEqual(fixture["localIdPattern"] as? String, "^[a-z0-9][a-z0-9._-]{0,63}$")
        let hosted = try XCTUnwrap(fixture["hosted"] as? [[String: String]])
        XCTAssertEqual(hosted, GenuiModel.hosted.map { ["value": $0.value, "label": $0.label] })
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        let C = GenuiModel.Copy.self
        let flat: [String: String] = [
            "title": C.title, "model": C.model, "off": C.off, "local": C.local,
            "fallback": C.fallback, "fallbackSubtitle": C.fallbackSubtitle,
        ]
        for (key, value) in flat { XCTAssertEqual(copy[key] as? String, value, key) }
        XCTAssertEqual(copy["reasons"] as? [String: String], C.reasons)
        let notices = try XCTUnwrap(copy["notices"] as? [String: [String: String]])
        XCTAssertEqual(Set(notices.keys), Set(C.notices.keys))
        for (key, raw) in notices {
            let mine = try XCTUnwrap(C.notices[key])
            XCTAssertEqual(raw, ["type": mine.type, "title": mine.title, "message": mine.message], key)
        }
        let ids = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(ids, [
            "section": GenuiModel.TestIds.section, "model": GenuiModel.TestIds.model,
            "fallback": GenuiModel.TestIds.fallback, "notice": GenuiModel.TestIds.notice,
        ])
    }

    /// The fixture's long and odd local ids against the hand-rolled pattern.
    func testLocalIdPattern() {
        XCTAssertEqual(GenuiModel.clamp(.init(genuiModel: "local:" + String(repeating: "a", count: 64))).genuiModel?.count, 70)
        XCTAssertNil(GenuiModel.clamp(.init(genuiModel: "local:" + String(repeating: "a", count: 65))).genuiModel)
        XCTAssertNil(GenuiModel.clamp(.init(genuiModel: "local:.ui")).genuiModel)
        XCTAssertNil(GenuiModel.clamp(.init(genuiModel: "local:ui\n")).genuiModel)
    }
}
