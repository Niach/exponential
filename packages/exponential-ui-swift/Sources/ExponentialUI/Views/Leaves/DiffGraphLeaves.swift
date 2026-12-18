import SwiftUI
import ExponentialUICore
import ExponentialUIPrimitives

// #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md): the Diff
// and Graph leaves. The core builds each as ONE leaf and owns every write
// (Diff `open`, Graph `value`); the leaf paints from the theme's recipes
// with the primitives' pure rules (`DiffModel`, `GraphLayout`) and sends
// Diff `toggle {open}` (a ready header's press; the core writes `open` and
// fires `change {open}`) and Graph `select {id}`.

/// A part's box: fill, hairline border, radius.
private struct DiffGraphBox: ViewModifier {
    let part: PartStyle

    func body(content: Content) -> some View {
        let s = part.style
        let shape = BoxShape(radius: s.radius)
        content
            .background { if let bg = s.background { shape.fill(bg) } }
            .overlay { if let c = s.borderColor, s.borderWidth > 0 { shape.strokeBorder(c, lineWidth: s.borderWidth) } }
    }
}

private extension View {
    func diffGraphBox(_ part: PartStyle) -> some View { modifier(DiffGraphBox(part: part)) }
}

/// A SwiftUI font for a text style (the face the measurer shapes with).
@MainActor
private func uiFont(_ ts: TextStyle, italic: Bool = false) -> Font {
    Font(ExponentialUIFonts.font(family: ts.fontFamily, weight: ts.fontWeight, size: ts.fontSize, italic: italic, tabular: ts.tabular) as CTFont)
}

// MARK: - Diff

/// The Diff's resolved props and sizes, shared by the leaf and the measurer.
enum DiffLook {
    static func phase(_ p: Props) -> String {
        let v = p.str("phase")
        return ["ready", "pending", "done", "failed"].contains(v) ? v : "ready"
    }

    static func open(_ p: Props) -> Bool { p["open"]?.bool ?? true }

    /// Lines show: `phase: ready` and `open`.
    static func bodyShows(_ p: Props) -> Bool { phase(p) == "ready" && open(p) }

    /// The colouring language: `language` (the core resolves it from the
    /// path, `diff_language`), `plain` / none = the rows' kind colours.
    static func language(_ p: Props) -> String? {
        let l = p.str("language")
        return l.isEmpty || l == "plain" ? nil : l
    }

    /// `maxLines` (≥ 1, floored), else nil.
    static func maxLines(_ p: Props) -> Int? {
        guard let m = p.num("maxLines"), m.isFinite, m >= 1 else { return nil }
        return Int(m.rounded(.down))
    }

    /// The body's height: every row `lineHeight` (none: the note), 2 px
    /// above and below, capped at `maxLines × lineHeight + 4`.
    static func bodyHeight(rows: Int, maxLines: Int?, noteHeight: CGFloat) -> CGFloat {
        let lh = CGFloat(DiffModel.geometry.lineHeight)
        let content = rows == 0 ? noteHeight : CGFloat(rows) * lh
        return 4 + (maxLines.map { min(content, CGFloat($0) * lh) } ?? content)
    }

    /// The note line: its recipe's line height + vertical padding.
    static func noteHeight(_ note: PartStyle, _ base: TextStyle) -> CGFloat {
        (note.px("lineHeight") ?? base.lineHeight) + 2 * note.style.paddingVertical
    }

    /// The whole leaf's content height: the header, plus the body while it shows.
    static func height(_ p: Props, rows: Int, noteHeight: CGFloat) -> CGFloat {
        let header = CGFloat(DiffModel.geometry.headerHeight)
        return bodyShows(p) ? header + bodyHeight(rows: rows, maxLines: maxLines(p), noteHeight: noteHeight) : header
    }

    /// Tabs to the next multiple of 4 columns (CSS `tab-size: 4`).
    static func expandTabs(_ s: String) -> String {
        guard s.contains("\t") else { return s }
        var out = ""
        var col = 0
        for c in s.unicodeScalars {
            if c == "\t" {
                let n = 4 - col % 4
                out += String(repeating: " ", count: n)
                col += n
            } else {
                out.unicodeScalars.append(c)
                col += 1
            }
        }
        return out
    }
}

