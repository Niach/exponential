import SwiftUI
import ExponentialUICore
import ExponentialUIPrimitives

private func platformColor(_ c: Color) -> PlatformColor {
    #if canImport(UIKit)
    UIColor(c)
    #else
    NSColor(c)
    #endif
}

/// An Input / Textarea `.field`: the owned text view inside the field box
/// (the node's own visual paints the chrome).
/// #EXP-1629: an Input `variant: row` field IS a Group row: the `label`
/// part leading (its whole line, never shrinking), the recipe `gap`, then
/// the text field filling the rest, end-aligned, the typed text at 70% of
/// the field's colour (the placeholder keeps its own). The label stays the
/// field's accessibility label.
struct TextFieldLeaf: View {
    let cx: LeafContext
    let multiline: Bool

    var body: some View {
        let owner = cx.ownerProps
        if !multiline && InputRow.isRow(cx.props) {
            let look = cx.part("Input", "label")
            let labelStyle = InputRow.labelStyle(cx.textStyle, look)
            let label = owner.str("label").isEmpty ? cx.props.str("label") : owner.str("label")
            let gap = label.isEmpty ? 0 : cx.style.gap
            let labelW = InputRow.labelWidth(label, labelStyle, width: cx.inner.width)
            HStack(spacing: 0) {
                if !label.isEmpty {
                    TextLabel(label, labelStyle, color: look.color ?? cx.ink, lines: 1)
                        .frame(width: labelW, height: labelStyle.lineHeight)
                        .accessibilityHidden(true)
                }
                field(owner, color: cx.ink.opacity(InputRow.valueOpacity), caret: InputRow.valueOpacity, alignment: cx.rtl ? .left : .right)
                    .padding(.leading, gap)
                    .frame(width: max(0, cx.inner.width - labelW), height: cx.inner.height)
            }
            .frame(width: cx.inner.width, height: cx.inner.height, alignment: .leading)
            .offset(x: cx.inner.minX, y: cx.inner.minY)
        } else if !multiline, let icon = cx.props["icon"]?.string, !icon.isEmpty {
            // #EXP-2549: a `search` Input leads with the core's `icon` glyph:
            // its `icon` part's size and ink, the field's recipe `gap` (else
            // 8) before the text (a Select search's layout).
            let look = cx.part("Input", "icon")
            let size = look.width ?? 16
            let gap = cx.style.gap > 0 ? cx.style.gap : 8
            HStack(spacing: gap) {
                ConceptIcon(name: icon, size: size, color: look.color ?? cx.themeColor("mutedForeground") ?? cx.ink.opacity(0.6), model: cx.model)
                    .accessibilityHidden(true)
                field(owner, color: cx.ink, caret: 1, alignment: .natural)
            }
            .frame(width: cx.inner.width, height: cx.inner.height)
            .offset(x: cx.inner.minX, y: cx.inner.minY)
        } else {
            field(owner, color: cx.ink, caret: 1, alignment: .natural)
                .frame(width: cx.inner.width, height: cx.inner.height)
                .offset(x: cx.inner.minX, y: cx.inner.minY)
        }
    }

    /// `caret` = the caret's opacity (a `row` value's tone).
    private func field(_ owner: Props, color: Color, caret: Double, alignment: NSTextAlignment) -> OwnedTextField {
        let placeholder = cx.part(cx.node.recipeComponent, "placeholder")
        let font = ExponentialUIFonts.font(family: cx.textStyle.fontFamily, weight: cx.textStyle.fontWeight, size: cx.textStyle.fontSize)
        return OwnedTextField(
            index: cx.index,
            model: cx.model,
            multiline: multiline,
            placeholder: owner.str("placeholder"),
            font: font,
            color: platformColor(color),
            placeholderColor: platformColor(placeholder.color ?? cx.themeColor("mutedForeground") ?? cx.ink.opacity(0.5)),
            lineHeight: cx.textStyle.lineHeight,
            disabled: cx.model.isDisabled(cx.index),
            submitsOnReturn: false,
            accessibilityLabel: owner.str("label").isEmpty ? owner.str("placeholder") : owner.str("label"),
            inputType: multiline ? "" : owner.str("type"),
            textAlignment: alignment,
            // #EXP-1787 `fieldInk`: the node's own `color` inks the typed
            // text only; the caret keeps the `field` recipe's (Compose `fieldCaretInk`).
            caretColor: platformColor(Self.caretInk(cx.part(cx.node.recipeComponent, "field").color, ink: cx.ink).opacity(caret))
        )
    }

