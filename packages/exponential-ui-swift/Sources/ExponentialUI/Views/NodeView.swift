import SwiftUI
import ExponentialUIPrimitives
import ExponentialUICore

/// Everything a leaf painter reads.
@MainActor
struct LeafContext {
    let model: SurfaceModel
    let node: NodeInfo
    let size: CGSize
    let style: PaintStyle
    let ink: Color
    let textStyle: TextStyle

    var index: Int { node.index }
    var props: Props { node.props }
    var ownerProps: Props { model.ownerProps(node.index) }
    /// The node's interaction states, the host's FORCED ones joined
    /// (#EXP-1781: a part the painter queries itself, a Slider thumb).
    var states: [String] {
        let forced = model.forcedStates(of: node.id)
        let own = model.states(of: node.id)
        return forced.isEmpty ? own : own + forced.filter { !own.contains($0) }
    }
    var dark: Bool { model.mode == .dark }
    var rtl: Bool { model.isRTL }

    /// The content box inside padding + border (per side).
    var inner: CGRect {
        let e = style.insets
        return CGRect(x: e.leading, y: e.top, width: max(0, size.width - e.leading - e.trailing), height: max(0, size.height - e.top - e.bottom))
    }

    func part(_ component: String, _ part: String, states: [String] = []) -> PartStyle {
        model.part(component, part, props: ownerProps, states: states)
    }

    func part(_ component: String, _ part: String, props: Props, states: [String] = []) -> PartStyle {
        model.part(component, part, props: props, states: states)
    }

    func themeColor(_ name: String) -> Color? { model.color(name) }
    /// #EXP-1629: a colour-typed prop: a `$color.<name>` token of the
    /// theme, else the host's resolved colour (`#rrggbb[aa]`, bound data).
    func propColor(_ value: String) -> Color? {
        value.hasPrefix("$color.") ? themeColor(String(value.dropFirst("$color.".count))) : Color(hex: value)
    }
    func spacing(_ name: String) -> CGFloat { model.spacing(name) }
    func control(_ name: String, _ fallback: CGFloat) -> CGFloat { model.control(name, fallback) }

    /// The leaf's font: the face the measurer shaped with.
    var font: Font {
        Font(ExponentialUIFonts.font(family: textStyle.fontFamily, weight: textStyle.fontWeight, size: textStyle.fontSize, italic: style.italic, tabular: textStyle.tabular) as CTFont)
    }

    /// The semantic tone colour of a `tone` prop.
    func tone(_ name: String) -> Color? {
        switch name {
        case "primary": themeColor("primary")
        case "success": themeColor("success")
        case "warning": themeColor("warning")
        case "danger", "destructive": themeColor("destructive")
        case "info": themeColor("info")
        case "neutral", "muted": themeColor("mutedForeground")
        default: nil
        }
    }
}

extension SurfaceModel {
    /// The accessible name of a pressable container: its visible leaves'
    /// labels in pre-order, comma-joined (what VoiceOver reads for a row).
    public func combinedLabel(_ index: Int) -> String {
        var parts: [String] = []
        func walk(_ i: Int) {
            guard let n = node(i), !n.hidden, !style(i).invisible, !n.a11y.hidden else { return }
            if n.isLeaf {
                if let l = n.accessibilityLabel, !l.isEmpty, n.component != "Icon" || n.props["label"] != nil { parts.append(l) }
            } else {
                for c in children[safe: i] ?? [] { walk(c) }
            }
        }
        walk(index)
        return parts.joined(separator: ", ")
    }

}

/// Which pressables handle their own gestures (no Button wrapper): every
/// host text field (incl. a NumberField / ChipInput `input`, a Select
/// `search`), the slider track, a Segmented, the carousel dots, a Canvas.
private func selfHandling(_ n: NodeInfo) -> Bool {
    if n.isTextField { return true }
    switch (n.component, n.part) {
    // Round 8: a Canvas sends its own `press {x, y}` (CanvasLeaf).
    // #EXP-2204: LogLines and JobGraph press their own rows and nodes.
    // #EDE-358: Diff presses its header, Graph its nodes.
    case ("Slider", "track"), ("Segmented", _), ("Canvas", _), ("LogLines", _), ("JobGraph", _), ("Diff", _), ("Graph", _): return true
    case ("Box", "indicator"): return n.ownerComponent == "Carousel"
    default: return false
    }
}

