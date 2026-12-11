import XCTest
import SwiftUI
import ExponentialUICore
import ExponentialUIPrimitives
@testable import ExponentialUI

/// #EXP-2696 (packages/exponential-ui/docs/round-10-contract.md): the
/// layout tree the core emits for round 10 as the SwiftUI painter reads it:
/// the Tabs' sliding `indicator` (a decorative box, never Carousel dots),
/// quiet tabs (scrolling row, separators, `iconColor`, header only), the
/// Segmented bar inside its padding, two submenu levels and the phone
/// sheet's Back row (eui-core `tests/round10.rs`).
@MainActor
final class Round10Tests: XCTestCase {
    private func model(_ tree: [String: Any], width: CGFloat = 600) throws -> SurfaceModel {
        let m = try makeModel("r10", theme: "exponential", mode: .dark, width: width)
        let json = String(data: try JSONSerialization.data(withJSONObject: tree), encoding: .utf8)!
        try m.setNested(json: json)
        m.pass()
        return m
    }

    private func tabs(_ variant: String, children: Bool = true, width: Any = "100%") -> [String: Any] {
        let tabs: [[String: Any]] = [
            ["label": "Issue", "value": "issue", "icon": "ui-issue"],
            ["label": "Assistant", "value": "assistant"],
            ["label": "Reviewer", "value": "reviewer", "icon": "bot", "iconColor": "$color.chart4"],
            ["label": "MacBook", "value": "macbook", "separatorBefore": true],
        ]
        let panels: [[String: Any]] = children ? (0..<4).map { ["id": "p\($0)", "component": "Text", "props": ["text": "Panel \($0)"]] } : []
        return ["id": "root", "component": "Box", "style": ["display": "flex", "flexDirection": "column", "width": width],
                "children": [["id": "tabs", "component": "Tabs", "props": ["variant": variant, "tabs": tabs, "value": "assistant"], "children": panels]]]
    }

    private func rel(_ m: SurfaceModel, _ id: String, _ to: String) -> CGRect {
        let f = m.frame(m.index(of: id) ?? -1)
        let p = m.frame(m.index(of: to) ?? -1)
        return f.offsetBy(dx: -p.minX, dy: -p.minY)
    }

    func testEveryTabsVariantSlidesOneDecorativeIndicator() throws {
        for (variant, header) in [("pill", "tab"), ("quiet", "tab"), ("strip", "item")] {
            let m = try model(tabs(variant))
            let ind = try XCTUnwrap(m.node(id: "tabs.indicator"), variant)
            XCTAssertFalse(ind.isFocusable, "\(variant): no focus stop")
            XCTAssertNotEqual(A11yInfo.role(of: ind, model: m), "tablist", variant)
            XCTAssertTrue(SlideOffset.slides(ind, m.style(ind.index)), "\(variant): tweens its place")
            XCTAssertEqual(m.style(ind.index).transition?.durationMs, 180, variant)
            XCTAssertEqual(m.children[m.index(of: "tabs.list")!].first, ind.index, "\(variant): behind the headers")
            XCTAssertEqual(rel(m, "tabs.indicator", "tabs.list"), rel(m, "tabs.\(header).1", "tabs.list"), variant)
            m.press(id: "tabs.tab.3")
            m.pass()
            XCTAssertEqual(rel(m, "tabs.indicator", "tabs.list"), rel(m, "tabs.\(header).3", "tabs.list"), "\(variant): follows the selection")
        }
    }

    func testQuietTabsScrollSeparateTintAndHeaderOnlyHasNoContent() throws {
        let m = try model(tabs("quiet", children: false))
        XCTAssertNil(m.node(id: "tabs.content"), "header only")
        let sep = try XCTUnwrap(m.node(id: "tabs.separator.3"))
        XCTAssertFalse(sep.pressable || sep.isFocusable)
        XCTAssertEqual(m.frame(sep.index).size, CGSize(width: 1, height: 16))
        XCTAssertEqual(m.node(id: "tabs.tab.2")?.props["iconColor"]?.string, "$color.chart4")
        XCTAssertNil(m.node(id: "tabs.tab.0")?.props["iconColor"])
        let narrow = try model(tabs("quiet", children: false, width: 120))
        let list = try XCTUnwrap(narrow.index(of: "tabs.list"))
        XCTAssertLessThanOrEqual(narrow.frame(list).width, 120.5)
        XCTAssertEqual(narrow.scroll(list)?.scrollsX, true, "the quiet row scrolls sideways")
    }

