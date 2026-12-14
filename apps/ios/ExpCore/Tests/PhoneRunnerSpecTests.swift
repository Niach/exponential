import Foundation
import XCTest
@testable import ExpCore

// #EXP-2746: the phone runner's pure pieces against
// packages/domain-contract/fixtures/phone-runner.json: the copy and
// defaults, the status line of every hold case (decided by the shared core's
// `hold_reason`), the doctor item and the register / heartbeat payloads.

final class PhoneRunnerSpecTests: XCTestCase {
    private func fixture() throws -> [String: Any] { try ciFixture("phone-runner.json") }

    private func encoded<T: Encodable>(_ value: T) throws -> [String: Any] {
        let data = try JSONEncoder().encode(value)
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    func testConstantsMatchFixture() throws {
        let f = try fixture()
        XCTAssertEqual(f["agentLabel"] as? String, PhoneRunnerSpec.agentLabel)
        XCTAssertEqual(f["modelLabels"] as? [String: String], PhoneRunnerSpec.modelLabels)
        XCTAssertEqual(f["heartbeatSeconds"] as? Int, PhoneRunnerSpec.heartbeatSeconds)
        XCTAssertEqual(f["backgroundTaskId"] as? String, PhoneRunnerSpec.backgroundTaskId)
        XCTAssertEqual(f["stopBelowOptions"] as? [Int], PhoneRunnerSpec.stopBelowOptions)
        let defaults = try XCTUnwrap(f["defaults"] as? [String: Any])
        XCTAssertEqual(defaults["enabled"] as? Bool, PhoneRunnerSpec.Defaults.enabled)
        XCTAssertEqual(defaults["onlyWhileCharging"] as? Bool, PhoneRunnerSpec.Defaults.onlyWhileCharging)
        XCTAssertEqual(defaults["minBatteryPercent"] as? Int, PhoneRunnerSpec.Defaults.minBatteryPercent)
        XCTAssertEqual(defaults["pauseWhenHot"] as? Bool, PhoneRunnerSpec.Defaults.pauseWhenHot)
        let doctor = try XCTUnwrap(f["doctor"] as? [String: String])
        XCTAssertEqual(doctor, [
            "group": PhoneRunnerSpec.Doctor.group, "groupLabel": PhoneRunnerSpec.Doctor.groupLabel,
            "key": PhoneRunnerSpec.Doctor.key, "label": PhoneRunnerSpec.Doctor.label,
        ])
        let copy = try XCTUnwrap(f["copy"] as? [String: String])
        typealias C = PhoneRunnerSpec.Copy
        XCTAssertEqual(copy["section"], C.section)
        XCTAssertEqual(copy["run"], C.run)
        XCTAssertEqual(copy["status"], C.status)
        XCTAssertEqual(copy["limits"], C.limits)
        XCTAssertEqual(copy["onlyWhileCharging"], C.onlyWhileCharging)
        XCTAssertEqual(copy["pauseWhenHot"], C.pauseWhenHot)
        XCTAssertEqual(copy["stopBelow"], C.stopBelow)
        XCTAssertEqual(copy["never"], C.never)
        XCTAssertEqual(copy["percent"]?.replacingOccurrences(of: "{percent}", with: "20"), C.percent(20))
        XCTAssertEqual(copy["consentTitle"]?.replacingOccurrences(of: "{name}", with: "Qwen"), C.consentTitle(name: "Qwen"))
        XCTAssertEqual(
            copy["consentBody"]?.replacingOccurrences(of: "{size}", with: "1.3 GB").replacingOccurrences(of: "{licence}", with: "Apache-2.0"),
            C.consentBody(size: "1.3 GB", licence: "Apache-2.0")
        )
        XCTAssertEqual(copy["consentConfirm"], C.consentConfirm)
        XCTAssertEqual(copy["consentCancel"], C.consentCancel)
        XCTAssertEqual(copy["failed"], C.failed)
        XCTAssertEqual(C.stopBelow(0), C.never)
        XCTAssertEqual(C.stopBelow(10), "10 %")
        // The device-doctor group and label the item lands in.
        let deviceDoctor = try ciFixture("device-doctor.json")
        let groups = try XCTUnwrap(deviceDoctor["groups"] as? [[String: Any]])
        XCTAssertTrue(groups.contains { $0["key"] as? String == PhoneRunnerSpec.Doctor.group && $0["label"] as? String == PhoneRunnerSpec.Doctor.groupLabel })
        XCTAssertEqual((deviceDoctor["labels"] as? [String: String])?[PhoneRunnerSpec.Doctor.key], PhoneRunnerSpec.Doctor.label)
    }

    func testStatusCopyMatchesFixture() throws {
        let statusCopy = try XCTUnwrap(try fixture()["statusCopy"] as? [String: Any])
        XCTAssertEqual(statusCopy["off"] as? String, PhoneRunnerSpec.line(.off))
        XCTAssertEqual(statusCopy["noModel"] as? String, PhoneRunnerSpec.line(.noModel))
        XCTAssertEqual(statusCopy["ready"] as? String, PhoneRunnerSpec.line(.ready))
        XCTAssertEqual(statusCopy["running"] as? String, PhoneRunnerSpec.line(.running))
        XCTAssertEqual(statusCopy["holds"] as? [String: String], PhoneRunnerSpec.holdCopy)
    }

    /// Every hold case through the core's `hold_reason`, then the status
    /// line and the doctor item the phone shows and sends for it.
    func testHoldCasesReadAsTheStatusLine() throws {
        let f = try fixture()
        let holds = try XCTUnwrap((f["statusCopy"] as? [String: Any])?["holds"] as? [String: String])
        let cases = try XCTUnwrap(f["holdCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let l = try XCTUnwrap(c["limits"] as? [String: Any])
            let k = try XCTUnwrap(c["conditions"] as? [String: Any])
            let limits = RunnerLimits(
                enabled: try XCTUnwrap(l["enabled"] as? Bool),
                onlyWhileCharging: try XCTUnwrap(l["onlyWhileCharging"] as? Bool),
                minBatteryPercent: UInt8(try XCTUnwrap(l["minBatteryPercent"] as? Int)),
                pauseWhenHot: try XCTUnwrap(l["pauseWhenHot"] as? Bool)
            )
            let thermal: Thermal = switch k["thermal"] as? String {
            case "nominal": .nominal
            case "fair": .fair
            case "serious": .serious
            default: .critical
            }
            let conditions = PhoneConditions(
                charging: try XCTUnwrap(k["charging"] as? Bool),
                batteryPercent: UInt8(try XCTUnwrap(k["batteryPercent"] as? Int)),
                lowPower: try XCTUnwrap(k["lowPower"] as? Bool),
                thermal: thermal
            )
            let hold = holdReason(limits: limits, conditions: conditions).map(PhoneRunnerHost.holdKey)
            XCTAssertEqual(hold, c["expected"] as? String, name)

            let status = PhoneRunnerSpec.status(enabled: limits.enabled, hasModel: true, hold: hold, running: false)
            let line = PhoneRunnerSpec.line(status)
            let item = PhoneRunnerSpec.doctorItem(status)
            XCTAssertEqual(item.detail, line, name)
            if let hold {
                XCTAssertEqual(line, holds[hold], name)
                XCTAssertEqual(item.state, hold == "off" ? "off" : "action", name)
            } else {
                XCTAssertEqual(line, "Ready", name)
                XCTAssertEqual(item.state, "ok", name)
            }
        }
    }

    func testStatusOrder() {
        XCTAssertEqual(PhoneRunnerSpec.status(enabled: false, hasModel: true, hold: nil, running: false), .off)
        XCTAssertEqual(PhoneRunnerSpec.status(enabled: true, hasModel: false, hold: "tooHot", running: false), .noModel)
        XCTAssertEqual(PhoneRunnerSpec.status(enabled: true, hasModel: true, hold: "tooHot", running: true), .held("tooHot"))
        XCTAssertEqual(PhoneRunnerSpec.status(enabled: true, hasModel: true, hold: nil, running: true), .running)
        XCTAssertEqual(PhoneRunnerSpec.line(.noModel), "No model")
    }

    func testDoctorItem() throws {
        let item = PhoneRunnerSpec.doctorItem(.noModel)
        XCTAssertEqual(item, PhoneDoctorItem(key: "local", group: "phone", label: "On-device model", state: "missing", detail: "No model"))
        XCTAssertEqual(PhoneRunnerSpec.doctorItem(.running).state, "ok")
        XCTAssertEqual(PhoneRunnerSpec.doctorItem(.off).state, "off")
        let doctor = try encoded(PhoneRunnerSpec.doctor(.ready, at: Date(timeIntervalSince1970: 0)))
        XCTAssertEqual(doctor["checkedAt"] as? String, "1970-01-01T00:00:00.000Z")
        let items = try XCTUnwrap(doctor["items"] as? [[String: Any]])
        XCTAssertEqual(items.count, 1)
        XCTAssertEqual(items[0]["state"] as? String, "ok")
        XCTAssertEqual(items[0]["detail"] as? String, "Ready")
    }

    func testRegisterPayload() throws {
        let models = #"{"dir":"","hardware":{"ramMb":6144},"items":[{"id":"llm.qwen3.5-2b","kind":"llm","role":"llm","name":"Qwen 3.5 2B","bytes":1280835840,"active":true,"state":"installed"}]}"#
        let input = PhoneRunnerSpec.registerInput(
            deviceId: "phone-1", label: "Danny's iPhone", version: "1.2.3", launch: true, hasModel: true,
            status: .ready, modelsJson: models, at: Date(timeIntervalSince1970: 0)
        )
        let json = try encoded(input)
        XCTAssertEqual(json["deviceId"] as? String, "phone-1")
        XCTAssertEqual(json["label"] as? String, "Danny's iPhone")
        XCTAssertEqual(json["kind"] as? String, "phone")
        XCTAssertEqual(json["platform"] as? String, "ios")
        XCTAssertEqual(json["agents"] as? [String], ["local"])
        XCTAssertEqual(json["caps"] as? [String], ["local-model"])
        XCTAssertEqual(json["version"] as? String, "1.2.3")
        XCTAssertEqual(json["launch"] as? Bool, true)
        let items = try XCTUnwrap((json["models"] as? [String: Any])?["items"] as? [[String: Any]])
        XCTAssertEqual(items.first?["id"] as? String, "llm.qwen3.5-2b")
        XCTAssertEqual(items.first?["bytes"] as? Int, 1_280_835_840)
        let doctorItems = try XCTUnwrap((json["doctor"] as? [String: Any])?["items"] as? [[String: Any]])
        XCTAssertEqual(doctorItems.first?["group"] as? String, "phone")
        XCTAssertEqual(doctorItems.first?["key"] as? String, "local")

        // No model downloaded: the row advertises no agent.
        let bare = try encoded(PhoneRunnerSpec.registerInput(
            deviceId: "phone-1", label: "iPhone", version: "1.2.3", launch: false, hasModel: false,
            status: .noModel, modelsJson: #"{"dir":"","items":[]}"#, at: Date()
        ))
        XCTAssertEqual(bare["agents"] as? [String], [])
        XCTAssertEqual(bare["caps"] as? [String], ["local-model"])
    }

    func testHeartbeatPayload() throws {
        let input = PhoneHeartbeatInput(
            deviceId: "phone-1", activeSessions: 1, liveSessionIds: ["s1"],
            doctor: PhoneRunnerSpec.doctor(.running, at: Date()), models: WireJSON(json: #"{"dir":"","items":[]}"#)
        )
        let data = try JSONEncoder().encode(input)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertTrue(json.keys.contains("defaultsSyncedAt"))
        XCTAssertTrue(json["defaultsSyncedAt"] is NSNull)
        XCTAssertEqual(json["liveSessionIds"] as? [String], ["s1"])
        XCTAssertEqual(json["activeSessions"] as? Int, 1)
    }

    func testModelPick() {
        XCTAssertEqual(PhoneRunnerSpec.pickModel(session: "qwen3.5-2b", active: "qwen3.5-0.8b", ready: ["qwen3.5-2b", "qwen3.5-0.8b"]), "qwen3.5-2b")
        XCTAssertEqual(PhoneRunnerSpec.pickModel(session: "qwen3.5-2b", active: "qwen3.5-0.8b", ready: ["qwen3.5-0.8b"]), "qwen3.5-0.8b")
        XCTAssertEqual(PhoneRunnerSpec.pickModel(session: nil, active: nil, ready: ["qwen3.5-0.8b"]), "qwen3.5-0.8b")
        XCTAssertNil(PhoneRunnerSpec.pickModel(session: "qwen3.5-2b", active: nil, ready: []))
        XCTAssertEqual(PhoneRunnerSpec.modelId(itemId: "llm.qwen3.5-2b"), "qwen3.5-2b")
        XCTAssertEqual(PhoneRunnerSpec.turnText([" hi ", "", "there"]), "hi\n\nthere")
        XCTAssertNil(PhoneRunnerHost.cardKind(nil))
        XCTAssertEqual(PhoneRunnerHost.cardKind(#"{"kind":"question"}"#), "question")
    }

    func testBindingOnlyWhileOnAndRegistered() {
        var settings = PhoneRunnerSettings(deviceId: "phone-1")
        XCTAssertNil(settings.boundDeviceId(accountId: "a"))
        settings.enabled = true
        XCTAssertNil(settings.boundDeviceId(accountId: "a"))
        settings.registeredAccounts = ["a"]
        XCTAssertEqual(settings.boundDeviceId(accountId: "a"), "phone-1")
        XCTAssertNil(settings.boundDeviceId(accountId: "b"))
        settings.enabled = false
        XCTAssertNil(settings.boundDeviceId(accountId: "a"))
    }

    func testInstallRegisterCarriesTheDevice() throws {
        let bound = RegisterInstallInput(
            kind: "ios", label: nil, platform: nil, endpointId: "e", x25519Public: "x", signedAt: "t", signature: "s",
            deviceId: "phone-1"
        )
        XCTAssertEqual(try encoded(bound)["deviceId"] as? String, "phone-1")
        let unbound = RegisterInstallInput(kind: "ios", label: nil, platform: nil, endpointId: "e", x25519Public: "x", signedAt: "t", signature: "s")
        XCTAssertFalse(try encoded(unbound).keys.contains("deviceId"))
    }
}