/// One node of the surface at its frame: the box (background, gradient,
/// border, radii, shadow, opacity, clip), the leaf content or the nested
/// container layout, the paint-only transform, motion, hover / press /
/// focus-visible, the cursor and the accessibility shape.
struct NodeView: View {
    let index: Int
    @Environment(SurfaceModel.self) private var model

    var body: some View {
        if let node = model.node(index), !node.hidden {
            let _ = model.paintProbe?(index)
            NodeBody(index: index, node: node, model: model)
        }
    }
}

private struct NodeBody: View {
    let index: Int
    let node: NodeInfo
    let model: SurfaceModel

    var body: some View {
        let frame = model.frame(index)
        let style = model.style(index)
        let size = frame.size
        let interactive = !style.pointerNone && !style.invisible
        // #EXP-2668: a `readOnly` Select's trigger is static text: no press,
        // no hover, never opens (whatever the node record says).
        let readOnly = SelectTrigger.isReadOnlyTrigger(node, model: model)
        let pressable = node.pressable && !selfHandling(node) && interactive && !readOnly
        let animation = style.transition?.animation(reduceMotion: model.reducedMotion)
        // An Icon NODE mirrors at its box, outside its own transform
        // (contract §4); its content then never flips again.
        let mirrorIcon = node.component == "Icon" && RTLGlyphs.mirrors(node.props.str("name"), rtl: model.isRTL)
        // The pointer (gpui `interactive`): pressables, focusables, fields,
        // hover triggers and boxes with a transition report `hover`.
        // Round 2: the core marks nodes that restyle under the pointer
        // (`hoverStyled`: a `:hover` block or a recipe `hover` rule).
        let hovers = interactive && !readOnly && (node.pressable || node.isFocusable || node.triggerFor != nil || node.hoverStyled || style.transition != nil)
        // #EXP-2303: on a phone a pressable smaller than the touch target
        // is hit over 44 pt, centred (the content shape only: the painted
        // box and the layout stay); wide = the box's own shape.
        let hit = pressable ? model.touchShape(index, size: size, base: style.shape(size)) : TouchTargetShape(base: style.shape(size), outsets: nil)
        Group {
            if pressable, model.isHoldButton(node) {
                // VAPP-162: a hold Button never presses; the gesture drives
                // the core's hold (it owns `pressed` and the label).
                painted(style: style, size: size, animation: animation)
                    .contentShape(hit)
                    .scaleEffect(!model.reducedMotion && model.isHeld(id: node.id) ? CGFloat(model.theme?.scale("press") ?? 1) : 1)
                    .modifier(HoldGesture(index: index, model: model))
            } else if pressable {
                Button {
                    model.press(index)
                } label: {
                    painted(style: style, size: size, animation: animation)
                        .contentShape(hit)
                }
                .buttonStyle(PressReportingStyle(id: node.id, model: model, pressScale: node.component == "Button" && !model.reducedMotion ? CGFloat(model.theme?.scale("press") ?? 1) : 1))
                .disabled(model.isDisabled(index))
            } else {
                painted(style: style, size: size, animation: animation)
            }
        }
        .modifier(TooltipLongPress(node: node, model: model))
        .modifier(RowLongPress(node: node, model: model))
        .modifier(NativeHooks(node: node, model: model))
        // #EXP-1629: a recording KeyRecorder field captures the keyboard.
        .modifier(KeyRecorderCaptureModifier(node: node, model: model, enabled: interactive))
        .modifier(HoverReporting(id: node.id, model: model, on: hovers))
        .modifier(BoxHoverFiring(id: node.id, model: model, on: interactive && node.component == "Box" && node.part == nil))
        .modifier(ResizeHandleModifier(node: node, model: model, enabled: interactive && !model.isDisabled(index)))
        .modifier(TabStripDragModifier(node: node, model: model, enabled: interactive && !model.isDisabled(index)))
        .modifier(ListReorderDragModifier(node: node, model: model, enabled: interactive && !model.isDisabled(index)))
        .modifier(ListDragOverlayModifier(node: node, model: model))
        // genUI round 4: the path to the List a drag paints over stays on top.
        .zIndex(model.isListDragPath(index) ? 1 : 0)
        .modifier(TabSwipeModifier(node: node, model: model, enabled: interactive))
        .modifier(CursorModifier(cursor: interactive && !readOnly ? style.cursor : nil))
        .modifier(AccessibilityModifier(node: node, model: model, style: style))
        .modifier(PaintOnly(style: style, animation: animation, mirror: mirrorIcon))
        // Round 2: keyframe animations from the core's frames, outside the
        // node's own transform; reduced motion = the rest frame.
        .modifier(KeyframeAnimationModifier(animation: node.exiting ? nil : style.animation, reducedMotion: model.reducedMotion, size: size, bandColor: style.background ?? model.color("muted")))
        // Round 4 motion: a leaving ghost plays its exit instead.
        .modifier(ExitAnimationModifier(id: node.id, exit: style.exit, exiting: node.exiting, model: model))
        .environment(\.xuiGlyphMirrored, mirrorIcon)
        .transformEnvironment(\.xuiTextPaint) { $0 = $0.merged(style) }
    }