    func testSegmentedBarLaysItsItemsInsideItsPadding() throws {
        let items: [[String: Any]] = [["label": "Chats", "value": "a", "icon": "ui-issue"], ["label": "Boards", "value": "b", "icon": "ui-issue"], ["label": "Me", "value": "c", "icon": "ui-issue"]]
        let m = try model(["id": "root", "component": "Box", "style": ["display": "flex", "flexDirection": "column", "alignItems": "flex-start"], "children": [
            ["id": "bar", "component": "Segmented", "props": ["variant": "bar", "items": items, "value": "a"]],
            ["id": "rail", "component": "Segmented", "props": ["variant": "bar", "orientation": "vertical", "items": items, "value": "a"]],
        ]])
        let tabBar = try XCTUnwrap(m.theme).control("tabBar", 56)
        XCTAssertEqual(m.frame(m.index(of: "bar")!).height, tabBar, accuracy: 0.01, "the bar's border box is tabBar")
        XCTAssertEqual(m.frame(m.index(of: "rail")!).height, 3 * tabBar + 8, accuracy: 0.01, "the rail: items × tabBar + its padding")
        XCTAssertEqual(m.frame(m.index(of: "rail")!).width, 80, accuracy: 0.01)
    }

    func testTheSlidingSegmentedItemDropsItsOwnChrome() {
        var s = PaintStyle()
        s.background = .red
        s.borderColor = .blue
        s.borderWidth = 1
        s.shadows = [ShadowLayer(x: 0, y: 1, blur: 2, spread: 0, color: .black)]
        s.color = .green
        let d = SegmentedLeaf.dropChrome(s)
        XCTAssertNil(d.background)
        XCTAssertEqual(d.borderColor, .clear)
        XCTAssertTrue(d.shadows.isEmpty)
        XCTAssertEqual(d.color, .green, "its text colour stays")
        let b = PaintStyle.boxOnly(s)
        XCTAssertEqual(b.background, .red)
        XCTAssertNil(b.color, "box keys only")
    }

    private func menu() -> [String: Any] {
        let items: [[String: Any]] = [
            ["label": "Attach a file", "value": "attach", "keepOpen": true],
            ["label": "Rename", "value": "rename"],
            ["kind": "separator"],
            ["label": "MCP connectors", "kind": "submenu", "items": [
                ["label": "GitHub", "value": "github", "kind": "checkbox", "checked": true],
                ["kind": "separator"],
                ["label": "Add connector", "kind": "submenu", "searchable": true, "items": [
                    ["label": "Figma", "value": "figma", "keepOpen": true],
                    ["label": "Linear", "value": "linear"],
                ]],
            ]],
        ]
        return ["id": "root", "component": "Box", "style": ["display": "flex", "flexDirection": "column", "width": "100%"],
                "children": [["id": "m", "component": "Menu", "props": ["label": "Options", "items": items], "on": ["select": ["event": ["name": "picked"]]],
                              "children": [["id": "t", "component": "Button", "props": ["label": "Options"]]]]]]
    }

    func testSubmenusNestTwoLevelsEachItsOwnLayer() throws {
        let m = try model(menu())
        m.setSettings(SurfaceSettings(formFactor: .wide))
        m.press(id: "t")
        m.pass()
        m.press(id: "m.item.3")
        m.pass()
        m.press(id: "m.item.3.2")
        m.pass()
        XCTAssertEqual(m.layers.filter { $0.owner == "m" }.count, 3)
        XCTAssertNotNil(m.node(id: "m.content.3.2"))
        XCTAssertNotNil(m.node(id: "m.search.3.2"), "the searchable level keeps its search on top")
    }

    func testAPhoneSheetHeadsASubmenuWithAPressableBackRow() throws {
        let m = try model(menu(), width: 390)
        m.setSettings(SurfaceSettings(hover: false, formFactor: .phone))
        m.press(id: "t")
        m.pass()
        XCTAssertEqual(m.layers.first { $0.owner == "m" }?.kind, "Drawer")
        m.press(id: "m.item.3")
        m.pass()
        XCTAssertEqual(m.layers.filter { $0.owner == "m" }.count, 1, "the sheet's rows change")
        XCTAssertNil(m.node(id: "m.item.0"))
        let back = try XCTUnwrap(m.node(id: "m.back"))
        XCTAssertTrue(back.pressable)
        XCTAssertEqual(A11yInfo.role(of: back, model: m), "button")
        XCTAssertEqual(m.node(id: "m.itemLabel.back")?.props["text"]?.string, "Back")
        m.press(id: "m.back")
        m.pass()
        XCTAssertNotNil(m.node(id: "m.item.0"))
        XCTAssertNil(m.node(id: "m.back"))
    }
}
