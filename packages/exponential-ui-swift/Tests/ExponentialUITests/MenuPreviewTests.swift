import XCTest
import ExponentialUICore
@testable import ExponentialUI

/// #EXP-1629: `fixtures/interactions-round1.json` `menuRows` + `menuPreview`
/// through the SwiftUI painter's MODEL (the core's fixed measure): the core
/// lays out an item's `identifier` (between its icon and its label) and
/// `detail` (after the label); a row's `preview` shows as the menu's own
/// layer while the row is hovered (`setHover`, after 150 ms on the test's
/// clock: the core's `hoverTimer` through `hoverTimerSink`) or keyboard-
/// highlighted (`setFocus` from the keyboard, at once), hides 80 ms after
/// both left, never takes Escape or the focus order, and its nested
/// surface's events fire the Menu's `action`.
@MainActor
final class MenuPreviewTests: XCTestCase {
    override func setUp() async throws {
        try XCTSkipUnless(Fixtures.available(), "fixtures not in this checkout")
    }

    private func mount(_ tree: JSONValue, host: Round1Host) throws -> SurfaceModel {
        let m = try makeModel("menu", theme: "neutral", mode: .light, width: 390)
        m.host = host
        // A mouse (hover): previews are a pointer feature, and a submenu opens
        // as its own layer beside its row (#EXP-2696: a touch phone's sheet
        // replaces the menu's rows instead).
        m.setSettings(SurfaceSettings(hover: true))
        try m.setNested(json: tree.json)
        m.pass()
        m.setOpen("m", true)
        m.pass()
        return m
    }

    private func menuTree(_ items: JSONValue) -> JSONValue {
        .object(["id": .string("m"), "component": .string("Menu"), "props": .object(["label": .string("More"), "items": items])])
    }