    private func painted(style: PaintStyle, size: CGSize, animation: Animation?) -> some View {
        Group {
            if node.component == "Embed", node.part == nil {
                // #EDE-65: the nested surface in place (sandboxed, `Model/Embed.swift`).
                EmbedContent(node: node, model: model, style: style, size: size)
            } else if node.isLeaf {
                let leaf = LeafContent(context: LeafContext(model: model, node: node, size: size, style: style, ink: model.ink(index), textStyle: model.textStyle(index)))
                if (model.children[safe: index] ?? []).isEmpty {
                    leaf
                } else {
                    // A measured leaf that also carries nodes (a Menu
                    // owner sized by its trigger): the nodes paint over it.
                    ZStack(alignment: .topLeading) {
                        leaf
                        ContainerContent(index: index, node: node, model: model, style: style, size: size)
                    }
                }
            } else if node.component == "VoiceWave", node.part == nil {
                // NEW-77: the rings behind the one child, centred. VAPP-162:
                // the `bars` meter keeps its child in the tree, never painted.
                let cx = LeafContext(model: model, node: node, size: size, style: style, ink: model.ink(index), textStyle: model.textStyle(index))
                ZStack(alignment: .topLeading) {
                    VoiceWaveLeaf(cx: cx)
                    VoiceWaveChild(index: index, model: model, size: size, hidden: node.props.str("variant") == "bars")
                }
            } else {
                ContainerContent(index: index, node: node, model: model, style: style, size: size)
            }
        }
        // Motion (contract §2): only THIS node's box animates, with its
        // own `transition` and easing; nothing animates without one.
        .animation(animation) { box in
            box
                .frame(width: size.width, height: size.height, alignment: .topLeading)
                .paintedBox(style, size: size, group: node.component == "Button" || node.component == "Toggle", rtl: model.isRTL, picture: style.picture.map { AnyView(BackgroundPicture(paint: $0, model: model, size: size)) })
                .modifier(BackdropBlurModifier(style: style, size: size))
                .modifier(SkeletonPulse(on: node.component == "Skeleton" && node.isLeaf))
                .modifier(ClipModifier(style: style, size: size))
        }
        .overlay {
            if let marker = FocusRecipe.marker(target: model.isRowRoot(node) ? .row : .box, selected: model.rowSelected(node), rtl: model.isRTL, frame: CGRect(origin: .zero, size: size)) {
                RowMarker(marker: marker, shape: style.shape(size), color: model.color(marker.token) ?? model.ink(index))
            }
        }
        .overlay {
            if style.shadows.isEmpty, let outline = FocusRing.outline(node, model: model, style: style, size: size) {
                FocusRing(style: style, size: size, outline: outline, color: model.color(outline.token) ?? model.ink(index))
            }
        }
    }
}

