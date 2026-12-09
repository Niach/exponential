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
        let m = try SurfaceModel(id: "picker", options: o, host: host)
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
}
#endif
