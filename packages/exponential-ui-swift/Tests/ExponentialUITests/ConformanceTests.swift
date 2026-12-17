import XCTest
import SwiftUI
import ExponentialUICore
@testable import ExponentialUI

/// VAPP-91: the SwiftUI painter's Exponential UI conformance runner. Every
/// suite of `packages/exponential-ui/conformance/manifest.json`: the painted
/// ones (catalog, extension, control-geometry, layout, overlay, replay)
/// through `SurfaceModel` + `ExponentialSurface` (hosted, so every
/// `NodeView` body runs) and the painter's TextKit measurer; the pure ones
/// through this package's bindings (`ExponentialUICore`). Writes the report
/// (`conformance/report.schema.json`) to `$EXPONENTIAL_UI_CONFORMANCE_REPORT`,
/// default `<repo>/.conformance/exponential-ui-swift.json`; check it with
/// `bun run --filter @exponential_app/eui conformance:check <report>`.
@MainActor
final class ConformanceTests: XCTestCase {
    typealias Case = (name: String, error: String?)

    /// One case; a thrown error is a failure, never the end of the run.
    func run(_ name: String, _ body: () throws -> String?) -> Case {
        do { return (name, try body()) } catch { return (name, "threw \(error)") }
    }

    /// nil when the JSON texts are equal (the core's comparison).
    func same(_ got: String, _ want: JSONValue) -> String? {
        let w = want.json
        return jsonEqual(a: got, b: w) ? nil : String(jsonDiff(a: got, b: w).prefix(300))
    }

    var repo: URL { Fixtures.dir.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent() }

    var catalog: JSONValue {
        get throws { JSONValue.parse(try String(contentsOf: Fixtures.dir.deletingLastPathComponent().appendingPathComponent("catalog/core.catalog.json"), encoding: .utf8)) }
    }

    func model(_ id: String, theme: String? = defaultThemeId(), mode: Mode = .light, catalogId: String = coreCatalogId()) throws -> SurfaceModel {
        var o = SurfaceOptions(catalogId: catalogId)
        o.theme = theme.flatMap { ThemeHandle.builtin($0) }
        o.mode = mode
        return try SurfaceModel(id: id, options: o, host: NoHost())
    }

    /// Paint the model in a hosting view at `width`: every `NodeView` body
    /// evaluated; returns the node indices painted.
    func paint(_ m: SurfaceModel, width: CGFloat, height: CGFloat = 800) -> Set<Int> {
        m.setViewport(width: width, height: height)
        var painted = Set<Int>()
        m.paintProbe = { painted.insert($0) }
        defer { m.paintProbe = nil }
        let root = ExponentialSurface(model: m).frame(width: width)
        #if canImport(AppKit)
        let view = NSHostingView(rootView: root)
        view.frame = CGRect(x: 0, y: 0, width: width, height: max(m.surfaceSize.height, height))
        view.layoutSubtreeIfNeeded()
        _ = view.fittingSize
        #else
        renderInWindow(root, size: CGSize(width: width, height: max(m.surfaceSize.height, height)))
        #endif
        return painted
    }

    /// No Unknown; every visible main-tree node (no hidden ancestor, not a
    /// windowed-out list row) painted.
    func checkPainted(_ m: SurfaceModel, _ painted: Set<Int>) -> String? {
        if let u = m.nodes.first(where: { $0.component == "Unknown" }) { return "Unknown placeholder at \(u.id)" }
        if m.nodes.isEmpty { return "no nodes" }
        if m.frames.count != m.nodes.count { return "frames \(m.frames.count) ≠ nodes \(m.nodes.count)" }
        var visible = [Bool](repeating: false, count: m.nodes.count)
        for n in m.nodes {
            let parentVisible = n.parent.map { visible[$0] } ?? true
            visible[n.index] = parentVisible && !n.hidden && n.layer == 0
        }
        let missing = m.nodes.filter { visible[$0.index] && !painted.contains($0.index) }
        return missing.isEmpty ? nil : "not painted: \(missing.prefix(5).map(\.id))"
    }

    /// VAPP-200 `read-only.json`: the case built through THIS painter's
    /// settings (`SurfaceSettings.readOnly` → the core): with it, every
    /// `disabled` and `inert` id builds disabled and every `live` id enabled;
    /// without it, the `disabled` ids build enabled.
    func readOnlySuite() throws -> [Case] {
        try (Fixtures.json("read-only.json")["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "") {
                @MainActor func built(_ readOnly: Bool) throws -> [String: Bool] {
                    var o = SurfaceOptions(catalogId: coreCatalogId())
                    o.theme = nil
                    o.mode = .light
                    o.settings = SurfaceSettings(mode: .light, readOnly: readOnly)
                    let m = try SurfaceModel(id: "read-only", options: o, host: NoHost())
                    try m.setNested(json: c["node"]!.json)
                    for (k, v) in c["data"]?.object ?? [:] { m.setData(path: "/\(k)", value: v) }
                    _ = m.surface.setViewport(width: 600, height: 0, maxHeight: nil)
                    _ = try m.surface.layoutFixed(sizesJson: nil, wrap: true)
                    var out: [String: Bool] = [:]
                    for n in m.surface.nodes() where n.part == nil && n.owner == nil {
                        out[n.id] = JSONValue.parse(n.propsJson).object?["disabled"]?.bool == true
                    }
                    return out
                }
                let on = try built(true)
                let off = try built(false)
                func ids(_ key: String) -> [String] { (c[key]?.array ?? []).compactMap { $0.string } }
                var bad: [String] = []
                bad += ids("disabled").filter { on[$0] != nil && on[$0] != true }.map { "\($0) not disabled" }
                bad += ids("inert").filter { on[$0] != true }.map { "\($0) not disabled" }
                bad += ids("live").filter { on[$0] != false }.map { "\($0) not live" }
                bad += ids("disabled").filter { off[$0] == true }.map { "\($0) disabled without readOnly" }
                return bad.isEmpty ? nil : bad.joined(separator: "; ")
            }
        }
    }