    /// The caret's ink: the `field` recipe's colour, else the field's ink.
    static func caretInk(_ recipe: Color?, ink: Color) -> Color { recipe ?? ink }
}

/// The Composer: a growing text view over a send row (attachments, send).
struct ComposerLeaf: View {
    let cx: LeafContext

    /// #EXP-1762 (interactions-round1.json composerSlots `field`): a flat
    /// Composer's text view in a row `row` tall: its text starts `padTop`
    /// (the field recipe's `paddingTop`) below the row's top, one line or
    /// grown, and it reaches the row's bottom.
    static func flatField(row: CGFloat, padTop: CGFloat) -> (y: CGFloat, height: CGFloat) {
        (padTop, max(row - padTop, 0))
    }

    var body: some View {
        let field = cx.part("Composer", "field")
        let send = cx.part("Composer", "send")
        // #EDE-65: the send/stop glyph's size is the `sendIcon` recipe part.
        let sendIcon = cx.part("Composer", "sendIcon").width ?? 16
        let placeholder = cx.part("Composer", "placeholder")
        let sendSize = send.height ?? cx.control("buttonIcon", 36)
        let gap = cx.style.gap
        let busy = cx.props.flag("busy")
        let fs = field.px("fontSize") ?? cx.textStyle.fontSize
        let lh = field.px("lineHeight") ?? cx.textStyle.lineHeight
        let font = ExponentialUIFonts.font(family: field.fontFamily ?? cx.textStyle.fontFamily, weight: cx.textStyle.fontWeight, size: fs)
        let attachments = cx.props.flag("attachments")
        let (w, h) = (cx.inner.width, cx.inner.height)
        // #EXP-1762: `flat` = one row: the field between the leading slot and
        // the controls, spanning the row (the disc's height while one line,
        // growing upward: the controls stay at the bottom); its text starts
        // the field recipe's paddingTop below the row's top, one line or
        // grown (composerSlots `field`; the text view has no inset of its own).
        let flat = cx.props.str("layout") == "flat"
        // #EXP-1762: the core lays an `above` slot out at the content top
        // (it paints over this leaf); the field (and a flat row) start one
        // gap below it.
        let top = cx.model.index(of: "\(cx.node.id).above").map { cx.model.frame($0).height + gap } ?? 0
        let part = { (name: String) -> CGRect? in cx.model.index(of: "\(cx.node.id).\(name)").map { cx.model.frame($0) } }
        let slotW = { (name: String) -> CGFloat in part(name).map { $0.width + gap } ?? 0 }
        // #EXP-2696: a row too narrow for `trailing` wraps it, the attach
        // control and send onto a second line (send below the spacer the
        // field sits on): the field spans the first line.
        let wrapped = flat && {
            guard let sp = part("spacer"), let se = part("sendSpace") else { return false }
            return se.minY > sp.minY + 0.5
        }()
        let rh = max(h - top - (wrapped ? (part("end")?.height ?? sendSize) + gap : 0), 0)
        let flatBox = Self.flatField(row: rh, padTop: field.px("paddingTop") ?? 0)
        let lead = flat ? slotW("leading") : 0
        let fieldW = !flat ? w : wrapped ? max(w - lead, 0) : max(w - lead - slotW("trailing") - (attachments ? SurfaceMeasurer.composerAttachWidth + gap : 0) - sendSize - gap, 0)
        let fieldH = flat ? flatBox.height : max(rh - sendSize - gap, 0)
        ZStack(alignment: .topLeading) {
            OwnedTextField(
                index: cx.index,
                model: cx.model,
                multiline: true,
                placeholder: cx.props.str("placeholder"),
                font: font,
                color: platformColor(field.color ?? cx.ink),
                placeholderColor: platformColor(placeholder.color ?? cx.themeColor("mutedForeground") ?? cx.ink.opacity(0.5)),
                lineHeight: lh,
                disabled: cx.model.isDisabled(cx.index),
                submitsOnReturn: true,
                accessibilityLabel: cx.props.str("placeholder").isEmpty ? cx.model.builtinString("send") : cx.props.str("placeholder"),
                inputType: ""
            )
            .frame(width: fieldW, height: fieldH)
            .offset(x: flat ? (cx.rtl ? w - lead - fieldW : lead) : 0, y: top + (flat ? flatBox.y : 0))
            HStack(spacing: cx.model.spacing("xs")) {
                Spacer(minLength: 0)
                // `attachments: true` = the attach control (catalog: "Shows
                // the attach control"; gpui `paint.rs` composer bar), firing
                // `attach`; the files themselves are the host's business.
                if attachments {
                    let att = cx.part("Composer", "attachment")
                    let attH = min(sendSize, att.height ?? 28)
                    Button {
                        cx.model.fire(cx.index, "attach")
                    } label: {
                        ConceptIcon(name: BuiltinIcons.name("Composer.attachment"), size: 16, color: att.color ?? cx.ink, model: cx.model)
                            .padding(.horizontal, 8)
                            .frame(minWidth: att.width ?? 28, minHeight: attH, maxHeight: attH)
                            .background(att.style.background ?? .clear, in: att.style.shape(CGSize(width: att.width ?? 28, height: attH)))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(cx.model.builtinString("browse"))
                }
                // #EDE-65 R: the core lays the `trailing` slot out before
                // the send disc (it paints over this leaf); the attach
                // control sits before it (composerSlots).
                if let t = cx.model.index(of: "\(cx.node.id).trailing") {
                    Color.clear.frame(width: cx.model.frame(t).width, height: 1)
                }
                let sendW = send.width ?? sendSize
                // Web: busy = the recipe's `when busy` opacity; an empty
                // draft = the disabled button (the `send` part's `state:
                // disabled` opacity, 0.5 without one), inert.
                let empty = !busy && !cx.model.composerHasText(cx.index)
                Button {
                    cx.model.composerSubmit(cx.index)
                } label: {
                    ConceptIcon(name: BuiltinIcons.name(busy ? "Composer.stop" : "Composer.send"), size: sendIcon, color: send.color ?? cx.themeColor("primaryForeground") ?? .white, model: cx.model, weight: .semibold)
                        .frame(width: sendW, height: sendSize)
                        .background(send.style.background ?? cx.themeColor("primary") ?? cx.ink, in: send.style.radius > 0 ? AnyShape(send.style.shape(CGSize(width: sendW, height: sendSize))) : AnyShape(Circle()))
                        .compositingGroup()
                        .opacity(empty ? (cx.part("Composer", "send", states: ["disabled"]).style.opacity ?? 0.5) : (send.style.opacity ?? 1))
                }
                .buttonStyle(.plain)
                // Inert, not `.disabled`: the plain style would dim the
                // label again on top of the 0.5 (a quarter, not web's half).
                .allowsHitTesting(!empty)
                .accessibilityLabel(busy ? cx.model.builtinString("stop") : (cx.props.str("submitLabel").isEmpty ? cx.model.builtinString("send") : cx.props.str("submitLabel")))
            }
            .frame(width: w, height: sendSize)
            .offset(y: h - sendSize)
        }
        .frame(width: w, height: h, alignment: .topLeading)
        .offset(x: cx.inner.minX, y: cx.inner.minY)
    }
}

/// A Checkbox `box` (or a Table's selection `checkbox` part, whose state
/// is its own): the check glyph when checked.
struct CheckBoxLeaf: View {
    let cx: LeafContext

