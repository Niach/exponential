@testable import ExpCore
import Foundation
import XCTest

// #EXP-2305: packages/domain-contract/fixtures/device-sharing.json, every
// case list the apps replay (TS `device-sharing.test.ts`, Android, desktop)
// plus `pickupCases` / `dispatchCases`, and the copy byte for byte.
final class DeviceSharingFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/device-sharing.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    private func cases(_ key: String) throws -> [Object] {
        let all = try XCTUnwrap(try fixture()[key] as? [Object], key)
        XCTAssertFalse(all.isEmpty, key)
        return all
    }

    private func teams() throws -> [DeviceSharing.Team] {
        let world = try XCTUnwrap(try fixture()["world"] as? Object)
        return try XCTUnwrap(world["teams"] as? [Object]).map {
            DeviceSharing.Team(id: $0["id"] as! String, name: $0["name"] as! String, image: $0["image"] as? String)
        }
    }

    func testTheCopyAndTestIds() throws {
        let f = try fixture()
        let copy = try XCTUnwrap(f["copy"] as? Object)
        let c = DeviceSharing.Copy.self
        XCTAssertEqual(copy["section"] as? String, c.section)
        XCTAssertEqual(copy["sessions"] as? [String: String], ["label": c.sessionsLabel, "description": c.sessionsDescription])
        XCTAssertEqual(copy["ci"] as? [String: String], ["label": c.ciLabel, "description": c.ciDescription])
        XCTAssertEqual(copy["assistants"] as? [String: String], ["description": c.assistantsDescription])
        XCTAssertEqual(copy["noTeams"] as? String, c.noTeams)
        XCTAssertEqual(copy["none"] as? String, c.none)
        XCTAssertEqual(copy["all"] as? String, c.all)
        XCTAssertEqual(f["namesMax"] as? Int, DeviceSharing.namesMax)
        XCTAssertEqual(copy.count, 7, "a copy key without a mirror")
        XCTAssertEqual(DeviceSharing.RowId.assistants.label, MemberSpace.Copy.optIn)
        XCTAssertEqual(
            f["testIds"] as? [String: String],
            [
                "section": DeviceSharing.TestIds.section, "sessions": DeviceSharing.TestIds.sessions,
                "ci": DeviceSharing.TestIds.ci, "assistants": DeviceSharing.TestIds.assistants,
            ]
        )
    }

    func testSectionCases() throws {
        for c in try cases("sectionCases") {
            let name = c["name"] as! String
            let got = DeviceSharing.section(mine: c["mine"] as! Bool, teams: c["teams"] as! Int)
            XCTAssertEqual(got.rawValue, c["expect"] as? String, name)
        }
    }

    func testRowCases() throws {
        for c in try cases("rowCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            let rows = DeviceSharing.rows(
                kind: input["kind"] as? String,
                platform: input["platform"] as? String,
                sharedTeamIds: input["sharedTeamIds"] as? [String] ?? [],
                runnerTeamIds: input["runnerTeamIds"] as? [String] ?? [],
                assistantsDisabled: input["assistantsDisabled"] as? String
            )
            let expect = try XCTUnwrap(c["expect"] as? [Object], name)
            XCTAssertEqual(rows.map(\.id.rawValue), expect.map { $0["id"] as! String }, name)
            for (row, want) in zip(rows, expect) {
                XCTAssertEqual(row.disabled, want["disabled"] as? Bool, "\(name) \(row.id)")
                XCTAssertEqual(row.description, want["description"] as? String, "\(name) \(row.id)")
                XCTAssertEqual(row.options, want["options"] as? [String], "\(name) \(row.id)")
            }
        }
    }

    func testTheViewersTeamOrderNamesTheAssistantsOptions() {
        let rows = DeviceSharing.rows(
            kind: "server", platform: "linux", sharedTeamIds: ["t3", "t1"], assistantsDisabled: nil, teamIds: ["t1", "t2", "t3"]
        )
        XCTAssertEqual(rows.last?.options, ["t1", "t3"])
    }

    func testSelectCases() throws {
        let teams = try teams()
        for c in try cases("selectCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            let row = try XCTUnwrap(DeviceSharing.RowId(rawValue: input["row"] as! String), name)
            let got = DeviceSharing.select(
                row: row, teams: teams, teamIds: input["teamIds"] as! [String],
                options: input["options"] as? [String], disabled: input["disabled"] as! Bool
            )
            XCTAssertEqual(got, CardJSON(any: c["expect"]), name)
        }
    }

    func testChangeCases() throws {
        let teams = try teams()
        for c in try cases("changeCases") {
            let name = c["name"] as! String
            let value = try XCTUnwrap(c["input"] as? Object, name)["value"]
            let got = (value as? String).map { DeviceSharing.change(teams: teams, value: $0) }
                ?? DeviceSharing.change(teams: teams, value: value as! [String])
            XCTAssertEqual(got, c["expect"] as? [String], name)
        }
    }

    func testLabelCases() throws {
        let teams = try teams()
        for c in try cases("labelCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            XCTAssertEqual(DeviceSharing.label(teams: teams, teamIds: input["teamIds"] as! [String]), c["expect"] as? String, name)
        }
    }

    func testNamesCases() throws {
        for c in try cases("namesCases") {
            XCTAssertEqual(DeviceSharing.names(c["names"] as! [String]), c["expect"] as? String, c["name"] as! String)
        }
    }

    func testConfirmCases() throws {
        let teams = try teams()
        for c in try cases("confirmCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            let got = DeviceSharing.confirm(
                row: try XCTUnwrap(DeviceSharing.RowId(rawValue: input["row"] as! String)),
                prev: input["prev"] as! [String], next: input["next"] as! [String],
                sharedTeamIds: input["sharedTeamIds"] as! [String], sandbox: input["sandbox"] as! Bool, teams: teams
            )
            let want: [DeviceSharing.Confirm] = try XCTUnwrap(c["expect"] as? [Object], name).map { ask in
                switch ask["kind"] as! String {
                case "unshare": .unshare(team: ask["team"] as! String)
                case "share": .share(team: ask["team"] as! String)
                default: .optIn
                }
            }
            XCTAssertEqual(got, want, name)
        }
    }

    func testEachConfirmsPromptAndAnswer() {
        let unshare = DeviceSharing.prompt(.unshare(team: "Feedback"))
        XCTAssertEqual(unshare.title, "Stop sharing with \"Feedback\"?")
        XCTAssertTrue(unshare.actions.contains { $0.id == DeviceSharing.answer(.unshare(team: "")) })
        XCTAssertEqual(DeviceSharing.prompt(.share(team: "Ops")).title, "Share with Ops?")
        XCTAssertTrue(DeviceSharing.prompt(.share(team: "Ops")).actions.contains { $0.id == DeviceSharing.answer(.share(team: "")) })
        XCTAssertTrue(DeviceSharing.prompt(.optIn).actions.contains { $0.id == DeviceSharing.answer(.optIn) })
    }

    func testPickupCases() throws {
        for c in try cases("pickupCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            let expect = try XCTUnwrap(c["expect"] as? Object, name)
            let got = DeviceSharing.pickup(
                owner: input["owner"] as! Bool, teamId: input["teamId"] as! String, sharedTeamIds: input["sharedTeamIds"] as! [String]
            )
            XCTAssertEqual(got.allowed, expect["allowed"] as? Bool, name)
            XCTAssertEqual(got.sandboxed, expect["sandboxed"] as? Bool, name)
        }
    }

    func testDispatchCases() throws {
        for c in try cases("dispatchCases") {
            let name = c["name"] as! String
            let input = try XCTUnwrap(c["input"] as? Object, name)
            XCTAssertEqual(
                DeviceSharing.runnerServes(runnerTeamIds: input["runnerTeamIds"] as! [String], teamId: input["teamId"] as! String),
                c["expect"] as? Bool, name
            )
        }
    }
}