    /// #EDE-301 `focus-ring.json`: every probe through the painter's recipe
    /// (`FocusRecipe`, what `FocusRing` / `RowMarker` paint) under each
    /// built-in theme × mode × contrast, the colour from the theme the
    /// painter queries (a `contrast: high` surface's effective theme) as
    /// opaque hex, alpha composited over `background`.
    func focusRingSuite() throws -> [Case] {
        var out: [Case] = []
        let f = try Fixtures.json("focus-ring.json")
        let probes = f["probes"]?.array ?? []
        for (themeId, byMode) in (f["themes"]?.object ?? [:]).sorted(by: { $0.key < $1.key }) {
            for (modeKey, entry) in (byMode.object ?? [:]).sorted(by: { $0.key < $1.key }) {
                let high = modeKey.hasSuffix("-contrast")
                let mode = Mode(rawValue: String(modeKey.split(separator: "-").first ?? "")) ?? .light
                var o = SurfaceOptions(catalogId: coreCatalogId())
                o.theme = ThemeHandle.builtin(themeId)
                o.mode = mode
                o.settings = SurfaceSettings(mode: mode == .dark ? .dark : .light, contrast: high ? .high : .normal)
                let m = try SurfaceModel(id: "focus-ring", options: o, host: NoHost())
                func opaque(_ token: String) -> String? {
                    guard let top = m.theme?.colorHex(token, mode: mode).flatMap(Self.rgba), let ground = m.theme?.colorHex("background", mode: mode).flatMap(Self.rgba) else { return nil }
                    let mix = (0..<3).map { Int((top[$0] * top[3] + ground[$0] * (1 - top[3])).rounded()) }
                    return "#" + mix.map { String(format: "%02x", $0) }.joined()
                }
                for p in probes {
                    let name = p["name"]?.string ?? "?"
                    out.append(run("\(themeId) \(modeKey) \(name)") {
                        guard m.highContrast == high else { return "the surface's highContrast is \(m.highContrast)" }
                        let i = p["input"]!
                        let fr = i["frame"]!
                        let frame = CGRect(x: fr["x"]!.number!, y: fr["y"]!.number!, width: fr["width"]!.number!, height: fr["height"]!.number!)
                        guard let target = FocusRecipe.Target(rawValue: i["target"]?.string ?? "") else { return "unknown target" }
                        let origin = i["origin"]?.string.flatMap(FocusRecipe.Origin.init(rawValue:))
                        let outline = FocusRecipe.outline(target: target, origin: origin, highContrast: high, frame: frame, radius: CGFloat(i["radius"]?.number ?? 0))
                        let marker = FocusRecipe.marker(target: target, selected: i["selected"]?.bool ?? false, rtl: i["direction"]?.string == "rtl", frame: frame)
                        func box(_ r: CGRect) -> [String: JSONValue] { ["x": .number(r.minX), "y": .number(r.minY), "width": .number(r.width), "height": .number(r.height)] }
                        var got: [String: JSONValue] = ["outline": .null, "marker": .null]
                        if let outline {
                            var b = box(outline.frame)
                            b["radius"] = .number(outline.radius)
                            b["strokeWidth"] = .number(outline.strokeWidth)
                            b["token"] = .string(outline.token)
                            b["color"] = opaque(outline.token).map { .string($0) } ?? .null
                            got["outline"] = .object(b)
                        }
                        if let marker {
                            var b = box(marker.frame)
                            b["token"] = .string(marker.token)
                            b["color"] = opaque(marker.token).map { .string($0) } ?? .null
                            got["marker"] = .object(b)
                        }
                        return same(JSONValue.object(got).json, entry["cases"]?[name] ?? .null)
                    })
                }
            }
        }
        return out
    }

    /// `#rgb`, `#rrggbb` or `#rrggbbaa` → [r, g, b] 0…255 + alpha 0…1.
    static func rgba(_ hex: String) -> [Double]? {
        var h = hex.trimmingCharacters(in: .whitespaces)
        guard h.hasPrefix("#") else { return nil }
        h.removeFirst()
        if h.count == 3 || h.count == 4 { h = h.map { "\($0)\($0)" }.joined() }
        guard h.count == 6 || h.count == 8, let v = UInt64(h, radix: 16) else { return nil }
        let c = h.count == 8 ? v : (v << 8) | 0xff
        return [Double((c >> 24) & 0xff), Double((c >> 16) & 0xff), Double((c >> 8) & 0xff), Double(c & 0xff) / 255]
    }

    // MARK: - suites

    func catalogSuite() throws -> [Case] {
        try (Fixtures.json("catalog-components.json")["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                let reduced = JSONValue.parse(try reduceNestedJson(nestedJson: c["node"]!.json, catalogId: coreCatalogId(), extensionsJson: nil))
                if let issues = reduced["issues"]?.array, !issues.isEmpty { return "issues \(issues)" }
                let m = try model("catalog")
                let out = try m.setNested(json: c["node"]!.json)
                if out.issuesJson != "[]" { return "surface issues \(out.issuesJson)" }
                return checkPainted(m, paint(m, width: 400))
            }
        }
    }

    func macrosSuite() throws -> [Case] {
        try (Fixtures.json("catalog-macros.json")["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                same(try reduceNestedJson(nestedJson: c["input"]!.json, catalogId: coreCatalogId(), extensionsJson: nil), .object(["root": c["expected"]!, "issues": .array([])]))
            }
        }
    }

    func basicMapSuite() throws -> [Case] {
        try (Fixtures.json("catalog-basic-map.json")["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                same(try reduceSurfaceJson(componentsJson: c["components"]!.json, catalogId: basicCatalogId(), extensionsJson: nil), c["expected"]!)
            }
        }
    }

    /// The extension's natives reach a painter: measured by it, painted by it.
    final class ProbePainter: ExtensionPainter {
        var measured = 0
        var painted = 0
        func measure(_ leaf: ExtensionLeaf, wrap: CGFloat?) -> CGSize? {
            measured += 1
            return CGSize(width: 120, height: 40)
        }
        func paint(_ context: ExtensionContext) -> AnyView {
            painted += 1
            return AnyView(Color.red)
        }
    }