/// The model, tokens and widths of one Diff, cached by their inputs.
@MainActor
final class DiffCache {
    private var patchKey: JSONValue?
    private(set) var model = DiffModel.Model()
    /// Each row's shown text (tabs expanded).
    private(set) var texts: [String] = []
    private var tokenKey: String?
    private var tokens: [Int: [JSONValue]] = [:]
    private var widthKey: TextStyle?
    private(set) var codeWidth: CGFloat = 0
    private(set) var hunkWidth: CGFloat = 0

    func update(patch: JSONValue?, language: String?, code: TextStyle, hunk: TextStyle) {
        if patch != patchKey {
            patchKey = patch
            model = DiffModel.model(patch?.any)
            texts = model.rows.map { DiffLook.expandTabs($0.text) }
            tokens = [:]
            widthKey = nil
        }
        if language != tokenKey {
            tokenKey = language
            tokens = [:]
        }
        if widthKey != code {
            widthKey = code
            var c: CGFloat = 0
            var h: CGFloat = 0
            for (i, r) in model.rows.enumerated() {
                switch r.kind {
                case "hunk": h = max(h, TextShaper.width(texts[i], hunk))
                case "gap": break
                default: c = max(c, TextShaper.width(texts[i], code))
                }
            }
            codeWidth = c.rounded(.up)
            hunkWidth = h.rounded(.up)
        }
    }

    /// Row `i`'s tokens in `language` (the CodeBlock tokenizer, the line on its own).
    func tokens(_ i: Int, language: String) -> [JSONValue] {
        if let t = tokens[i] { return t }
        let t = JSONValue.parse(tokenizeCodeJson(code: texts[i], language: language)).array?.first?.array ?? []
        tokens[i] = t
        return t
    }
}

struct DiffLeaf: View {
    let cx: LeafContext
    @State private var cache = DiffCache()
    @State private var hovered = false

    private var g: DiffModel.Geometry { DiffModel.geometry }

    var body: some View {
        let p = cx.props
        let path = p.str("path")
        let shows = DiffLook.bodyShows(p)
        let bodyLook = cx.part("Diff", "body", props: rootProps)
        let code = SurfaceMeasurer.codeStyle(CiLook.text(bodyLook, cx.textStyle))
        let hunkTS = code
        let language = DiffLook.language(p)
        let _ = cache.update(patch: p["patch"], language: language, code: code, hunk: hunkTS)
        let inner = cx.inner
        let radius = max(0, cx.style.radius - cx.style.borderWidth)
        VStack(alignment: .leading, spacing: 0) {
            header(path: path, shows: shows)
            if shows {
                // The header's hairline: what the core's height leaves
                // between the header and the body.
                let body = DiffLook.bodyHeight(rows: cache.model.rows.count, maxLines: DiffLook.maxLines(p), noteHeight: DiffLook.noteHeight(cx.part("Diff", "note", props: rootProps), cx.textStyle))
                let hairline = min(1, max(0, inner.height - CGFloat(g.headerHeight) - body))
                Rectangle().fill(cx.part("Diff", "header", props: rootProps).style.borderColor ?? .clear).frame(width: inner.width, height: hairline)
                bodyView(code: code, language: language, width: inner.width)
            }
        }
        .frame(width: inner.width, height: inner.height, alignment: .topLeading)
        .clipShape(BoxShape(radius: radius))
        .offset(x: inner.minX, y: inner.minY)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(path)
    }

    /// The recipe props every part queries with.
    private var rootProps: Props {
        let p = cx.props
        return [
            "status": .string(DiffModel.status(p["status"]?.string)),
            "phase": .string(DiffLook.phase(p)),
            "open": .bool(DiffLook.open(p)),
            "flush": .bool(p.flag("flush")),
        ]
    }