/// VAPP-162 (round-5 contract §9): a hold Button's pointer: a zero-distance
/// drag claimed over the platform's long-press and scroll gestures
/// (`highPriorityGesture`), its locations (the button's own coordinates)
/// handed to the core as pointer down / move / up; the slop (24 pt) and
/// the slide-away cancel are the core's. A drag the system took back (the
/// gesture state reset without an end) is a pointer cancel.
struct HoldGesture: ViewModifier {
    let index: Int
    let model: SurfaceModel
    @GestureState private var tracking = false
    @State private var down = false

    func body(content: Content) -> some View {
        content
            .highPriorityGesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .updating($tracking) { _, state, _ in state = true }
                    .onChanged { v in
                        if !down {
                            down = true
                            model.holdPointer(index, "pointerdown", at: v.startLocation)
                            if v.location != v.startLocation { model.holdPointer(index, "pointermove", at: v.location) }
                        } else {
                            model.holdPointer(index, "pointermove", at: v.location)
                        }
                    }
                    .onEnded { v in
                        guard down else { return }
                        down = false
                        model.holdPointer(index, "pointerup", at: v.location)
                    }
            )
            .onChange(of: tracking) { _, now in
                guard !now else { return }
                // `onEnded` runs first on a normal release; a reset without it
                // = the gesture was cancelled.
                Task { @MainActor in
                    if down {
                        down = false
                        model.holdPointerCancel(index)
                    }
                }
            }
            .accessibilityAction { model.holdToggle(index) }
    }
}

/// Reports press-down / up to the model (the `pressed` state → the
/// `:pressed` style through the core).
struct PressReportingStyle: ButtonStyle {
    let id: String
    let model: SurfaceModel
    /// EXP-1259: a pressed Button scales to the theme's `scale.press` (1 =
    /// none; never under reduced motion).
    var pressScale: CGFloat = 1

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? pressScale : 1)
            .animation(pressScale == 1 ? nil : .timingCurve(0.2, 0, 0, 1, duration: (model.theme?.motion("fast") ?? 120) / 1000), value: configuration.isPressed)
            .onChange(of: configuration.isPressed) { _, pressed in
                if pressed { model.pressDown(id) } else { model.pressUp(id) }
            }
    }
}

/// A container: its children nested at their frames (relative to it); a
/// scroll container (the core's `overflow: scroll | auto` per axis, or a
/// windowed List) in a scroll view.
struct ContainerContent: View {
    let index: Int
    let node: NodeInfo
    let model: SurfaceModel
    let style: PaintStyle
    let size: CGSize

    var body: some View {
        let kids = (model.children[safe: index] ?? []).filter { k in
            guard let c = model.node(k), !c.hidden else { return false }
            // Layer roots paint in their layer, never nested in the tree.
            return c.layer == node.layer
        }
        let origin = model.frame(index).origin
        if model.scroll(index) != nil || model.lists[node.id]?.windowed == true {
            ScrollContainer(index: index, node: node, model: model, size: size, kids: kids, origin: origin)
        } else {
            ChildrenLayout(size: size, kids: kids, origin: origin, model: model)
        }
    }
}

struct ChildrenLayout: View {
    let size: CGSize
    let kids: [Int]
    let origin: CGPoint
    let model: SurfaceModel

    var body: some View {
        var rel: [Int: CGRect] = [:]
        // #EXP-2696: a sliding box (the Tabs `indicator`) sits at the
        // parent's origin and moves by an animated offset instead.
        var slides: [Int: CGPoint] = [:]
        for k in kids {
            var r = model.frame(k).offsetBy(dx: -origin.x, dy: -origin.y)
            if SlideOffset.slides(model.node(k), model.style(k)) {
                slides[k] = r.origin
                r.origin = .zero
            }
            rel[k] = r
        }
        // VAPP-250: read in `body`: ForEach's closure runs outside its observation.
        let pins = model.sticky
        return FrameLayout(size: size, frames: rel) {
            ForEach(kids, id: \.self) { k in
                NodeView(index: k)
                    .modifier(SlideOffset(offset: slides[k], animation: slides[k] == nil ? nil : model.style(k).transition?.animation(reduceMotion: model.reducedMotion)))
                    // Round 2: a sticky node / pinned section header moves by the core's offset.
                    .modifier(StickyModifier(offset: pins[k]))
                    .layoutValue(key: NodeIndexKey.self, value: k)
                    // VoiceOver reads in PAINT order (slots are not pre-order).
                    .accessibilitySortPriority(model.accessibilityPriority(k))
            }
        }
    }
}