    func extensionSuite() throws -> [Case] {
        let f = try Fixtures.json("catalog-extension.json")
        let ext = f["extension"]!
        let kinds = (ext["components"]?.object ?? [:]).filter { $0.value["kind"]?.string == "native" }.map(\.key)
        return (f["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                if let d = same(try reduceSurfaceJson(componentsJson: c["components"]!.json, catalogId: c["catalogId"]!.string!, extensionsJson: JSONValue.array([ext]).json), c["expected"]!) { return d }
                guard c["expected"]!.json.contains(#""component":"Extension""#) else { return nil }
                let probe = ProbePainter()
                let m = try model("ext", catalogId: c["catalogId"]!.string!)
                try m.register(extension: ext.json, painters: Dictionary(uniqueKeysWithValues: kinds.map { ($0, probe as ExtensionPainter) }))
                _ = try m.setComponents(json: c["components"]!.json)
                let painted = paint(m, width: 400)
                if let d = checkPainted(m, painted) { return d }
                let leaves = m.nodes.filter { $0.component == "Extension" }
                if leaves.isEmpty { return "no Extension leaf" }
                if probe.measured == 0 { return "the painter measured nothing" }
                if probe.painted == 0 { return "the painter painted nothing" }
                if let l = leaves.first(where: { m.frame($0.index).height != 40 }) { return "\(l.id) not at the painter's size" }
                return nil
            }
        }
    }

    func themeResolvedSuite() throws -> [Case] {
        try (Fixtures.json("theme-resolved.json")["themes"]?.object ?? [:]).sorted { $0.key < $1.key }.map { id, expected in
            run(id) {
                guard let json = builtinThemeJson(id: id) else { return "not a built-in" }
                // The painter's handle loads the same theme.
                guard ThemeHandle.builtin(id)?.id == id else { return "ThemeHandle.builtin(\(id)) failed" }
                return same(json, expected)
            }
        }
    }

    func themeRecipesSuite() throws -> [Case] {
        var themes: [String: String] = [:]
        for id in builtinThemeIds() { themes[id] = builtinThemeJson(id: id) }
        return try (Fixtures.json("theme-recipes.json")["cases"]?.array ?? []).map { c in
            let component = c["component"]!.string!, part = c["part"]!.string!
            return run("\(component)/\(part) \(c["props"]!.json)") {
                for (themeId, byMode) in c["visuals"]?.object ?? [:] {
                    guard let theme = themes[themeId] else { return "\(themeId): not a built-in" }
                    for (mode, byState) in byMode.object ?? [:] {
                        for (state, style) in byState.object ?? [:] {
                            let got = try resolveRecipeJson(themeJson: theme, component: component, part: part, propsJson: c["props"]!.json, states: state == "default" ? [] : [state], mode: mode)
                            if let d = same(got, style) { return "\(themeId)/\(mode)/\(state): \(d)" }
                        }
                    }
                }
                return nil
            }
        }
    }

    func themeExtendsSuite() throws -> [Case] {
        try (Fixtures.json("theme-extends.json")["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                let resolved = try loadThemeJson(themeJson: c["theme"]!.json, parentsJson: nil)
                if let d = same(JSONValue.parse(resolved)["chain"]?.json ?? "null", c["expected"]!["chain"]!) { return "chain: \(d)" }
                // The painter's handle loads it too.
                _ = try ThemeHandle.load(json: c["theme"]!.json)
                for p in c["expected"]!["probes"]?.array ?? [] {
                    let got = try resolveRecipeJson(themeJson: resolved, component: p["component"]!.string!, part: p["part"]!.string!, propsJson: (p["props"] ?? .object([:])).json, states: (p["states"]?.array ?? []).compactMap(\.string), mode: p["mode"]!.string!)
                    if let d = same(got, p["style"]!) { return "\(p["component"]!.string!)/\(p["part"]!.string!): \(d)" }
                }
                return nil
            }
        }
    }

    func themeInvalidSuite() throws -> [Case] {
        // The validator reports issues in the theme's KEY order, so each
        // case's theme goes in as the fixture's own text (`JSONValue`
        // objects are unordered: re-serialising would reorder the issues).
        let raw = try Fixtures.text("theme-invalid.json")
        let texts = RawJSON.arrayElements(in: RawJSON.value(of: "cases", inObject: raw) ?? "[]").map { RawJSON.value(of: "theme", inObject: $0) }
        return try (Fixtures.json("theme-invalid.json")["cases"]?.array ?? []).enumerated().map { i, c in
            run(c["name"]?.string ?? "?") {
                let theme = (i < texts.count ? texts[i] : nil) ?? c["theme"]!.json
                if (try? ThemeHandle.load(json: theme)) != nil { return "loaded" }
                return same(themeIssuesJson(themeJson: theme, parentsJson: nil), c["issues"]!)
            }
        }
    }

    /// The border box the PAINTER gives a control's sizing part: its node's
    /// frame (the measurer's answer) + the box it paints with, or the box
    /// it draws a sub-part with (Slider thumb, Segmented item).
    func measuredBox(_ m: SurfaceModel, component: String, part: String) -> [String: Double]? {
        func box(_ i: Int) -> [String: Double] {
            let f = m.frame(i), s = m.style(i)
            // A CONTAINER part (a NumberField / ChipInput `field`) keeps its
            // padding in the layout, not the visual: the recipe's, which the
            // core lays its children out with (gpui `control_geometry_suite`).
            let n = m.node(i)
            let recipe = n.flatMap { n in n.isLeaf ? nil : m.part(n.recipeComponent, n.part ?? "root", props: m.ownerProps(i)).style }
            let ph = s.paddingHorizontal > 0 ? s.paddingHorizontal : recipe?.paddingHorizontal ?? 0
            let pv = s.paddingVertical > 0 ? s.paddingVertical : recipe?.paddingVertical ?? 0
            return ["width": f.width, "height": f.height, "paddingHorizontal": ph, "paddingVertical": pv, "gap": s.gap, "borderWidth": s.borderWidth, "borderRadius": min(s.radius, 9999)].mapValues { Double($0) }
        }
        func drawn(_ d: DrawnBox) -> [String: Double] {
            var out: [String: Double] = ["height": d.height, "paddingHorizontal": d.paddingHorizontal, "paddingVertical": d.paddingVertical, "gap": d.gap, "borderWidth": d.borderWidth, "borderRadius": min(d.borderRadius, 9999)].mapValues { Double($0) }
            if let w = d.width { out["width"] = Double(w) }
            return out
        }
        switch (component, part) {
        case ("Slider", "thumb"):
            guard let track = m.nodes.first(where: { $0.component == "Slider" && $0.part == "track" }) else { return nil }
            return drawn(m.part("Slider", "thumb", props: m.ownerProps(track.index)).sliderThumbBox)
        case ("Segmented", "item"):
            guard let g = m.nodes.first(where: { $0.component == "Segmented" }) else { return nil }
            var d = m.part("Segmented", "item", props: g.props).toggleItemBox
            // The leaf's frame holds the items at their drawn height.
            d.height = min(d.height, m.frame(g.index).height - 2 * m.style(g.index).paddingVertical)
            return drawn(d)
        case (_, "root"):
            return m.nodes.first.map { box($0.index) }
        case ("Radio", "item"):
            return m.nodes.first(where: { $0.component == "Radio" && $0.part == "dot" }).map { box($0.index) }
        default:
            return m.nodes.first(where: { $0.recipeComponent == component && $0.part == part }).map { box($0.index) }
        }
    }

    /// `check_geometry`: every key the fixture fixes within 0.5, except
    /// `height` when the fixture has `minHeight` (then only the floor).
    func checkGeometry(_ want: [String: JSONValue], _ got: [String: Double]) -> String? {
        var issues: [String] = []
        for key in ["width", "height", "paddingHorizontal", "paddingVertical", "borderWidth", "borderRadius"] {
            guard let w = want[key]?.number else { continue }
            if key == "height", want["minHeight"] != nil { continue }
            guard let a = got[key] else { issues.append("\(key) \(w)≠nil"); continue }
            if abs(a - w) > 0.5 { issues.append("\(key) \(w)≠\(a)") }
        }
        if let floor = want["minHeight"]?.number, (got["height"] ?? 0) + 0.5 < floor { issues.append("minHeight \(floor)>\(got["height"] ?? 0)") }
        return issues.isEmpty ? nil : issues.joined(separator: ", ")
    }

    func controlGeometrySuite() throws -> [Case] {
        let f = try Fixtures.json("control-geometry.json")
        let components = try catalog["components"]?.object ?? [:]
        var out: [Case] = []
        for (themeId, byComponent) in (f["themes"]?.object ?? [:]).sorted(by: { $0.key < $1.key }) {
            for (component, entry) in (byComponent.object ?? [:]).sorted(by: { $0.key < $1.key }) {
                let part = entry["part"]!.string!
                for (name, c) in (entry["cases"]?.object ?? [:]).sorted(by: { $0.key < $1.key }) {
                    out.append(run("\(themeId) \(component) \(name)") {
                        var props = components[component]?["example"]?.object ?? [:]
                        for (k, v) in c["props"]?.object ?? [:] { props[k] = v }
                        let m = try model("cg", theme: themeId)
                        try m.setNested(json: JSONValue.object(["id": .string("root"), "component": .string(component), "props": .object(props)]).json)
                        m.setViewport(width: 360, height: 800)
                        guard let box = measuredBox(m, component: component, part: part) else { return "part \(part) not painted" }
                        return checkGeometry(c["geometry"]?.object ?? [:], box)
                    })
                }
            }
        }
        return out
    }

    func layoutSuite() throws -> [Case] {
        let fx = try Fixtures.json("layout-geometry.json")
        return (fx["cases"]?.object ?? [:]).sorted { $0.key < $1.key }.map { name, c in
            run(name) {
                var tree = fx["surface"]!.object!
                var style = tree["style"]?.object ?? [:]
                style["direction"] = c["direction"]
                tree["style"] = .object(style)
                let m = try model("geometry", theme: nil)
                m.fixedMeasure = true
                let outcome = try m.setNested(json: JSONValue.object(tree).json)
                if outcome.issuesJson != "[]" { return "issues \(outcome.issuesJson)" }
                let width = c["width"]!.number!
                _ = m.surface.setViewport(width: Float(width), height: 0, maxHeight: nil)
                let out = try m.surface.layoutFixed(sizesJson: fx["measures"]!.json, wrap: false)
                m.setViewport(width: CGFloat(width), height: 0)
                let expected = c["frames"]?.array ?? []
                if out.frames.count != expected.count { return "\(out.frames.count) frames, expected \(expected.count)" }
                for (i, want) in expected.enumerated() {
                    let f = out.frames[i]
                    let rect = CGRect(f)
                    let id = m.nodes[Int(f.index)].id
                    if id != want["id"]?.string { return "order at \(i): \(id)" }
                    for (k, v) in [("x", rect.minX), ("y", rect.minY), ("w", rect.width), ("h", rect.height)] {
                        if abs(Double(v) - want[k]!.number!) > 0.001 { return "\(id).\(k) = \(v), expected \(want[k]!.number!)" }
                    }
                }
                return nil
            }
        }
    }

    func overlaySuite() throws -> [Case] {
        let fx = try Fixtures.json("overlay-geometry.json")
        let tolerance = fx["tolerancePx"]?.number ?? 0
        return (fx["cases"]?.array ?? []).map { c in
            run(c["name"]?.string ?? "?") {
                let a = c["anchor"]!, s = c["size"]!, v = c["viewport"]!, e = c["expected"]!
                let vw = v["width"]!.number!, vh = v["height"]!.number!
                // The painter's popover: anchored at the core's placement.
                // VAPP-276: `align` along the side; `byId` = no trigger, the
                // Popover names a SIBLING box in `anchor`.
                let align = c["align"]?.string ?? "center"
                let at: JSONValue = .object(["position": .string("absolute"), "left": a["x"]!, "top": a["y"]!, "width": a["width"]!, "height": a["height"]!])
                let content: JSONValue = .array([.object(["id": .string("content"), "component": .string("Box"), "style": .object(["width": s["width"]!, "height": s["height"]!])])])
                let children: JSONValue = c["byId"]?.bool == true
                    ? .array([
                        .object(["id": .string("anchor"), "component": .string("Box"), "style": at]),
                        .object(["id": .string("pop"), "component": .string("Popover"), "props": .object(["open": .bool(true), "side": c["side"]!, "align": .string(align), "anchor": .string("anchor")]), "children": content]),
                    ])
                    : .array([.object([
                        "id": .string("pop"), "component": .string("Popover"),
                        "props": .object(["open": .bool(true), "side": c["side"]!, "align": .string(align)]),
                        "style": at,
                        "slots": .object(["trigger": .object(["id": .string("anchor"), "component": .string("Box"), "style": .object(["width": a["width"]!, "height": a["height"]!])])]),
                        "children": content,
                    ])])
                let tree: JSONValue = .object([
                    "id": .string("root"), "component": .string("Box"),
                    "style": .object(["position": .string("relative"), "width": .number(vw), "height": .number(vh), "overflow": .string("hidden")]),
                    "children": children,
                ])
                let m = try model("ov", theme: "neutral")
                try m.setNested(json: tree.json)
                m.setViewport(width: CGFloat(vw), height: CGFloat(vh))
                _ = paint(m, width: CGFloat(vw), height: CGFloat(vh))
                guard let layer = m.layers.first(where: { $0.kind == "Popover" }) else { return "no popover layer" }
                let got = layer.frame
                let want = try placeOverlayAligned(anchorX: a["x"]!.number!, anchorY: a["y"]!.number!, anchorW: a["width"]!.number!, anchorH: a["height"]!.number!, sizeW: Double(got.width), sizeH: Double(got.height), viewportW: vw, viewportH: vh, side: c["side"]!.string!, align: align)
                if layer.placementSide != e["side"]?.string { return "side \(layer.placementSide ?? "nil")" }
                if want.side != e["side"]?.string { return "placeOverlay side \(want.side)" }
                if layer.flipped != (e["flipped"]?.bool ?? false) { return "flipped \(layer.flipped)" }
                if abs(Double(got.minX) - want.x) > tolerance || abs(Double(got.minY) - want.y) > tolerance { return "frame \(got) vs \(want.x),\(want.y)" }
                return nil
            }
        }
    }

    func replaySuite() throws -> [Case] {
        let sink = try Fixtures.json("kitchen-sink.json")
        var expected = try Fixtures.json("kitchen-sink.expanded.json").object ?? [:]
        expected["$comment"] = nil
        // The expanded tree's pre-order.
        var order: [String] = []
        func walk(_ n: JSONValue) {
            if let id = n["id"]?.string { order.append(id) }
            for (_, slot) in (n["slots"]?.object ?? [:]).sorted(by: { $0.key < $1.key }) { walk(slot) }
            for child in n["children"]?.array ?? [] { walk(child) }
        }
        walk(expected["root"] ?? .null)
        var out: [Case] = []
        for themeId in builtinThemeIds() {
            for mode in Mode.allCases {
                out.append(run("\(themeId)/\(mode.rawValue)") {
                    if let d = same(try reduceNestedJson(nestedJson: sink.json, catalogId: coreCatalogId(), extensionsJson: nil), .object(expected)) { return "reduced tree differs: \(d)" }
                    let m = try model("ks", theme: themeId, mode: mode)
                    let outcome = try m.setNested(json: sink.json)
                    if outcome.issuesJson != "[]" { return "issues \(outcome.issuesJson)" }
                    try m.apply(json: #"{"version":"1.0","updateDataModel":{"surfaceId":"ks","value":{"posts":[{"title":"One"},{"title":"Two"}],"ui":{"confirmOpen":false}}}}"#)
                    for width in [390.0, 900.0] {
                        let painted = paint(m, width: width)
                        if let d = checkPainted(m, painted) { return "\(width): \(d)" }
                        // Accessibility order = pre-order: the painter sorts
                        // VoiceOver by node index, which must follow the
                        // expanded tree's pre-order for every painted node.
                        let idx = order.compactMap { m.index(of: $0) }.filter { painted.contains($0) }
                        if idx.count < 50 { return "\(width): only \(idx.count) nodes painted" }
                        for (i, v) in idx.enumerated() where i > 0 && v <= idx[i - 1] { return "\(width): a11y order is not the pre-order at \(m.nodes[v].id)" }
                        for n in m.nodes { if let p = n.parent, p >= n.index { return "\(n.id) before its parent" } }
                    }
                    return nil
                })
            }
        }
        return out
    }

    func feed(_ decoder: (String) -> String, _ end: () -> String, _ chunks: [JSONValue]) -> JSONValue {
        var messages: [JSONValue] = [], issues: [JSONValue] = []
        for out in chunks.map({ decoder($0.string ?? "") }) + [end()] {
            let v = JSONValue.parse(out)
            messages += v["messages"]?.array ?? []
            issues += v["issues"]?.array ?? []
        }
        return .object(["messages": .array(messages), "issues": .array(issues)])
    }

    /// `feed` plus the prose pieces (`text`, absent when empty).
    func feedExpress(_ decoder: (String) -> String, _ end: () -> String, _ chunks: [JSONValue]) -> JSONValue {
        var messages: [JSONValue] = [], issues: [JSONValue] = [], text: [JSONValue] = []
        for out in chunks.map({ decoder($0.string ?? "") }) + [end()] {
            let v = JSONValue.parse(out)
            messages += v["messages"]?.array ?? []
            issues += v["issues"]?.array ?? []
            text += v["text"]?.array ?? []
        }
        var out: [String: JSONValue] = ["messages": .array(messages), "issues": .array(issues)]
        if !text.isEmpty { out["text"] = .array(text) }
        return .object(out)
    }

    /// #AXC-12: `host-transport.json` `express*`: the Express inference format on every wire.
    func expressSuite() throws -> [Case] {
        let f = try Fixtures.json("host-transport.json")
        var out: [Case] = []
        for c in f["express"]?.array ?? [] {
            out.append(run("express: \(c["name"]?.string ?? "")") {
                let d = ExpressDecoder(wrapped: c["wrapped"]?.bool ?? true, surfaceId: c["surfaceId"]?.string ?? "main")
                return same(feedExpress({ d.push(chunk: $0) }, { d.end() }, c["chunks"]?.array ?? []).json, c["expected"]!)
            })
        }
        // #VAPP-300: the open block after every push, then after end().
        for c in f["expressOpen"]?.array ?? [] {
            out.append(run("open: \(c["name"]?.string ?? "")") {
                let chunks = (c["chunks"]?.array ?? []).compactMap(\.string)
                let reads: [String]
                switch c["decoder"]?.string {
                case "sse":
                    let d = SseDecoder.withSurface(surfaceId: c["surfaceId"]?.string)
                    reads = chunks.map { d.push(chunk: $0) } + [d.end()]
                case "ws":
                    let d = FrameDecoder(surfaceId: c["surfaceId"]?.string)
                    reads = chunks.map { d.push(frame: $0) } + [d.end()]
                default:
                    let d = ExpressDecoder(wrapped: c["wrapped"]?.bool ?? true, surfaceId: c["surfaceId"]?.string ?? "main")
                    reads = chunks.map { d.push(chunk: $0) } + [d.end()]
                }
                return same(JSONValue.array(reads.map { JSONValue.parse($0)["open"] ?? .array([]) }).json, c["expected"]!)
            })
        }
        for c in f["expressSse"]?.array ?? [] {
            out.append(run("sse: \(c["name"]?.string ?? "")") {
                let d = SseDecoder.withSurface(surfaceId: c["surfaceId"]?.string)
                return same(feedExpress({ d.push(chunk: $0) }, { d.end() }, c["chunks"]?.array ?? []).json, c["expected"]!)
            })
        }
        for c in f["expressWs"]?.array ?? [] {
            out.append(run("ws: \(c["name"]?.string ?? "")") {
                let d = FrameDecoder(surfaceId: c["surfaceId"]?.string)
                return same(feedExpress({ d.push(frame: $0) }, { d.end() }, c["frames"]?.array ?? []).json, c["expected"]!)
            })
        }
        for c in f["expressMcp"]?.array ?? [] {
            out.append(run("mcp: \(c["name"]?.string ?? "")") { same(try messagesFromMcpResultWithJson(resultJson: c["result"]!.json, surfaceId: c["surfaceId"]?.string), c["expected"]!) })
        }
        for c in f["expressContentTypes"]?.array ?? [] {
            out.append(run("contentType: \(c["name"]?.string ?? "")") { same(JSONValue.string(inferenceFormatOf(contentType: c["contentType"]?.string ?? "")).json, c["expected"]!) })
        }
        for c in f["expressCapabilities"]?.array ?? [] {
            out.append(run("capabilities: \(c["name"]?.string ?? "")") {
                same(try rendererCapabilitiesWithJson(extensionIds: (c["extensionIds"]?.array ?? []).compactMap(\.string), inlineCatalogsJson: nil, inferenceFormats: c["inferenceFormats"]?.array?.compactMap(\.string)), c["expected"]!)
            })
        }
        return out
    }

    func transportSuite() throws -> [Case] {
        let f = try Fixtures.json("host-transport.json")
        var out: [Case] = []
        for c in f["jsonl"]?.array ?? [] {
            out.append(run("jsonl: \(c["name"]?.string ?? "")") {
                let d = JsonlDecoder()
                return same(feed({ d.push(chunk: $0) }, { d.end() }, c["chunks"]?.array ?? []).json, c["expected"]!)
            })
        }
        for c in f["sse"]?.array ?? [] {
            out.append(run("sse: \(c["name"]?.string ?? "")") {
                let d = SseDecoder()
                return same(feed({ d.push(chunk: $0) }, { d.end() }, c["chunks"]?.array ?? []).json, c["expected"]!)
            })
        }
        for c in f["mcp"]?.array ?? [] {
            out.append(run("mcp: \(c["name"]?.string ?? "")") { same(try messagesFromMcpResultJson(resultJson: c["result"]!.json), c["expected"]!) })
        }
        for c in f["mcpAction"]?.array ?? [] {
            out.append(run("mcpAction: \(c["name"]?.string ?? "")") { same(try mcpActionCallJson(messageJson: c["message"]!.json, tool: c["tool"]?.string, metadataJson: c["metadata"]?.json), c["expected"]!) })
        }
        return out
    }

    func policySuite() throws -> [Case] {
        let f = try Fixtures.json("host-policy.json")
        var out: [Case] = []
        for c in f["functions"]?.array ?? [] {
            out.append(run("function: \(c["name"]?.string ?? "")") {
                same(JSONValue.string(try decideFunction(policyJson: c["policy"]?.json, name: c["fn"]!.string!, registered: c["registered"]!.bool!)).json, c["expected"]!)
            })
        }
        for c in f["combine"]?.array ?? [] {
            out.append(run("combine: \(c["a"]?.string ?? "") + \(c["b"]?.string ?? "")") {
                same(JSONValue.string(try combineDecisions(a: c["a"]!.string!, b: c["b"]!.string!)).json, c["expected"]!)
            })
        }
        for c in f["urls"]?.array ?? [] {
            out.append(run("url: \(c["name"]?.string ?? "")") { same(try decideUrlJson(policyJson: c["policy"]?.json, url: c["url"]!.string!), c["expected"]!) })
        }
        for c in f["media"]?.array ?? [] {
            out.append(run("media: \(c["name"]?.string ?? "")") {
                let got = try mediaRequestJson(url: c["url"]!.string!, optionsJson: c["options"]!.json) ?? "null"
                if let d = same(got, c["expected"]!) { return d }
                // The host's URLRequest carries the same url + headers.
                let host = ExponentialHost(HostOptions(policy: HostPolicy(media: try JSONDecoder().decode(MediaOptions.self, from: Data(c["options"]!.json.utf8)))))
                let r = host.mediaRequest(c["url"]!.string!)
                guard let want = c["expected"], !want.isNull else { return r == nil ? nil : "host built a request" }
                if r?.url?.absoluteString != want["url"]?.string { return "host url \(r?.url?.absoluteString ?? "nil")" }
                for (k, v) in want["headers"]?.object ?? [:] where r?.value(forHTTPHeaderField: k) != v.string { return "host header \(k)" }
                return nil
            })
        }
        for c in f["sources"]?.array ?? [] {
            out.append(run("source: \(c["uri"]?.string ?? "")") { same(parseSourceJson(uri: c["uri"]!.string!) ?? "null", c["expected"]!) })
        }
        // VAPP-122: the bind action's params encoding.
        for c in f["sourceParams"]?.array ?? [] {
            out.append(run("sourceParams: \(c["expected"]?.string ?? "")") { same(JSONValue.string(sourceWithParamsJson(source: c["source"]!.string!, paramsJson: c["params"]?.json)).json, c["expected"]!) })
        }
        for c in f["negotiation"]?.array ?? [] {
            let ids = (c["extensionIds"]?.array ?? []).compactMap(\.string)
            out.append(run("negotiation: \(ids.count) extension ids") {
                if let d = same(JSONValue.array(supportedCatalogIdsFor(extensionIds: ids).map { .string($0) }).json, c["expected"]!["supportedCatalogIds"]!) { return d }
                return same(try! rendererCapabilitiesJson(extensionIds: ids, inlineCatalogsJson: nil), c["expected"]!["rendererCapabilities"]!)
            })
        }
        return out
    }

    func routerSuite() throws -> [Case] {
        let f = try Fixtures.json("host-router.json")
        let packages = f["packages"]!
        var out: [Case] = []
        for v in f["validation"]?.array ?? [] {
            let id = v["package"]!.string!
            out.append(run("validation: \(id)") { same(try validatePackageJson(packageJson: packages[id]!.json, catalogIds: nil), v["expected"]!) })
        }
        // VAPP-122: a record against its kind's schema.
        for c in f["records"]?.array ?? [] {
            let schema = packages[c["package"]!.string!]!["records"]![c["kind"]!.string!]!["schema"]!
            out.append(run("records: \(c["name"]?.string ?? "")") { same(try validateRecordJson(schemaJson: schema.json, dataJson: c["data"]!.json), c["expected"]!) })
        }
        // VAPP-218: the screens a host opens, the navigate targets.
        for c in f["screens"]?.array ?? [] {
            let pkg = packages[c["package"]!.string!]!
            out.append(run("screens: \(c["name"]?.string ?? "")") { same(try resolveScreenJson(packageJson: pkg.json, screen: c["screen"]?.string, paramsJson: c["params"]?.json), c["expected"]!) })
        }
        for c in f["navigate"]?.array ?? [] {
            let pkg = packages[c["package"]!.string!]!
            out.append(run("navigate: \(c["name"]?.string ?? "")") { same(try navigateTargetJson(packageJson: pkg.json, argsJson: c["args"]!.json), c["expected"]!) })
        }
        // #EXP-1674: what a link from another app may open.
        for c in f["crossApp"]?.array ?? [] {
            let pkg = packages[c["package"]!.string!]!
            let params: [String: String]? = c["params"]?.object?.compactMapValues(\.string)
            out.append(run("crossApp: \(c["name"]?.string ?? "")") {
                let got: JSONValue
                switch Screens.crossAppTarget(pkg, screen: c["screen"]?.string, params: params) {
                case let .success(t): got = .object(["screen": .string(t.screen), "params": .object(t.params.mapValues { .string($0) })])
                case let .failure(r): got = .object(["error": .string(r.message)])
                }
                return same(got.json, c["expected"]!)
            })
        }
        for flow in f["flows"]?.array ?? [] {
            out.append(run("flow: \(flow["name"]?.string ?? "")") {
                let router = HostRouter(extensionIds: (flow["extensionIds"]?.array ?? []).compactMap(\.string))
                for id in (flow["packages"]?.array ?? []).compactMap(\.string) {
                    if let d = same(try router.installPackage(packageJson: packages[id]!.json), flow["installIssues"]![id]!) { return "install \(id): \(d)" }
                }
                for (i, step) in (flow["steps"]?.array ?? []).enumerated() {
                    if let d = same(router.routeJson(messageJson: step["message"]!.json, trusted: step["trusted"]?.bool ?? false), step["expected"]!) { return "step \(i): \(d)" }
                }
                return nil
            })
        }
        return out
    }

    /// Round 9 §15: the A2UI 1.0 wire.
    func a2ui10Suite() throws -> [Case] {
        let f = try Fixtures.json("a2ui10-messages.json")
        let packages = f["packages"]!
        func names(_ v: JSONValue?) -> [String] { (v?.array ?? []).compactMap(\.string) }
        var out: [Case] = []
        for c in f["ids"]?.array ?? [] {
            let id = c["id"]!.string!
            out.append(run("id \(id)") {
                same(JSONValue.object(["identifier": .bool(isIdentifier(id: id)), "mangle": .string(mangleId(id: id))]).json, c["expected"]!)
            })
        }
        for flow in f["flows"]?.array ?? [] {
            out.append(run("flow: \(flow["name"]?.string ?? "")") {
                let router = HostRouter(extensionIds: names(flow["extensionIds"]))
                for id in names(flow["inlineCatalogs"]) { router.registerInlineCatalog(id: id) }
                for id in names(flow["packages"]) { _ = try router.installPackage(packageJson: packages[id]!.json) }
                for (i, step) in (flow["steps"]?.array ?? []).enumerated() {
                    let got = router.routeJson(messageJson: step["message"]!.json, trusted: step["trusted"]?.bool ?? false)
                    if let d = same(got, step["expected"]!) { return "step \(i): \(d)" }
                }
                return nil
            })
        }
        for c in f["mint"]?.array ?? [] {
            out.append(run("mint: \(c["name"]?.string ?? "")") {
                let router = HostRouter(extensionIds: [])
                func ops(_ kind: String, _ body: JSONValue) -> String {
                    let routed = JSONValue.parse(router.routeJson(messageJson: JSONValue.object(["version": .string("1.0"), kind: body]).json, trusted: false))
                    return JSONValue.array((routed.array ?? []).map { $0["op"] ?? .null }).json
                }
                for (i, step) in (c["steps"]?.array ?? []).enumerated() {
                    let got: String
                    if let id = step["create"] {
                        got = ops("createSurface", .object(["surfaceId": id, "catalogId": .string("https://ui.exponential.at/catalogs/core/v1")]))
                    } else if let id = step["delete"] {
                        got = ops("deleteSurface", .object(["surfaceId": id]))
                    } else {
                        got = JSONValue.string(router.mintSurfaceId(base: step["mint"]!.string!)).json
                    }
                    if let d = same(got, step["expected"]!) { return "step \(i): \(d)" }
                }
                return nil
            })
        }
        for c in f["errors"]?.array ?? [] {
            out.append(run("error: \(c["name"]?.string ?? "")") {
                let got: String
                if let call = c["target"]?["functionCallId"]?.string {
                    got = functionErrorMessageJson(code: c["code"]!.string!, functionCallId: call, message: c["message"]!.string!, path: c["path"]?.string)
                } else {
                    got = errorMessageJson(code: c["code"]!.string!, surfaceId: c["target"]!["surfaceId"]!.string!, message: c["message"]!.string!, path: c["path"]?.string)
                }
                return same(got, c["expected"]!)
            })
        }
        for c in f["rendererCalls"]?.array ?? [] {
            out.append(run("rendererCall: \(c["name"]?.string ?? "")") {
                same(try answerRendererCallJson(opJson: c["op"]!.json, dataJson: c["data"]?.json ?? "{}", availableCatalogIds: nil), c["expected"]!)
            })
        }
        for c in f["actions"]?.array ?? [] {
            let i = c["input"]!
            out.append(run("action: \(c["name"]?.string ?? "")") {
                same(try actionMessageWithUserMessageJson(surfaceId: i["surfaceId"]!.string!, componentId: i["sourceComponentId"]!.string!, name: i["name"]!.string!, contextJson: i["context"]!.json, payloadJson: i["payload"]?.json, timestamp: i["timestamp"]!.string!, userMessage: i["userMessage"]?.string), c["expected"]!)
            })
        }
        for c in f["cards"]?.array ?? [] {
            out.append(run("card: \(c["name"]?.string ?? "")") {
                same(try cardV10Json(cardJson: c["input"]!.json), c["expected"]!)
            })
        }
        return out
    }

    func suite(_ id: String) throws -> [Case] {
        switch id {
        case "catalog": try catalogSuite()
        case "macros": try macrosSuite()
        case "basic-map": try basicMapSuite()
        case "extension": try extensionSuite()
        case "theme-resolved": try themeResolvedSuite()
        case "theme-recipes": try themeRecipesSuite()
        case "theme-extends": try themeExtendsSuite()
        case "theme-invalid": try themeInvalidSuite()
        case "control-geometry": try controlGeometrySuite()
        case "layout": try layoutSuite()
        case "overlay": try overlaySuite()
        case "replay": try replaySuite()
        case "host-transport": try transportSuite()
        case "host-express": try expressSuite()
        case "host-policy": try policySuite()
        case "host-router": try routerSuite()
        case "a2ui10": try a2ui10Suite()
        // Manifest v2 (round 2): `Round2Suites`.
        case "bind": try Round2Suites.bind()
        case "style-conditions": try Round2Suites.styleConditions()
        case "code-tokens": try Round2Suites.codeTokens()
        case "format": try Round2Suites.format()
        case "template-items": try Round2Suites.templateItems()
        case "text-direction": try Round2Suites.textDirection()
        case "resizable": try Round2Suites.resizable()
        case "virtual-list": try Round2Suites.virtualList()
        case "animations": try Round2Suites.animations()
        case "pointer": try Round2Suites.pointer()
        case "read-only": try readOnlySuite()
        case "text-shimmer": try Round2Suites.textShimmer()
        case "text-clusters": try Round2Suites.textClusters()
        case "focus-ring": try focusRingSuite()
        default: [("suite \(id)", "the runner does not know the suite \(id): add it")]
        }
    }

    func testTheSwiftUIPainterPassesEveryConformanceSuiteAndWritesItsReport() throws {
        try XCTSkipUnless(Fixtures.available(), "fixtures not in this checkout")
        let manifest = JSONValue.parse(try String(contentsOf: Fixtures.dir.deletingLastPathComponent().appendingPathComponent("conformance/manifest.json"), encoding: .utf8))
        var suites: [String: JSONValue] = [:]
        var problems: [String] = []
        for s in manifest["suites"]?.array ?? [] {
            let id = s["id"]!.string!
            let cases = try suite(id)
            let failed = cases.compactMap { c in c.error.map { "\(c.name): \($0)" } }
            let want = Int(s["cases"]!.number!)
            if cases.count != want { problems.append("\(id): ran \(cases.count) of \(want) cases") }
            if !failed.isEmpty { problems.append("\(id): \(failed.count) failed\n  \(failed.prefix(20).joined(separator: "\n  "))") }
            suites[id] = .object(["cases": .number(Double(cases.count)), "passed": .number(Double(cases.count - failed.count)), "failed": .array(failed.map { .string($0) })])
        }
        let report: JSONValue = .object([
            "renderer": .string("ExponentialUI"),
            "platform": .string("ios"),
            "version": .string(ExponentialUI.coreVersion),
            "conformanceVersion": manifest["version"] ?? .number(1),
            "suites": .object(suites),
        ])
        let path = ProcessInfo.processInfo.environment["EXPONENTIAL_UI_CONFORMANCE_REPORT"].map { URL(fileURLWithPath: $0) } ?? repo.appendingPathComponent(".conformance/exponential-ui-swift.json")
        try FileManager.default.createDirectory(at: path.deletingLastPathComponent(), withIntermediateDirectories: true)
        let data = try JSONSerialization.data(withJSONObject: report.any, options: [.prettyPrinted, .sortedKeys])
        try (String(decoding: data, as: UTF8.self) + "\n").write(to: path, atomically: true, encoding: .utf8)
        print("conformance report: \(path.path)")
        XCTAssertEqual(problems, [], "not conformant:\n\(problems.joined(separator: "\n"))")
    }
}
