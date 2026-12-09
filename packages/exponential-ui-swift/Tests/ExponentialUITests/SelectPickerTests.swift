import XCTest
import SwiftUI
import ExponentialUICore
@testable import ExponentialUI

#if canImport(AppKit)
import AppKit

/// #EXP-2625 (fixtures/select-picker.json): the core's picker parts reach
/// the SwiftUI painter: on a touch phone a multiple pill Select opens as the
/// Drawer's bottom sheet (`handle`), the presets (`item.preset<k>`) over the
/// Menu's hairline (`separator`), every option row led by its Avatar
/// (`itemAvatar.<i>`), the full-width `done` Button closing it.
/// `EXP2625_SHOT=<path>` also writes the open sheet (440 × 956, dark) as PNG.
@MainActor
final class SelectPickerTests: XCTestCase {
    override func setUp() async throws {
        try XCTSkipUnless(Fixtures.available(), "fixtures not in this checkout")
    }

    func testPhoneSheetPaintsThePickerParts() throws {
        var o = SurfaceOptions()
        o.theme = ThemeHandle.builtin("exponential")
        o.mode = .dark
        o.settings = SurfaceSettings(hover: false)
        let m = try SurfaceModel(id: "picker", options: o, host: NoHost())
        let options: [JSONValue] = [
            .object(["label": .string("Exponential"), "value": .string("t1"), "image": .string("https://example.com/e.png"), "section": .string("Teams")]),
            .object(["label": .string("Acme"), "value": .string("t2"), "image": .string(""), "section": .string("Teams")]),
            .object(["label": .string("Methode 5"), "value": .string("t3"), "image": .string(""), "section": .string("Teams")]),
            .object(["label": .string("Personal"), "value": .string("t4"), "image": .string(""), "section": .string("Teams")]),
        ]
        let presets: JSONValue = .array([.object(["label": .string("All teams")]), .object(["label": .string("Only Exponential"), "values": .array([.string("t1")])])])
        let select: JSONValue = .object(["id": .string("sel"), "component": .string("Select"), "props": .object([
            "label": .string("Teams"), "name": .string("teams"), "triggerVariant": .string("pill"), "multiple": .bool(true),
            "value": .string("t1,t2,t3,t4"), "presets": presets, "options": .array(options),
        ])])
        let root: JSONValue = .object(["id": .string("root"), "component": .string("Stack"), "props": .object(["padding": .string("md")]), "children": .array([select])])
        try m.setNested(json: root.json)
        let size = CGSize(width: 440, height: 956)
        m.setViewport(width: size.width, height: size.height)
        m.pass()
        m.press(id: "sel.trigger")
        m.pass()

        let layer = try XCTUnwrap(m.layers.first { $0.owner == "sel" }, "the popup is open")
        XCTAssertEqual(layer.kind, "Drawer", "the bottom sheet")
        XCTAssertEqual(layer.position, "bottom")
        for id in ["sel.handle", "sel.item.preset0", "sel.item.preset1", "sel.separator", "sel.itemAvatar.0", "sel.itemAvatar.1", "sel.itemAvatar.2", "sel.itemAvatar.3", "sel.done"] {
            XCTAssertNotNil(m.index(of: id), "\(id) painted")
        }
        XCTAssertEqual(m.node(id: "sel.item.preset0")?.props["selected"]?.bool, true, "All teams reads checked")
        XCTAssertEqual(m.node(id: "sel.done")?.props["label"]?.string, "Done")
        XCTAssertEqual(m.node(id: "sel.itemAvatar.1")?.props["name"]?.string, "Acme")

        let view = NSHostingView(rootView: ExponentialSurface(model: m).frame(width: size.width, height: size.height, alignment: .topLeading).background(m.color("background") ?? .black))
        view.frame = CGRect(origin: .zero, size: size)
        view.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        if let path = ProcessInfo.processInfo.environment["EXP2625_SHOT"] {
            try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
        }

        // Done closes it.
        m.press(id: "sel.done")
        m.pass()
        XCTAssertNil(m.layers.first { $0.owner == "sel" }, "Done closed the sheet")
    }

