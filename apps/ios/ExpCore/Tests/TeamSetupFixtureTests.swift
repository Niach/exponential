@testable import ExpCore
import Foundation
import XCTest

// #EXP-2277: packages/domain-contract/fixtures/team-setup.json, every case
// list (TS `team-setup.test.ts`, desktop, Android) and the copy, compared whole.
final class TeamSetupFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/team-setup.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    private func cases(_ key: String) throws -> [Object] {
        let all = try XCTUnwrap(try fixture()[key] as? [Object], key)
        XCTAssertFalse(all.isEmpty, key)
        return all
    }

    private func entry(_ value: Any?) throws -> TeamSetup.Entry {
        try XCTUnwrap(TeamSetup.Entry(rawValue: try XCTUnwrap(value as? String)))
    }

    func testTheEveryCaseListIsReplayed() throws {
        let replayed: Set<String> = ["entryCases", "resumeCases", "slugCases", "copyFromCases", "emailCases", "labelCases", "peopleNavCases", "deviceCases", "doneCases"]
        let lists = Set(try fixture().keys.filter { $0.hasSuffix("Cases") })
        XCTAssertEqual(lists, replayed)
    }

    func testTheConstants() throws {
        let f = try fixture()
        let frame = try XCTUnwrap(f["frame"] as? Object)
        XCTAssertEqual(frame["maxWidth"] as? Int, TeamSetup.maxWidth)
        XCTAssertEqual(frame["phonePadding"] as? Int, TeamSetup.phonePadding)
        XCTAssertEqual(f["maxSuggestions"] as? Int, TeamSetup.maxSuggestions)
        XCTAssertEqual((f["teamImage"] as? Object)?["markSize"] as? Int, TeamSetup.markSize)
        let t = TeamSetup.TestId.self
        XCTAssertEqual(f["testIds"] as? [String: String], [
            "frame": t.frame, "stepper": t.stepper, "advance": t.advance, "skip": t.skip, "back": t.back, "close": t.close,
        ])
        let steps = try XCTUnwrap(f["steps"] as? [String: [String]])
        let stepper = try XCTUnwrap(f["stepper"] as? [String: [String]])
        XCTAssertEqual(Set(steps.keys), Set(TeamSetup.Entry.allCases.map(\.rawValue)))
        for e in TeamSetup.Entry.allCases {
            XCTAssertEqual(TeamSetup.steps(e).map(\.rawValue), steps[e.rawValue], e.rawValue)
            XCTAssertEqual(TeamSetup.stepperSteps(e).map(\.rawValue), stepper[e.rawValue], e.rawValue)
        }
        XCTAssertEqual(TeamSetup.skippable.map(\.rawValue), f["skippable"] as? [String])
    }

    func testTheCopyWhole() throws {
        let copy = try XCTUnwrap(try fixture()["copy"] as? NSDictionary)
        typealias C = TeamSetup.Copy
        let ours: NSDictionary = [
            "stepLabels": ["team": C.stepLabel(.team), "board": C.stepLabel(.board), "people": C.stepLabel(.people), "devices": C.stepLabel(.devices), "join": C.stepLabel(.join)],
            "progress": C.progress, "skip": C.skip, "continue": C.continueLabel, "back": C.back, "close": C.close,
            "signedIn": C.signedIn, "signOut": C.signOut,
            "welcome": ["title": C.Welcome.title, "create": C.Welcome.create, "createHint": C.Welcome.createHint, "join": C.Welcome.join, "joinHint": C.Welcome.joinHint],
            "team": [
                "title": C.Team.title, "newTitle": C.Team.newTitle, "name": C.Team.name, "namePlaceholder": C.Team.namePlaceholder,
                "image": C.Team.image, "copyFrom": C.Team.copyFrom, "copyFromHint": C.Team.copyFromHint, "create": C.Team.create,
            ],
            "board": [
                "title": C.Board.title, "subtitle": C.Board.subtitle, "repo": C.Board.repo, "repoUse": C.Board.repoUse,
                "repoHosted": C.Board.repoHosted, "repoGithub": C.Board.repoGithub, "repoNone": C.Board.repoNone, "create": C.Board.create,
            ],
            "people": [
                "title": C.People.title, "subtitle": C.People.subtitle, "emails": C.People.emails, "emailsPlaceholder": C.People.emailsPlaceholder,
                "suggestions": C.People.suggestions, "link": C.People.link, "generate": C.People.generate, "copy": C.People.copy,
                "copied": C.People.copied, "sendOne": C.People.sendOne, "sendMany": C.People.sendMany,
            ],
            "devices": [
                "title": C.Devices.title, "shareTitle": C.Devices.shareTitle, "yours": C.Devices.yours, "none": C.Devices.none,
                "sandboxTitle": C.Devices.sandboxTitle, "sandboxBody": C.Devices.sandboxBody, "shareOne": C.Devices.shareOne, "shareMany": C.Devices.shareMany,
            ],
            "done": [
                "title": C.Done.title, "setUp": C.Done.setUp, "next": C.Done.next, "open": C.Done.open, "board": C.Done.board,
                "invitesOne": C.Done.invitesOne, "invitesMany": C.Done.invitesMany, "devicesOne": C.Done.devicesOne,
                "devicesMany": C.Done.devicesMany, "sandboxed": C.Done.sandboxed, "joined": C.Done.joined,
            ],
            "join": [
                "title": C.Join.title, "invitedBy": C.Join.invitedBy, "accept": C.Join.accept, "expired": C.Join.expired,
                "used": C.Join.used, "link": C.Join.link, "linkPlaceholder": C.Join.linkPlaceholder,
            ],
        ]
        XCTAssertEqual(ours, copy)
        XCTAssertEqual(C.progress(entry: .newTeam, step: .board), "Step 2 of 4 · Board")
        XCTAssertEqual(C.progress(entry: .join, step: .join), "Step 1 of 2 · Join")
        XCTAssertNil(C.progress(entry: .first, step: .welcome))
    }

    func testEntryCases() throws {
        for c in try cases("entryCases") {
            let s = try XCTUnwrap(c["signals"] as? [String: Bool])
            let got = TeamSetup.entry(
                pendingInvite: s["pendingInvite"]!, hasTeam: s["hasTeam"]!, ownsTeam: s["ownsTeam"]!, onboarded: s["onboarded"]!
            )
            let expected = try XCTUnwrap(c["expected"] as? String)
            let want: TeamSetup.EntryOrNone = expected == "none" ? .none : .entry(try entry(expected))
            XCTAssertEqual(got, want, c["name"] as? String ?? "")
        }
    }

    func testResumeCases() throws {
        for c in try cases("resumeCases") {
            let s = try XCTUnwrap(c["signals"] as? [String: Bool])
            let got = TeamSetup.resumeStep(try entry(c["entry"]), hasBoard: s["hasBoard"]!, hasPeople: s["hasPeople"]!, hasDevices: s["hasDevices"]!)
            XCTAssertEqual(got.rawValue, c["expected"] as? String, c["name"] as? String ?? "")
        }
    }

    func testSlugCases() throws {
        for c in try cases("slugCases") {
            XCTAssertEqual(TeamSetup.slugPreview(try XCTUnwrap(c["input"] as? String)), c["expected"] as? String, c["name"] as? String ?? "")
        }
    }

    func testCopyFromCases() throws {
        for c in try cases("copyFromCases") {
            let got = TeamSetup.offersCopyFrom(
                linkedRepositories: try XCTUnwrap(c["linkedRepositories"] as? Int), sharedDevices: try XCTUnwrap(c["sharedDevices"] as? Int)
            )
            XCTAssertEqual(got, c["expected"] as? Bool, c["name"] as? String ?? "")
        }
    }

    func testEmailCases() throws {
        for c in try cases("emailCases") {
            let got = TeamSetup.parseInviteEmails(try XCTUnwrap(c["input"] as? String), existing: try XCTUnwrap(c["existing"] as? [String]))
            XCTAssertEqual(got, c["expected"] as? [String], c["name"] as? String ?? "")
        }
    }

    func testLabelCases() throws {
        for c in try cases("labelCases") {
            let step = try XCTUnwrap(TeamSetup.Step(rawValue: try XCTUnwrap(c["step"] as? String)))
            XCTAssertEqual(TeamSetup.primaryLabel(step, count: try XCTUnwrap(c["count"] as? Int)), c["expected"] as? String, c["name"] as? String ?? "")
        }
    }

    func testPeopleNavCases() throws {
        for c in try cases("peopleNavCases") {
            let expected = try XCTUnwrap(c["expected"] as? [String: Any])
            let got = TeamSetup.peopleNav(count: try XCTUnwrap(c["count"] as? Int), linkCopied: try XCTUnwrap(c["linkCopied"] as? Bool))
            XCTAssertEqual(got, TeamSetup.PeopleNav(primary: expected["primary"] as? String, skip: try XCTUnwrap(expected["skip"] as? Bool)), c["name"] as? String ?? "")
        }
    }

    func testDeviceCases() throws {
        for c in try cases("deviceCases") {
            let devices = try XCTUnwrap(c["devices"] as? [Object]).map { d in
                TeamSetup.Device(
                    deviceId: d["deviceId"] as! String, label: d["label"] as! String, kind: d["kind"] as! String,
                    platform: d["platform"] as? String, online: d["online"] as! Bool, sharedTeamIds: d["sharedTeamIds"] as! [String],
                    sandbox: d["sandbox"] as! Bool, sandboxDecided: d["sandboxDecided"] as! Bool, sandboxReady: d["sandboxReady"] as! Bool
                )
            }
            let got = TeamSetup.deviceRows(
                teamId: try XCTUnwrap(c["teamId"] as? String), sourceTeamId: c["sourceTeamId"] as? String,
                devices: devices, ticked: c["ticked"] as? [String]
            )
            let expected = try XCTUnwrap(c["expected"] as? [Object]).map { e in
                TeamSetup.DeviceRow(
                    deviceId: e["deviceId"] as! String, checked: e["checked"] as! Bool,
                    badge: (e["badge"] as? String).flatMap(DeviceSandbox.Badge.init(rawValue:))
                )
            }
            XCTAssertEqual(got, expected, c["name"] as? String ?? "")
        }
    }

    func testDoneCases() throws {
        for c in try cases("doneCases") {
            let r = try XCTUnwrap(c["result"] as? Object)
            let board = (r["board"] as? Object).map {
                TeamSetup.Result.Board(prefix: $0["prefix"] as! String, repository: $0["repository"] as? String)
            }
            let devices = try XCTUnwrap(r["devices"] as? [Object]).map {
                TeamSetup.Result.SharedDevice(label: $0["label"] as! String, badge: ($0["badge"] as? String).flatMap(DeviceSandbox.Badge.init(rawValue:)))
            }
            let result = TeamSetup.Result(team: r["team"] as! String, board: board, invites: r["invites"] as! Int, devices: devices)
            let expected = try XCTUnwrap(c["expected"] as? [Object]).map {
                TeamSetup.DoneRow(title: $0["title"] as! String, subtitle: $0["subtitle"] as? String)
            }
            XCTAssertEqual(TeamSetup.doneRows(try entry(c["entry"]), result), expected, c["name"] as? String ?? "")
        }
    }
}