/// #EXP-2696 (round-10 §2): a transitioned DECORATIVE box
/// (`pointerEvents: none` + a `transition`: the sliding Tabs indicator)
/// tweens its place in its parent too, not only its size (gpui
/// `frame_changed` with `position`): the offset animates with the node's own
/// transition; SwiftUI retargets a slide from the shown frame; reduced
/// motion and a drag (`transition: 0`) snap; the first paint never slides.
struct SlideOffset: ViewModifier {
    let offset: CGPoint?
    let animation: Animation?

    /// The Tabs indicator always (a swipe drag's `transition: 0` keeps its
    /// place in the tree), any other decorative transitioned box too.
    static func slides(_ n: NodeInfo?, _ s: PaintStyle) -> Bool {
        if n?.ownerComponent == "Tabs", n?.part == "indicator" { return true }
        return s.pointerNone && (s.transition?.durationMs ?? 0) > 0
    }

    func body(content: Content) -> some View {
        let o = offset ?? .zero
        content
            .offset(x: o.x, y: o.y)
            .animation(animation, value: o)
    }
}

/// #EDE-65 (`fixtures/embed.json`): an Embed's card, a NESTED surface with
/// its own model (data, ids, interaction state) painted inside the Embed's
/// content box; it lays out at that width (`ExponentialSurface` reports
/// it), the host measured the same height. Nothing of the host's paint
/// (inherited text keys, a mirrored glyph box) reaches into it.
struct EmbedContent: View {
    let node: NodeInfo
    let model: SurfaceModel
    let style: PaintStyle
    let size: CGSize

    var body: some View {
        let e = style.insets
        if let nested = model.embedModel(id: node.id, props: node.props) {
            ExponentialSurface(model: nested)
                .environment(\.xuiTextPaint, TextPaint())
                .environment(\.xuiGlyphMirrored, false)
                .frame(width: max(0, size.width - e.leading - e.trailing), alignment: .topLeading)
                .padding(e)
                .frame(width: size.width, height: size.height, alignment: .topLeading)
        }
    }
}

/// NEW-77 THE CHILD RULE: a VoiceWave's one child at the frame the core
/// centres it at (its own size), drawn scaled about the wave box's centre
/// by the core's `child.scale` (min(1, childSize / its longer edge), never
/// up); at `sm` (scale 0) kept in the tree but not painted, no hit target,
/// hidden from VoiceOver.
struct VoiceWaveChild: View {
    let index: Int
    let model: SurfaceModel
    let size: CGSize
    /// VAPP-162: the `bars` meter keeps its child like `sm` (scale 0).
    var hidden = false

    var body: some View {
        let edge = min(size.width, size.height)
        let kids = Array((model.children[safe: index] ?? []).filter { model.node($0)?.hidden == false }.prefix(1))
        let origin = model.frame(index).origin
        var rel: [Int: CGRect] = [:]
        for k in kids { rel[k] = model.frame(k).offsetBy(dx: -origin.x, dy: -origin.y) }
        return FrameLayout(size: size, frames: rel) {
            ForEach(kids, id: \.self) { k in
                let f = rel[k] ?? .zero
                let scale = hidden ? 0 : VoiceWaveFrame.childBox(size: edge, child: f.size)?.scale ?? 0
                NodeView(index: k)
                    .voiceWaveChild(scale: scale, frame: f, centre: CGPoint(x: size.width / 2, y: size.height / 2))
                    .layoutValue(key: NodeIndexKey.self, value: k)
            }
        }
    }
}

/// VAPP-279: a `strip` Tabs' tab drags into place after a long press
/// (`tabLongPressMs`, the touch rule every renderer shares): `drag {phase,
/// delta}` in pt along the row since the drag STARTED, global coordinates
/// (the tab moves with the preview after each `move`).
struct TabStripDragModifier: ViewModifier {
    let node: NodeInfo
    let model: SurfaceModel
    let enabled: Bool
    @State private var dragging = false