    var body: some View {
        let own = cx.node.part == "checkbox" || cx.node.recipeComponent == "Table"
        let mixed = !own && cx.model.indeterminate(cx.index)
        let checked = own ? (cx.node.checked || cx.props.flag("checked")) : cx.model.checked(cx.index)
        if checked || mixed {
            let check = cx.part("Checkbox", "check")
            // Round 8: the mixed box = the checked look with the dash.
            ConceptIcon(name: BuiltinIcons.name(mixed ? "Checkbox.check.indeterminate" : "Checkbox.check"), size: check.width ?? 12, color: check.color ?? cx.style.color ?? cx.ink, model: cx.model, weight: .bold)
                .frame(width: cx.size.width, height: cx.size.height)
        } else {
            Color.clear
        }
    }
}

/// A Radio `dot`: the inner dot when chosen.
struct RadioDotLeaf: View {
    let cx: LeafContext

    var body: some View {
        if cx.model.radioChecked(cx.index) {
            let dot = cx.part("Radio", "dot", states: ["checked"])
            let d = dot.width ?? min(cx.size.width, cx.size.height) / 2
            Circle().fill(dot.style.background ?? cx.ink).frame(width: d, height: d)
                .frame(width: cx.size.width, height: cx.size.height)
        } else {
            Color.clear
        }
    }
}

/// A Switch `track`: the thumb travelled right when checked (the drawn
/// style), or the platform switch scaled into the track when the recipe
/// leaves `native` unset.
struct SwitchTrackLeaf: View {
    let cx: LeafContext

