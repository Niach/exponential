import SwiftUI
import ExponentialUIPrimitives

/// The content of a measured leaf, dispatched by component and part. The
/// round-1 natives are the core's PARTS (a picker's `trigger`, a calendar's
/// `day`, a NumberField's `input`, a Table's `headerCell` / `cell`, a
/// CodeBlock's `code` line, a menu's `itemLabel`, a toast's `icon`): the
/// core builds and lays them out; each is painted here.
struct LeafContent: View {
    let context: LeafContext

    @ViewBuilder
    var body: some View {
        let cx = context
        let n = cx.node
        let owner = n.recipeComponent
        switch (n.component, n.part) {
        case ("Extension", _):
            ExtensionLeafView(context: cx)
        case _ where SurfaceMeasurer.isInlineField(owner, n.part):
            InlineFieldLeaf(cx: cx)
        case ("Select", "trigger"), ("DatePicker", "trigger"), ("DateRangePicker", "trigger"), ("TimePicker", "trigger"):
            PickerTriggerLeaf(cx: cx)
        case ("Text", "tab"):
            TabLeaf(cx: cx)
        case ("Text", "trigger"):
            AccordionTriggerLeaf(cx: cx)
        case ("Text", "cell") where owner == "Table":
            TableCellLeaf(cx: cx)
        case ("Text", "headerCell"):
            TableHeaderCellLeaf(cx: cx)
        case ("Text", "code") where owner == "CodeBlock" && n.props["tokens"] != nil:
            CodeLineLeaf(cx: cx)
        case ("Text", "item") where owner == "Select":
            SelectItemLeaf(cx: cx)
        case ("Text", "itemLabel"):
            MenuItemLabelLeaf(cx: cx)
        case ("Text", "day") where owner == "DatePicker" && !n.props.str("mark").isEmpty:
            CalendarMarkedDayLeaf(cx: cx)
        case ("Text", _):
            TextLeaf(cx: cx)
        case ("Markdown", _):
            MarkdownLeaf(cx: cx)
        case ("Button", _), ("Toggle", _):
            ButtonLeaf(cx: cx)
        case ("Link", _):
            LinkLeaf(cx: cx)
        case ("Icon", _):
            IconLeaf(cx: cx)
        case ("Avatar", _):
            AvatarLeaf(cx: cx)
        case ("Image", _):
            ImageLeaf(cx: cx)
        case ("Video", _):
            VideoLeaf(cx: cx)
        case ("ZoomableImage", _):
            ZoomableImageLeaf(cx: cx)
        case ("Motion", _):
            MotionLeaf(cx: cx)
        case ("Canvas", _):
            CanvasLeaf(cx: cx)
        case ("AudioPlayer", _):
            AudioLeaf(cx: cx)
        case ("Spinner", _):
            SpinnerView(size: min(cx.inner.width, cx.inner.height), color: cx.ink).frame(width: cx.size.width, height: cx.size.height)
        case ("Ring", _):
            RingLeaf(cx: cx)
        case ("CountBadge", _):
            CountBadgeLeaf(cx: cx)
        case ("VoiceWave", _):
            VoiceWaveLeaf(cx: cx)
        case ("QrCode", _):
            QrCodeLeaf(cx: cx)
        case ("QrScanner", _):
            QrScannerLeaf(cx: cx)
        case ("Skeleton", _):
            Color.clear
        case ("Chart", _):
            ChartLeaf(cx: cx)
        // #EXP-2204: the CI leaves (CiLeaves.swift).
        case ("LogLines", _):
            LogLinesLeaf(cx: cx)
        case ("JobGraph", _):
            JobGraphLeaf(cx: cx)
        // #EDE-358: Diff and Graph (DiffGraphLeaves.swift).
        case ("Diff", _):
            DiffLeaf(cx: cx)
        case ("Graph", _):
            GraphLeaf(cx: cx)
        case ("TreeGuides", _):
            TreeGuidesLeaf(cx: cx)
        case ("Unknown", _):
            UnknownLeaf(cx: cx)
        // #EXP-2696: only a Carousel's dots (a Tabs' sliding indicator is a box).
        case ("Box", "indicator") where n.ownerComponent == "Carousel":
            CarouselIndicatorLeaf(cx: cx)
        case ("Input", "field"), ("Textarea", "field"):
            TextFieldLeaf(cx: cx, multiline: n.component == "Textarea")
        case ("Composer", _):
            ComposerLeaf(cx: cx)
        case ("Checkbox", "box"), ("Checkbox", "checkbox"):
            CheckBoxLeaf(cx: cx)
        case ("Radio", "dot"):
            RadioDotLeaf(cx: cx)
        case ("Switch", "track"):
            SwitchTrackLeaf(cx: cx)
        case ("Slider", "track"):
            SliderTrackLeaf(cx: cx)
        case ("Segmented", _):
            SegmentedLeaf(cx: cx)
        // Geometry mode (no theme): a field native is one leaf showing its
        // value; a Table / CodeBlock / FileUpload its text. (Themed, the
        // natives are containers of parts; a Table stays a leaf that carries
        // its parts, which paint over it.)
        case (let c, nil) where ["Input", "Select", "DatePicker", "Textarea", "NumberField", "TimePicker", "DateRangePicker", "ChipInput"].contains(c) && (cx.model.children[safe: n.index] ?? []).isEmpty:
            let v = n.props["value"]?.displayText ?? ""
            TextLabel(v.isEmpty ? n.props.str("placeholder") : v, cx.textStyle, color: cx.ink, lines: 1)
                .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
                .offset(x: cx.inner.minX, y: cx.inner.minY)
        case (let c, nil) where ["Table", "CodeBlock", "FileUpload"].contains(c) && (cx.model.children[safe: n.index] ?? []).isEmpty:
            TextLabel(n.component == "CodeBlock" ? n.props.str("code") : n.component, cx.textStyle, color: cx.ink)
                .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
                .offset(x: cx.inner.minX, y: cx.inner.minY)
        default:
            Color.clear
        }
    }
}