    func body(content: Content) -> some View {
        if enabled, model.isStripTab(node.index) {
            let index = node.index
            content.simultaneousGesture(
                LongPressGesture(minimumDuration: tabLongPressSeconds)
                    .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .global))
                    .onChanged { value in
                        guard case .second(true, let drag?) = value else { return }
                        if !dragging {
                            dragging = true
                            model.tabDrag(index, phase: "start", delta: 0)
                        }
                        model.tabDrag(index, phase: "move", delta: drag.translation.width)
                    }
                    .onEnded { value in
                        guard dragging else { return }
                        dragging = false
                        var delta: CGFloat = 0
                        if case .second(true, let drag?) = value { delta = drag.translation.width }
                        model.tabDrag(index, phase: "end", delta: delta)
                    }
            )
        } else {
            content
        }
    }
}

/// EXP-1832 (fixtures/list-reorder.json): a `reorderable` List's row drags
/// after a long press (`tabLongPressMs`, the touch rule every renderer
/// shares): `start` with the press point, a `move` per change, `end` on the
/// release (the core fires `move {id, before | after | into}`), `cancel`
/// when the system takes the touch back. Points are the row's local
/// location plus its UNSCROLLED frame origin (the row itself never moves:
/// the lifted copy is paint). The dragged row paints at the style's `dim`.
struct ListReorderDragModifier: ViewModifier {
    let node: NodeInfo
    let model: SurfaceModel
    let enabled: Bool
    @Environment(\.xuiListLift) private var lifted
    @GestureState private var tracking = false
    @State private var dragging = false

    func body(content: Content) -> some View {
        if model.isReorderRow(node.index) {
            let index = node.index
            let dimmed = !lifted && model.isListDragRow(index)
            let painted = content.opacity(dimmed ? CGFloat(listDragStyle().dim) : 1)
            if enabled, !lifted {
                painted.simultaneousGesture(
                    LongPressGesture(minimumDuration: tabLongPressSeconds)
                        .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .local))
                        .updating($tracking) { _, state, _ in state = true }
                        .onChanged { value in
                            guard case .second(true, let drag?) = value else { return }
                            let origin = model.frame(index).origin
                            if !dragging {
                                dragging = true
                                model.listDrag(index, phase: "start", at: CGPoint(x: origin.x + drag.startLocation.x, y: origin.y + drag.startLocation.y))
                            }
                            model.listDrag(index, phase: "move", at: CGPoint(x: origin.x + drag.location.x, y: origin.y + drag.location.y))
                        }
                        .onEnded { value in
                            guard dragging else { return }
                            dragging = false
                            let origin = model.frame(index).origin
                            if case .second(true, let drag?) = value {
                                model.listDrag(index, phase: "end", at: CGPoint(x: origin.x + drag.location.x, y: origin.y + drag.location.y))
                            } else {
                                model.listDrag(index, phase: "cancel", at: nil)
                            }
                        }
                )
                .onChange(of: tracking) { _, now in
                    // A reset without `onEnded` = the system took the touch.
                    guard !now else { return }
                    Task { @MainActor in
                        if dragging {
                            dragging = false
                            model.listDrag(index, phase: "cancel", at: nil)
                        }
                    }
                }
            } else {
                painted
            }
        } else {
            content
        }
    }
}

/// EXP-1832: the live drag's paint over its List (frames from the core,
/// UNSCROLLED surface space, mapped into the List's box): the drop line
/// (primary, radius 1) with its ring (a circle on the background colour,
/// a primary stroke `line` wide) for before / after, the into highlight
/// (the primary at `intoFill`, an inset primary stroke, `$radius.md`), and
/// the lifted copy of the row (the popover colour, `$radius.md`, shadow
/// 0 8 24 black 35%, at `liftOpacity`). Paint only: no hit testing.
struct ListDragOverlayModifier: ViewModifier {
    let node: NodeInfo
    let model: SurfaceModel