    private func toggle() {
        guard DiffLook.phase(cx.props) == "ready" else { return }
        cx.model.fire(cx.index, "toggle", payload: .object(["open": .bool(!DiffLook.open(cx.props))]))
    }

    // MARK: header

    @ViewBuilder
    private func header(path: String, shows: Bool) -> some View {
        let props = rootProps
        let phase = DiffLook.phase(cx.props)
        let open = DiffLook.open(cx.props)
        let ready = phase == "ready"
        let look = cx.part("Diff", "header", props: props, states: hovered && ready ? ["hover"] : [])
        let hts = CiLook.text(look, cx.textStyle)
        let letter = cx.part("Diff", "letter", props: props)
        let dir = cx.part("Diff", "dir", props: props)
        let base = cx.part("Diff", "base", props: props)
        let previous = cx.part("Diff", "previousPath", props: props)
        let parts = DiffModel.pathParts(path)
        let status = DiffModel.status(cx.props["status"]?.string)
        let previousPath = cx.props.str("previousPath")
        let labels = DiffModel.countLabels(cache.model)
        HStack(spacing: look.style.gap > 0 ? look.style.gap : 8) {
            let lts = CiLook.text(letter, hts)
            Text(DiffModel.statusLetter[status] ?? "M")
                .font(uiFont(lts))
                .foregroundStyle(letter.color ?? cx.ink)
                .frame(width: letter.width ?? 12)
            HStack(spacing: 0) {
                if !parts.dir.isEmpty {
                    Text(parts.dir)
                        .font(uiFont(CiLook.text(dir, hts)))
                        .foregroundStyle(dir.color ?? cx.ink)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
                Text(parts.base)
                    .font(uiFont(CiLook.text(base, hts)))
                    .foregroundStyle(base.color ?? cx.ink)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .layoutPriority(1)
            }
            .layoutPriority(1)
            if !previousPath.isEmpty {
                Text("\u{2190} \(previousPath)")
                    .font(uiFont(CiLook.text(previous, hts)))
                    .foregroundStyle(previous.color ?? cx.ink)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
            if ready {
                let add = cx.part("Diff", "additions", props: props)
                let del = cx.part("Diff", "deletions", props: props)
                HStack(spacing: 0) {
                    Text(labels.additions).font(uiFont(CiLook.text(add, hts))).foregroundStyle(add.color ?? cx.ink)
                    Text(" ").font(uiFont(hts))
                    Text(labels.deletions).font(uiFont(CiLook.text(del, hts))).foregroundStyle(del.color ?? cx.ink)
                }
                .lineLimit(1)
                .fixedSize()
            }
            if phase == "failed" {
                let failed = cx.part("Diff", "failed", props: props)
                Text(cx.model.builtinString("diffFailed"))
                    .font(uiFont(CiLook.text(failed, hts)))
                    .foregroundStyle(failed.color ?? cx.ink)
                    .lineLimit(1)
                    .fixedSize()
            }
            if ready || phase == "pending" {
                let chevron = cx.part("Diff", "chevron", props: props)
                let size = chevron.width ?? 14
                ConceptIcon(name: "ui-chevron-down", size: size, color: chevron.color ?? cx.ink, model: cx.model)
                    .frame(width: size, height: chevron.height ?? size)
                    .rotationEffect(.degrees(open ? 180 : 0))
                    .opacity(chevron.style.opacity ?? 1)
            }
        }
        .padding(.horizontal, look.style.paddingHorizontal > 0 ? look.style.paddingHorizontal : CGFloat(g.paddingX))
        .frame(maxWidth: .infinity, minHeight: CGFloat(g.headerHeight), maxHeight: CGFloat(g.headerHeight), alignment: .leading)
        .background(look.style.background ?? .clear)
        .contentShape(Rectangle())
        .onTapGesture { toggle() }
        .onHover { hovered = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(path) \(labels.additions) \(labels.deletions)")
        .accessibilityValue(ready ? (open ? "expanded" : "collapsed") : "")
        .accessibilityAddTraits(ready ? .isButton : [])
        .accessibilityAction { toggle() }
    }

    // MARK: body

    @ViewBuilder
    private func bodyView(code: TextStyle, language: String?, width: CGFloat) -> some View {
        let p = cx.props
        let props = rootProps
        let model = cache.model
        let note = cx.part("Diff", "note", props: props)
        let height = DiffLook.bodyHeight(rows: model.rows.count, maxLines: DiffLook.maxLines(p), noteHeight: DiffLook.noteHeight(note, cx.textStyle))
        if model.rows.isEmpty {
            let nts = CiLook.text(note, cx.textStyle)
            TextLabel(cx.model.builtinString(DiffModel.note(model, status: p["status"]?.string)), nts, color: note.color ?? cx.ink, lines: 1)
                .padding(.horizontal, note.style.paddingHorizontal)
                .frame(width: width, height: height, alignment: .leading)
        } else {
            let lh = CGFloat(g.lineHeight)
            let gutter = CGFloat(g.gutterWidth)
            let sign = CGFloat(g.signWidth)
            let padX = CGFloat(g.paddingX)
            let lineWidth = 2 * gutter + sign + cache.codeWidth + padX
            let content = max(width, lineWidth, cache.hunkWidth + 2 * padX)
            let tokenize = language != nil && model.rows.count <= 1500
            let rows = ZStack(alignment: .topLeading) {
                ScrollView(.horizontal, showsIndicators: true) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(model.rows.indices, id: \.self) { i in
                            row(i, code: code, language: tokenize ? language : nil, width: content)
                        }
                    }
                    .padding(.vertical, 2)
                }
                // A gap's text stays at the visible start while the rows
                // scroll sideways: it is drawn over them, outside the scroller.
                gapLabels(code: code, width: width)
                    .allowsHitTesting(false)
            }
            .frame(width: width, alignment: .topLeading)
            if DiffLook.maxLines(p) != nil {
                ScrollView(.vertical, showsIndicators: true) { rows }
                    .frame(width: width, height: height)
            } else {
                rows.frame(width: width, height: height, alignment: .topLeading)
            }
        }
    }

    private func gapText(_ count: Int) -> String {
        count == 1 ? cx.model.builtinString("unchangedLine") : cx.model.builtinString("unchangedLines", ["count": .number(Double(count))])
    }

    private func gapLabels(code: TextStyle, width: CGFloat) -> some View {
        let lh = CGFloat(g.lineHeight)
        let look = cx.part("Diff", "gap", props: rootProps)
        let rows = cache.model.rows
        return ZStack(alignment: .topLeading) {
            ForEach(rows.indices.filter { rows[$0].kind == "gap" }, id: \.self) { i in
                TextLabel(gapText(rows[i].count), code, color: look.color ?? cx.ink, lines: 1)
                    .padding(.horizontal, look.style.paddingHorizontal)
                    .frame(width: width, height: lh, alignment: .leading)
                    .offset(y: 2 + CGFloat(i) * lh)
                    .accessibilityLabel(gapText(rows[i].count))
            }
        }
        .frame(width: width, height: 4 + CGFloat(rows.count) * lh, alignment: .topLeading)
    }

    @ViewBuilder
    private func row(_ i: Int, code: TextStyle, language: String?, width: CGFloat) -> some View {
        let r = cache.model.rows[i]
        let lh = CGFloat(g.lineHeight)
        var ts: TextStyle = code
        let _ = ts.lineHeight = lh
        switch r.kind {
        case "gap":
            let look = cx.part("Diff", "gap", props: rootProps)
            Color.clear
                .frame(width: width, height: lh)
                .background(look.style.background ?? .clear)
                .accessibilityHidden(true)
        case "hunk":
            let look = cx.part("Diff", "hunk", props: rootProps)
            TextLabel(cache.texts[i], ts, color: look.color ?? cx.ink, lines: 1)
                .fixedSize()
                .padding(.horizontal, look.style.paddingHorizontal)
                .frame(width: width, height: lh, alignment: .leading)
                .background(look.style.background ?? .clear)
        default:
            lineRow(i, r, ts: ts, language: language, width: width)
        }
    }

    private func lineRow(_ i: Int, _ r: DiffModel.Row, ts: TextStyle, language: String?, width: CGFloat) -> some View {
        var props = rootProps
        props["kind"] = .string(r.kind)
        let lh = CGFloat(g.lineHeight)
        let look = cx.part("Diff", "line", props: props)
        let gutterLook = cx.part("Diff", "gutter", props: props)
        let signLook = cx.part("Diff", "sign", props: props)
        var gts = ts
        gts.tabular = true
        let signText = r.kind == "add" ? "+" : r.kind == "del" ? "\u{2212}" : ""
        let spoken = r.kind == "add" ? cx.model.builtinString("diffLineAdded") + ", " : r.kind == "del" ? cx.model.builtinString("diffLineRemoved") + ", " : ""
        return HStack(spacing: 0) {
            if r.kind == "meta" {
                Color.clear.frame(width: CGFloat(g.paddingX), height: 1)
            } else {
                gutterCell(r.old, gts, gutterLook)
                gutterCell(r.new, gts, gutterLook)
                TextLabel(signText, ts, color: signLook.color ?? cx.ink, align: "center", lines: 1)
                    .frame(width: CGFloat(g.signWidth), height: lh)
                    .accessibilityHidden(true)
            }
            TextLabel(attributed: attributed(i, r, props: props, ts: ts, language: language), lineHeight: lh, lines: 1)
                .fixedSize()
                .frame(height: lh)
                .accessibilityLabel(spoken + r.text)
            Spacer(minLength: 0)
        }
        .frame(width: width, height: lh, alignment: .leading)
        .background(look.style.background ?? .clear)
        .accessibilityElement(children: .combine)
    }

    private func gutterCell(_ n: Int?, _ ts: TextStyle, _ look: PartStyle) -> some View {
        TextLabel(n.map(String.init) ?? "", ts, color: look.color ?? cx.ink, align: "right", lines: 1)
            .padding(.horizontal, look.style.paddingHorizontal)
            .frame(width: CGFloat(g.gutterWidth), height: CGFloat(g.lineHeight), alignment: .trailing)
            .accessibilityHidden(true)
    }

    /// The row's code: tokens in the `token {kind}` recipe (a language and
    /// ≤ 1500 rows), else the `code {kind}` colour (meta italic).
    private func attributed(_ i: Int, _ r: DiffModel.Row, props: Props, ts: TextStyle, language: String?) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let text = cache.texts[i]
        if let language, r.kind != "meta" {
            var looks: [String: PartStyle] = [:]
            for token in cache.tokens(i, language: language) {
                let t = token["text"]?.string ?? ""
                if t.isEmpty { continue }
                let kind = token["kind"]?.string ?? "plain"
                let look = looks[kind] ?? cx.part("Diff", "token", props: props.merging(["kind": .string(kind)]) { $1 })
                looks[kind] = look
                var tts = ts
                if let w = look.props.num("fontWeight") { tts.fontWeight = Int(w) }
                var attrs = TextShaper.attributes(tts, italic: look.props.str("fontStyle") == "italic", lineBreak: .byClipping)
                attrs[.foregroundColor] = HighlightPainter.platform(look.color ?? cx.ink)
                out.append(NSAttributedString(string: DiffLook.expandTabs(t), attributes: attrs))
            }
            if out.length > 0 || text.isEmpty { return out }
        }
        let look = cx.part("Diff", "code", props: props)
        var attrs = TextShaper.attributes(ts, italic: look.style.italic || look.props.str("fontStyle") == "italic", lineBreak: .byClipping)
        attrs[.foregroundColor] = HighlightPainter.platform(look.color ?? cx.ink)
        out.append(NSAttributedString(string: text, attributes: attrs))
        return out
    }
}