    var body: some View {
        let checked = cx.model.checked(cx.index)
        let track = cx.part("Switch", "track")
        let props: Props = { var p = cx.ownerProps; p["checked"] = .bool(checked); return p }()
        let thumb = cx.part("Switch", "thumb", props: props, states: checked ? ["checked"] : [])
        let size = thumb.width ?? max(4, cx.size.height - 4)
        let inset = max(0, (cx.size.height - size) / 2)
        if track.native == false || cx.model.theme == nil {
            ZStack(alignment: .leading) {
                Circle()
                    .fill(thumb.style.background ?? cx.themeColor("background") ?? .white)
                    .frame(width: size, height: size)
                    .shadow(color: .black.opacity(thumb.style.shadows.isEmpty ? 0 : 0.15), radius: 1, y: 1)
                    .offset(x: checked ? cx.size.width - size - inset : inset, y: inset)
            }
            .frame(width: cx.size.width, height: cx.size.height, alignment: .topLeading)
            .animation(.easeInOut(duration: 0.15), value: checked)
        } else {
            #if os(iOS)
            let scale = cx.size.height / 31
            Toggle("", isOn: Binding(get: { checked }, set: { _ in cx.model.press(cx.index) }))
                .labelsHidden()
                .toggleStyle(.switch)
                .tint(cx.themeColor("primary"))
                .scaleEffect(scale)
                .frame(width: cx.size.width, height: cx.size.height)
            #else
            Toggle("", isOn: Binding(get: { checked }, set: { _ in cx.model.press(cx.index) }))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .frame(width: cx.size.width, height: cx.size.height)
            #endif
        }
    }
}

/// A Slider `track`, drawn by hand from the web recipe on every theme
/// (EXP-1555: the platform slider looked nothing like web's): the thin
/// `track` capsule, the filled `range` up to the value and the hollow
/// ring `thumb` (its recipe fill, hairline border and shadow) at the
/// value, with a drag. VoiceOver adjusts it through the node's
/// `accessibilityAdjustableAction` (`Adjustable`).
struct SliderTrackLeaf: View {
    let cx: LeafContext