    func body(content: Content) -> some View {
        if node.component == "List", node.part == nil, let paint = model.listDragPaints.first(where: { Int($0.listIndex) == node.index }) {
            content.overlay(alignment: .topLeading) {
                ListDragPaintView(paint: paint, list: node.index, model: model)
            }
        } else {
            content
        }
    }
}

private struct ListDragPaintView: View {
    let paint: FfiListDragPaint
    let list: Int
    let model: SurfaceModel

    var body: some View {
        let style = listDragStyle()
        let primary = model.color("primary") ?? .accentColor
        let radius = CGFloat(model.theme?.radius("md") ?? 6)
        let line = CGFloat(style.line)
        ZStack(alignment: .topLeading) {
            if let into = paint.into {
                let r = rect(into)
                RoundedRectangle(cornerRadius: radius)
                    .fill(primary.opacity(Double(style.intoFill)))
                    .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(primary, lineWidth: line))
                    .frame(width: r.width, height: r.height)
                    .offset(x: r.minX, y: r.minY)
            }
            if let bar = paint.line {
                let r = rect(bar)
                RoundedRectangle(cornerRadius: 1)
                    .fill(primary)
                    .frame(width: r.width, height: r.height)
                    .offset(x: r.minX, y: r.minY)
            }
            if let ring = paint.ring {
                let r = rect(ring)
                Circle()
                    .fill(model.color("background") ?? .clear)
                    .overlay(Circle().strokeBorder(primary, lineWidth: line))
                    .frame(width: r.width, height: r.height)
                    .offset(x: r.minX, y: r.minY)
            }
            let lift = rect(paint.lift)
            NodeView(index: Int(paint.row))
                .frame(width: lift.width, height: lift.height, alignment: .topLeading)
                .background(model.color("popover") ?? .clear, in: RoundedRectangle(cornerRadius: radius))
                .clipShape(RoundedRectangle(cornerRadius: radius))
                .shadow(color: .black.opacity(0.35), radius: 12, x: 0, y: 8)
                .opacity(Double(style.liftOpacity))
                .offset(x: lift.minX, y: lift.minY)
                .environment(\.xuiListLift, true)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    /// A core frame in the List's own box (its origin, minus its scroll).
    private func rect(_ f: FfiFrame) -> CGRect {
        let origin = model.frame(list).origin
        let scrolled = model.scroll(list)?.offset ?? .zero
        return CGRect(x: CGFloat(f.x) - origin.x - scrolled.x, y: CGFloat(f.y) - origin.y - scrolled.y, width: CGFloat(f.w), height: CGFloat(f.h))
    }
}

private struct ListLiftKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// EXP-1832: inside a List drag's lifted copy (never dimmed, never dragged).
    var xuiListLift: Bool {
        get { self[ListLiftKey.self] }
        set { self[ListLiftKey.self] = newValue }
    }
}

/// FEED-200: a `swipeable` Tabs' `content` pages under a TOUCH drag (iOS;
/// a mouse never pages, like the web). A zero-distance drag beside the
/// content's own gestures (`simultaneousGesture`: buttons and scroll views
/// inside keep theirs): the first change decides whether the touch is the
/// pager's at all (`swipeBlocked`: it started inside a node that scrolls,
/// pans or drags sideways); then the axis waits for the slop (`swipeLock`):
/// `vertical` leaves the rest of this touch alone, `horizontal` fires
/// `swipe {phase: start}` and a `move` per change with the SCREEN offset
/// since the touch started (the core mirrors for RTL); the release fires
/// `end` with the velocity (pt/ms), a gesture the system took back
/// (reset without an end) `cancel`.
struct TabSwipeModifier: ViewModifier {
    let node: NodeInfo
    let model: SurfaceModel
    let enabled: Bool

    func body(content: Content) -> some View {
        #if os(iOS)
        if enabled, model.isSwipeContent(node.index) {
            content.modifier(TabSwipeGesture(index: node.index, model: model))
        } else {
            content
        }
        #else
        content
        #endif
    }
}

#if os(iOS)
/// One touch on swipeable content: undecided → pending (inside the slop)
/// → swiping, or ignored (blocked / vertical) until it lifts.
enum TabSwipeTouch: Equatable {
    case idle, pending, swiping, ignored
}

