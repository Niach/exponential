import Foundation
import XCTest
@testable import ExpCore

// #EXP-2248: the Models block of a device, replayed against
// packages/domain-contract/fixtures/device-models.json `cases` (TS
// `device-models.test.ts`, desktop `ui::device_models`, Android
// `DeviceModelsTest`); the Swift copy is locked to the fixture's.

/// #EXP-2302: a fixture ctx's optional `peers` (device-models.json ctx.peers).
func fixturePeers(_ ctx: [String: Any]) throws -> [DeviceModels.Peer]? {
    guard let raw = ctx["peers"] as? [[String: Any]] else { return nil }
    return try raw.map { peer in
        var models: DeviceModels.Report?
        if let m = peer["models"], !(m is NSNull) {
            models = try JSONDecoder().decode(DeviceModels.Report.self, from: JSONSerialization.data(withJSONObject: m))
        }
        return DeviceModels.Peer(
            deviceId: peer["deviceId"] as? String ?? "",
            device: peer["device"] as? String ?? "",
            online: peer["online"] as? Bool ?? false,
            models: models
        )
    }
}

final class DeviceModelsTests: XCTestCase {
    private func any(_ value: String?) -> Any { value ?? NSNull() }

    private func json(_ view: DeviceModels.View?) -> Any {
        guard let view else { return NSNull() }
        let meter: Any = view.meter.map { meter -> Any in
            [
                "label": meter.label, "value": meter.value, "max": meter.max,
                "segments": meter.segments.map { ["kind": $0.kind, "label": $0.label, "value": $0.value, "tone": $0.tone] },
            ]
        } ?? NSNull()
        let notice: Any = view.notice.map { ["type": $0.type, "title": $0.title, "message": $0.message] } ?? NSNull()
        let groups = view.groups.map { group -> [String: Any] in
            [
                "kind": group.kind, "title": group.title, "icon": group.icon,
                "rows": group.rows.map { row -> [String: Any] in
                    [
                        "id": row.id, "title": row.title, "subtitle": row.subtitle, "icon": row.icon,
                        "badge": row.badge.map { ["text": $0.text, "variant": $0.variant] as Any } ?? NSNull(),
                        "button": row.button.map { ["action": $0.action, "label": $0.label, "icon": $0.icon] as Any } ?? NSNull(),
                        "progress": row.progress.map { ["value": $0.value, "text": $0.text] as Any } ?? NSNull(),
                        "alert": row.alert.map { ["title": $0.title, "message": $0.message] as Any } ?? NSNull(),
                        "menu": row.menu.map { ["action": $0.action, "label": $0.label, "icon": $0.icon, "destructive": $0.destructive] },
                        "source": row.source.map { ["deviceId": $0.deviceId, "device": $0.device] as Any } ?? NSNull(),
                    ]
                },
            ]
        }
        return ["hardware": any(view.hardware), "meter": meter, "notice": notice, "groups": groups] as [String: Any]
    }