    func testMenuRowCases() throws {
        let cases = try XCTUnwrap(Fixtures.json("interactions-round1.json")["menuRows"]?.array)
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let m = try mount(menuTree(c["items"]!), host: Round1Host())
            if let sub = c["submenu"]?.number {
                m.press(id: "m.item.\(Int(sub))")
                m.pass()
                // A searchable submenu: type into its field.
                if let q = c["query"]?.string {
                    let field = try XCTUnwrap(m.index(of: "m.search.\(Int(sub))"), "\(name): field")
                    m.fieldEdited(field, text: q)
                    m.flushPending(field)
                    m.pass()
                }
                if let shown = c["shown"]?.array?.compactMap(\.string) {
                    let list = try XCTUnwrap(m.node(id: "m.list.\(Int(sub))"), "\(name): list")
                    let got = list.children.compactMap { m.node($0) }.filter { $0.part == "item" }.map { String($0.id.dropFirst("m.item.".count)) }
                    XCTAssertEqual(got, shown, "\(name): shown rows")
                }
            }
            for r in c["rows"]?.array ?? [] {
                let key = r["key"]?.string ?? "?"
                let row = try XCTUnwrap(m.node(id: "m.item.\(key)"), "\(name): row \(key)")
                var parts: [String] = []
                for child in row.children {
                    guard let n = m.node(child) else { continue }
                    switch n.part {
                    case "itemLabel":
                        if n.props["icon"]?.string != nil {
                            parts.append("icon")
                            if let tint = r["iconColor"]?.string { XCTAssertEqual(n.props["iconColor"]?.string, tint, "\(name): \(key) tint") }
                        }
                        parts.append("label")
                        XCTAssertEqual(n.props.text("text"), r["label"]?.string, "\(name): \(key) label")
                    case "itemIcon":
                        parts.append("icon")
                        // An identifier row's own glyph carries the tint (the
                        // core resolved it into the node's ink).
                        if r["iconColor"]?.string != nil {
                            let label = try XCTUnwrap(row.children.compactMap { m.node($0) }.first { $0.part == "itemLabel" }, "\(name): \(key) label")
                            XCTAssertNotEqual(m.ink(n.index), m.ink(label.index), "\(name): \(key) tint")
                        }
                    case "check": parts.append("check")
                    case "identifier":
                        parts.append("identifier")
                        XCTAssertEqual(m.textStyle(n.index).fontFamily, m.theme?.fontFamily("mono"), "\(name): \(key) mono")
                        XCTAssertEqual(n.props.text("text"), r["identifier"]?.string, "\(name): \(key) identifier")
                    case "detail":
                        parts.append("detail")
                        XCTAssertEqual(n.props.text("text"), r["detail"]?.string, "\(name): \(key) detail")
                    case "shortcut": parts.append("shortcut")
                    case "submenuIndicator": parts.append("submenuIndicator")
                    default: break
                    }
                }
                XCTAssertEqual(parts, r["parts"]?.array?.compactMap(\.string), "\(name): \(key) parts")
            }
        }
    }

    /// The row whose preview shows (its layer's root `m.preview.<key>`).
    private func shown(_ m: SurfaceModel) -> String? {
        let previews = m.layers.filter { l in m.node(l.root).map { $0.ownerComponent == "Menu" && $0.part == "preview" } ?? false }
        XCTAssertLessThanOrEqual(previews.count, 1, "one preview at most")
        return previews.first.flatMap { m.node($0.root)?.id }.map { String($0.dropFirst("m.preview.".count)) }
    }

    /// Every Text / Button text of the preview's nested surface.
    private func previewTexts(_ m: SurfaceModel, _ key: String) throws -> [String] {
        let leaf = try XCTUnwrap(m.node(id: "m.preview.\(key).surface"))
        let nested = try XCTUnwrap(m.embedModel(id: leaf.id, props: leaf.props))
        if nested.width == 0 { nested.setViewport(width: 224, height: 800) }
        nested.pass()
        return nested.order.compactMap { nested.node($0) }.filter { !$0.hidden }.compactMap { n in
            n.component == "Text" ? n.props.text("text") : n.component == "Button" ? n.props.text("label") : nil
        }.filter { !$0.isEmpty }
    }

    func testMenuPreviewCases() throws {
        let fx = try XCTUnwrap(Fixtures.json("interactions-round1.json")["menuPreview"])
        let cases = try XCTUnwrap(fx["cases"]?.array)
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let host = Round1Host()
            let m = try mount(fx["menu"]!, host: host)
            var now = 0.0
            var due: Double?
            m.hoverTimerSink = { owner, ms in
                XCTAssertEqual(owner, "m.preview", "\(name): the timer's owner")
                due = now + ms
            }
            if let sub = c["submenu"]?.number {
                m.press(id: "m.item.\(Int(sub))")
                m.pass()
            }
            var hovered: String?
            for (i, step) in (c["steps"]?.array ?? []).enumerated() {
                let before = host.actions.count
                if case .object(let o) = step, o.keys.contains("hover") {
                    if let h = hovered { m.setHover(id: "m.item.\(h)", false) }
                    hovered = step["hover"]?.string
                    if let h = hovered { m.setHover(id: "m.item.\(h)", true) }
                }
                if case .object(let o) = step, o.keys.contains("highlight") {
                    m.setFocus(step["highlight"]?.string.map { "m.item.\($0)" }, keyboard: true)
                }
                if let over = step["overPreview"]?.bool {
                    let key = try XCTUnwrap(shown(m), "\(name): step \(i): a preview to hover")
                    m.setHover(id: "m.preview.\(key)", over)
                }
                m.pass()
                if let wait = step["wait"]?.number {
                    now += wait
                    while let d = due, d <= now {
                        due = nil
                        let at = now
                        now = d
                        m.dispatch(m.surface.hoverTimeout(owner: "m.preview"))
                        now = at
                        m.pass()
                    }
                }
                if let inner = step["press"]?.string {
                    let key = try XCTUnwrap(shown(m))
                    let leaf = try XCTUnwrap(m.node(id: "m.preview.\(key).surface"))
                    let nested = try XCTUnwrap(m.embedModel(id: leaf.id, props: leaf.props))
                    if nested.width == 0 { nested.setViewport(width: 224, height: 800) }
                    nested.press(id: inner)
                    m.pass()
                }
                let key = shown(m)
                XCTAssertEqual(key, step["shown"]?.string, "\(name): step \(i): shown")
                if let key {
                    let texts = try previewTexts(m, key)
                    for t in step["texts"]?.array?.compactMap(\.string) ?? [] {
                        XCTAssertTrue(texts.contains { $0.contains(t) }, "\(name): step \(i): \(t) in \(texts)")
                    }
                    // The preview never takes the focus order (the menu keeps it).
                    XCTAssertFalse(m.focusOrder().contains { m.node($0)?.id.hasPrefix("m.preview.") ?? false }, "\(name): step \(i): focus order")
                }
                let heard = host.actions.dropFirst(before).filter { $0.name != "picked" }.map { JSONValue.object(["name": .string($0.name), "context": $0.context]) }
                XCTAssertEqual(heard, step["events"]?.array ?? [], "\(name): step \(i): events")
                XCTAssertTrue(m.layers.contains { $0.owner == "m" && m.node($0.root)?.id == "m.content" }, "\(name): step \(i): the menu stays open")
            }
        }
    }

    /// #EDE-253 `menuOpen`: a Menu's bindable `open` (Popover's rule)
    /// through the core: a host write opens a press Menu and a context Menu;
    /// Escape, an outside press (the layer's dismiss), a pick or the
    /// trigger's press writes /open and fires `change {open}`; a host write
    /// fires nothing.
    func testMenuOpenCases() throws {
        let fx = try XCTUnwrap(Fixtures.json("interactions-round1.json")["menuOpen"])
        let cases = try XCTUnwrap(fx["cases"]?.array)
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let host = Round1Host()
            let m = try makeModel("menu", theme: "neutral", mode: .light, width: 390)
            m.host = host
            let surface = try XCTUnwrap(fx["surfaces"]?[c["surface"]?.string ?? ""], "\(name): surface")
            try m.setNested(json: surface.json)
            if case .object(let seed) = c["data"] ?? .null {
                for (k, v) in seed { m.setData(path: "/\(k)", value: v) }
            }
            m.pass()
            for (i, step) in (c["steps"]?.array ?? []).enumerated() {
                let at = "\(name): step \(i) (\(step["do"]?.string ?? "?"))"
                let before = host.actions.count
                switch step["do"]?.string {
                case "open": m.setData(path: "/open", value: .bool(true))
                case "close": m.setData(path: "/open", value: .bool(false))
                case "escape": XCTAssertTrue(m.escape(), "\(at): Escape handled")
                case "outside": m.dismissLayer("m")
                case "pick": m.press(id: "m.item.0")
                case "pressTrigger": m.press(id: "t")
                default: break
                }
                m.pass()
                XCTAssertEqual(m.layers.contains { $0.owner == "m" && m.node($0.root)?.id == "m.content" }, step["shown"]?.bool, "\(at): shown")
                if let want = step["data"]?.bool { XCTAssertEqual(m.data["open"]?.bool, want, "\(at): /open") }
                let fired = host.actions.dropFirst(before)
                XCTAssertEqual(fired.filter { $0.name == "change" }.map { $0.context["open"]?.bool }, (step["changes"]?.array ?? []).map(\.bool), "\(at): changes")
                XCTAssertEqual(fired.filter { $0.name == "select" }.map { $0.context["value"]?.string }, (step["selects"]?.array ?? []).map(\.string), "\(at): selects")
            }
        }
    }

    /// #EXP-2460 `rowLongPress`: a long press on a Row opens the LAST press
    /// Menu inside it (its trailing slot's) through the core's `contextmenu`
    /// on the row, fires no `press` (the Button release ending it is
    /// swallowed while the Menu shows); a tap still presses; a row without
    /// one opens nothing. On a phone (no hover) the Menu is the Drawer's
    /// bottom sheet.
    func testRowLongPressCases() throws {
        let fx = try XCTUnwrap(Fixtures.json("interactions-round1.json")["rowLongPress"])
        let cases = try XCTUnwrap(fx["cases"]?.array)
        XCTAssertGreaterThanOrEqual(cases.count, 5)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let host = Round1Host()
            // A touch phone (no hover pointer): the Menu is the bottom sheet.
            var options = SurfaceOptions()
            options.theme = ThemeHandle.builtin("neutral")
            options.mode = .light
            options.settings = SurfaceSettings(hover: false)
            let m = try SurfaceModel(id: "row", options: options, host: host)
            m.setViewport(width: 390, height: 800)
            let surface = try XCTUnwrap(fx["surfaces"]?[c["surface"]?.string ?? ""], "\(name): surface")
            try m.setNested(json: surface.json)
            m.pass()
            for (i, step) in (c["steps"]?.array ?? []).enumerated() {
                let at = "\(name): step \(i) (\(step["do"]?.string ?? "?"))"
                let row = try XCTUnwrap(m.index(of: "r"), at)
                switch step["do"]?.string {
                case "longPress":
                    m.rowLongPress(row)
                    m.pass()
                    // The finger lifts: the row's Button releases.
                    if m.node(row)?.pressable == true { m.press(row) }
                case "tap": m.press(row)
                case "pick": m.press(id: "m.item.0")
                default: break
                }
                m.pass()
                XCTAssertEqual(m.layers.contains { $0.owner == "m" }, step["shown"]?.bool, "\(at): shown")
                XCTAssertEqual(host.actions.filter { $0.name == "press" }.count, step["presses"]?.number.map(Int.init), "\(at): presses")
                XCTAssertEqual(host.actions.filter { $0.name == "select" }.map { $0.context["value"]?.string }, (step["selects"]?.array ?? []).map(\.string), "\(at): selects")
                if let l = m.layers.first(where: { $0.owner == "m" }) {
                    XCTAssertEqual(l.kind, "Drawer", "\(at): the Drawer's bottom sheet")
                    XCTAssertTrue(l.modal, at)
                    XCTAssertEqual(l.position, "bottom", at)
                }
            }
        }
    }

    /// #EDE-264 / #EDE-270 `eventArgs` through the core: an action's
    /// relative paths read the event's payload first (a Menu `select`'s
    /// {value} in a host function's args, a `set`'s value, the event's
    /// context), then the scope; a Toggle with only `on.change` is a press
    /// target (`pressable`, what the tap gesture keys on) and each press
    /// runs its function.
    func testEventArgsCases() throws {
        let fx = try XCTUnwrap(Fixtures.json("interactions-round1.json")["eventArgs"])
        let cases = try XCTUnwrap(fx["cases"]?.array)
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let host = Round1Host()
            let m = try makeModel("ea", theme: "neutral", mode: .light, width: 390)
            m.host = host
            guard case .object(var root) = try XCTUnwrap(fx["surfaces"]?[c["surface"]?.string ?? ""], "\(name): surface"),
                  case .array(var kids) = root["children"] ?? .null, case .object(var first) = kids.first ?? .null else { return XCTFail("\(name): surface shape") }
            first["on"] = c["on"] ?? .null
            kids[0] = .object(first)
            root["children"] = .array(kids)
            try m.setNested(json: JSONValue.object(root).json)
            if case .object(let seed) = c["data"] ?? .null {
                for (k, v) in seed { m.setData(path: "/\(k)", value: v) }
            }
            m.pass()
            if let want = c["pressable"]?.bool { XCTAssertEqual(m.node(id: "t")?.pressable, want, "\(name): pressable") }
            for step in c["steps"]?.array ?? [] {
                m.press(id: step.string == "pick" ? "m.item.0" : "t")
                m.pass()
            }
            XCTAssertEqual(JSONValue.array(host.calls.map { .object(["name": .string($0.name), "args": .object($0.args)]) }), c["calls"], "\(name): calls")
            XCTAssertEqual(JSONValue.array(host.actions.map { .object(["name": .string($0.name), "context": $0.context]) }), c["events"], "\(name): events")
            if case .object(let after) = c["after"] ?? .null {
                for (k, v) in after { XCTAssertEqual(m.data[k], v, "\(name): /\(k)") }
            }
        }
    }
}