struct TabSwipeGesture: ViewModifier {
    let index: Int
    let model: SurfaceModel
    @GestureState private var tracking = false
    @State private var touch = TabSwipeTouch.idle

    func body(content: Content) -> some View {
        content
            .simultaneousGesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .updating($tracking) { _, state, _ in state = true }
                    .onChanged { v in changed(v) }
                    .onEnded { v in ended(v) }
            )
            .onChange(of: tracking) { _, now in
                guard !now else { return }
                // `onEnded` runs first on a normal release; a reset without
                // it = the system cancelled the touch.
                Task { @MainActor in
                    if touch == .swiping { model.tabSwipe(index, phase: "cancel", offset: 0) }
                    touch = .idle
                }
            }
    }

    private func changed(_ v: DragGesture.Value) {
        if touch == .idle {
            // The start point in surface coordinates (the content never
            // moves; only its panels' paint-time transforms do).
            let origin = model.frame(index).origin
            let start = CGPoint(x: origin.x + v.startLocation.x, y: origin.y + v.startLocation.y)
            touch = model.swipeBlocked(index, at: start) ? .ignored : .pending
        }
        switch touch {
        case .pending:
            switch model.swipeAxis(dx: v.translation.width, dy: v.translation.height) {
            case "horizontal":
                touch = .swiping
                model.tabSwipe(index, phase: "start", offset: v.translation.width)
            case "vertical":
                touch = .ignored
            default:
                break
            }
        case .swiping:
            model.tabSwipe(index, phase: "move", offset: v.translation.width)
        case .idle, .ignored:
            break
        }
    }

    private func ended(_ v: DragGesture.Value) {
        let was = touch
        touch = .idle
        guard was == .swiping else { return }
        // `velocity` is pt/s (iOS 17); the core reads pt/ms.
        model.tabSwipe(index, phase: "end", offset: v.translation.width, velocity: v.velocity.width / 1000)
    }
}
#endif

/// `catalog/layout.json` `tabLongPressMs`, in seconds.
let tabLongPressSeconds: Double = 0.5

/// A Resizable `handle` (round 2 §1): a drag along the group's axis,
/// reported as `drag {phase, delta}` in pt of pointer travel since the drag
/// STARTED (the core resizes from the sizes at the start), measured in
/// GLOBAL coordinates (the handle moves with the split after each `move`);
/// an 8 pt hit area centred on the hairline; VoiceOver adjusts it with the
/// core's keys.
struct ResizeHandleModifier: ViewModifier {
    let node: NodeInfo
    let model: SurfaceModel
    let enabled: Bool
    @State private var dragging = false

    func body(content: Content) -> some View {
        if node.ownerComponent == "Resizable", node.part == "handle", enabled {
            // `orientation` = the LINE's: a horizontal line moves along y.
            let alongY = node.props.str("orientation") == "horizontal"
            let index = node.index
            let hit: CGFloat = 8
            content
                .contentShape(Rectangle().inset(by: -hit / 2))
                .gesture(
                    DragGesture(minimumDistance: 0, coordinateSpace: .global)
                        .onChanged { g in
                            let delta = alongY ? g.translation.height : g.translation.width
                            if !dragging {
                                dragging = true
                                model.pressDown(node.id)
                                model.resizeDrag(index, phase: "start", delta: 0)
                            }
                            model.resizeDrag(index, phase: "move", delta: delta)
                        }
                        .onEnded { g in
                            let delta = alongY ? g.translation.height : g.translation.width
                            dragging = false
                            model.resizeDrag(index, phase: "end", delta: delta)
                            model.pressUp(node.id)
                        }
                )
                .accessibilityAdjustableAction { direction in
                    switch direction {
                    case .increment: model.nodeKey(index, key: alongY ? "ArrowDown" : (model.isRTL ? "ArrowLeft" : "ArrowRight"))
                    case .decrement: model.nodeKey(index, key: alongY ? "ArrowUp" : (model.isRTL ? "ArrowRight" : "ArrowLeft"))
                    @unknown default: break
                    }
                }
        } else {
            content
        }
    }
}