private struct ExtensionLeafView: View {
    let context: LeafContext

    var body: some View {
        let kind = context.node.extensionKind ?? ""
        let ctx = ExtensionContext(node: context.node, props: context.props, style: context.style, textStyle: context.textStyle, ink: context.ink, size: context.size, theme: context.model.theme, mode: context.model.mode, model: context.model, children: nil)
        // A painter that throws (or a kind without one) paints an empty box
        // and reports `onPaintError`; the surface keeps painting.
        // A node that failed on these very props is not painted again.
        let props = context.props.json
        if context.model.paintFailed(componentId: context.node.id, props: props) {
            Color.clear.frame(width: context.size.width, height: context.size.height)
        } else {
            switch Self.paint(kind: kind, ctx, model: context.model) {
            case let .success(view):
                view
            case let .failure(error):
                // Reported from the body: `paintError` records it and defers
                // the host call past this update.
                let _ = context.model.paintError(componentId: context.node.id, message: error.message, props: props)
                Color.clear.frame(width: context.size.width, height: context.size.height)
            }
        }
    }

    struct Failure: Error {
        let message: String
    }

    @MainActor
    static func paint(kind: String, _ ctx: ExtensionContext, model: SurfaceModel) -> Result<AnyView, Failure> {
        guard let painter = model.extensions.painter(for: kind) else {
            return .failure(Failure(message: "no painter for the extension kind \(kind.isEmpty ? "?" : kind)"))
        }
        do {
            return .success(try painter.paint(ctx))
        } catch {
            return .failure(Failure(message: "\(kind): \(String(describing: error))"))
        }
    }
}

// MARK: - Text

/// A `Text` leaf: its lines broken EXACTLY as the measurer broke them
/// (`TextShaper.lines` at the content width), each drawn unwrapped one line
/// box tall (gpui `paint_text` + `text_lines`), so painted wraps equal
/// measured wraps. A `lines` clamp keeps the first lines, the last one
/// carrying the rest truncated.
struct TextLeaf: View {
    let cx: LeafContext