// MARK: - Graph

struct GraphLeaf: View {
    let cx: LeafContext
    @State private var hovered: String?
    @FocusState private var focused: String?

    var body: some View {
        let p = cx.props
        let compact = p.flag("compact")
        let layout = GraphLayout.layout(p["nodes"]?.any, p["edges"]?.any, orientation: p["orientation"]?.string, compact: compact)
        ScrollView([.horizontal, .vertical], showsIndicators: true) {
            graph(layout, compact: compact)
        }
        .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
        .offset(x: cx.inner.minX, y: cx.inner.minY)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(cx.model.builtinString("graph"))
    }

    private func select(_ id: String) { cx.model.fire(cx.index, "select", payload: .object(["id": .string(id)])) }

    private func graph(_ layout: GraphLayout.Layout, compact: Bool) -> some View {
        let g = GraphLayout.geometry
        var edgeLooks: [String: Color] = [:]
        for t in GraphLayout.tones {
            edgeLooks[t] = cx.part("Graph", "edge", props: ["tone": .string(t), "compact": .bool(compact)]).color ?? cx.themeColor("borderStrong") ?? cx.ink
        }
        return ZStack(alignment: .topLeading) {
            // Edges first, behind the nodes; decorative.
            Canvas { ctx, _ in
                for e in layout.edges {
                    var path = Path()
                    path.move(to: e.start)
                    path.addCurve(to: e.end, control1: e.c1, control2: e.c2)
                    ctx.stroke(path, with: .color(edgeLooks[e.tone] ?? cx.ink), style: StrokeStyle(lineWidth: g.edgeWidth, lineCap: .round, dash: e.dashed ? [4, 3] : []))
                }
            }
            .frame(width: layout.width, height: layout.height)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            ForEach(layout.nodes, id: \.id) { n in
                node(n, compact: compact)
                    .offset(x: n.x, y: n.y)
            }
        }
        .frame(width: layout.width, height: layout.height, alignment: .topLeading)
    }