    /// #EXP-2628: the sheet's `title` row (the Drawer's), the issue rows'
    /// `itemIdentifier` (the Menu's), the search over the identifier, and
    /// the `create` row firing `create {query}` then closing a single Select.
    /// `EXP2628_SHOT=<path>` also writes the open sheet (440 × 956, dark).
    func testPhoneSheetTitleIdentifiersAndCreate() throws {
        var o = SurfaceOptions()
        o.theme = ThemeHandle.builtin("exponential")
        o.mode = .dark
        o.settings = SurfaceSettings(hover: false)
        let host = Round1Host()
        let m = try SurfaceModel(id: "picker", options: o, host: host ?? NoHost())
        let options: [JSONValue] = [
            .object(["label": .string("Fix login"), "value": .string("i1"), "identifier": .string("EXP-12")]),
            .object(["label": .string("Ship the picker"), "value": .string("i2"), "identifier": .string("EXP-13"), "hint": .string("Todo")]),
        ]
        let select: JSONValue = .object(["id": .string("sel"), "component": .string("Select"), "props": .object([
            "label": .string("Issue"), "name": .string("issue"), "title": .string("Link issue"), "createLabel": .string("Create issue \"{query}\""), "options": .array(options),
        ]), "on": .object(["create": .object(["event": .object(["name": .string("create")])])])])
        let root: JSONValue = .object(["id": .string("root"), "component": .string("Stack"), "children": .array([select])])
        try m.setNested(json: root.json)
        let size = CGSize(width: 440, height: 956)
        m.setViewport(width: size.width, height: size.height)
        m.pass()
        m.press(id: "sel.trigger")
        m.pass()

        XCTAssertEqual(m.layers.first { $0.owner == "sel" }?.kind, "Drawer", "the bottom sheet")
        XCTAssertEqual(m.node(id: "sel.title")?.props["text"]?.string, "Link issue", "the title row")
        XCTAssertEqual(m.node(id: "sel.itemIdentifier.0")?.props["text"]?.string, "EXP-12")
        XCTAssertEqual(m.node(id: "sel.itemIdentifier.1")?.props["text"]?.string, "EXP-13")

        let search = try XCTUnwrap(m.index(of: "sel.search"), "a createLabel shows the field")
        m.fieldEdited(search, text: "exp-13")
        m.flushPending(search)
        m.pass()
        XCTAssertNil(m.index(of: "sel.item.0"), "the identifier filters")
        XCTAssertNotNil(m.index(of: "sel.item.1"))
        XCTAssertEqual(m.node(id: "sel.item.create")?.props["text"]?.string, "Create issue \"exp-13\"")

        let view = NSHostingView(rootView: ExponentialSurface(model: m).frame(width: size.width, height: size.height, alignment: .topLeading).background(m.color("background") ?? .black))
        view.frame = CGRect(origin: .zero, size: size)
        view.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        if let path = ProcessInfo.processInfo.environment["EXP2628_SHOT"] {
            try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
        }

        m.press(id: "sel.item.create")
        m.pass()
        XCTAssertEqual(host.actions.filter { $0.name == "create" }.map { $0.payload?["query"]?.string }, ["exp-13"])
        XCTAssertNil(m.layers.first { $0.owner == "sel" }, "a single Select closed")
    }