    var body: some View {
        // #EXP-1674: a `hostLinks` Text (the Row subtitle) the host links part of.
        if TextRuns.paintsRich(cx.props) {
            // Round 4 (fixtures/text-runs.json): runs and a drop cap.
            TextRunsLeaf(cx: cx)
        } else if cx.props.flag("hostLinks"), cx.props["runs"] == nil, let segments = cx.model.textLinkSegments(cx.props.text("text")) {
            linked(segments)
                .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
                .clipped()
                .offset(x: cx.inner.minX, y: cx.inner.minY)
        } else {
            // EXP-1324: `shimmer` = the glyphs filled with the moving gradient.
            let shimmer = cx.props.flag("shimmer") ? TextShimmer.resolve(color: cx.ink.hexRGBA(), dark: cx.dark) : nil
            ShimmerMask(shimmer: shimmer, size: cx.inner.size, rtl: cx.rtl) {
                lines(shimmer == nil ? cx.ink : .black, marked: shimmer == nil)
            }
            .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
            .clipped()
            .offset(x: cx.inner.minX, y: cx.inner.minY)
        }
    }

    /// One ellipsized line, the links in the text's own colour, underlined. A
    /// tap on a link opens it through the URL policy and never presses the Row
    /// behind it; a tap on the rest presses the nearest pressable ancestor (the
    /// tap gesture shadows the Row's button under the whole text).
    private func linked(_ segments: [TextLinkSegment]) -> some View {
        let ts = cx.textStyle
        let ink = PlatformColor(cx.ink)
        let plain = TextShaper.runs(
            segments.map { MarkdownInline(text: ts.shown($0.text), link: $0.href) },
            MarkdownTextSpec(size: ts.fontSize, lineHeight: ts.lineHeight, weight: ts.fontWeight, family: ts.fontFamily),
            mono: nil, ink: ink, link: ink, codeBackground: nil
        )
        // #EDE-95: the search marks over the linked line (its own text).
        let runs: NSAttributedString
        if let spec = TextHighlightSpec(cx.props["highlight"]) {
            let fills = HighlightPainter.colors(cx.model)
            runs = HighlightPainter.marked(plain, query: spec.query, current: spec.localCurrent, match: HighlightPainter.platform(fills.match), currentFill: HighlightPainter.platform(fills.current)).text
        } else {
            runs = plain
        }
        return TextLabel(attributed: runs, lineHeight: ts.lineHeight, lines: 1)
            .frame(width: cx.inner.width, height: ts.lineHeight)
            .contentShape(Rectangle())
            .onTapGesture(coordinateSpace: .local) { point in
                if let href = TextShaper.link(in: runs, lineHeight: ts.lineHeight, wrap: 1_000_000, at: point) {
                    cx.model.openLink(href)
                } else {
                    var ancestor = cx.node.parent
                    while let index = ancestor {
                        let node = cx.model.nodes[index]
                        if node.pressable {
                            cx.model.press(index)
                            return
                        }
                        ancestor = node.parent
                    }
                }
            }
    }