    var body: some View {
        let min = cx.props.num("min") ?? 0
        let max = cx.props.num("max") ?? 100
        let value = cx.model.sliderValue(cx.index)
        let track = cx.part("Slider", "track")
        let disabled = cx.model.isDisabled(cx.index)
        let range = cx.part("Slider", "range")
        let thumb = cx.part("Slider", "thumb", states: cx.states.filter { $0 == "focus" || $0 == "hover" })
        let barH = Swift.min(track.height ?? 6, Swift.max(cx.size.height, 1))
        let t = thumb.sliderThumbBox.width ?? cx.control("slider", 16)
        let f = max > min ? CGFloat(Swift.min(1, Swift.max(0, (value - min) / (max - min)))) : 0
        let w = cx.size.width
        // The minimum sits at the right edge in rtl (gpui `slider_geometry`).
        let (fillX, fillW, thumbX) = cx.rtl ? (w * (1 - f), w * f, (w - t) * (1 - f)) : (0, w * f, (w - t) * f)
        let originX = cx.model.frame(cx.index).minX
        var ring = thumb.style
        if ring.background == nil { ring.background = cx.themeColor("background") ?? .white }
        if ring.borderColor == nil { ring.borderColor = cx.themeColor("primary") ?? cx.ink }
        if !ring.borderWidths.contains(where: { $0 > 0 }) { ring.borderWidths = [1, 1, 1, 1]; ring.borderWidth = 1 }
        ring.radii = [t / 2, t / 2, t / 2, t / 2]
        ring.radius = t / 2
        return ZStack(alignment: .leading) {
            Capsule().fill(track.style.background ?? cx.themeColor("muted") ?? cx.ink.opacity(0.15)).frame(width: w, height: barH)
            Capsule().fill(range.style.background ?? cx.themeColor("primary") ?? cx.ink).frame(width: fillW, height: barH).offset(x: fillX)
            Color.clear
                .frame(width: t, height: t)
                .paintedBox(ring, size: CGSize(width: t, height: t))
                .offset(x: thumbX)
        }
        .frame(width: w, height: cx.size.height)
        // #EXP-2303: 8 pt around the track, or the phone's touch target
        // where that reaches further (a 16 pt track is hit over 44).
        .contentShape(Self.hitShape(cx, size: CGSize(width: w, height: cx.size.height)))
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { g in
                    cx.model.sliderDrag(cx.index, value: cx.model.sliderValue(at: originX + g.location.x, trackIndex: cx.index))
                }
                .onEnded { _ in cx.model.sliderRelease(cx.index) }
        )
        .disabled(disabled)
    }

    /// #EXP-2303: the track's hit area: 8 pt past every edge (wide), at
    /// least the touch target's outsets on a phone.
    static func hitShape(_ cx: LeafContext, size: CGSize) -> TouchTargetShape<Rectangle> {
        let o = touchHitArea(width: size.width, height: size.height, formFactor: cx.model.formFactor)
        return TouchTargetShape(base: Rectangle(), outsets: TouchOutsets(horizontal: max(8, o?.horizontal ?? 0), vertical: max(8, o?.vertical ?? 0)))
    }
}

/// A Segmented (round 3, the old ToggleGroup): a row of items, the chosen
/// ones selected (single or multiple); `segmented` draws the row on a track,
/// `bar` (the old TabBar) lays each item out as a COLUMN (icon over a
/// caption label) sharing the full width. Keyboard focus rings the ROVING
/// item (`segmentedFocusIndex`, gpui `paint_segmented`).
///
/// VAPP-162 (round-5 contract §3): `orientation: vertical` stacks the
/// items top to bottom (each as wide as the control); a vertical `bar` is
/// THE navigation rail (items the rail's width × `$control.tabBar`, laid
/// out by the core). A `bar` item's `count` paints the `badge` centred on
/// its icon's top-end corner (`segmentedBadgeText`: `99+` above 99, none
/// at 0) and reads after the label ("Chats, 3").
///
/// #EXP-2696 (round-10 §2): a `type: single` Segmented (every variant,
/// either orientation) draws ONE sliding `indicator` behind the items: the
/// `item` recipe in `selected` (box keys only) at the selected item's box,
/// moved between items with a matched geometry over `$motion.standard` on
/// `$ease.standard`; the first paint and reduced motion snap. The selected
/// item then paints none of its own fill, border or shadow.
struct SegmentedLeaf: View {
    let cx: LeafContext
    @Namespace private var indicatorSpace

