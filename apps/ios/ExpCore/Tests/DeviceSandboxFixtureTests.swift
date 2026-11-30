@testable import ExpCore
import Foundation
import XCTest

// #EXP-2231: packages/domain-contract/fixtures/device-sandbox.json, every
// case list (TS `device-sandbox.test.ts`, the daemon, Android) and the copy.
final class DeviceSandboxFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/device-sandbox.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    private func cases(_ key: String) throws -> [Object] {
        let all = try XCTUnwrap(try fixture()[key] as? [Object], key)
        XCTAssertFalse(all.isEmpty, key)
        return all
    }

    func testTheConstantsAndTheCopy() throws {
        let f = try fixture()
        XCTAssertEqual(DeviceSandbox.doctorKey, f["doctorKey"] as? String)
        XCTAssertEqual(DeviceSandbox.maxHosts, f["maxHosts"] as? Int)
        let copy = try XCTUnwrap(f["copy"] as? Object)
        let c = DeviceSandbox.Copy.self
        let ours: [String: String] = [
            "toggle": c.toggle, "doctorLabel": c.doctorLabel, "hosts": c.hosts, "hostsPlaceholder": c.hostsPlaceholder, "hostInvalid": c.hostInvalid,
            "sessionChip": c.sessionChip, "offTitle": c.offTitle, "offBody": c.offBody, "offConfirm": c.offConfirm,
            "shareTitle": c.shareTitle, "shareBody": c.shareBody, "shareConfirm": c.shareConfirm, "unavailable": c.unavailable,
            "computerUseOff": c.computerUseOff, "noToken": c.noToken, "rolloutTitle": c.rolloutTitle, "rolloutBody": c.rolloutBody,
        ]
        var flat = copy.compactMapValues { $0 as? String }
        XCTAssertEqual(flat.count, copy.count - 1)
        XCTAssertEqual(ours, flat)
        let badge = try XCTUnwrap(copy["badge"] as? [String: String])
        flat = Dictionary(uniqueKeysWithValues: DeviceSandbox.Badge.allCases.map { ($0.rawValue, $0.text) })
        XCTAssertEqual(flat, badge)
        XCTAssertEqual(DeviceSandbox.Copy.sessionChip(device: "unraid"), "Sandboxed on unraid")
        XCTAssertEqual(DeviceSandbox.sharePrompt(team: "Acme").title, "Share with Acme?")
        XCTAssertEqual(DeviceSandbox.offPrompt().actions.last?.role, .destructive)
        XCTAssertEqual(DeviceReadiness.labels[DeviceSandbox.doctorKey], DeviceSandbox.Copy.doctorLabel)
        XCTAssertEqual(DeviceSandbox.Copy.doctorLabel, "Sandbox support")
    }

    func testSandboxedCases() throws {
        for c in try cases("sandboxedCases") {
            let got = DeviceSandbox.isSandboxed(sandbox: try XCTUnwrap(c["sandbox"] as? Bool), treeIsOwner: try XCTUnwrap(c["treeIsOwner"] as? Bool))
            XCTAssertEqual(got, try XCTUnwrap(c["expected"] as? Bool), c["name"] as? String ?? "")
        }
    }

    func testFirstShareCases() throws {
        for c in try cases("firstShareCases") {
            let got = DeviceSandbox.afterShare(
                decided: try XCTUnwrap(c["decided"] as? Bool), sandbox: try XCTUnwrap(c["sandbox"] as? Bool), adds: try XCTUnwrap(c["adds"] as? Bool)
            )
            let want = try XCTUnwrap(c["expected"] as? Object)
            let name = c["name"] as? String ?? ""
            XCTAssertEqual(got.sandbox, want["sandbox"] as? Bool, name)
            XCTAssertEqual(got.decided, want["decided"] as? Bool, name)
        }
    }

    func testToggleCases() throws {
        for c in try cases("toggleCases") {
            let got = DeviceSandbox.mayToggle(caller: try XCTUnwrap(c["caller"] as? String), sandbox: try XCTUnwrap(c["sandbox"] as? Bool))
            XCTAssertEqual(got, try XCTUnwrap(c["expected"] as? Bool), c["name"] as? String ?? "")
        }
    }

    func testHostCases() throws {
        for c in try cases("hostCases") {
            let host = try XCTUnwrap(c["host"] as? String)
            let name = c["name"] as? String ?? ""
            let got = DeviceSandbox.validHost(host)
            if try XCTUnwrap(c["expected"] as? Bool) {
                XCTAssertEqual(got, (c["stored"] as? String) ?? host, name)
            } else {
                XCTAssertNil(got, name)
            }
        }
    }

    func testAddressCases() throws {
        for c in try cases("addressCases") {
            let got = DeviceSandbox.hostAllowed(
                ip: try XCTUnwrap(c["ip"] as? String), port: try XCTUnwrap(c["port"] as? Int),
                hosts: try XCTUnwrap(c["hosts"] as? [String]), resolved: try XCTUnwrap(c["resolved"] as? [String: [String]])
            )
            XCTAssertEqual(got, try XCTUnwrap(c["expected"] as? Bool), c["name"] as? String ?? "")
        }
    }

    func testAvailableCases() throws {
        for c in try cases("availableCases") {
            let got = DeviceSandbox.available(platform: c["platform"] as? String, doctor: c["doctor"] as? String)
            XCTAssertEqual(got, try XCTUnwrap(c["expected"] as? Bool), c["name"] as? String ?? "")
        }
    }

    func testStartCases() throws {
        for c in try cases("startCases") {
            let got = DeviceSandbox.start(
                sandbox: try XCTUnwrap(c["sandbox"] as? Bool), treeIsOwner: try XCTUnwrap(c["treeIsOwner"] as? Bool),
                available: try XCTUnwrap(c["available"] as? Bool)
            )
            XCTAssertEqual(got.rawValue, try XCTUnwrap(c["expected"] as? String), c["name"] as? String ?? "")
        }
    }

    func testComputerUseCases() throws {
        for c in try cases("computerUseCases") {
            let got = DeviceSandbox.computerUse(sandboxed: try XCTUnwrap(c["sandboxed"] as? Bool), asked: try XCTUnwrap(c["asked"] as? Bool))
            XCTAssertEqual(got, try XCTUnwrap(c["expected"] as? Bool), c["name"] as? String ?? "")
        }
    }

    func testBadgeCases() throws {
        for c in try cases("badgeCases") {
            let got = DeviceSandbox.badge(
                shared: try XCTUnwrap(c["shared"] as? Bool), sandbox: try XCTUnwrap(c["sandbox"] as? Bool),
                available: try XCTUnwrap(c["available"] as? Bool)
            )
            let name = c["name"] as? String ?? ""
            XCTAssertEqual(got?.badge.rawValue, c["expected"] as? String, name)
            XCTAssertEqual(got?.tone.rawValue, c["tone"] as? String, name)
        }
    }

    /// The rows the UI reads: a device row's badge off its synced columns and
    /// doctor report, a teammate's row shared by definition.
    func testTheDeviceRowBadge() throws {
        let doctor = #"{"items":[{"key":"sandbox","group":"storage","state":"ok"}]}"#
        let mine = DeviceEntity(id: "r1", userId: "u1", deviceId: "srv", label: "srv", kind: "server", platform: "linux", doctor: doctor, sharedTeamIds: ["t1"], sandbox: true)
        XCTAssertEqual(SteerDevice(entity: mine, currentUserId: "u1").sandboxBadge?.badge, .sandboxed)
        let unshared = DeviceEntity(id: "r2", userId: "u1", deviceId: "srv2", label: "srv2", platform: "linux", doctor: doctor, sandbox: true)
        XCTAssertNil(SteerDevice(entity: unshared, currentUserId: "u1").sandboxBadge)
        let teammate = DeviceEntity(id: "r3", userId: "u2", deviceId: "mac", label: "mac", platform: "macos")
        XCTAssertEqual(SteerDevice(entity: teammate, currentUserId: "u1").sandboxBadge?.badge, .fullAccess)
        let wire = try JSONDecoder().decode(DeviceEntity.self, from: Data(#"{"id":"r","user_id":"u","device_id":"d","sandbox":"t","sandbox_hosts":"{nas.home:443,10.0.0.2:22}"}"#.utf8))
        XCTAssertTrue(wire.sandbox)
        XCTAssertEqual(wire.sandboxHosts, ["nas.home:443", "10.0.0.2:22"])
        XCTAssertEqual(DeviceSandbox.hostsFrom(["NAS.home:443", "nas.home:443", "127.0.0.1:22"]).hosts, ["nas.home:443"])
        XCTAssertTrue(DeviceSandbox.hostsFrom(["127.0.0.1:22"]).refused)
        XCTAssertTrue(DeviceSandbox.shareNeedsConfirm(sharedTeamIds: [], sandbox: false, shared: true))
        XCTAssertFalse(DeviceSandbox.shareNeedsConfirm(sharedTeamIds: ["t1"], sandbox: false, shared: true))
        XCTAssertFalse(DeviceSandbox.shareNeedsConfirm(sharedTeamIds: [], sandbox: true, shared: true))
    }
}