    /// Both sides through JSONSerialization, so numbers and nulls compare alike.
    private func canonical(_ value: Any) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: ["v": value], options: [.sortedKeys])
        return String(decoding: data, as: UTF8.self)
    }

    func testCasesReplay() throws {
        let fixture = try ciFixture("device-models.json")
        let cases = try XCTUnwrap(fixture["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = testCase["name"] as? String ?? "?"
            var report: DeviceModels.Report?
            if let raw = testCase["models"], !(raw is NSNull) {
                let data = try JSONSerialization.data(withJSONObject: raw)
                report = try JSONDecoder().decode(DeviceModels.Report.self, from: data)
                // The synced column's JSON text decodes the same.
                XCTAssertEqual(DeviceModels.Report.decode(json: String(decoding: data, as: UTF8.self)), report, name)
            }
            let ctxRaw = try XCTUnwrap(testCase["ctx"] as? [String: Any])
            let peers = try fixturePeers(ctxRaw)
            let ctx = DeviceModels.Context(
                local: ctxRaw["local"] as? Bool ?? false,
                owner: ctxRaw["owner"] as? Bool ?? false,
                online: ctxRaw["online"] as? Bool ?? false,
                capable: ctxRaw["capable"] as? Bool ?? false,
                device: ctxRaw["device"] as? String ?? "",
                peers: peers
            )
            let got = try canonical(json(DeviceModels.view(report, ctx)))
            let want = try canonical(testCase["expect"] ?? NSNull())
            XCTAssertEqual(got, want, name)
        }
    }

    func testConstantsMatchFixture() throws {
        let fixture = try ciFixture("device-models.json")
        XCTAssertEqual(fixture["cap"] as? String, DeviceModels.cap)
        XCTAssertEqual(fixture["commands"] as? [String: String], DeviceModels.commands)
        XCTAssertEqual(fixture["roleIcons"] as? [String: String], DeviceModels.roleIcons)
        let kinds = try XCTUnwrap(fixture["kinds"] as? [[String: Any]])
        XCTAssertEqual(kinds.map { $0["kind"] as? String }, DeviceModels.kinds.map(\.kind))
        XCTAssertEqual(kinds.map { $0["icon"] as? String }, DeviceModels.kinds.map(\.icon))
        XCTAssertEqual(kinds.map { $0["tone"] as? String }, DeviceModels.kinds.map(\.tone))
        XCTAssertEqual(kinds.map { $0["managed"] as? Bool }, DeviceModels.kinds.map(\.managed))
        let actions = try XCTUnwrap(fixture["actions"] as? [String: [String: Any]])
        XCTAssertEqual(Set(actions.keys), Set(DeviceModels.actions.keys))
        for (key, raw) in actions {
            let mine = try XCTUnwrap(DeviceModels.actions[key])
            XCTAssertEqual(raw["label"] as? String, mine.label, key)
            XCTAssertEqual(raw["icon"] as? String, mine.icon, key)
            XCTAssertEqual(raw["destructive"] as? Bool, mine.destructive, key)
        }
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        let C = DeviceModels.Copy.self
        let flat: [String: String] = [
            "title": C.title, "reveal": C.reveal, "used": C.used, "ram": C.ram, "needsGpu": C.needsGpu,
            "needsRam": C.needsRam, "progress": C.progress, "failed": C.failed, "failedUnknown": C.failedUnknown,
            "removeConfirm": C.removeConfirm, "onPeer": C.onPeer,
        ]
        for (key, value) in flat { XCTAssertEqual(copy[key] as? String, value, key) }
        XCTAssertEqual(copy["groups"] as? [String: String], C.groups)
        XCTAssertEqual(copy["roles"] as? [String: String], C.roles)
        XCTAssertEqual(copy["badges"] as? [String: String], C.badges)
        let notices = try XCTUnwrap(copy["notices"] as? [String: [String: String]])
        XCTAssertEqual(Set(notices.keys), Set(C.notices.keys))
        for (key, raw) in notices {
            let mine = try XCTUnwrap(C.notices[key])
            XCTAssertEqual(raw, ["type": mine.type, "title": mine.title, "message": mine.message], key)
        }
        let ids = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(ids["section"], DeviceModels.TestIds.section)
        XCTAssertEqual(ids["row"], DeviceModels.TestIds.row("{id}"))
        XCTAssertEqual(ids["menu"], DeviceModels.TestIds.menu("{id}"))
        XCTAssertEqual(ids["button"], DeviceModels.TestIds.button("{id}"))
    }

    func testSize() {
        XCTAssertEqual(DeviceModels.size(674_342_336), "674 MB")
        XCTAssertEqual(DeviceModels.size(1_299_999_999, down: true), "1.2 GB")
        XCTAssertEqual(DeviceModels.size(1_250_000_000), "1.3 GB")
    }

    /// The section's genUI tree: the row test ids, the trailing button and
    /// menu, the progress as the row's child.
    func testTree() throws {
        let report = DeviceModels.Report(dir: "d", freeBytes: 10, items: [
            .init(id: "ui.2b", kind: "ui", role: "ui", name: "Express 2B", bytes: 5, state: "installed", active: false),
            .init(id: "ui.4b", kind: "ui", role: "ui", name: "Express 4B", bytes: 7, state: "absent"),
            .init(id: "voice.tts", kind: "voice", role: "tts", name: "Qwen", bytes: 100, state: "downloading", received: 50),
        ])
        let view = try XCTUnwrap(DeviceModels.view(report, .init(local: false, owner: true, online: true, capable: true, device: "mint")))
        let text = DeviceModels.tree(view).compactString
        for id in ["device-models", "device-model-ui.2b", "device-model-menu-ui.2b", "device-model-button-ui.4b", "device-model-voice.tts-progress"] {
            XCTAssertTrue(text.contains("\"\(id)\""), id)
        }
        XCTAssertTrue(text.contains("\"Meter\""))
        // #EXP-2519: top-level Sections (Models, then one per group); the
        // storage line is a SettingsRow, the notice never a framed Alert.
        guard case let .object(root) = DeviceModels.tree(view), case let .array(sections)? = root["children"] else {
            return XCTFail("a Stack of Sections")
        }
        XCTAssertEqual(root["component"], .string("Stack"))
        XCTAssertEqual(sections.compactMap { section -> String? in
            if case let .object(node) = section, case let .string(id)? = node["id"] { return id }
            return nil
        }, ["device-models", "device-models-group-voice", "device-models-group-ui"])
        XCTAssertTrue(text.contains("\"device-models-meter-row\""))
        XCTAssertTrue(text.contains("\"SettingsRow\""))
    }

    func testEntityCarriesModels() throws {
        let wire = try JSONDecoder().decode(DeviceEntity.self, from: Data(#"{"id":"r","user_id":"u","device_id":"d","models":{"dir":"/m","items":[]}}"#.utf8))
        XCTAssertEqual(DeviceModels.Report.decode(json: wire.models), DeviceModels.Report(dir: "/m", items: []))
        let none = try JSONDecoder().decode(DeviceEntity.self, from: Data(#"{"id":"r","user_id":"u","device_id":"d"}"#.utf8))
        XCTAssertNil(none.models)
    }
}
