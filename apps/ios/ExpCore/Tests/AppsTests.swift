import Foundation
import XCTest
@testable import ExpCore

// VAPP-110: Exponential apps, locked ×4 against
// packages/domain-contract/fixtures/apps.json (TS `apps.test.ts`, desktop
// `domain::apps`, Android `AppsTest`): the copy, the
// panes, the preview frame and the test ids are pinned; `slugifyCases`,
// `versionLabelCases`, `sortAppsCases`, `templateCases`, `automationRowCases` and `webhookRowCases` replay. The caps pin to
// `contract.json` `apps`. The `exp:` source derivations pin to the web host.
final class AppsTests: XCTestCase {
    private func repoFile(_ path: String) throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent(path)
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func fixture() throws -> [String: Any] {
        try repoFile("packages/domain-contract/fixtures/apps.json")
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    func testCopyMatchesTheFixture() throws {
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: Any])
        let flat: [String: String] = [
            "nav": Apps.Copy.nav, "title": Apps.Copy.title, "newApp": Apps.Copy.newApp,
            "untitled": Apps.Copy.untitled, "import": Apps.Copy.import,
            "version": Apps.Copy.version, "noVersion": Apps.Copy.noVersion,
            "versions": Apps.Copy.versions, "head": Apps.Copy.head, "noNote": Apps.Copy.noNote,
            "byAgent": Apps.Copy.byAgent, "viewing": Apps.Copy.viewing, "exitPreview": Apps.Copy.exitPreview, "restore": Apps.Copy.restore,
            "restored": Apps.Copy.restored, "restoredNote": Apps.Copy.restoredNote,
            "live": Apps.Copy.live, "publishDraft": Apps.Copy.publishDraft, "publishVersion": Apps.Copy.publishVersion,
            "published": Apps.Copy.published,
            "publishedToast": Apps.Copy.publishedToast, "publishNothing": Apps.Copy.publishNothing,
            "migrating": Apps.Copy.migrating, "migratingOf": Apps.Copy.migratingOf, "migrationFailed": Apps.Copy.migrationFailed,
            "rollbackTitle": Apps.Copy.rollbackTitle, "rollbackBody": Apps.Copy.rollbackBody,
            "empty": Apps.Copy.empty,
            "chatEmpty": Apps.Copy.chatEmpty, "previewEmpty": Apps.Copy.previewEmpty,
            "versionsEmpty": Apps.Copy.versionsEmpty, "draftPlaceholder": Apps.Copy.draftPlaceholder,
            "starterTitle": Apps.Copy.starterTitle,
            "composerPlaceholder": Apps.Copy.composerPlaceholder, "noDevice": Apps.Copy.noDevice,
            "namePlaceholder": Apps.Copy.namePlaceholder, "descriptionPlaceholder": Apps.Copy.descriptionPlaceholder,
            "deleteTitle": Apps.Copy.deleteTitle,
            "deleteBody": Apps.Copy.deleteBody, "delete": Apps.Copy.delete,
            "settingsTitle": Apps.Copy.settingsTitle,
            "records": Apps.Copy.records,
            "recordsOne": Apps.Copy.recordsOne, "recordsOf": Apps.Copy.recordsOf,
            "recordsNone": Apps.Copy.recordsNone, "preview": Apps.Copy.preview,
            "runEmpty": Apps.Copy.runEmpty,
            "needsUpdate": Apps.Copy.needsUpdate, "needsUpdateVersion": Apps.Copy.needsUpdateVersion,
        ]
        // Every string key of `copy`, both ways.
        let strings = copy.compactMapValues { $0 as? String }
        XCTAssertEqual(strings, flat)
        XCTAssertEqual(copy["menu"] as? [String: String], [
            "versions": Apps.Copy.Menu.versions, "settings": Apps.Copy.Menu.settings,
            "export": Apps.Copy.Menu.export, "delete": Apps.Copy.Menu.delete,
            "edit": Apps.Copy.Menu.edit,
        ])
        XCTAssertEqual(copy["starters"] as? [String], Apps.Copy.starters)
        XCTAssertEqual(copy["tabs"] as? [String: String], [
            "chat": Apps.Copy.Tabs.chat, "preview": Apps.Copy.Tabs.preview, "data": Apps.Copy.Tabs.data,
            "versions": Apps.Copy.Tabs.versions, "settings": Apps.Copy.Tabs.settings,
        ])
        let automationsCopy = try XCTUnwrap(copy["automations"] as? [String: Any])
        XCTAssertEqual(automationsCopy["pausedReasons"] as? [String: String], Apps.Copy.Automations.pausedReasons)
        XCTAssertEqual(automationsCopy.filter { $0.key != "pausedReasons" } as? [String: String], [
            "title": Apps.Copy.Automations.title, "schedule": Apps.Copy.Automations.schedule,
            "scheduleZone": Apps.Copy.Automations.scheduleZone, "create": Apps.Copy.Automations.create,
            "update": Apps.Copy.Automations.update, "delete": Apps.Copy.Automations.delete,
            "event": Apps.Copy.Automations.event, "webhook": Apps.Copy.Automations.webhook,
            "paused": Apps.Copy.Automations.paused,
            "failed": Apps.Copy.Automations.failed, "ok": Apps.Copy.Automations.ok,
            "never": Apps.Copy.Automations.never, "runsAs": Apps.Copy.Automations.runsAs,
            "dropped": Apps.Copy.Automations.dropped, "droppedOne": Apps.Copy.Automations.droppedOne,
        ])
        XCTAssertEqual(copy["webhooks"] as? [String: String], [
            "title": Apps.Copy.Webhooks.title, "ready": Apps.Copy.Webhooks.ready,
            "unsigned": Apps.Copy.Webhooks.unsigned, "copyUrl": Apps.Copy.Webhooks.copyUrl,
            "copied": Apps.Copy.Webhooks.copied, "mint": Apps.Copy.Webhooks.mint,
            "rotate": Apps.Copy.Webhooks.rotate, "secret": Apps.Copy.Webhooks.secret,
            "copySecret": Apps.Copy.Webhooks.copySecret,
        ])
        XCTAssertEqual(Apps.Copy.viewing(2), "Viewing v2")
        XCTAssertEqual(Apps.publishLabel(1), "Publish v1")
        XCTAssertEqual(Apps.restoreLabel(1), "Restore v1 as draft")
        XCTAssertEqual(Apps.needsUpdateLabel(1), "v1 needs an update")
        XCTAssertEqual(Apps.Copy.restored(1, as: 4), "Restored v1 as v4")
        XCTAssertEqual(Apps.Copy.publishedToast(3), "Published v3")
        XCTAssertEqual(Apps.Copy.deleteTitle("Team dashboard"), "Delete Team dashboard?")
    }

    func testPanesPreviewAndTestIdsMatchTheFixture() throws {
        let fixture = try fixture()
        // Exponential ships no built-in apps (2026-10-24).
        XCTAssertNil(fixture["builtin"])
        XCTAssertEqual(fixture["panes"] as? [String: Double], [
            "chat": Apps.Panes.chat, "preview": Apps.Panes.preview,
            "chatMinWidth": Apps.Panes.chatMinWidth, "breakpoint": Apps.Panes.breakpoint,
        ])
        XCTAssertEqual(fixture["start"] as? [String: Double], ["maxWidth": Apps.Start.maxWidth])
        let preview = try XCTUnwrap(fixture["preview"] as? [String: Any])
        XCTAssertEqual(preview["radius"] as? Double, Apps.Preview.radius)
        XCTAssertEqual(preview["padding"] as? Double, Apps.Preview.padding)
        XCTAssertEqual(preview["surfaceId"] as? String, Apps.Preview.surfaceId)
        // VAPP-179: the preview toolbar (web ≥ md + desktop; phones have
        // none, so its frames are pinned here only as keys).
        XCTAssertEqual(Set(preview.keys), ["radius", "padding", "surfaceId", "$comment", "frames", "defaultFrame", "phoneWidth"])
        XCTAssertEqual(fixture["testIds"] as? [String: String], [
            "list": Apps.TestIds.list, "row": Apps.TestIds.row, "newApp": Apps.TestIds.newApp,
            "editor": Apps.TestIds.editor, "chat": Apps.TestIds.chat, "preview": Apps.TestIds.preview,
            "versions": Apps.TestIds.versions, "versionRow": Apps.TestIds.versionRow, "tabs": Apps.TestIds.tabs,
            "composer": Apps.TestIds.composer, "viewing": Apps.TestIds.viewing,
            "importApp": Apps.TestIds.importApp, "starter": Apps.TestIds.starter,
            "menu": Apps.TestIds.menu, "settings": Apps.TestIds.settings,
            "versionPreview": Apps.TestIds.versionPreview, "versionRestore": Apps.TestIds.versionRestore,
            "publish": Apps.TestIds.publish, "versionPublish": Apps.TestIds.versionPublish,
            "data": Apps.TestIds.data,
            "previewToolbar": Apps.TestIds.previewToolbar, "previewFrame": Apps.TestIds.previewFrame,
            "previewTemplate": Apps.TestIds.previewTemplate, "previewRunAs": Apps.TestIds.previewRunAs,
            "automations": Apps.TestIds.automations, "automationRow": Apps.TestIds.automationRow,
            "webhooks": Apps.TestIds.webhooks, "webhookRow": Apps.TestIds.webhookRow,
            "webhookSecret": Apps.TestIds.webhookSecret,
            "previewScreens": Apps.TestIds.previewScreens,
            "start": Apps.TestIds.start, "exitPreview": Apps.TestIds.exitPreview,
            "run": Apps.TestIds.run, "runMenu": Apps.TestIds.runMenu, "newMenu": Apps.TestIds.newMenu,
            "accounts": Apps.TestIds.accounts, "importUpstreams": Apps.TestIds.importUpstreams, "importUpstream": Apps.TestIds.importUpstream,
            "accountRow": Apps.TestIds.accountRow,
            "mcpTools": Apps.TestIds.mcpTools, "mcpToolRow": Apps.TestIds.mcpToolRow,
            "policies": Apps.TestIds.policies, "policyRow": Apps.TestIds.policyRow,
            "eventsTab": Apps.TestIds.eventsTab, "recentRuns": Apps.TestIds.recentRuns, "runRow": Apps.TestIds.runRow,
        ])
        // VAPP-177: the floating layout and its chat card are gone.
        XCTAssertNil(fixture["layout"])
        XCTAssertNil(fixture["layoutCases"])
        XCTAssertNil(fixture["dockCard"])
        XCTAssertNil(fixture["chatCardCases"])
    }

    func testCapsMatchTheContract() throws {
        let apps = try XCTUnwrap(try repoFile("packages/domain-contract/contract.json")["apps"] as? [String: Any])
        XCTAssertEqual(apps["slugMax"] as? Int, Apps.slugMax)
        XCTAssertEqual(apps["nameMax"] as? Int, Apps.nameMax)
        XCTAssertEqual(apps["descriptionMax"] as? Int, Apps.descriptionMax)
        XCTAssertEqual(apps["noteMax"] as? Int, Apps.noteMax)
        XCTAssertEqual(apps["packageMaxBytes"] as? Int, Apps.packageMaxBytes)
        XCTAssertEqual(apps["templateMaxComponents"] as? Int, Apps.templateMaxComponents)
        XCTAssertEqual(apps["slugPattern"] as? String, Apps.slugPattern)
        XCTAssertEqual(apps["kindPattern"] as? String, Apps.kindPattern)
        XCTAssertEqual(apps["recordMaxBytes"] as? Int, Apps.recordMaxBytes)
        XCTAssertEqual(apps["recordKindsMax"] as? Int, Apps.recordKindsMax)
    }

    func testSlugifyCases() throws {
        for item in try cases("slugifyCases") {
            let name = try XCTUnwrap(item["name"] as? String)
            let taken = item["taken"] as? [String] ?? []
            XCTAssertEqual(Apps.slugify(name, taken: taken), item["slug"] as? String, name)
        }
    }

    func testSlugsMatchTheContractPattern() throws {
        let pattern = try NSRegularExpression(pattern: Apps.slugPattern)
        for item in try cases("slugifyCases") {
            let slug = Apps.slugify(try XCTUnwrap(item["name"] as? String), taken: item["taken"] as? [String] ?? [])
            XCTAssertNotNil(pattern.firstMatch(in: slug, range: NSRange(slug.startIndex..., in: slug)), slug)
        }
    }

    func testVersionLabelCases() throws {
        for item in try cases("versionLabelCases") {
            let head = try XCTUnwrap(item["headVersion"] as? Int)
            XCTAssertEqual(Apps.versionLabel(head), item["label"] as? String)
        }
    }

    // #VAPP-256: `rollbackWarns` replays `rollbackCases`.
    func testRollbackCases() throws {
        let block = try XCTUnwrap(try fixture()["rollbackCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let rows = try XCTUnwrap(item["rows"] as? [[String: Any]]).map { (number: $0["number"] as? Int ?? 0, migrationState: $0["migrationState"] as? String) }
            XCTAssertEqual(
                Apps.rollbackWarns(published: try XCTUnwrap(item["published"] as? Int), target: try XCTUnwrap(item["target"] as? Int), rows: rows),
                item["warns"] as? Bool,
                item["name"] as? String ?? ""
            )
        }
        XCTAssertEqual(Apps.Copy.rollbackTitle(2), "Roll back to v2?")
    }

    // eApps R8 (#VAPP-233): `versionMigration` replays `migrationCases`.
    func testMigrationCases() throws {
        let block = try XCTUnwrap(try fixture()["migrationCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let row = try XCTUnwrap(item["row"] as? [String: Any])
            let got = Apps.versionMigration(state: row["migrationState"] as? String, total: row["migrationTotal"] as? Int ?? 0, done: row["migrationDone"] as? Int ?? 0, error: row["migrationError"] as? String)
            XCTAssertEqual(got, item["expected"] as? String, item["name"] as? String ?? "")
        }
    }

    // eApps V1 (#VAPP-210): `shownVersion`, `canPublish`, `grantVersion`,
    // `listPill`, `editorPill`, `publishDraftLabel` and `versionRow` replay `publishCases`.
    func testPublishCases() throws {
        let block = try XCTUnwrap(try fixture()["publishCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let name = item["name"] as? String ?? ""
            let raw = try XCTUnwrap(item["app"] as? [String: Any])
            let app = Apps.Versions(
                headVersion: try XCTUnwrap(raw["headVersion"] as? Int),
                publishedVersion: try XCTUnwrap(raw["publishedVersion"] as? Int)
            )
            let editing = try XCTUnwrap(item["editing"] as? Bool)
            let viewing = item["viewing"] as? Int
            XCTAssertEqual(Apps.shownVersion(app, editing: editing, viewing: viewing), item["shown"] as? Int, name)
            XCTAssertEqual(Apps.canPublish(app), item["canPublish"] as? Bool, name)
            XCTAssertEqual(Apps.grantVersion(app), item["grant"] as? Int, name)
            XCTAssertEqual(Apps.listPill(app), item["pill"] as? String, name)
            XCTAssertEqual(Apps.editorPill(app), try XCTUnwrap(item["editorPill"] as? String, name), name)
            XCTAssertNotNil(item["publishLabel"], name)
            XCTAssertEqual(Apps.publishDraftLabel(app), item["publishLabel"] as? String, name)
            let rows = try XCTUnwrap(item["rows"] as? [[Any]])
            for row in rows {
                let number = try XCTUnwrap(row[0] as? Int)
                XCTAssertEqual(Apps.versionRow(app, number: number).rawValue, row[1] as? String, "\(name) v\(number)")
            }
        }
    }

    // #VAPP-220: `automationRow` replays `automationRowCases`.
    // #FEED-204: `editorDevice` replays `editorDeviceCases` (+ #EXP-1849's `slot`).
    func testEditorDeviceCases() throws {
        for item in try cases("editorDeviceCases") {
            let root = item["root"] as? [String: Any]
            let candidates = try XCTUnwrap(item["candidates"] as? [[String: Any]]).map {
                (deviceId: $0["deviceId"] as? String ?? "", isDefault: $0["isDefault"] as? Bool ?? false)
            }
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            XCTAssertEqual(
                Apps.editorDevice(
                    rootStatus: root?["status"] as? String,
                    rootDeviceId: root?["deviceId"] as? String,
                    candidates: candidates,
                    remembered: item["remembered"] as? String,
                    slot: item["slot"] as? String
                ),
                Apps.EditorDeviceChoice(
                    deviceId: expected["deviceId"] as? String,
                    move: expected["move"] as? Bool ?? false
                ),
                item["name"] as? String ?? ""
            )
        }
    }

    // #EXP-1849 (`agentSlot`): the App settings' Agent group copy + test id,
    // the slot's empty = each member's own device, the team-shared picker.
    func testAgentSlot() throws {
        let block = try XCTUnwrap(try fixture()["agentSlot"] as? [String: Any])
        XCTAssertEqual(block["testId"] as? String, Apps.AgentSlot.testId)
        XCTAssertEqual(block["copy"] as? [String: String], [
            "title": Apps.AgentSlot.Copy.title,
            "runsOn": Apps.AgentSlot.Copy.runsOn,
            "eachMember": Apps.AgentSlot.Copy.eachMember,
        ])
        XCTAssertNil(Apps.AgentSlot.slot(nil))
        XCTAssertNil(Apps.AgentSlot.slot(""))
        XCTAssertEqual(Apps.AgentSlot.slot("build-server"), "build-server")
        XCTAssertEqual(Apps.AgentSlot.write(Apps.AgentSlot.eachMemberId), "")
        XCTAssertEqual(Apps.AgentSlot.write("build-server"), "build-server")
        XCTAssertEqual(
            Apps.AgentSlot.deviceIds(
                [
                    (deviceId: "mint", sharedTeamIds: []),
                    (deviceId: "build-server", sharedTeamIds: ["t1"]),
                    (deviceId: "other-team", sharedTeamIds: ["t2"]),
                ],
                teamId: "t1"
            ),
            ["build-server"]
        )
        // An empty slot never wins: the member's own device rule.
        XCTAssertEqual(
            Apps.editorDevice(
                rootStatus: nil, rootDeviceId: nil,
                candidates: [(deviceId: "mint", isDefault: true)], remembered: nil, slot: ""
            ),
            Apps.EditorDeviceChoice(deviceId: "mint", move: false)
        )
    }

    // #EXP-1729: `editorHeader` replays `editorHeaderCases` (the WHOLE
    // value); its copy pins.
    func testEditorHeaderCases() throws {
        let block = try XCTUnwrap(try fixture()["editorHeader"] as? [String: Any])
        XCTAssertEqual(block["copy"] as? [String: String], [
            "queued": Apps.EditorHeaderCopy.queued,
            "needsInput": Apps.EditorHeaderCopy.needsInput,
            "working": Apps.EditorHeaderCopy.working,
            "noDeviceOnline": Apps.EditorHeaderCopy.noDeviceOnline,
        ])
        for item in try cases("editorHeaderCases") {
            let root = (item["root"] as? [String: Any]).map {
                (
                    status: $0["status"] as? String ?? "",
                    busy: $0["busy"] as? Bool ?? false,
                    needsInput: $0["needsInput"] as? Bool ?? false
                )
            }
            let device = (item["device"] as? [String: Any]).map {
                (name: $0["name"] as? String ?? "", online: $0["online"] as? Bool ?? false)
            }
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            XCTAssertEqual(
                Apps.editorHeader(root: root, device: device),
                Apps.EditorHeader(
                    subtitle: try XCTUnwrap(expected["subtitle"] as? String),
                    tone: try XCTUnwrap(Apps.EditorHeaderTone(rawValue: expected["tone"] as? String ?? ""))
                ),
                item["name"] as? String ?? ""
            )
        }
    }

    func testAutomationRowCases() throws {
        let block = try XCTUnwrap(try fixture()["automationRowCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let name = item["name"] as? String ?? ""
            let raw = try XCTUnwrap(item["row"] as? [String: Any])
            let on = try XCTUnwrap(raw["on"] as? [String: Any])
            let trigger: Apps.AutomationTrigger
            if let schedule = on["schedule"] as? [String: Any] {
                trigger = .schedule(cron: try XCTUnwrap(schedule["cron"] as? String), tz: schedule["tz"] as? String)
            } else if let record = on["record"] as? [String: Any] {
                trigger = .record(kind: try XCTUnwrap(record["kind"] as? String), op: try XCTUnwrap(record["op"] as? String))
            } else if let webhook = on["webhook"] as? [String: Any] {
                trigger = .webhook(try XCTUnwrap(webhook["name"] as? String))
            } else {
                trigger = .event(try XCTUnwrap(on["event"] as? String))
            }
            let row = Apps.AutomationRowInput(
                name: try XCTUnwrap(raw["name"] as? String),
                on: trigger,
                paused: raw["paused"] as? String,
                lastStatus: raw["lastStatus"] as? String
            )
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            let result = Apps.automationRow(row)
            XCTAssertEqual(result.trigger, expected["trigger"] as? String, name)
            XCTAssertEqual(result.status.rawValue, expected["status"] as? String, name)
            XCTAssertEqual(result.label, expected["label"] as? String, name)
        }
    }

    // #VAPP-243: `automationSponsor` replays `automationSponsorCases`.
    func testAutomationSponsorCases() throws {
        let block = try XCTUnwrap(try fixture()["automationSponsorCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            XCTAssertEqual(
                Apps.automationSponsor(paused: item["paused"] as? String, sponsorName: item["sponsorName"] as? String),
                item["expected"] as? String,
                item["name"] as? String ?? ""
            )
        }
    }

    // #VAPP-255: `automationDropped` replays `automationDroppedCases`.
    func testAutomationDroppedCases() throws {
        let block = try XCTUnwrap(try fixture()["automationDroppedCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            XCTAssertEqual(
                Apps.automationDropped(try XCTUnwrap(item["n"] as? Int)),
                item["expected"] as? String,
                item["name"] as? String ?? ""
            )
        }
    }

    // #VAPP-238: `webhookRow` replays `webhookRowCases`.
    func testWebhookRowCases() throws {
        let block = try XCTUnwrap(try fixture()["webhookRowCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let name = item["name"] as? String ?? ""
            let raw = try XCTUnwrap(item["row"] as? [String: Any])
            let row = Apps.WebhookRowInput(
                name: try XCTUnwrap(raw["name"] as? String),
                hasSecret: try XCTUnwrap(raw["hasSecret"] as? Bool)
            )
            let isOwner = try XCTUnwrap(item["isOwner"] as? Bool)
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            let result = Apps.webhookRow(row, isOwner: isOwner)
            XCTAssertEqual(result.status.rawValue, expected["status"] as? String, name)
            XCTAssertEqual(result.label, expected["label"] as? String, name)
            XCTAssertEqual(result.action?.rawValue, expected["action"] as? String, name)
            XCTAssertEqual(result.actionLabel, expected["actionLabel"] as? String, name)
        }
    }

    // #VAPP-254: clearing a mapping travels as a literal null (the router requires the key).
    func testUpstreamMappingInputKeepsNull() throws {
        let cleared = try JSONSerialization.jsonObject(with: JSONEncoder().encode(
            AppUpstreamMappingInput(appId: "a", upstream: "crm", serverId: nil)
        )) as? [String: Any]
        XCTAssertTrue(cleared?["serverId"] is NSNull)
        let picked = try JSONSerialization.jsonObject(with: JSONEncoder().encode(
            AppUpstreamMappingInput(appId: "a", upstream: "crm", serverId: "s1")
        )) as? [String: Any]
        XCTAssertEqual(picked?["serverId"] as? String, "s1")
    }

    // #VAPP-254: `upstreamPicker` + `accountCaption` replay `upstreamPickerCases`.
    func testUpstreamPickerCases() throws {
        let block = try XCTUnwrap(try fixture()["upstreamPickerCases"] as? [String: Any])
        XCTAssertEqual(block["none"] as? String, Apps.upstreamPickerNone)
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let name = item["name"] as? String ?? ""
            let row = try XCTUnwrap(item["row"] as? [String: Any])
            let upstream = try XCTUnwrap(row["name"] as? String)
            let servers = try XCTUnwrap(item["servers"] as? [[String: String]]).map { (id: $0["id"]!, name: $0["name"]!) }
            let got = Apps.upstreamPicker(name: upstream, serverId: row["serverId"] as? String, servers: servers)
            if let expected = item["expected"] as? [String: Any] {
                XCTAssertEqual(got?.value, expected["value"] as? String, name)
                let options = try XCTUnwrap(expected["options"] as? [[String: String]])
                XCTAssertEqual(got?.options.map(\.value), options.map { $0["value"]! }, name)
                XCTAssertEqual(got?.options.map(\.label), options.map { $0["label"]! }, name)
            } else {
                XCTAssertNil(got, name)
            }
            XCTAssertEqual(Apps.accountCaption(name: upstream, serverName: row["serverName"] as? String), item["caption"] as? String, name)
        }
    }

    // #VAPP-243: `accountRow` replays `accountRowCases`; the copy and the
    // test ids pin to the fixture.
    func testAccountRowCases() throws {
        let block = try XCTUnwrap(try fixture()["accountRowCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let name = item["name"] as? String ?? ""
            let raw = try XCTUnwrap(item["row"] as? [String: Any])
            let row = Apps.AccountRowInput(
                name: try XCTUnwrap(raw["name"] as? String),
                serverId: raw["serverId"] as? String,
                state: raw["state"] as? String
            )
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            let result = Apps.accountRow(row)
            XCTAssertEqual(result.status, expected["status"] as? String, name)
            XCTAssertEqual(result.label, expected["label"] as? String, name)
            XCTAssertEqual(result.action?.rawValue, expected["action"] as? String, name)
            XCTAssertEqual(result.actionLabel, expected["actionLabel"] as? String, name)
        }
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: Any])
        XCTAssertEqual(copy["accounts"] as? [String: String], [
            "title": Apps.Copy.Accounts.title, "connect": Apps.Copy.Accounts.connect,
            "reconnect": Apps.Copy.Accounts.reconnect, "connected": Apps.Copy.Accounts.connected,
            "notSetUp": Apps.Copy.Accounts.notSetUp, "addServer": Apps.Copy.Accounts.addServer,
            "usesServer": Apps.Copy.Accounts.usesServer,
        ])
        XCTAssertEqual(copy["mcpTools"] as? [String: String], [
            "title": Apps.Copy.McpTools.title, "read": Apps.Copy.McpTools.read, "write": Apps.Copy.McpTools.write,
        ])
    }

    // #VAPP-243: `policyCaption` replays `policyRowCases`; the copy pins.
    func testPolicyRowCases() throws {
        let block = try XCTUnwrap(try fixture()["policyRowCases"] as? [String: Any])
        let list = try XCTUnwrap(block["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let policy = try XCTUnwrap(item["policy"] as? [String: String])
            XCTAssertEqual(Apps.policyCaption(policy), item["expected"] as? String, item["name"] as? String ?? "")
        }
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: Any])
        let policies = try XCTUnwrap(copy["policies"] as? [String: Any])
        XCTAssertEqual(policies["title"] as? String, Apps.Copy.Policies.title)
        XCTAssertEqual(policies["ops"] as? [String: String], Apps.Copy.Policies.ops)
        XCTAssertEqual(policies["levels"] as? [String: String], Apps.Copy.Policies.levels)
        let rows = Apps.policyRows(package: #"{"records":{"note":{},"entry":{"policy":{"read":"author"}}}}"#)
        XCTAssertEqual(rows.map(\.kind), ["entry", "note"])
        XCTAssertEqual(rows.first?.caption, "Read: Author · Add: Members · Change: Author · Delete: Author")
    }

    func testEditorTabsMatchTheFixture() throws {
        let tabs = try XCTUnwrap(try fixture()["editorTabs"] as? [String: Any])
        XCTAssertEqual(tabs["wide"] as? [String], Apps.EditorTabs.wide)
        XCTAssertEqual(tabs["phone"] as? [String], Apps.EditorTabs.phone)
        XCTAssertEqual(tabs["menu"] as? [String], Apps.EditorTabs.menu)
        XCTAssertEqual(tabs["default"] as? String, Apps.EditorTabs.default)
        XCTAssertEqual(tabs["phoneDefault"] as? String, Apps.EditorTabs.phoneDefault)
        XCTAssertEqual(tabs["settingsMaxWidth"] as? Double, Apps.EditorTabs.settingsMaxWidth)
        XCTAssertEqual(tabs["search"] as? String, Apps.EditorTabs.search)
        XCTAssertEqual(tabs.count, 7)
    }

    func testEditorTabCases() throws {
        for item in try cases("editorTabCases") {
            let requested = item["requested"] as? String
            let phone = try XCTUnwrap(item["phone"] as? Bool)
            let target = Apps.editorTab(requested: requested, phone: phone)
            let label = "\(requested ?? "nil") phone=\(phone)"
            XCTAssertEqual(target.tab, item["tab"] as? String, label)
            XCTAssertEqual(target.sheet, item["sheet"] as? String, label)
        }
    }

    func testIsDraft() {
        XCTAssertTrue(Apps.isDraft(headVersion: 0))
        XCTAssertFalse(Apps.isDraft(headVersion: 1))
    }

    func testSortAppsCases() throws {
        struct Row { let slug: String; let name: String }
        for item in try cases("sortAppsCases") {
            let rows = try XCTUnwrap(item["apps"] as? [[String: Any]]).map {
                XCTAssertNil($0["builtin"])
                return Row(slug: $0["slug"] as? String ?? "", name: $0["name"] as? String ?? "")
            }
            let sorted = Apps.sortApps(rows, name: \.name).map(\.slug)
            XCTAssertEqual(sorted, item["order"] as? [String])
        }
    }

    func testEditorBriefMatchesTheReference() {
        let brief = Apps.editorBrief(name: "Team dashboard", slug: "team-dashboard", headVersion: 3, description: "  Feedback at a glance ")
        XCTAssertTrue(brief.hasPrefix(
            "You are the editor session of the Exponential app \"Team dashboard\" (slug `team-dashboard`, v3). It is for: Feedback at a glance\n"
        ))
        XCTAssertTrue(brief.contains("exponential_apps {op: \"upsert\", slug: \"team-dashboard\", package, note} (members keep running the published version)"))
        XCTAssertTrue(brief.contains("publish with exponential_apps {op: \"publish\", slug: \"team-dashboard\"} only when the person asks"))
        XCTAssertTrue(brief.hasSuffix("keep replies to one or two lines and save drafts early."))
        XCTAssertFalse(brief.contains("DRAFT"))
        let draft = Apps.editorBrief(name: Apps.Copy.untitled, slug: "untitled-app", headVersion: 0, description: nil)
        XCTAssertTrue(draft.contains("(slug `untitled-app`, Draft).\nIt is a new DRAFT with a placeholder name"))
    }

    func testTemplateCases() throws {
        for item in try cases("templateCases") {
            let ids = try XCTUnwrap(item["templates"] as? [String])
            let templates = Dictionary(uniqueKeysWithValues: ids.map { ($0, ["components": [Any]()]) })
            let json = String(decoding: try JSONSerialization.data(withJSONObject: ["id": "a", "templates": templates]), as: UTF8.self)
            let label = "\(ids) picked=\(item["picked"] as? String ?? "nil")"
            XCTAssertEqual(Apps.previewTemplates(packageJSON: json), item["list"] as? [String], label)
            XCTAssertEqual(Apps.previewTemplate(packageJSON: json, picked: item["picked"] as? String), item["shown"] as? String, label)
        }
        XCTAssertEqual(Apps.previewTemplates(packageJSON: "not json"), [])
        XCTAssertNil(Apps.previewTemplate(packageJSON: "not json"))
    }

    // MARK: - VAPP-218 screens (`screens`, `screenShellCases`, `screenPathCases`, `screenQueryCases`)

    func testScreensConstantsMatchTheFixture() throws {
        let screens = try XCTUnwrap(try fixture()["screens"] as? [String: Any])
        XCTAssertEqual(screens["sidebarWidth"] as? Double, Apps.ScreenSpec.sidebarWidth)
        XCTAssertEqual(screens["reserved"] as? [String], Apps.ScreenSpec.reserved)
    }

    func testSurfaceStateCases() throws {
        for item in try cases("surfaceStateCases") {
            let got = Apps.surfaceState(
                hasPackage: try XCTUnwrap(item["hasPackage"] as? Bool),
                applied: try XCTUnwrap(item["applied"] as? Bool),
                hasSurface: try XCTUnwrap(item["hasSurface"] as? Bool)
            )
            XCTAssertEqual(got.rawValue, item["state"] as? String, "\(item["name"] ?? "")")
        }
    }

    func testScreenShellCases() throws {
        for item in try cases("screenShellCases") {
            let count = try XCTUnwrap(item["screens"] as? Int)
            let phone = try XCTUnwrap(item["phone"] as? Bool)
            XCTAssertEqual(Apps.screenShell(screenCount: count, phone: phone)?.rawValue, item["shell"] as? String, "\(count) phone=\(phone)")
        }
    }

    func testScreenStepCases() throws {
        func at(_ value: Any?) throws -> Apps.ScreenRequest? {
            guard let item = value as? [String: Any] else { return nil }
            return Apps.ScreenRequest(screen: try XCTUnwrap(item["screen"] as? String), params: try XCTUnwrap(item["params"] as? [String: String]))
        }
        for item in try cases("screenStepCases") {
            let step = Apps.screenStep(
                shown: try XCTUnwrap(try at(item["shown"])), previous: try at(item["previous"]), target: try XCTUnwrap(try at(item["target"]))
            )
            XCTAssertEqual(step.rawValue, item["step"] as? String, "\(item["$why"] ?? "")")
        }
    }

    func testScreenPathCases() throws {
        for item in try cases("screenPathCases") {
            let path = try XCTUnwrap(item["path"] as? String)
            XCTAssertEqual(Apps.screenPath(
                teamSlug: try XCTUnwrap(item["teamSlug"] as? String),
                appSlug: try XCTUnwrap(item["appSlug"] as? String),
                screen: try XCTUnwrap(item["screen"] as? String),
                params: try XCTUnwrap(item["params"] as? [String: String])
            ), path, path)
        }
    }

    func testScreenQueryCases() throws {
        for item in try cases("screenQueryCases") {
            let query = try XCTUnwrap(item["query"] as? [String: Any])
            XCTAssertEqual(Apps.screenParamsFromQuery(query), try XCTUnwrap(item["params"] as? [String: String]), "\(query)")
        }
    }

    // MARK: - VAPP-157 the media rule (`mediaPolicy.cases`)

    func testMediaPolicyConstantsMatchTheFixture() throws {
        let policy = try XCTUnwrap(try fixture()["mediaPolicy"] as? [String: Any])
        XCTAssertEqual(policy["dataMimePrefixes"] as? [String], Apps.mediaDataMimePrefixes)
        XCTAssertEqual(policy["deniedDataMimes"] as? [String], Apps.mediaDeniedDataMimes)
        XCTAssertEqual(policy["attachmentPath"] as? String, Apps.mediaAttachmentPath)
    }

    func testMediaPolicyCases() throws {
        let policy = try XCTUnwrap(try fixture()["mediaPolicy"] as? [String: Any])
        let origin = try XCTUnwrap(policy["origin"] as? String)
        let list = try XCTUnwrap(policy["cases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let src = try XCTUnwrap(item["src"] as? String)
            XCTAssertEqual(Apps.appMediaAllowed(src, origin: origin), try XCTUnwrap(item["expected"] as? Bool), src)
        }
        // A trailing slash on the origin changes nothing; no origin = relative + data only.
        let uuid = "0b6c1a52-3e1f-4d7a-9c55-2f8e4a1b7c90"
        XCTAssertTrue(Apps.appMediaAllowed("\(origin)/api/attachments/\(uuid)", origin: origin + "/"))
        XCTAssertFalse(Apps.appMediaAllowed("\(origin)/api/attachments/\(uuid)", origin: ""))
        XCTAssertTrue(Apps.appMediaAllowed("/api/attachments/\(uuid)", origin: ""))
        XCTAssertFalse(Apps.appMediaAllowed("/api/attachments/\(uuid)\n", origin: origin))
    }

    // MARK: - VAPP-221 the FileUpload uploads (`appFiles`)

    private func appFiles() throws -> [String: Any] {
        try XCTUnwrap(try fixture()["appFiles"] as? [String: Any])
    }

    func testAppFilesConstantsMatchTheFixture() throws {
        let files = try appFiles()
        XCTAssertEqual(files["uploadPath"] as? String, Apps.Files.uploadPath)
        XCTAssertEqual(files["partName"] as? String, Apps.Files.partName)
        XCTAssertEqual(files["failedVerb"] as? String, Apps.Files.failedVerb)
        XCTAssertEqual(files["failedThing"] as? String, Apps.Files.failedThing)
        XCTAssertEqual(Apps.appUploadPath("abc"), "/api/apps/abc/files")
        XCTAssertEqual(Apps.appUploadPath("a/b c"), "/api/apps/a%2Fb%20c/files")
    }

    func testAppUploadTargetCases() throws {
        let list = try XCTUnwrap(try appFiles()["targetCases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let components = try XCTUnwrap(item["components"] as? [Any]).map { CardJSON(any: $0) ?? .null }
            let name = try XCTUnwrap(item["name"] as? String)
            XCTAssertEqual(Apps.appUploadTarget(components, name: name), item["expected"] as? String, item["$why"] as? String ?? "")
        }
    }

    func testWithUploadedUrlCases() throws {
        let list = try XCTUnwrap(try appFiles()["urlCases"] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        for item in list {
            let fileName = try XCTUnwrap(item["fileName"] as? String)
            let url = try XCTUnwrap(item["url"] as? String)
            let got = Apps.withUploadedUrl(CardJSON(any: item["list"]), fileName: fileName, url: url)
            XCTAssertEqual(got.map(CardJSON.array) ?? .null, CardJSON(any: item["expected"]) ?? .null, item["$why"] as? String ?? "")
        }
        XCTAssertNil(Apps.withUploadedUrl(nil, fileName: "a", url: "/u"))
    }

    func testValueAtPointer() {
        let root: CardJSON = .object(["draft": .object(["files": .array([.string("x")])]), "a~b/c": .number(1)])
        XCTAssertEqual(Apps.valueAt(pointer: "/draft/files", in: root), .array([.string("x")]))
        XCTAssertEqual(Apps.valueAt(pointer: "/draft/files/0", in: root), .string("x"))
        XCTAssertEqual(Apps.valueAt(pointer: "/a~0b~1c", in: root), .number(1))
        XCTAssertEqual(Apps.valueAt(pointer: "", in: root), root)
        XCTAssertNil(Apps.valueAt(pointer: "/missing/x", in: root))
        XCTAssertNil(Apps.valueAt(pointer: "/draft/files/3", in: root))
    }

    // MARK: - exp: sources (web `devicesValue`; the rest: AppSourcesTests)

    func testDevicesValueDerivesLikeTheWebHost() {
        let now = Date(timeIntervalSince1970: 1_760_000_000)
        func stamp(_ secondsAgo: Double) -> String {
            ISO8601DateFormatter().string(from: now.addingTimeInterval(-secondsAgo))
        }
        let value = AppHostSources.devicesValue([
            .init(id: "s", label: "build-box", kind: "server", platform: "linux", version: "1.2.0", icon: "server", lastSeenAt: stamp(3 * 3600)),
            .init(id: "n", label: "Never", kind: "desktop", platform: nil, version: nil, icon: "laptop", lastSeenAt: nil),
            .init(id: "o", deviceId: "steer-o", label: "Alex's MacBook Pro", kind: "desktop", platform: "macos", version: nil, icon: "laptop", lastSeenAt: stamp(5)),
        ], now: now)
        XCTAssertEqual(value.rows.map(\.id), ["o", "s", "n"])
        XCTAssertEqual(value.count, 3)
        XCTAssertEqual(value.online, 1)
        XCTAssertEqual(value.rows[0], .init(id: "o", deviceId: "steer-o", value: "steer-o", label: "Alex's MacBook Pro", detail: "Desktop · macos", icon: "laptop", discTone: "success", tone: "live", status: "Online"))
        XCTAssertEqual(value.rows[1].detail, "Server · linux · v1.2.0")
        XCTAssertEqual(value.rows[1].status, "Last seen 3 h ago")
        XCTAssertEqual(value.rows[1].tone, "idle")
        XCTAssertEqual(value.rows[1].discTone, "muted")
        XCTAssertEqual(value.rows[2].status, "Offline")
    }

    // #EXP-1850 (`eventsTab`): the constants, the copy and every `runCases` row.
    func testEventsTabMatchesTheFixture() throws {
        let tab = try XCTUnwrap(try fixture()["eventsTab"] as? [String: Any])
        XCTAssertEqual(tab["limit"] as? Int, Apps.EventsTab.limit)
        XCTAssertEqual(tab["days"] as? Int, Apps.EventsTab.days)
        XCTAssertEqual(tab["pausedErrors"] as? [String], Apps.EventsTab.pausedErrors)
        let copy = try XCTUnwrap(tab["copy"] as? [String: Any])
        XCTAssertEqual(copy["recentRuns"] as? String, Apps.EventsTab.Copy.recentRuns)
        XCTAssertEqual(copy["noRuns"] as? String, Apps.EventsTab.Copy.noRuns)
        XCTAssertEqual(copy["removedTrigger"] as? String, Apps.EventsTab.Copy.removedTrigger)
        XCTAssertEqual(copy["errors"] as? [String: String], Apps.EventsTab.Copy.errors)
        let badges = try XCTUnwrap(copy["badges"] as? [String: String])
        XCTAssertEqual(Set(badges.keys), Set(Apps.EventsTab.Badge.allCases.map(\.rawValue)))
        for badge in Apps.EventsTab.Badge.allCases {
            XCTAssertEqual(badges[badge.rawValue], badge.label)
        }
    }

    func testEventRunRowReplaysEveryCase() throws {
        let tab = try XCTUnwrap(try fixture()["eventsTab"] as? [String: Any])
        let cases = try XCTUnwrap(tab["runCases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let run = try XCTUnwrap(c["run"] as? [String: Any])
            let triggers = try XCTUnwrap(c["triggers"] as? [Any])
            let raw = try XCTUnwrap(String(data: JSONSerialization.data(withJSONObject: triggers), encoding: .utf8))
            let row = Apps.eventRunRow(
                Apps.EventsTab.Run(
                    triggerId: run["triggerId"] as? String,
                    status: try XCTUnwrap(run["status"] as? String),
                    error: run["error"] as? String,
                    tool: try XCTUnwrap(run["tool"] as? String)
                ),
                triggers: AgentTrigger.parseList(raw)
            )
            let expected = try XCTUnwrap(c["expected"] as? [String: Any])
            XCTAssertEqual(row.title, expected["title"] as? String, name)
            XCTAssertEqual(row.badge.rawValue, expected["badge"] as? String, name)
            XCTAssertEqual(row.detail, expected["detail"] as? String, name)
        }
    }
}
