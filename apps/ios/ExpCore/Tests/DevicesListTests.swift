import Foundation
import XCTest
@testable import ExpCore

// A-16 / EXP-1560: the Devices page card, replayed ×4 against `devices-list.json`.
final class DevicesListTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/devices-list.json")
        return try XCTUnwrap(
            try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any]
        )
    }

    func testCopyMatchesTheFixture() throws {
        var copy = try XCTUnwrap(try fixture()["copy"] as? [String: Any])
        let status = try XCTUnwrap(copy.removeValue(forKey: "status") as? [String: String])
        XCTAssertEqual(status, [
            "needs_relogin": DevicesList.Copy.status(.needsRelogin),
            "signed_out": DevicesList.Copy.status(.signedOut),
            "limit": DevicesList.Copy.status(.limit),
        ])
        let declared: [String: String] = [
            "mine": DevicesList.Copy.mine,
            "team": DevicesList.Copy.team,
            "offline": DevicesList.Copy.offline,
            "noAccount": DevicesList.Copy.noAccount,
            "checking": DevicesList.Copy.checking,
            "addAccount": DevicesList.Copy.addAccount,
            "updateAvailable": DevicesList.Copy.updateAvailable,
            "updateQueued": DevicesList.Copy.updateQueued,
            "needsRelogin": DevicesList.Copy.needsRelogin,
            "signedOut": DevicesList.Copy.signedOut,
            "update": DevicesList.Copy.update,
            "signIn": DevicesList.Copy.signIn,
            "signInTitle": DevicesList.Copy.signInTitle,
            "signInWaiting": DevicesList.Copy.signInWaiting,
            "limitReached": DevicesList.Copy.limitReached,
            "deviceActions": DevicesList.Copy.deviceActions,
            "settings": DevicesList.Copy.settings,
            "removeFromTeam": DevicesList.Copy.removeFromTeam,
            "moreAccounts": DevicesList.Copy.moreAccounts,
            "longLivedRefused": DevicesList.Copy.longLivedRefused,
            "persistLogin": DevicesList.Copy.persistLogin,
            "renewPersistedLogin": DevicesList.Copy.renewPersistedLogin,
            "persistNote": DevicesList.Copy.persistNote,
            "persistedBrowser": DevicesList.Copy.persistedBrowser,
            "persistedToken": DevicesList.Copy.persistedToken,
        ]
        XCTAssertEqual(declared, try XCTUnwrap(copy as? [String: String]))
    }

    /// #EXP-2519: the device settings page's Danger zone copy.
    func testDangerZoneMatchesTheFixture() throws {
        let zone = try XCTUnwrap(try fixture()["dangerZone"] as? [String: Any])
        XCTAssertEqual(zone["band"] as? String, DevicesList.DangerZone.band)
        XCTAssertEqual(zone["text"] as? String, DevicesList.DangerZone.text)
        XCTAssertEqual(zone["button"] as? String, DevicesList.DangerZone.button)
    }

    /// EXP-1560: the card grid's geometry, and the column formula.
    func testCardMatchesTheFixture() throws {
        let card = try XCTUnwrap(try fixture()["card"] as? [String: Any])
        XCTAssertEqual((card["minWidth"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.minWidth))
        XCTAssertEqual((card["gap"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.gap))
        XCTAssertEqual((card["padding"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.padding))
        XCTAssertEqual((card["iconSize"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.iconSize))
        XCTAssertEqual((card["markSize"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.markSize))
        XCTAssertEqual(card["maxAccountIcons"] as? Int, DevicesList.Card.maxAccountIcons)
        XCTAssertEqual((card["deviceIconSize"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.deviceIconSize))
        XCTAssertEqual((card["panelGap"] as? NSNumber)?.doubleValue, Double(DevicesList.Card.panelGap))
        // A 390pt phone's section (16pt page padding each side) = 1 column.
        XCTAssertEqual(DevicesList.columns(width: 358), 1)
        XCTAssertEqual(DevicesList.columns(width: 1100), 3)
        XCTAssertEqual(DevicesList.columns(width: 0), 1)
    }

    /// EXP-1626: no renewal reminder, so no reminder window.
    func testNoRenewalReminderWindow() throws {
        XCTAssertNil(try fixture()["keepSignedIn"])
    }

    /// EXP-1560: `accountIcons` — five fit, a sixth folds behind `⋯`.
    func testAccountIconsReplay() throws {
        let cases = try XCTUnwrap(try fixture()["accountIcons"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let expect = try XCTUnwrap(testCase["expect"] as? [String: Any], name)
            let got = DevicesList.accountIcons(
                count: try XCTUnwrap(input["count"] as? Int, name),
                expanded: input["expanded"] as? Bool ?? false
            )
            XCTAssertEqual(got.visible, expect["visible"] as? Int, name)
            XCTAssertEqual(got.more, expect["more"] as? Bool, name)
        }
    }

    /// #EXP-1643: `accountPanelCases` — key absent = never touched, null =
    /// closed by hand, a key = the login opened last.
    func testAccountPanelCasesReplay() throws {
        let cases = try XCTUnwrap(try fixture()["accountPanelCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let loginKeys = try XCTUnwrap(testCase["loginKeys"] as? [String], name)
            let remembered: String?? = testCase.keys.contains("remembered")
                ? .some(testCase["remembered"] as? String)
                : .none
            XCTAssertEqual(
                DevicesList.openDeviceAccount(loginKeys: loginKeys, remembered: remembered),
                testCase["expect"] as? String,
                name
            )
        }
    }

    /// EXP-1560: `limitHit` reads FRESH windows only.
    func testLimitHitNeedsAFreshFullWindow() {
        let now = Date()
        let iso = ISO8601DateFormatter()
        let fresh = iso.string(from: now.addingTimeInterval(-60))
        let old = iso.string(from: now.addingTimeInterval(-3600))
        let full = [AgentUsageWindow(key: "session", label: "5h", percent: 100, resetsAt: nil)]
        let half = [AgentUsageWindow(key: "session", label: "5h", percent: 50, resetsAt: nil)]
        XCTAssertTrue(DevicesList.limitHit(AgentUsage(fetchedAt: fresh, windows: full), now: now))
        XCTAssertFalse(DevicesList.limitHit(AgentUsage(fetchedAt: fresh, windows: half), now: now))
        XCTAssertFalse(DevicesList.limitHit(AgentUsage(fetchedAt: old, windows: full), now: now))
        XCTAssertFalse(DevicesList.limitHit(AgentUsage(fetchedAt: fresh, stale: true, windows: full), now: now))
        XCTAssertFalse(DevicesList.limitHit(nil, now: now))
    }

    func testEveryCaseReplays() throws {
        let cases = try XCTUnwrap(try fixture()["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let expect = try XCTUnwrap(testCase["expect"] as? [String: Any], name)
            let logins = try XCTUnwrap(input["logins"] as? [[String: Any]], name).map { login in
                DevicesList.Login(
                    agent: login["agent"] as? String ?? "",
                    profileId: login["profileId"] as? String ?? "",
                    label: login["label"] as? String ?? "",
                    health: AgentAccountHealth.parse(login["health"] as? String),
                    limitHit: login["limitHit"] as? Bool ?? false,
                    tokenExpiresAt: login["tokenExpiresAt"] as? String
                )
            }
            let row = DevicesList.row(DevicesList.Input(
                online: input["online"] as? Bool ?? false,
                mine: input["mine"] as? Bool ?? false,
                server: input["server"] as? Bool ?? false,
                registered: input["registered"] as? Bool ?? false,
                outdated: input["outdated"] as? Bool ?? false,
                latest: input["latest"] as? String,
                updateQueued: input["updateQueued"] as? Bool ?? false,
                accountsReported: input["accountsReported"] as? Bool ?? false,
                logins: logins,
                now: try XCTUnwrap(DevicesList.parseIso(try XCTUnwrap(input["now"] as? String, name)), name)
            ))
            XCTAssertEqual(row.group.rawValue, expect["group"] as? String, name)
            XCTAssertEqual(row.noAccount, expect["noAccount"] as? Bool, name)
            let items = try XCTUnwrap(expect["attention"] as? [[String: Any]], name)
            XCTAssertEqual(row.attention.count, items.count, name)
            for (got, want) in zip(row.attention, items) {
                XCTAssertEqual(got.kind.rawValue, want["kind"] as? String, name)
                XCTAssertEqual(got.text, want["text"] as? String, name)
                XCTAssertEqual(got.action?.rawValue, want["action"] as? String, name)
                XCTAssertEqual(got.agent, want["agent"] as? String, name)
                XCTAssertEqual(got.profileId, want["profileId"] as? String, name)
                XCTAssertEqual(got.status?.rawValue, want["status"] as? String, name)
            }
        }
    }

    /// #EXP-2873: a signed-out device's line and alert (`signedOut`).
    func testSignedOutReplaysTheFixture() throws {
        let signedOut = try XCTUnwrap(try fixture()["signedOut"] as? [String: Any])
        let copy = try XCTUnwrap(signedOut["copy"] as? [String: Any])
        XCTAssertEqual(copy["session"] as? String, DevicesList.SignedOut.session)
        let lines = try XCTUnwrap(signedOut["lineCases"] as? [[String: Any]])
        XCTAssertFalse(lines.isEmpty)
        for entry in lines {
            let name = try XCTUnwrap(entry["name"] as? String)
            XCTAssertEqual(
                DevicesList.signedOutLine(
                    signedOut: try XCTUnwrap(entry["signedOut"] as? Bool, name),
                    mine: try XCTUnwrap(entry["mine"] as? Bool, name)
                ),
                entry["expect"] as? String, name
            )
        }
        let alerts = try XCTUnwrap(signedOut["alertCases"] as? [[String: Any]])
        XCTAssertFalse(alerts.isEmpty)
        for entry in alerts {
            let name = try XCTUnwrap(entry["name"] as? String)
            let expect = try XCTUnwrap(entry["expect"] as? [String: Any], name)
            let got = DevicesList.signedOutAlert(
                kind: try XCTUnwrap(entry["kind"] as? String, name), origin: entry["origin"] as? String ?? ""
            )
            XCTAssertEqual(got.title, expect["title"] as? String, name)
            XCTAssertEqual(got.body, expect["body"] as? String, name)
            XCTAssertEqual(got.command, expect["command"] as? String, name)
        }
    }

    /// #EXP-2582: the card's Saturated badge (`saturated.cases`).
    func testSaturatedBadgeReplaysTheFixture() throws {
        let saturated = try XCTUnwrap(try fixture()["saturated"] as? [String: Any])
        XCTAssertEqual(saturated["doctorKey"] as? String, DevicesList.Saturated.doctorKey)
        XCTAssertEqual((saturated["copy"] as? [String: String])?["label"], DevicesList.Saturated.label)
        let badge = try XCTUnwrap(saturated["badge"] as? [String: String])
        XCTAssertEqual(badge, ["variant": DevicesList.Saturated.variant, "icon": DevicesList.Saturated.icon])
        let cases = try XCTUnwrap(saturated["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for entry in cases {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let got = DevicesList.saturatedBadge(
                online: try XCTUnwrap(input["online"] as? Bool, name),
                doctorKeys: try XCTUnwrap(input["doctorKeys"] as? [String], name)
            )
            if let want = entry["badge"] as? [String: String] {
                XCTAssertEqual(got, DevicesList.Badge(text: want["text"]!, variant: want["variant"]!, icon: want["icon"]), name)
            } else {
                XCTAssertNil(got, name)
            }
        }
    }

    /// #EXP-2582: the Lanes section (`lanes.cases`), decoded through `DeviceDoctor` like the synced column.
    func testLaneRowsReplayTheFixture() throws {
        let lanes = try XCTUnwrap(try fixture()["lanes"] as? [String: Any])
        let copy = try XCTUnwrap(lanes["copy"] as? [String: String])
        XCTAssertEqual(copy, [
            "title": DevicesList.Lanes.title,
            "running": DevicesList.Lanes.running,
            "waiting": DevicesList.Lanes.waiting,
            "free": DevicesList.Lanes.free,
        ])
        let icons = try XCTUnwrap(lanes["icons"] as? [String: Any])
        XCTAssertEqual(icons["running"] as? String, DevicesList.Lanes.runningIcon)
        XCTAssertEqual(icons["waiting"] as? String, DevicesList.Lanes.waitingIcon)
        XCTAssertEqual(icons["free"] as? [String: String], DevicesList.Lanes.freeIcons)
        let cases = try XCTUnwrap(lanes["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for entry in cases {
            let name = entry["name"] as? String ?? "?"
            let input = try XCTUnwrap(entry["input"] as? [String: Any], name)
            let now = try XCTUnwrap(DevicesList.parseIso(try XCTUnwrap(input["now"] as? String, name)), name)
            let doctorJson = try JSONSerialization.data(withJSONObject: ["items": [], "lanes": input["lanes"] ?? NSNull()])
            let doctor = try XCTUnwrap(DeviceDoctor.decode(json: String(data: doctorJson, encoding: .utf8)), name)
            let got = DevicesList.laneRows(doctor.lanes, now: now)
            let expect = try XCTUnwrap(entry["expect"] as? [String: Any], name)
            XCTAssertEqual(got.count, expect["count"] as? Int, name)
            let rows = try XCTUnwrap(expect["rows"] as? [[String: Any]], name)
            XCTAssertEqual(got.rows.count, rows.count, name)
            for (row, want) in zip(got.rows, rows) {
                XCTAssertEqual(row.title, want["title"] as? String, name)
                XCTAssertEqual(row.subtitle, want["subtitle"] as? String, name)
                XCTAssertEqual(row.icon, want["icon"] as? String, name)
                XCTAssertEqual(row.meta, want["meta"] as? String, name)
                let badge = (want["badge"] as? [String: String]).map { DevicesList.Badge(text: $0["text"]!, variant: $0["variant"]!) }
                XCTAssertEqual(row.badge, badge, name)
            }
        }
    }

    /// #EXP-2582: an unreadable `doctor.lanes` draws no section; a malformed entry drops alone.
    func testLanesDecodeLeniently() {
        XCTAssertNil(DeviceDoctor.decode(json: #"{"items":[],"lanes":"nope"}"#)?.lanes)
        XCTAssertNil(DeviceDoctor.decode(json: #"{"items":[]}"#)?.lanes)
        XCTAssertEqual(
            DeviceDoctor.decode(json: #"{"items":[],"lanes":[{"state":"free"},{"class":"ios","state":"free"}]}"#)?.lanes,
            [DeviceDoctor.Lane(laneClass: "ios", state: "free")]
        )
    }

    /// The old IDE bug: an agent installed but never signed in (no profile)
    /// badges nothing — the device-level health folds profiles only.
    func testAnAgentWithoutProfilesBadgesNothing() {
        XCTAssertEqual(AgentAccountsRows.deviceHealth([], deviceId: "mint"), .unknown)
        XCTAssertNil(AgentAccountsRows.deviceHealth([], deviceId: "mint").badgeLabel)
    }
}