    private func lines(_ ink: Color, marked: Bool = true) -> some View {
        let align = cx.style.textAlign ?? cx.props["align"]?.string
        let lh = cx.textStyle.lineHeight
        let shown = shownLines()
        let marks = marked ? lineMarks(shown) : []
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(shown.enumerated()), id: \.offset) { i, line in
                TextLabel(line, cx.textStyle, color: ink, align: align, lines: 1, marks: i < marks.count ? marks[i] : [])
                    .frame(width: cx.inner.width, height: lh)
            }
        }
        .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
    }

    /// #EDE-95: each shown line's search marks (the matches in the node's
    /// text, `match` / `matchCurrent` behind them); none without a
    /// `highlight`. A shimmering text paints none.
    private func lineMarks(_ shown: [String]) -> [[(range: NSRange, color: PlatformColor)]] {
        guard let spec = TextHighlightSpec(cx.props["highlight"]) else { return [] }
        let text = cx.props.text("text")
        let middle = cx.props["truncate"]?.string == "middle" ? cx.textStyle.shown(text.replacingOccurrences(of: "\n", with: " ")) : nil
        let fills = HighlightPainter.colors(cx.model)
        let match = HighlightPainter.platform(fills.match), current = HighlightPainter.platform(fills.current)
        return HighlightPainter.lineMarks(text, lines: shown, spec: spec, middle: middle).map { line -> [(range: NSRange, color: PlatformColor)] in
            line.map { m in (range: m.range, color: m.current ? current : match) }
        }
    }

    /// #EXP-1778: `truncate: middle` = start…end in the content box (the
    /// core keeps it one line), each character measured with the leaf's font.
    private func shownLines() -> [String] {
        let text = cx.props.text("text")
        guard cx.props["truncate"]?.string == "middle" else {
            return Self.shown(text, cx.textStyle, width: cx.inner.width, clamp: cx.node.lines)
        }
        return [Self.middle(text, cx.textStyle, width: cx.inner.width)]
    }

    /// One middle-cut line (`middleTruncateWidth` over the shown text).
    static func middle(_ text: String, _ ts: TextStyle, width: CGFloat) -> String {
        var cache: [String: Double] = [:]
        let line = ts.shown(text.replacingOccurrences(of: "\n", with: " "))
        return middleTruncateWidth(line, width: Double(width)) { ch in
            if let w = cache[ch] { return w }
            let w = Double(TextShaper.maxContent(ch, ts))
            cache[ch] = w
            return w
        }
    }

    /// The lines a text leaf draws (gpui `text_lines`).
    static func shown(_ text: String, _ ts: TextStyle, width: CGFloat, clamp: Int?, anywhere: Bool = false) -> [String] {
        let clamp = clamp.flatMap { $0 > 0 ? $0 : nil }
        if clamp == 1 { return [text.replacingOccurrences(of: "\n", with: " ")] }
        let lines = TextShaper.lines(text, ts, wrap: max(width, 1), anywhere: anywhere)
        guard let n = clamp, lines.count > n else { return lines }
        return Array(lines[..<(n - 1)]) + [lines[(n - 1)...].joined(separator: " ")]
    }
}

/// A Tabs `tab`: icon + label + count, centred; the indicator under it.
struct TabLeaf: View {
    let cx: LeafContext

    var body: some View {
        let selected = cx.node.selected
        let ind = cx.part("Tabs", "indicator", states: selected ? ["selected"] : [])
        let indH = ind.height ?? 0
        ZStack(alignment: .bottom) {
            // [icon] label [count], `$spacing.xs` apart (the measure's chrome);
            // the count in the label's style, muted.
            HStack(spacing: cx.spacing("xs")) {
                if let icon = cx.props["icon"]?.string {
                    // #EXP-2696: `iconColor` tints the icon only.
                    ConceptIcon(name: icon, size: 16, color: cx.props["iconColor"]?.string.flatMap(cx.propColor) ?? cx.ink, model: cx.model)
                }
                MeasuredLabel(text: cx.props.text("text"), ts: cx.textStyle, color: cx.ink)
                if let count = cx.props["count"] {
                    MeasuredLabel(text: count.displayText, ts: cx.textStyle, color: cx.themeColor("mutedForeground") ?? cx.ink)
                }
            }
            .frame(width: cx.inner.width, height: cx.inner.height)
            .offset(y: 0)
            if selected, indH > 0, let bg = ind.style.background {
                RoundedRectangle(cornerRadius: ind.style.radius).fill(bg).frame(width: cx.size.width, height: indH)
            }
        }
        .frame(width: cx.size.width, height: cx.size.height, alignment: .bottom)
    }
}

/// A one-line label inside a control's row (a Button / Toggle label, a
/// tab, an Accordion title, their counts): the TextKit label at the width
/// the measurer gave it (`TextShaper.width`, tracking included), one line
/// box tall. A SwiftUI `Text` sizes itself in its own pass (pixel-ceiled,
/// no inherited tracking) and truncated a label that fit as measured
/// (VAPP-164, the Segmented "Boa…" class). It still shrinks, truncating,
/// when the row is given less than its width.
struct MeasuredLabel: View {
    let text: String
    let ts: TextStyle
    let color: Color
    var underline = false

    var body: some View {
        TextLabel(text, ts, color: color, lines: 1, underline: underline)
            .frame(maxWidth: TextShaper.width(ts.shown(text), ts))
            .frame(height: ts.lineHeight)
    }
}

/// An Accordion `trigger`: title (+ count) and a chevron that turns open.
struct AccordionTriggerLeaf: View {
    let cx: LeafContext

