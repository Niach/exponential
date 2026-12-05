@testable import ExpCore
import Foundation
import XCTest

// #EXP-2362: packages/domain-contract/fixtures/cloud-device.json, every case
// list (TS `cloud-device.test.ts`, desktop, Android), the constants and the copy.
final class CloudDeviceFixtureTests: XCTestCase {
    typealias Object = [String: Any]

    private func fixture() throws -> Object {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/cloud-device.json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? Object)
    }

    private func cases(_ key: String) throws -> [Object] {
        let all = try XCTUnwrap(try fixture()[key] as? [Object], key)
        XCTAssertFalse(all.isEmpty, key)
        return all
    }

    private func str(_ c: Object, _ key: String) throws -> String { try XCTUnwrap(c[key] as? String, key) }
    private func opt(_ c: Object, _ key: String) -> String? { c[key] as? String }
    private func bool(_ c: Object, _ key: String) throws -> Bool { try XCTUnwrap(c[key] as? Bool, key) }
    private func int(_ c: Object, _ key: String) throws -> Int { try XCTUnwrap((c[key] as? NSNumber)?.intValue, key) }
    private func int64(_ c: Object, _ key: String) throws -> Int64 { try XCTUnwrap((c[key] as? NSNumber)?.int64Value, key) }
    private func double(_ c: Object, _ key: String) throws -> Double { try XCTUnwrap((c[key] as? NSNumber)?.doubleValue, key) }
    private func name(_ c: Object) -> String { c["name"] as? String ?? "" }

    func testTheConstantsAndTheCopy() throws {
        let f = try fixture()
        XCTAssertEqual(CloudDevice.states, f["states"] as? [String])
        let tiers = try XCTUnwrap(f["tiers"] as? [String: Object])
        XCTAssertEqual(Set(tiers.keys), Set(CloudDevice.tiers.keys))
        for (key, t) in tiers {
            let want = CloudDevice.Tier(
                label: try str(t, "label"), vcpu: try int(t, "vcpu"), vcpuBurst: try int(t, "vcpuBurst"), ramGb: try int(t, "ramGb"),
                diskGb: try int64(t, "diskGb"), activeHours: try int64(t, "activeHours"), sessions: try int(t, "sessions"),
                egressMbit: try int(t, "egressMbit"), egressMonthGb: try int64(t, "egressMonthGb")
            )
            XCTAssertEqual(CloudDevice.tiers[key], want, key)
        }
        XCTAssertEqual(CloudDevice.throttleMbit, try int(f, "throttleMbit"))
        XCTAssertEqual(CloudDevice.idleSuspendMinutes, try int(f, "idleSuspendMinutes"))
        XCTAssertEqual(CloudDevice.installTokenMinutes, try int(f, "installTokenMinutes"))
        XCTAssertEqual(CloudDevice.hostLostMinutes, try int(f, "hostLostMinutes"))
        let restoreRetry = try XCTUnwrap(f["restoreRetry"] as? Object)
        XCTAssertEqual(CloudDevice.restoreBackoffMinutes, restoreRetry["backoffMinutes"] as? [Int])
        XCTAssertEqual(CloudDevice.transitions, f["transitions"] as? [String: [String: String]])
        XCTAssertEqual(CloudDevice.actions, f["actions"] as? [String: [String]])
        XCTAssertEqual(CloudDevice.actionTargets, f["actionTargets"] as? [String: String])
        XCTAssertEqual(CloudDevice.bootsFrom, f["bootsFrom"] as? [String: [String]])
        let refusals = try XCTUnwrap(f["refusals"] as? [String: [String: String]])
        XCTAssertEqual(CloudDevice.refusals, refusals.mapValues { CloudDevice.Refusal(code: $0["code"]!, copy: $0["copy"]!) })
        XCTAssertEqual(CloudDevice.wakeTriggers, f["wakeTriggers"] as? [String])
        let steps = try XCTUnwrap(f["createSteps"] as? [[String: String]])
        XCTAssertEqual(CloudDevice.createSteps.map { [$0.key, $0.label] }, steps.map { [$0["key"]!, $0["label"]!] })
        let menu = try XCTUnwrap(f["menu"] as? [Object])
        XCTAssertEqual(CloudDevice.menu.map { "\($0.key)|\($0.label)|\($0.destructive)" }, try menu.map { "\(try str($0, "key"))|\(try str($0, "label"))|\(try bool($0, "destructive"))" })
        let badges = try XCTUnwrap(f["badges"] as? [String: [String: String]])
        XCTAssertEqual(CloudDevice.badges, badges.mapValues { CloudDevice.Badge(label: $0["label"]!, tone: $0["tone"]!) })
        XCTAssertEqual(CloudDevice.kindIcons, f["kindIcons"] as? [String: String])
        let c = CloudDevice.Copy.self
        let ours: [String: String] = [
            "title": c.title, "usage": c.usage, "activeHours": c.activeHours, "disk": c.disk, "sessions": c.sessions,
            "hoursValue": c.hoursValue, "diskValue": c.diskValue, "sessionsValue": c.sessionsValue, "hoursUsedUp": c.hoursUsedUp,
            "upgrade": c.upgrade, "ownAccount": c.ownAccount, "queued": c.queued,
            "resetTitle": c.resetTitle, "resetBody": c.resetBody, "resetConfirm": c.resetConfirm,
            "deleteTitle": c.deleteTitle, "deleteBody": c.deleteBody, "deleteConfirm": c.deleteConfirm,
            "create": c.create, "tierSpec": c.tierSpec, "firstPrompt": c.firstPrompt,
        ]
        XCTAssertEqual(ours, f["copy"] as? [String: String])
        XCTAssertTrue(DomainContract.deviceKindValues.contains("cloud"))
        XCTAssertEqual(CloudDevice.defaultTier, try str(f, "defaultTier"))
        let starter = try XCTUnwrap(f["starter"] as? [String: String])
        XCTAssertEqual(
            starter,
            ["name": CloudDevice.Starter.name, "defaultBranch": CloudDevice.Starter.defaultBranch, "remote": CloudDevice.Starter.remote]
        )
        var specimen = try XCTUnwrap(f["specimen"] as? Object)
        XCTAssertEqual(CloudDevice.Specimen.starterRemote, specimen.removeValue(forKey: "starterRemote") as? String)
        XCTAssertEqual(Set(specimen.keys), Set(CloudDevice.Specimen.all.keys))
        for (key, value) in specimen {
            let want: CloudDevice.View? = try (value as? Object).map {
                CloudDevice.View(
                    tier: try str($0, "tier"), state: try str($0, "state"), queued: try bool($0, "queued"), step: opt($0, "step"),
                    activeSeconds: try int64($0, "activeSeconds"), diskBytes: try int64($0, "diskBytes"),
                    busySessions: try int($0, "busySessions"), periodEnd: try str($0, "periodEnd")
                )
            }
            XCTAssertEqual(CloudDevice.Specimen.all[key] ?? nil, want, key)
        }
    }

    func testTransitionCases() throws {
        for c in try cases("transitionCases") {
            XCTAssertEqual(CloudDevice.transition(state: try str(c, "state"), event: try str(c, "event")), opt(c, "expected"), name(c))
        }
    }

    func testRestoreCases() throws {
        for c in try cases("restoreCases") {
            let e = try XCTUnwrap(c["expected"] as? Object)
            let want = CloudDevice.RestoreVerdict(verdict: try str(e, "verdict"), afterMinutes: (e["afterMinutes"] as? NSNumber)?.intValue)
            XCTAssertEqual(CloudDevice.restoreRetry(failures: try int(c, "failures")), want, name(c))
        }
    }

    func testActionCases() throws {
        for c in try cases("actionCases") {
            let input = CloudDevice.ActionInput(
                action: try str(c, "action"), caller: try str(c, "caller"), state: opt(c, "state"), entitled: try bool(c, "entitled"),
                hoursLeft: try bool(c, "hoursLeft"), capacity: try bool(c, "capacity"), periodEnd: try str(c, "periodEnd")
            )
            let e = try XCTUnwrap(c["expected"] as? Object)
            let want: CloudDevice.ActionResult = try bool(e, "ok")
                ? .ok(state: try str(e, "state"), queued: try bool(e, "queued"))
                : .refused(refusal: try str(e, "refusal"), code: try str(e, "code"), message: try str(e, "message"))
            XCTAssertEqual(CloudDevice.cloudAction(input), want, name(c))
        }
    }

    func testWakeCases() throws {
        for c in try cases("wakeCases") {
            XCTAssertEqual(CloudDevice.wakes(try str(c, "trigger")), try bool(c, "expected"), name(c))
        }
    }

    func testSuspendCases() throws {
        for c in try cases("suspendCases") {
            let got = CloudDevice.suspendDue(
                state: try str(c, "state"), tier: try str(c, "tier"), busySessions: try int(c, "busySessions"),
                lastActiveAt: try str(c, "lastActiveAt"), now: try str(c, "now"), activeSeconds: try int64(c, "activeSeconds")
            )
            XCTAssertEqual(got, opt(c, "expected"), name(c))
        }
    }

    func testSessionCases() throws {
        for c in try cases("sessionCases") {
            XCTAssertEqual(CloudDevice.sessionStart(tier: try str(c, "tier"), busySessions: try int(c, "busySessions")), try str(c, "expected"), name(c))
        }
    }

    func testActiveCases() throws {
        for c in try cases("activeCases") {
            let spans = try XCTUnwrap(c["spans"] as? [Object]).map {
                CloudDevice.Span(state: $0["state"] as! String, from: $0["from"] as! String, to: $0["to"] as? String)
            }
            XCTAssertEqual(
                CloudDevice.activeSeconds(spans: spans, periodStart: try str(c, "periodStart"), now: try str(c, "now")),
                try int64(c, "expected"), name(c)
            )
        }
    }

    func testPeriodAndLabelCases() throws {
        for c in try cases("periodCases") {
            XCTAssertEqual(CloudDevice.periodEnd(try str(c, "periodStart")), try str(c, "expected"), name(c))
        }
        for c in try cases("labelCases") {
            XCTAssertEqual(CloudDevice.resetsLabel(try str(c, "date")), try str(c, "expected"), name(c))
        }
    }

    func testEgressCases() throws {
        for c in try cases("egressCases") {
            XCTAssertEqual(CloudDevice.egressMbit(tier: try str(c, "tier"), bytes: try int64(c, "bytes")), try int(c, "expected"), name(c))
        }
    }

    func testUsageCases() throws {
        for c in try cases("usageCases") {
            let want = try XCTUnwrap(c["expected"] as? [Object]).map {
                CloudDevice.UsageRow(
                    key: try str($0, "key"), label: try str($0, "label"), value: try str($0, "value"),
                    fraction: try double($0, "fraction"), tone: try str($0, "tone")
                )
            }
            let got = CloudDevice.usageRows(
                tier: try str(c, "tier"), activeSeconds: try int64(c, "activeSeconds"), diskBytes: try int64(c, "diskBytes"),
                busySessions: try int(c, "busySessions")
            )
            XCTAssertEqual(got, want, name(c))
        }
    }

    func testAlertCases() throws {
        for c in try cases("alertCases") {
            let want = try (c["expected"] as? Object).map { e in
                CloudDevice.LimitAlert(
                    title: try str(e, "title"),
                    actions: try XCTUnwrap(e["actions"] as? [[String: String]]).map { CloudDevice.AlertAction(key: $0["key"]!, label: $0["label"]!) }
                )
            }
            let got = CloudDevice.limitAlert(tier: try str(c, "tier"), activeSeconds: try int64(c, "activeSeconds"), periodEnd: try str(c, "periodEnd"))
            XCTAssertEqual(got, want, name(c))
        }
    }

    func testBadgeCases() throws {
        for c in try cases("badgeCases") {
            let want = (c["expected"] as? [String: String]).map { CloudDevice.Badge(label: $0["label"]!, tone: $0["tone"]!) }
            XCTAssertEqual(CloudDevice.stateBadge(state: try str(c, "state"), queued: try bool(c, "queued")), want, name(c))
        }
    }

    func testProgressCases() throws {
        for c in try cases("progressCases") {
            let e = try XCTUnwrap(c["expected"] as? Object)
            let want = CloudDevice.CreateProgress(
                value: try double(e, "value"),
                steps: try XCTUnwrap(e["steps"] as? [Object]).map {
                    CloudDevice.ProgressStep(key: try str($0, "key"), label: try str($0, "label"), status: try str($0, "status"), detail: $0["detail"] as? String)
                }
            )
            XCTAssertEqual(CloudDevice.createProgress(state: try str(c, "state"), step: opt(c, "step"), queued: try bool(c, "queued")), want, name(c))
        }
    }

    func testMenuCases() throws {
        for c in try cases("menuCases") {
            let want = try XCTUnwrap(c["expected"] as? [Object]).map {
                CloudDevice.MenuItem(key: try str($0, "key"), label: try str($0, "label"), destructive: try bool($0, "destructive"), enabled: try bool($0, "enabled"))
            }
            XCTAssertEqual(CloudDevice.menuItems(state: try str(c, "state")), want, name(c))
        }
    }

    func testKindCases() throws {
        for c in try cases("kindCases") {
            XCTAssertEqual(CloudDevice.kindIcon(try str(c, "kind")), try str(c, "expected"), name(c))
        }
    }

    func testTierRowCases() throws {
        for c in try cases("tierRowCases") {
            let want = try XCTUnwrap(c["expected"] as? [Object]).map {
                CloudDevice.TierRow(key: try str($0, "key"), label: try str($0, "label"), spec: try str($0, "spec"), selected: try bool($0, "selected"))
            }
            XCTAssertEqual(CloudDevice.tierRows(selected: opt(c, "selected")), want, name(c))
        }
    }

    func testCardCases() throws {
        for c in try cases("cardCases") {
            XCTAssertEqual(
                CloudDevice.createCard(state: opt(c, "state"), step: opt(c, "step"), firstPrompt: try bool(c, "firstPrompt")),
                try str(c, "expected"), name(c)
            )
        }
    }

    // #EXP-2372: zero-setup onboarding.

    func testFirstPromptCases() throws {
        for c in try cases("firstPromptCases") {
            XCTAssertEqual(
                CloudDevice.firstPrompt(starterRepositoryId: opt(c, "starterRepositoryId"), sessions: try int(c, "sessions")),
                try bool(c, "expected"), name(c)
            )
        }
    }

    func testStepCases() throws {
        for c in try cases("stepCases") {
            XCTAssertEqual(
                CloudDevice.nextStep(step: opt(c, "step"), event: try str(c, "event"), starterTeam: try bool(c, "starterTeam")),
                opt(c, "expected"), name(c)
            )
        }
    }

    func testStarterCases() throws {
        for c in try cases("starterCases") {
            XCTAssertEqual(CloudDevice.starterRemote(teamSlug: try str(c, "team")), try str(c, "expected"), name(c))
        }
    }

    func testPlanCases() throws {
        for c in try cases("planCases") {
            XCTAssertEqual(
                CloudDevice.planStep(entitled: try bool(c, "entitled"), trialOffered: try bool(c, "trialOffered")),
                try bool(c, "expected"), name(c)
            )
        }
    }

    func testLoginCases() throws {
        for c in try cases("loginCases") {
            XCTAssertEqual(
                CloudDevice.loginReachable(online: try bool(c, "online"), cloudState: opt(c, "cloudState")),
                try bool(c, "expected"), name(c)
            )
        }
    }

    func testSessionAlertCases() throws {
        for c in try cases("sessionAlertCases") {
            let cloud = try (c["cloud"] as? Object).map {
                (tier: try str($0, "tier"), activeSeconds: try int64($0, "activeSeconds"), periodEnd: try str($0, "periodEnd"))
            }
            let e = try XCTUnwrap(c["expected"] as? Object)
            let want = CloudDevice.SessionAlert(alert: opt(e, "alert"), sendDisabled: try bool(e, "sendDisabled"))
            XCTAssertEqual(CloudDevice.sessionAlert(cloud: cloud, weeklyAlert: try bool(c, "weeklyAlert")), want, name(c))
        }
    }

    func testPresenceCases() throws {
        for c in try cases("presenceCases") {
            let cloud = try (c["cloud"] as? Object).map { (state: try str($0, "state"), queued: try bool($0, "queued")) }
            let e = try XCTUnwrap(c["expected"] as? Object)
            let want = CloudDevice.Presence(
                online: try bool(e, "online"), muted: try bool(e, "muted"),
                badge: (e["badge"] as? [String: String]).map { CloudDevice.Badge(label: $0["label"]!, tone: $0["tone"]!) },
                pickable: try bool(e, "pickable")
            )
            XCTAssertEqual(CloudDevice.devicePresence(online: try bool(c, "online"), cloud: cloud), want, name(c))
        }
    }
}
