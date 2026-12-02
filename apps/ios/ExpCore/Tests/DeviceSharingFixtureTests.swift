@testable import ExpCore
import Foundation
import XCTest

// #EXP-2305: packages/domain-contract/fixtures/device-sharing.json, every
// case list (TS `device-sharing.test.ts`, the server, Android, desktop) and
// the copy.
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

    private func worldTeams() throws -> [ScopePicker.Team] {
        let world = try XCTUnwrap(try fixture()["world"] as? Object)
        return try XCTUnwrap(world["teams"] as? [Object]).map {
            ScopePicker.Team(id: $0["id"] as! String, name: $0["name"] as! String)
        }
    }

    func testTheCopyAndTestIds() throws {
        let f = try fixture()
        let copy = try XCTUnwrap(f["copy"] as? Object)
        let c = DeviceSharing.Copy.self
        XCTAssertEqual(copy["section"] as? String, c.section)
        XCTAssertEqual(copy["noTeams"] as? String, c.noTeams)
        XCTAssertEqual(copy["sessions"] as? [String: String], ["label": c.sessionsLabel, "description": c.sessionsDescription])
        XCTAssertEqual(copy["ci"] as? [String: String], ["label": c.ciLabel, "description": c.ciDescription])
        XCTAssertEqual(copy["assistants"] as? [String: String], ["description": c.assistantsDescription])
        XCTAssertEqual(copy.count, 5)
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
            let got = DeviceSharing.section(mine: try XCTUnwrap(c["mine"] as? Bool), teams: try XCTUnwrap(c["teams"] as? Int))
            XCTAssertEqual(got.rawValue, c["expect"] as? String, c["name"] as? String ?? "")
        }
    }

    func testOrderCases() throws {
        for c in try cases("orderCases") {
            let teams = try XCTUnwrap(c["teams"] as? [Object]).map {
                ScopePicker.Team(id: $0["id"] as! String, name: $0["name"] as! String)
            }
            XCTAssertEqual(DeviceSharing.teamOrder(teams).map(\.id), c["expect"] as? [String], c["name"] as? String ?? "")
        }
    }

    func testRowCases() throws {
        for c in try cases("rowCases") {
            let input = try XCTUnwrap(c["input"] as? Object)
            let got = DeviceSharing.rows(
                kind: input["kind"] as? String,
                platform: input["platform"] as? String,
                sharedTeamIds: try XCTUnwrap(input["sharedTeamIds"] as? [String]),
                assistantsDisabled: input["assistantsDisabled"] as? String,
                teamIds: input["teamIds"] as? [String]
            ).map { row -> NSDictionary in
                var out: Object = ["id": row.id.rawValue, "disabled": row.disabled]
                if let description = row.description { out["description"] = description }
                if let options = row.options { out["options"] = options }
                return NSDictionary(dictionary: out)
            }
            let expected = try XCTUnwrap(c["expect"] as? [Object]).map { NSDictionary(dictionary: $0) }
            XCTAssertEqual(got, expected, c["name"] as? String ?? "")
        }
    }

    func testConfirmCases() throws {
        let teams = try worldTeams()
        for c in try cases("confirmCases") {
            let input = try XCTUnwrap(c["input"] as? Object)
            let got = DeviceSharing.confirms(
                row: try XCTUnwrap(DeviceSharing.RowId(rawValue: try XCTUnwrap(input["row"] as? String))),
                prev: try XCTUnwrap(input["prev"] as? [String]),
                next: try XCTUnwrap(input["next"] as? [String]),
                sharedTeamIds: try XCTUnwrap(input["sharedTeamIds"] as? [String]),
                sandbox: try XCTUnwrap(input["sandbox"] as? Bool),
                teams: teams
            ).map { ask -> NSDictionary in
                switch ask {
                case let .share(team): NSDictionary(dictionary: ["kind": "share", "team": team])
                case let .unshare(team): NSDictionary(dictionary: ["kind": "unshare", "team": team])
                case .optIn: NSDictionary(dictionary: ["kind": "optIn"])
                }
            }
            let expected = try XCTUnwrap(c["expect"] as? [Object]).map { NSDictionary(dictionary: $0) }
            XCTAssertEqual(got, expected, c["name"] as? String ?? "")
        }
    }

    func testPickupCases() throws {
        for c in try cases("pickupCases") {
            let input = try XCTUnwrap(c["input"] as? Object)
            let expect = try XCTUnwrap(c["expect"] as? Object)
            let got = DeviceSharing.pickup(
                owner: try XCTUnwrap(input["owner"] as? Bool),
                teamId: try XCTUnwrap(input["teamId"] as? String),
                sharedTeamIds: try XCTUnwrap(input["sharedTeamIds"] as? [String])
            )
            XCTAssertEqual(got.allowed, expect["allowed"] as? Bool, c["name"] as? String ?? "")
            XCTAssertEqual(got.sandboxed, expect["sandboxed"] as? Bool, c["name"] as? String ?? "")
        }
    }

    func testDispatchCases() throws {
        for c in try cases("dispatchCases") {
            let input = try XCTUnwrap(c["input"] as? Object)
            let got = DeviceSharing.runnerServes(
                runnerTeamIds: try XCTUnwrap(input["runnerTeamIds"] as? [String]),
                teamId: try XCTUnwrap(input["teamId"] as? String)
            )
            XCTAssertEqual(got, c["expect"] as? Bool, c["name"] as? String ?? "")
        }
    }
}