    private func label(_ n: GraphLayout.Node) -> String {
        n.identifier.map { "\($0) \(n.title)" } ?? n.title
    }

    private func node(_ n: GraphLayout.Node, compact: Bool) -> some View {
        let selected = cx.props.str("value") == n.id
        var props: Props = ["compact": .bool(compact)]
        if let r = n.ring { props["ring"] = .string(r) }
        var states: [String] = []
        if hovered == n.id { states.append("hover") }
        if focused == n.id { states.append("focus") }
        if selected { states.append("selected") }
        let look = cx.part("Graph", "node", props: props, states: states)
        let iconLook = cx.part("Graph", "icon", props: props)
        let idLook = cx.part("Graph", "identifier", props: props)
        let titleLook = cx.part("Graph", "title", props: props)
        let its = CiLook.text(idLook, cx.textStyle)
        let tts = CiLook.text(titleLook, cx.textStyle)
        let size = iconLook.width ?? 14
        let showTitle = !(compact && n.identifier != nil)
        return HStack(spacing: look.style.gap > 0 ? look.style.gap : 6) {
            if let icon = n.icon {
                ConceptIcon(name: icon, size: size, color: n.iconColor.flatMap(cx.propColor) ?? iconLook.color ?? cx.ink, model: cx.model)
                    .frame(width: size, height: iconLook.height ?? size)
            }
            if let id = n.identifier {
                MeasuredLabel(text: id, ts: its, color: idLook.color ?? cx.ink)
                    .fixedSize()
                    .layoutPriority(1)
            }
            if showTitle {
                TextLabel(n.title, tts, color: titleLook.color ?? cx.ink, lines: 1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .frame(height: tts.lineHeight)
            } else {
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, look.style.paddingHorizontal)
        .frame(width: n.width, height: n.height, alignment: .leading)
        .diffGraphBox(look)
        .contentShape(Rectangle())
        .onTapGesture { select(n.id) }
        .onHover { hovered = $0 ? n.id : (hovered == n.id ? nil : hovered) }
        .focusable()
        .focused($focused, equals: n.id)
        .onKeyPress(.return) { select(n.id); return .handled }
        .onKeyPress(.space) { select(n.id); return .handled }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label(n))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { select(n.id) }
    }
}