    var body: some View {
        let title = cx.props.text("text")
        // Round 2 §7: the count is its own muted part after the title.
        return HStack(spacing: max(cx.style.gap, 8)) {
            HStack(spacing: 8) {
                MeasuredLabel(text: title, ts: cx.textStyle, color: cx.ink)
                if let count = cx.props["count"] {
                    MeasuredLabel(text: count.displayText, ts: cx.textStyle, color: cx.themeColor("mutedForeground") ?? cx.ink)
                }
            }
            Spacer(minLength: 0)
            ConceptIcon(name: BuiltinIcons.name("Accordion.trigger"), size: 16, color: cx.ink, model: cx.model).rotationEffect(.degrees(cx.node.open ? 180 : 0))
        }
        .frame(width: cx.inner.width, height: cx.inner.height)
        .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

struct MarkdownLeaf: View {
    let cx: LeafContext

    var body: some View {
        let text = cx.props.text("text")
        // Round 9 §9.1: the inline profile is always the built-in painter.
        if MarkdownPainter.inlineVariant(cx.props) == nil, let view = cx.model.host.markdown(text, width: cx.inner.width) {
            view.frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading).offset(x: cx.inner.minX, y: cx.inner.minY)
        } else {
            // #VAPP-258 step 5: the host's options (the chat rhythm, selection).
            let options = cx.model.host.markdownOptions
            let props = MarkdownPainter.props(cx.props, chat: options.chat)
            let styles = MarkdownPainter.imaged(MarkdownPainter.styles(theme: cx.model.theme, mode: cx.model.mode, body: cx.textStyle, props: props, fontScale: cx.model.textScale), options: options, viewport: cx.model.viewportHeight)
            MarkdownView(text: text, width: cx.inner.width, styles: styles, ink: cx.ink, model: cx.model, props: props, node: cx.index)
                .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
                .clipped()
                .markdownSelection(options.selectable, text: text, model: cx.model)
                .offset(x: cx.inner.minX, y: cx.inner.minY)
        }
    }
}

/// Button / Toggle content: spinner or icon, then the label, centred (a
/// CodeBlock `copy` part's `copied` resets through the model's timer).
///
/// EXP-1259 (feedback-states.json `pending`): a `loading` Button refuses
/// presses at once (the core) but LOOKS idle for `pendingDelayMs`; then the
/// icon slot is the spinner and the label `pendingLabel`, in the box the
/// measurer sized for the wider face.
struct ButtonLeaf: View {
    let cx: LeafContext
    @State private var pendingShown = false

    var body: some View {
        let loading = cx.props.flag("loading")
        face(pending: loading && pendingShown)
            .task(id: loading) {
                pendingShown = false
                guard loading else { return }
                try? await Task.sleep(for: .milliseconds(Int(FeedbackTiming.pendingDelayMs)))
                if !Task.isCancelled { pendingShown = true }
            }
    }

