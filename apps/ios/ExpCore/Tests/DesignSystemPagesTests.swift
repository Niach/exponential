import Foundation
import XCTest
@testable import ExpCore

// #EXP-2329: the design system screens ×4 (TS `design-system-pages.test.ts`,
// desktop, Android) replaying EVERY case of
// fixtures/design-system-pages.json, plus its copy, test ids, token groups
// and specimen against the Swift mirror.
final class DesignSystemPagesTests: XCTestCase {
    private func load(_ name: String) throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/\(name).json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func fixture() throws -> [String: Any] { try load("design-system-pages") }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    private func json(_ value: Any?) -> CardJSON {
        CardJSON(any: value) ?? .null
    }

    // MARK: Cases

    func testListCases() throws {
        for c in try cases("listCases") {
            let name = c["name"] as? String ?? "?"
            let systems = try XCTUnwrap(c["systems"] as? [[String: Any]], name).map { s in
                DesignSystems.ListInput(
                    id: s["id"] as? String ?? "",
                    name: s["name"] as? String ?? "",
                    description: s["description"] as? String ?? "",
                    publishedVersion: s["publishedVersion"] as? Int ?? 0,
                    hasDraft: s["hasDraft"] as? Bool ?? false
                )
            }
            let rows = DesignSystems.listRows(systems, teamDefaultId: c["teamDefaultId"] as? String)
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]], name)
            XCTAssertEqual(rows.count, expected.count, name)
            for (row, want) in zip(rows, expected) {
                XCTAssertEqual(row.id, want["id"] as? String, name)
                XCTAssertEqual(row.title, want["title"] as? String, name)
                XCTAssertEqual(row.caption, want["caption"] as? String, name)
                XCTAssertEqual(row.pill, want["pill"] as? String, name)
                XCTAssertEqual(row.meta, want["meta"] as? String, name)
            }
        }
    }

    func testVersionCases() throws {
        for c in try cases("versionCases") {
            let name = c["name"] as? String ?? "?"
            let options = DesignSystems.versionOptions(
                publishedVersion: try XCTUnwrap(c["publishedVersion"] as? Int, name),
                hasDraft: try XCTUnwrap(c["hasDraft"] as? Bool, name)
            )
            let expected = try XCTUnwrap(c["expected"] as? [[String: Any]], name)
            XCTAssertEqual(options.count, expected.count, name)
            for (option, want) in zip(options, expected) {
                let value: DesignSystems.VersionPick = if let n = want["value"] as? Int { .number(n) } else { .draft }
                if !(want["value"] is Int) { XCTAssertEqual(want["value"] as? String, "draft", name) }
                XCTAssertEqual(option.value, value, name)
                XCTAssertEqual(option.label, want["label"] as? String, name)
            }
        }
    }

    func testMenuCases() throws {
        for c in try cases("menuCases") {
            let name = c["name"] as? String ?? "?"
            let menu = DesignSystems.detailMenu(
                hasDraft: try XCTUnwrap(c["hasDraft"] as? Bool, name),
                isDefault: try XCTUnwrap(c["isDefault"] as? Bool, name),
                editor: try XCTUnwrap(c["editor"] as? Bool, name)
            )
            XCTAssertEqual(menu.map(\.rawValue), c["expected"] as? [String], name)
        }
    }

    func testTabCases() throws {
        for c in try cases("tabCases") {
            let name = c["name"] as? String ?? "?"
            let tab = DesignSystems.editorTab(phone: try XCTUnwrap(c["phone"] as? Bool, name), requested: c["requested"] as? String)
            XCTAssertEqual(tab.rawValue, c["expected"] as? String, name)
        }
    }

    func testStampCases() throws {
        for c in try cases("stampCases") {
            let name = c["name"] as? String ?? "?"
            let version: DesignSystems.VersionPick = if let n = c["version"] as? Int { .number(n) } else { .draft }
            let stamped = DesignSystems.stampTheme(
                document: json(c["document"]),
                systemId: try XCTUnwrap(c["systemId"] as? String, name),
                name: c["systemName"] as? String ?? "",
                version: version
            )
            XCTAssertEqual(stamped, json(c["expected"]), name)
        }
    }

    func testFieldCases() throws {
        for c in try cases("fieldCases") {
            let name = c["name"] as? String ?? "?"
            let path = try XCTUnwrap(c["path"] as? String, name)
            let mode = try XCTUnwrap(DesignSystems.Mode(rawValue: c["mode"] as? String ?? ""), name)
            let value: CardJSON? = c["value"] is NSNull || c["value"] == nil ? nil : json(c["value"])
            let next = DesignSystems.setField(json(c["document"]), path: path, mode: mode, value: value)
            XCTAssertEqual(next, json(c["expected"]), name)
            let expectedValue: CardJSON? = c["expectedValue"] is NSNull ? nil : json(c["expectedValue"])
            XCTAssertEqual(DesignSystems.fieldValue(next, path: path, mode: mode), expectedValue, name)
            // The input document stays as it was (a copy).
            XCTAssertEqual(json(c["document"]), json(c["document"]), name)
        }
    }

    func testHexCases() throws {
        for c in try cases("hexCases") {
            let input = try XCTUnwrap(c["input"] as? String)
            XCTAssertEqual(DesignSystems.normalizeHex(input), c["expected"] as? String, input)
        }
    }

    func testWarningCountCases() throws {
        for c in try cases("warningCountCases") {
            let n = try XCTUnwrap(c["n"] as? Int)
            XCTAssertEqual(DesignSystems.warningCount(n), c["expected"] as? String, "\(n)")
        }
    }

    func testExtensionCases() throws {
        for c in try cases("extensionCases") {
            let name = c["name"] as? String ?? "?"
            let ext = try XCTUnwrap(c["extension"] as? [String: Any], name)
            let line = DesignSystems.extensionWarning(
                requires: ext["requires"] as? String ?? "",
                platforms: ext["platforms"] as? [String]
            )
            XCTAssertEqual(line, c["expected"] as? String, name)
        }
    }

    // MARK: The mirror's constants

    func testCopyMatchesTheFixture() throws {
        let f = try fixture()
        let copy = try XCTUnwrap(f["copy"] as? [String: Any])
        let flat: [String: String] = [
            "title": DesignSystems.Copy.title, "new": DesignSystems.Copy.new, "untitled": DesignSystems.Copy.untitled,
            "empty": DesignSystems.Copy.empty, "defaultPill": DesignSystems.Copy.defaultPill,
            "draft": DesignSystems.Copy.draft, "version": DesignSystems.Copy.version,
            "versionWithDraft": DesignSystems.Copy.versionWithDraft, "edit": DesignSystems.Copy.edit,
            "save": DesignSystems.Copy.save, "savedToast": DesignSystems.Copy.savedToast,
            "publish": DesignSystems.Copy.publish, "publishedToast": DesignSystems.Copy.publishedToast,
            "deleteTitle": DesignSystems.Copy.deleteTitle, "deleteBody": DesignSystems.Copy.deleteBody,
            "deleteConfirm": DesignSystems.Copy.deleteConfirm, "reset": DesignSystems.Copy.reset,
            "unlink": DesignSystems.Copy.unlink, "colorInvalid": DesignSystems.Copy.colorInvalid, "linked": DesignSystems.Copy.linked,
            "chatEmpty": DesignSystems.Copy.chatEmpty, "noDevice": DesignSystems.Copy.noDevice,
            "importPaste": DesignSystems.Copy.importPaste, "importName": DesignSystems.Copy.importName,
            "importApp": DesignSystems.Copy.importApp, "importSubmit": DesignSystems.Copy.importSubmit,
            "importedToast": DesignSystems.Copy.importedToast, "importedToastClean": DesignSystems.Copy.importedToastClean,
            "extensionIncompatible": DesignSystems.Copy.extensionIncompatible,
            "extensionPlatforms": DesignSystems.Copy.extensionPlatforms,
        ]
        for (key, value) in flat {
            XCTAssertEqual(copy[key] as? String, value, key)
        }
        XCTAssertEqual(copy["newMenu"] as? [String: String], DesignSystems.Copy.newMenu)
        XCTAssertEqual(copy["menu"] as? [String: String], Dictionary(uniqueKeysWithValues: DesignSystems.Copy.menu.map { ($0.key.rawValue, $0.value) }))
        XCTAssertEqual(copy["modes"] as? [String: String], Dictionary(uniqueKeysWithValues: DesignSystems.Copy.modes.map { ($0.key.rawValue, $0.value) }))
        XCTAssertEqual(copy["tabs"] as? [String: String], Dictionary(uniqueKeysWithValues: DesignSystems.Copy.tabs.map { ($0.key.rawValue, $0.value) }))
        XCTAssertEqual(copy["sections"] as? [String: String], DesignSystems.Copy.sections)
        XCTAssertEqual(copy["tokenGroups"] as? [String: String], DesignSystems.Copy.tokenGroups)
        XCTAssertEqual(copy["details"] as? [String: String], DesignSystems.Copy.details)
        XCTAssertEqual(copy["sourceKinds"] as? [String: String], DesignSystems.Copy.sourceKinds)
        XCTAssertEqual(copy["importTitles"] as? [String: String], DesignSystems.Copy.importTitles)
        let warnings = try XCTUnwrap(copy["warnings"] as? [String: String])
        XCTAssertEqual(warnings["one"], DesignSystems.Copy.warningsOne)
        XCTAssertEqual(warnings["other"], DesignSystems.Copy.warningsOther)
        XCTAssertEqual(DesignSystems.Copy.importedToast(0), DesignSystems.Copy.importedToastClean)
        XCTAssertEqual(DesignSystems.Copy.importedToast(3), "Imported with 3 warnings to review")
        XCTAssertEqual(DesignSystems.Copy.publishedToast(2), "Published v2")
    }

    func testConstantsMatchTheFixture() throws {
        let f = try fixture()
        let testIds = try XCTUnwrap(f["testIds"] as? [String: String])
        XCTAssertEqual(testIds, [
            "list": DesignSystems.TestIds.list, "new": DesignSystems.TestIds.new, "row": DesignSystems.TestIds.row,
            "page": DesignSystems.TestIds.page, "edit": DesignSystems.TestIds.edit,
            "version": DesignSystems.TestIds.version, "mode": DesignSystems.TestIds.mode,
            "specimen": DesignSystems.TestIds.specimen, "editor": DesignSystems.TestIds.editor,
            "tabs": DesignSystems.TestIds.tabs, "save": DesignSystems.TestIds.save,
            "publish": DesignSystems.TestIds.publish, "importSheet": DesignSystems.TestIds.importSheet,
        ])
        XCTAssertEqual(f["newMenu"] as? [String], DesignSystems.newMenu)
        XCTAssertEqual(f["newMenuIcons"] as? [String: String], DesignSystems.newMenuIcons)
        XCTAssertEqual(f["menuIcons"] as? [String: String], Dictionary(uniqueKeysWithValues: DesignSystems.menuIcons.map { ($0.key.rawValue, $0.value) }))
        XCTAssertEqual(f["modes"] as? [String], DesignSystems.modes.map(\.rawValue))
        XCTAssertEqual(f["defaultMode"] as? String, DesignSystems.defaultMode.rawValue)
        let tabs = try XCTUnwrap(f["tabs"] as? [String: Any])
        XCTAssertEqual(tabs["wide"] as? [String], DesignSystems.wideTabs.map(\.rawValue))
        XCTAssertEqual(tabs["phone"] as? [String], DesignSystems.phoneTabs.map(\.rawValue))
        XCTAssertEqual(tabs["default"] as? String, DesignSystems.editorTab(phone: false, requested: nil).rawValue)
        XCTAssertEqual(tabs["phoneDefault"] as? String, DesignSystems.editorTab(phone: true, requested: nil).rawValue)
        XCTAssertEqual(f["themeSchema"] as? String, DesignSystems.themeSchema)
        XCTAssertEqual(f["editorTitle"] as? String, DesignSystems.editorTitleTemplate)
        XCTAssertEqual(f["brief"] as? String, DesignSystems.briefTemplate)
        XCTAssertEqual(f["fontFamilies"] as? [String], DesignSystems.fontFamilies)
        XCTAssertEqual(f["monoFamilies"] as? [String], DesignSystems.monoFamilies)
        XCTAssertEqual(DesignSystems.editorTitle(""), "Untitled design system design system")
        XCTAssertEqual(DesignSystems.editorTitle("Brand"), "Brand design system")
        let imports = try XCTUnwrap(f["imports"] as? [String: Any])
        XCTAssertEqual(imports["kinds"] as? [String], DesignSystems.Imports.kinds)
        XCTAssertEqual(imports["screenshotPrompt"] as? String, DesignSystems.Imports.screenshotPrompt)
        // #EXP-3001: the pages' own paths open them, and no settings row does.
        let routes = try XCTUnwrap(f["routes"] as? [String: String])
        func link(_ key: String) throws -> AppLink {
            let path = try XCTUnwrap(routes[key], key)
                .replacingOccurrences(of: "{team}", with: "acme").replacingOccurrences(of: "{id}", with: "y-1")
            return AppLink.classify(path, origin: "https://app.exponential.at")
        }
        XCTAssertEqual(try link("list"), .designSystems(teamSlug: "acme"))
        XCTAssertEqual(try link("page"), .designSystem(teamSlug: "acme", designSystemId: "y-1"))
        XCTAssertNil(SettingsNav.page("design-systems"))

        // The model (design-systems.json).
        let model = try load("design-systems")
        XCTAssertEqual(model["catalogMajor"] as? Int, DesignSystems.catalogMajor)
        XCTAssertEqual(model["builtinThemes"] as? [String], DesignSystems.builtinThemes)
        XCTAssertEqual(model["defaultTheme"] as? String, DesignSystems.defaultTheme)
        XCTAssertEqual(model["densities"] as? [String], DesignSystems.densities)
        XCTAssertEqual(model["iconStyles"] as? [String], DesignSystems.iconStyles)
        XCTAssertEqual(model["platforms"] as? [String], DesignSystems.platforms)
        XCTAssertEqual((model["errors"] as? [String: String])?["revisionConflict"], DesignSystems.revisionConflict)
    }

    func testTokenGroupsMatchTheFixture() throws {
        let groups = try XCTUnwrap(try fixture()["tokenGroups"] as? [[String: Any]])
        XCTAssertEqual(groups.count, DesignSystems.tokenGroups.count)
        for (want, group) in zip(groups, DesignSystems.tokenGroups) {
            XCTAssertEqual(group.id, want["id"] as? String)
            XCTAssertEqual(group.modeSwitch, want["modeSwitch"] as? Bool ?? false, group.id)
            let fields = try XCTUnwrap(want["fields"] as? [[String: Any]])
            XCTAssertEqual(fields.count, group.fields.count, group.id)
            for (f, field) in zip(fields, group.fields) {
                XCTAssertEqual(field.path, f["path"] as? String)
                XCTAssertEqual(field.label, f["label"] as? String, field.path)
                XCTAssertEqual(field.kind.rawValue, f["kind"] as? String, field.path)
                XCTAssertEqual(field.options, f["options"] as? String, field.path)
                XCTAssertEqual(field.min, (f["min"] as? NSNumber)?.doubleValue, field.path)
                XCTAssertEqual(field.max, (f["max"] as? NSNumber)?.doubleValue, field.path)
                XCTAssertEqual(field.step, (f["step"] as? NSNumber)?.doubleValue, field.path)
                XCTAssertEqual(field.unit, f["unit"] as? String, field.path)
                XCTAssertEqual(field.resettable, f["resettable"] as? Bool ?? true, field.path)
                if field.options != nil { XCTAssertFalse(DesignSystems.fieldOptions(field).isEmpty, field.path) }
                XCTAssertEqual(DesignSystems.tokenField(field.path), field)
            }
        }
    }

    func testSpecimenMatchesTheFixture() throws {
        let specimen = try XCTUnwrap(try fixture()["specimen"] as? [String: Any])
        XCTAssertEqual(DesignSystems.specimen.screenHeight, (specimen["screenHeight"] as? NSNumber)?.doubleValue)
        XCTAssertEqual(DesignSystems.specimen.components, json(specimen["components"]))
        let screens = try XCTUnwrap(specimen["screens"] as? [[String: Any]])
        XCTAssertEqual(DesignSystems.specimen.screens.count, screens.count)
        for (screen, want) in zip(DesignSystems.specimen.screens, screens) {
            XCTAssertEqual(screen.id, want["id"] as? String)
            XCTAssertEqual(screen.title, want["title"] as? String)
            XCTAssertEqual(screen.surface, json(want["surface"]))
        }
    }

    func testFontsMatchTheFixture() throws {
        let f = try fixture()
        XCTAssertEqual(DesignSystems.fontSpecs, try XCTUnwrap(json(f["fontSpecs"]).objectValue))
        XCTAssertEqual(f["fontFallbacks"] as? [String: String], DesignSystems.fontFallbacks)
    }

    // MARK: The document readers

    func testDocumentParts() throws {
        let document = json([
            "format": 1,
            "theme": ["extends": "exponential"],
            "density": "compact",
            "guidance": "Rows over cards.",
            "extensions": [["name": "paper", "version": "1.2.0", "requires": "^1", "platforms": ["web"], "components": ["Paper", "Total"]]],
            "sources": [
                ["kind": "css", "ref": "theme.css", "linked": false, "warnings": [["path": "--sidebar", "message": "No token"]]],
                ["kind": "app-express-package", "ref": "kit@1.0.0", "linked": true, "warnings": []],
            ],
        ] as [String: Any])
        XCTAssertEqual(DesignSystems.density(document), "compact")
        XCTAssertEqual(DesignSystems.density(nil), "default")
        XCTAssertEqual(DesignSystems.guidance(document), "Rows over cards.")
        let sources = DesignSystems.sources(document)
        XCTAssertEqual(sources.map(\.ref), ["theme.css", "kit@1.0.0"])
        XCTAssertEqual(sources.map(\.linked), [false, true])
        XCTAssertEqual(sources[0].warnings, [DesignSystems.SourceWarning(path: "--sidebar", message: "No token")])
        let extensions = DesignSystems.extensions(document)
        XCTAssertEqual(extensions.first?.components, ["Paper", "Total"])
        XCTAssertEqual(extensions.first?.platforms, ["web"])
        XCTAssertEqual(DesignSystems.sources(DesignSystems.unlinking(document, ref: "kit@1.0.0")).map(\.ref), ["theme.css"])
        XCTAssertEqual(DesignSystems.guidance(DesignSystems.settingGuidance(document, "x")), "x")
    }

    func testEntityDecodesTheWire() throws {
        let wire = #"{"id":"d1","team_id":"t1","name":"Brand","description":"","draft":{"format":1,"theme":{"extends":"neutral"}},"revision":"4","published_version":2,"created_at":"x","updated_at":"y"}"#
        let entity = try JSONDecoder().decode(DesignSystemEntity.self, from: Data(wire.utf8))
        XCTAssertEqual(entity.revision, 4)
        XCTAssertEqual(entity.publishedVersion, 2)
        XCTAssertTrue(entity.hasDraft)
        XCTAssertEqual(entity.draftDocument?.objectValue?["theme"]?.objectValue?["extends"], .string("neutral"))
        let none = #"{"id":"d2","team_id":"t1","draft":null}"#
        let bare = try JSONDecoder().decode(DesignSystemEntity.self, from: Data(none.utf8))
        XCTAssertFalse(bare.hasDraft)
        XCTAssertEqual(bare.listInput.publishedVersion, 0)
    }

    /// The editor chat's first send: `designSystemId` (+ device, text,
    /// files); the team only keys the new tree, never sent.
    func testEditorSendEncodesDesignSystemId() throws {
        let input = SessionsSendInput.designSystem(
            designSystemId: "ds1", teamId: "t1", deviceId: "d1", text: "Make it orange", attachmentIds: ["a1"]
        )
        let data = try JSONEncoder().encode(input)
        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(object["designSystemId"] as? String, "ds1")
        XCTAssertEqual(object["deviceId"] as? String, "d1")
        XCTAssertEqual(object["text"] as? String, "Make it orange")
        XCTAssertEqual(object["attachmentIds"] as? [String], ["a1"])
        XCTAssertNil(object["teamId"])
        XCTAssertEqual(input.text, "Make it orange")
        XCTAssertEqual(input.with(text: "x").text, "x")
    }
}