    /// #EXP-2668 (13) `readOnlyCases`: a `readOnly` Select's trigger reads
    /// what it would (the chosen option's `selectedLabel` / `label`, the
    /// `triggerCases` rule, else the `placeholder`) and is ONE static text
    /// element named `<label>: <text>` (no button / combobox trait).
    func testReadOnlyCasesReplay() throws {
        let cases = try Fixtures.json("select-picker.json")["readOnlyCases"]?.array ?? []
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? ""
            let multiple = c["multiple"]?.bool ?? false
            let values = (c["value"]?.array ?? []).compactMap(\.string)
            var props: [String: JSONValue] = [
                "name": .string("sel"), "readOnly": .bool(true), "multiple": .bool(multiple),
                "options": c["options"] ?? .array([]),
                "value": .string(multiple ? values.joined(separator: ",") : values.first ?? ""),
            ]
            for key in ["presets", "countLabel", "placeholder", "label"] {
                if let v = c[key] { props[key] = v }
            }
            let m = try readOnlySurface(props)
            let trigger = try XCTUnwrap(m.index(of: "sel.trigger"), name)
            let t = try XCTUnwrap(m.node(trigger))
            XCTAssertEqual(t.props.text("text"), c["expected"]?["text"]?.string, name)
            let a = A11yInfo.of(t, model: m, style: m.style(trigger))
            XCTAssertEqual(a.role, "text", name)
            XCTAssertEqual(a.label, c["expected"]?["a11yName"]?.string, name)
            XCTAssertFalse(a.traits.contains(.isButton), name)
            XCTAssertNil(a.value, "\(name): no expanded / collapsed")
        }
        XCTAssertEqual(SelectTrigger.readOnlyName(text: "Claude", label: "Account"), "Account: Claude")
        XCTAssertEqual(SelectTrigger.readOnlyName(text: "2 teams", label: ""), "2 teams")
    }

    /// #EXP-2668 (13): a `readOnly` trigger keeps its variant's parts but
    /// draws no chevron (the measured box loses the glyph and its gap),
    /// never opens (a press, an `open` write), fires no `change`; its
    /// `description` is the hint.
    func testReadOnlyTriggerNeverOpensAndDropsTheChevron() throws {
        let options: JSONValue = .array([
            .object(["label": .string("Alex's MacBook Pro"), "value": .string("d1"), "icon": .string("ui-check")]),
            .object(["label": .string("Acme build server"), "value": .string("d2")]),
        ])
        let base: [String: JSONValue] = [
            "label": .string("Runs on"), "name": .string("device"), "triggerVariant": .string("pill"),
            "value": .string("d2"), "options": options,
        ]
        let host = Round1Host()
        var fixed = base
        fixed["readOnly"] = .bool(true)
        fixed["description"] = .string("Set by Triage")
        let m = try readOnlySurface(fixed, host: host)
        let live = try readOnlySurface(base)
        let trigger = try XCTUnwrap(m.index(of: "sel.trigger"))
        let liveTrigger = try XCTUnwrap(live.index(of: "sel.trigger"))
        let t = try XCTUnwrap(m.node(trigger))
        XCTAssertTrue(SelectTrigger.isReadOnly(t.props, owner: m.ownerProps(trigger)))
        XCTAssertTrue(SelectTrigger.isReadOnlyTrigger(t, model: m))
        XCTAssertFalse(SelectTrigger.isReadOnlyTrigger(try XCTUnwrap(live.node(liveTrigger)), model: live))
        let glyph = SelectTrigger.glyphSize(live.part("Select", "chevron", props: live.ownerProps(liveTrigger)))
        XCTAssertLessThan(m.frame(trigger).width, live.frame(liveTrigger).width - glyph + 0.5, "no chevron, no gap before it")

        m.press(id: "sel.trigger")
        m.pass()
        XCTAssertNil(m.layers.first { $0.owner == "sel" }, "a press never opens it")
        m.setOpen("sel", true)
        m.pass()
        XCTAssertNil(m.layers.first { $0.owner == "sel" }, "an open write is ignored")
        XCTAssertTrue(host.actions.isEmpty, "no change / open event")
        XCTAssertTrue(host.inputs.filter { $0.componentId == "sel" }.isEmpty, "no change")

        let a = A11yInfo.of(t, model: m, style: m.style(trigger))
        XCTAssertEqual(a.role, "text")
        XCTAssertEqual(a.label, "Runs on: Acme build server")
        XCTAssertEqual(a.hint, "Set by Triage")
        XCTAssertTrue(a.traits.contains(.isStaticText))
        XCTAssertFalse(a.traits.contains(.isButton))

        // The live one still opens.
        live.press(id: "sel.trigger")
        live.pass()
        XCTAssertNotNil(live.layers.first { $0.owner == "sel" })
    }

    /// #EXP-2668 (12): `subtle` is pill-like (no label part, the
    /// `Select.dropdown` glyph), its chevron and value icon the recipe's
    /// 12 / 14 px.
    func testSubtleTriggerIsPillLike() throws {
        let options: JSONValue = .array([.object(["label": .string("Claude"), "value": .string("c"), "icon": .string("ui-check")])])
        let m = try readOnlySurface(["label": .string("Agent"), "triggerVariant": .string("subtle"), "value": .string("c"), "options": options])
        let trigger = try XCTUnwrap(m.index(of: "sel.trigger"))
        let t = try XCTUnwrap(m.node(trigger))
        XCTAssertTrue(SelectTrigger.isSubtle(t.props, owner: m.ownerProps(trigger)))
        XCTAssertTrue(SelectTrigger.isPillLike(t.props, owner: m.ownerProps(trigger)))
        XCTAssertFalse(SelectTrigger.isPill(t.props, owner: m.ownerProps(trigger)), "the pill's own popup rules stay the pill's")
        XCTAssertNil(m.index(of: "sel.label"), "no label part")
        XCTAssertEqual(SelectTrigger.glyphSize(m.part("Select", "chevron", props: m.ownerProps(trigger))), 12)
        XCTAssertEqual(SelectTrigger.glyphSize(m.part("Select", "valueIcon", props: m.ownerProps(trigger))), 14)
        XCTAssertEqual(t.props.str("valueIcon"), "ui-check", "the chosen option's icon leads a single Select's value")
    }

    /// A Select `sel` in a Stack, laid out at 390 wide (dark, exponential).
    private func readOnlySurface(_ props: [String: JSONValue], host: HostPlugin? = nil) throws -> SurfaceModel {
        var o = SurfaceOptions()
        o.theme = ThemeHandle.builtin("exponential")
        o.mode = .dark
        let m = try SurfaceModel(id: "picker", options: o, host: host)
        let select: JSONValue = .object(["id": .string("sel"), "component": .string("Select"), "props": .object(props)])
        let root: JSONValue = .object(["id": .string("root"), "component": .string("Stack"), "children": .array([select])])
        try m.setNested(json: root.json)
        m.setViewport(width: 390, height: 800)
        m.pass()
        return m
    }
}
#endif