    @ViewBuilder
    private func face(pending loading: Bool) -> some View {
        let pendingLabel = cx.props.str("pendingLabel")
        let label = loading && !pendingLabel.isEmpty ? pendingLabel : cx.props.str("label")
        let icon = cx.props.str("icon")
        let iconOnly = ["icon", "icon-xs"].contains(cx.props.str("size")) || cx.props.str("variant") == "fab" // #EXP-1837
        // Web: a CodeBlock's copy glyph is 12 px (`.xui-CodeBlock-copy>svg`).
        let iconPart = cx.part(cx.node.component, "icon")
        let iconSize = cx.node.recipeComponent == "CodeBlock" && cx.node.part == "copy" ? 12 : (iconPart.width ?? cx.control("iconSm", 16))
        // #EXP-1876: the icon part's sheen (`backgroundClip: text`, the `fab`
        // `lg` mark), its glyph at its own size even past the circle (72 in 60).
        let sheen = iconPart.style.backgroundClipText ? iconPart.style.gradient : nil
        HStack(spacing: cx.style.gap) {
            if loading {
                SpinnerView(size: iconSize, color: cx.ink)
            } else if !icon.isEmpty, let sheen {
                ConceptIcon(name: icon, size: iconSize, color: .white, model: cx.model)
                    .glyphSheen(sheen, size: iconSize)
                    .frame(width: iconSize, height: iconSize)
                    .fixedSize()
            } else if !icon.isEmpty {
                ConceptIcon(name: icon, size: iconSize, color: cx.ink, model: cx.model)
            } else if iconOnly {
                ConceptIcon(name: "", size: iconSize, color: cx.ink, model: cx.model)
            }
            if !iconOnly, !label.isEmpty {
                MeasuredLabel(text: label, ts: cx.textStyle, color: cx.ink)
            }
        }
        .frame(width: cx.inner.width, height: cx.inner.height)
        .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

/// A Link: an underlined label (also without an href), centred when the leaf
/// is wider. An href the URL policy denies paints as plain text (pressing it opens nothing).
struct LinkLeaf: View {
    let cx: LeafContext

    var body: some View {
        let label = cx.props.str("label").isEmpty ? cx.props.str("href") : cx.props.str("label")
        // Round 4: a press-only Link (no href) is underlined too, as on web and Compose.
        let allowed = cx.props.str("href").isEmpty || cx.model.linkHref(cx.props.str("href")) != nil
        MeasuredLabel(text: label, ts: cx.textStyle, color: cx.ink, underline: allowed)
            .frame(width: cx.inner.width, height: cx.inner.height)
            .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

/// #FEED-232: a CountBadge: its label (the core's `text`; a `""` badge is
/// hidden by the core) centred in the box the `CountBadge/root` recipe fills
/// and rounds, one line in the leaf's (tabular) type.
struct CountBadgeLeaf: View {
    let cx: LeafContext

    var body: some View {
        MeasuredLabel(text: cx.props.str("text"), ts: cx.textStyle, color: cx.ink, underline: false)
            .frame(width: cx.inner.width, height: cx.inner.height)
            .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

/// The `Unknown` placeholder note.
struct UnknownLeaf: View {
    let cx: LeafContext

    var body: some View {
        let label = cx.part("Unknown", "label")
        let color = label.color ?? cx.themeColor("destructive") ?? cx.ink
        let ts = TextStyle(fontSize: label.px("fontSize") ?? 12, fontWeight: 400, lineHeight: label.px("lineHeight") ?? 16, fontFamily: label.fontFamily)
        TextLabel(SurfaceMeasurer.unknownLabel(cx.props, cx.node.component), ts, color: color)
            .frame(width: cx.inner.width, height: cx.inner.height, alignment: .topLeading)
            .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

extension View {
    /// #VAPP-258 step 5 (`markdown.options.selectable`): `true` = the text
    /// selects natively, block by block (macOS: the labels' own selection;
    /// iOS: `SelectableTextLabel`), `false` = never (a `userSelect: text` style
    /// cannot opt it back in), nil = as before.
    @ViewBuilder
    func markdownSelection(_ selectable: Bool?, text: String, model: SurfaceModel) -> some View {
        switch selectable {
        case .none: self
        case .some(false): self.transformEnvironment(\.xuiTextPaint) { $0.userSelect = "none" }
        case .some(true):
            // #VAPP-258: every text block selects natively (iOS: a
            // selectable TextKit view per block; macOS: the labels).
            self.transformEnvironment(\.xuiTextPaint) { $0.userSelect = "text" }
        }
    }
}

/// #VAPP-282: a marked calendar day: the day's text + its event dot (4 x 4,
/// centred, 1 pt over the bottom; primaryForeground on the selected day;
/// fixtures/month-grid.json).
struct CalendarMarkedDayLeaf: View {
    let cx: LeafContext

    var body: some View {
        let selected = cx.node.states.contains("selected")
        let dot = (selected ? cx.themeColor("primaryForeground") : (cx.props.str("mark") == "neutral" ? cx.themeColor("mutedForeground") : cx.tone(cx.props.str("mark")))) ?? cx.themeColor("primary") ?? cx.ink
        ZStack(alignment: .topLeading) {
            TextLeaf(cx: cx)
            Circle().fill(dot).frame(width: 4, height: 4)
                .offset(x: (cx.size.width - 4) / 2, y: cx.size.height - 1 - 4)
                .accessibilityHidden(true)
        }
        .frame(width: cx.size.width, height: cx.size.height, alignment: .topLeading)
    }
}