    /// The indicator's slide (nil = snap: reduced motion or no duration).
    static func slide(_ model: SurfaceModel) -> Animation? {
        let ms = model.theme?.motion("standard") ?? 180
        guard !model.reducedMotion, ms > 0 else { return nil }
        let e = model.theme?.ease("standard") ?? [0.2, 0, 0, 1]
        return .timingCurve(e[0], e[1], e[2], e[3], duration: ms / 1000)
    }

    /// The selected item's own chrome the indicator paints instead.
    static func dropChrome(_ s: PaintStyle) -> PaintStyle {
        var s = s
        s.background = nil
        s.gradient = nil
        s.borderColor = .clear
        s.shadows = []
        return s
    }

    var body: some View {
        let props = cx.props
        let items = props.list("items")
        let values = cx.model.segmentedValues(cx.index)
        let bar = props.str("variant") == "bar"
        let vertical = props.str("orientation") == "vertical"
        let item = cx.part("Segmented", "item")
        let box = item.toggleItemBox
        let pad = box.paddingHorizontal
        let h = bar ? (vertical ? (item.height ?? cx.control("tabBar", 56)) : cx.inner.height) : box.height
        // The measurer's text style (`SurfaceMeasurer.segmented`): the
        // label is drawn by the shaper at its measured width, so the item
        // painted is the item measured (a SwiftUI `Text` sized itself in
        // its own font and truncated "Board" to "Boa…").
        let ts = TextStyle(fontSize: item.px("fontSize") ?? cx.textStyle.fontSize, fontWeight: Int(item.props.num("fontWeight") ?? 500), lineHeight: cx.textStyle.lineHeight, fontFamily: item.fontFamily, letterSpacing: cx.textStyle.letterSpacing, textTransform: cx.textStyle.textTransform)
        let border = item.px("borderWidth") ?? 0
        let fill = props.flag("fill") || bar || vertical
        let disabledAll = cx.model.isDisabled(cx.index)
        let roving = cx.model.focusVisible(cx.node.id) ? cx.model.segmentedFocusIndex(cx.index) : nil
        let layout = vertical ? AnyLayout(VStackLayout(spacing: bar ? 0 : cx.style.gap)) : AnyLayout(HStackLayout(spacing: cx.style.gap))
        // #EXP-2303: on a phone an item is hit over the touch target ACROSS
        // the row only (along it the next item is the direct hit).
        let across = touchHitArea(width: vertical ? cx.inner.width : touchTargetSize, height: vertical ? touchTargetSize : h, formFactor: cx.model.formFactor)
        let single = props.str("type") != "multiple"
        let picked = single ? items.firstIndex { it in values.contains((it["value"] ?? .string(it["label"]?.displayText ?? "")).displayText) } : nil
        let indicator = cx.part("Segmented", "item", states: ["selected"]).style
        let row = layout {
            ForEach(Array(items.enumerated()), id: \.offset) { k, it in
                let value = it["value"] ?? .string(it["label"]?.displayText ?? "")
                let selected = values.contains(value.displayText)
                let disabled = disabledAll || it["disabled"]?.bool == true
                let ring = roving == k
                let states = Self.itemStates(cx.model, id: cx.node.id, k, selected: selected, disabled: disabled, ring: ring)
                let part = cx.part("Segmented", "item", states: states)
                let slid = picked == k
                let st = (style: slid ? Self.dropChrome(part.style) : part.style, color: part.color)
                let badge = bar ? Self.badge(it["count"]) : nil
                let name = it["label"]?.displayText ?? value.displayText
                Button {
                    cx.model.segmentedSelect(cx.index, value: value)
                } label: {
                    Group {
                        if bar {
                            barItem(it, states: states, color: st.color ?? cx.ink, badge: badge)
                        } else {
                            HStack(spacing: item.px("gap") ?? 0) {
                                if let icon = it["icon"]?.string {
                                    ConceptIcon(name: icon, size: 16, color: st.color ?? cx.ink, model: cx.model)
                                }
                                if let label = it["label"]?.displayText, !label.isEmpty {
                                    TextLabel(label, ts, color: st.color ?? cx.ink, lines: 1)
                                        .frame(width: TextShaper.width(label, ts), height: ts.lineHeight)
                                }
                            }
                            .padding(.horizontal, pad + border)
                        }
                    }
                    .frame(maxWidth: fill ? .infinity : nil)
                    .frame(height: h)
                    // EXP-1555: the corners clamp to half the SHORTER side; a
                    // zero width clamped every radius to 0 (sharp segments,
                    // toggle tiles and outline buttons). The item's own width
                    // when the recipe gives one (the rail), else wide enough
                    // that the height bounds the radius (a `full` pill).
                    .background {
                        if slid {
                            Color.clear
                                .paintedBox(PaintStyle.boxOnly(indicator), size: CGSize(width: box.width ?? max(h, 1) * 1000, height: h))
                                .matchedGeometryEffect(id: "indicator", in: indicatorSpace)
                                .transition(.identity)
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .paintedBox(st.style, size: CGSize(width: box.width ?? max(h, 1) * 1000, height: h))
                    .overlay {
                        if ring, part.style.shadows.isEmpty {
                            // #EDE-301: the roving item's outline, the recipe's (`FocusRecipe`).
                            let hc = cx.model.highContrast
                            let reach = FocusRecipe.reach(highContrast: hc)
                            RoundedRectangle(cornerRadius: FocusRecipe.outerRadius(part.style.radius, highContrast: hc))
                                .strokeBorder(cx.themeColor(hc ? FocusRecipe.contrastColor : FocusRecipe.color) ?? cx.ink, lineWidth: hc ? FocusRecipe.contrastWidth : FocusRecipe.width)
                                .padding(-reach)
                        }
                    }
                    .contentShape(TouchTargetShape(base: Rectangle(), outsets: across))
                }
                .buttonStyle(.plain)
                .disabled(disabled)
                .accessibilityLabel(badge.map { "\(name), \($0)" } ?? name)
                .accessibilityAddTraits(selected ? [.isButton, .isSelected] : [.isButton])
            }
        }
        .animation(Self.slide(cx.model), value: picked)
        .frame(width: cx.inner.width, height: cx.inner.height, alignment: vertical ? .top : .leading)
        .offset(x: cx.inner.minX, y: cx.inner.minY)
        // A `bar` = navigation (the bottom destinations, the rail):
        // VoiceOver's tab bar container; the selected item carries
        // `.isSelected` (SwiftUI has no `aria-current`).
        if bar {
            row.accessibilityElement(children: .contain).accessibilityAddTraits(.isTabBar)
        } else {
            row
        }
    }

    /// Item `k`'s part states (gpui `paint_segmented`); #EXP-1781: a
    /// forced state of the item (`<id>.item.<k>`, or the node's key
    /// covering it) joins them.
    static func itemStates(_ model: SurfaceModel, id: String, _ k: Int, selected: Bool, disabled: Bool, ring: Bool) -> [String] {
        var states = (selected ? ["selected"] : []) + (disabled ? ["disabled"] : []) + (ring ? ["focus-visible"] : [])
        for s in model.forcedStates(of: "\(id).item.\(k)") where !states.contains(s) { states.append(s) }
        return states
    }

    /// The badge text of an option's `count` (the core's rule).
    static func badge(_ count: JSONValue?) -> String? {
        guard let n = count?.number else { return nil }
        return segmentedBadgeText(count: n)
    }

    /// One `bar` item: the `icon` part (`$control.iconMd`) over the caption
    /// `label` part, `xxs` apart, `xs` vertical padding (gpui
    /// `segmented_bar_item`); the count `badge` on the icon's top-end corner.
    @ViewBuilder
    private func barItem(_ it: JSONValue, states: [String], color: Color, badge: String?) -> some View {
        let iconInk = cx.part("Segmented", "icon", states: states).color ?? color
        let labelPart = cx.part("Segmented", "label", states: states)
        let caption = SurfaceMeasurer.barCaption(cx.part("Text", "root", props: ["variant": .string("caption")]), base: cx.textStyle)
        let ts = TextStyle(fontSize: caption.fontSize, fontWeight: Int(labelPart.props.num("fontWeight") ?? Double(cx.textStyle.fontWeight)), lineHeight: caption.lineHeight, fontFamily: caption.fontFamily, italic: caption.italic)
        let rtl = cx.rtl
        VStack(spacing: cx.spacing("xxs")) {
            if let icon = it["icon"]?.string {
                ConceptIcon(name: icon, size: cx.control("iconMd", 20), color: iconInk, model: cx.model)
                    .overlay(alignment: rtl ? .topLeading : .topTrailing) {
                        if let badge {
                            let b = SegmentedBadge(text: badge, part: cx.part("Segmented", "badge", states: states), base: cx.textStyle)
                            // The badge's centre on the icon box's top-end corner.
                            b.offset(x: (rtl ? -1 : 1) * b.size.width / 2, y: -b.size.height / 2)
                        }
                    }
            }
            if let label = it["label"]?.displayText, !label.isEmpty {
                // Centred under the icon (the web's column item): the label
                // spans the item, so a natural paragraph would sit leading.
                TextLabel(label, ts, color: labelPart.color ?? color, align: "center", lines: 1)
                    .frame(maxWidth: .infinity)
                    .frame(height: ts.lineHeight)
            }
        }
        .padding(.vertical, cx.spacing("xs"))
        .frame(minWidth: 0, maxWidth: .infinity)
    }
}

/// VAPP-162: a `bar` item's count badge (the `badge` part: min width 16,
/// 16 tall, `xxs` horizontal padding, a full radius, primary fill, xs
/// medium text in tabular figures).
struct SegmentedBadge: View {
    let text: String
    let part: PartStyle
    let base: TextStyle

    private var textStyle: TextStyle {
        TextStyle(fontSize: part.px("fontSize") ?? 12, fontWeight: Int(part.props.num("fontWeight") ?? 500), lineHeight: part.px("lineHeight") ?? (part.height ?? 16), fontFamily: part.fontFamily ?? base.fontFamily)
    }

    /// The pill: at least `minWidth` wide, the text + padding when wider.
    var size: CGSize {
        let pad = part.px("paddingHorizontal") ?? part.px("padding") ?? 2
        return CGSize(width: max(part.px("minWidth") ?? 16, TextShaper.width(text, textStyle) + 2 * pad), height: part.height ?? 16)
    }

    var body: some View {
        let size = size
        TextLabel(text, textStyle, color: part.color ?? .white, align: "center", lines: 1)
            .frame(width: size.width, height: size.height)
            .background(Capsule().fill(part.style.background ?? .red))
            .fixedSize()
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// The border box of a sub-part the painter DRAWS inside a leaf (no node of
/// its own): what the control-geometry conformance suite probes (VAPP-91).
struct DrawnBox: Equatable {
    var width: CGFloat?
    var height: CGFloat
    var paddingHorizontal: CGFloat = 0
    var paddingVertical: CGFloat = 0
    var gap: CGFloat = 0
    var borderWidth: CGFloat = 0
    var borderRadius: CGFloat = 0
}

extension PartStyle {
    /// A Segmented `item` as `SegmentedLeaf` draws it.
    var toggleItemBox: DrawnBox {
        // VAPP-162: a rail item carries its width (72) in the recipe.
        DrawnBox(width: width, height: height ?? 36, paddingHorizontal: px("paddingHorizontal") ?? px("padding") ?? 12, gap: style.gap, borderWidth: style.borderWidth, borderRadius: style.radius)
    }

    /// The drawn Slider `thumb` (a circle `width` across).
    var sliderThumbBox: DrawnBox {
        let t = width ?? 16
        return DrawnBox(width: t, height: height ?? t, borderWidth: style.borderWidth, borderRadius: style.radius)
    }
}
