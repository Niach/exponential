import CoreText
import SwiftUI

#if canImport(UIKit)
import UIKit

/// A TextKit label: the same engine the measurer shaped the text with, so
/// a measured height is the painted height (line heights pinned by the
/// paragraph style). `lines` truncates with an ellipsis. The inherited text
/// keys (`xuiTextPaint`: tracking, decoration, transform, italic) and the
/// surface direction (`xuiRTL`) shape the runs here.
struct TextLabel: UIViewRepresentable {
    let attributed: NSAttributedString
    var lineHeight: CGFloat
    var lines: Int? = nil
    var wraps: Bool = true

    final class Label: UILabel {
        var halfLeading: CGFloat = 0
        var rtl = false
        /// The runs and the break `lines` asks for; `fitBreak` paints them
        /// (without the ellipsis when the measured line fits).
        var source = NSAttributedString()
        var wantedLines = 0
        var wantedBreak: NSLineBreakMode = .byWordWrapping
        private var fitted: (source: NSAttributedString, mode: NSLineBreakMode, width: CGFloat)?

        override func layoutSubviews() {
            super.layoutSubviews()
            fitBreak()
        }

        /// VAPP-166: a line the measurer fitted in this box never truncates.
        func fitBreak() {
            let scale = window?.screen.scale ?? traitCollection.displayScale
            let fits = wantedBreak == .byTruncatingTail && TextLabel.fitsOneLine(source, width: bounds.width, scale: scale)
            // #EXP-2227 (#EXP-2173 done-when): ONE truncated line cuts like
            // CSS `text-overflow: ellipsis` and Compose: the longest start
            // that fits with the `…`, its trailing space kept ("7m …").
            // TextKit's own tail cut drops that space ("7m…") and cuts
            // elsewhere, so a CI row's duration read differently on iOS.
            let cut = !fits && wantedBreak == .byTruncatingTail && wantedLines == 1 && bounds.width > 0
                && !source.string.contains(where: TextShaper.isNewline)
            let mode: NSLineBreakMode = fits || cut ? .byClipping : wantedBreak
            let width = cut ? bounds.width + 2 / max(scale, 1) : 0
            if fitted?.source !== source || fitted?.mode != mode || fitted?.width != width {
                fitted = (source, mode, width)
                attributedText = cut ? TextLabel.breaking(TextLabel.tailCut(source, width: width), mode) : TextLabel.breaking(source, mode)
            }
            let lines = fits || cut ? 1 : wantedLines
            if numberOfLines != lines { numberOfLines = lines }
            if lineBreakMode != mode { lineBreakMode = mode }
        }

        override func drawText(in rect: CGRect) {
            // TextKit sits the glyphs at the BOTTOM of a pinned line (the
            // extra height goes above the ascender); CSS centres them
            // (half-leading). Shift the text up by half the leading.
            let scale = window?.screen.scale ?? traitCollection.displayScale
            let box = TextLabel.labelPaintRect(rect, alignment: textAlignment, rtl: rtl, scale: scale)
            super.drawText(in: box.offsetBy(dx: 0, dy: -halfLeading))
        }
    }

    func makeUIView(context: Context) -> Label {
        let label = Label()
        label.backgroundColor = .clear
        label.isUserInteractionEnabled = false
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        label.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        label.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return label
    }

    func updateUIView(_ label: Label, context: Context) {
        let rtl = context.environment.xuiRTL
        let shaped = TextLabel.shaped(attributed, context.environment.xuiTextPaint, rtl: rtl)
        label.source = shaped
        label.semanticContentAttribute = rtl ? .forceRightToLeft : .forceLeftToRight
        label.rtl = rtl
        label.wantedLines = wraps ? (lines ?? 0) : 1
        label.wantedBreak = wraps ? ((lines ?? 0) > 0 ? .byTruncatingTail : .byWordWrapping) : .byClipping
        label.fitBreak()
        label.halfLeading = shaped.length > 0 ? (shaped.attribute(.init("ExponentialUI.halfLeading"), at: 0, effectiveRange: nil) as? CGFloat ?? 0) : 0
        label.textAlignment = (shaped.length > 0 ? (shaped.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?.alignment : nil) ?? .natural
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Label, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? uiView.intrinsicContentSize.width, height: proposal.height ?? lineHeight)
    }
}

/// #VAPP-258 (`markdown.options.selectable`): a text block that selects
/// natively: a non-editable TextKit 1 `UITextView` over the same shaped
/// runs (pinned line heights, the half-leading as a baseline offset, as on
/// macOS), so it paints the measurer's lines. `wraps: false` = its lines
/// never wrap (TextKit clips them; the caller hands it the measurer's
/// breaks). `onTap` = a tap at a point (the links). Copy writes the plain
/// text: an inline chip as its label, the forced line separators dropped.
struct SelectableTextLabel: UIViewRepresentable {
    let attributed: NSAttributedString
    var lineHeight: CGFloat
    var wraps: Bool = true
    var onTap: ((CGPoint) -> Void)? = nil

    final class View: UITextView, UIGestureRecognizerDelegate {
        var onTap: ((CGPoint) -> Void)?

        @objc func tapped(_ g: UITapGestureRecognizer) {
            guard selectedRange.length == 0 else { return }
            onTap?(g.location(in: self))
        }

        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

        /// #EXP-2535: the container is the measurer's lines, not the
        /// snapped bounds (`TextLabel.selectableContainerSize`).
        override func layoutSubviews() {
            super.layoutSubviews()
            let scale = window?.screen.scale ?? traitCollection.displayScale
            let size = TextLabel.selectableContainerSize(bounds.size, scale: scale)
            if textContainer.size != size { textContainer.size = size }
        }

        override func copy(_ sender: Any?) {
            let range = selectedRange
            guard range.length > 0, let text = attributedText, NSMaxRange(range) <= text.length else { return super.copy(sender) }
            UIPasteboard.general.string = SelectableTextLabel.plain(text.attributedSubstring(from: range))
        }
    }

    /// The copied text of `a`: chips as their labels, no line separators.
    static func plain(_ a: NSAttributedString) -> String {
        var out = ""
        a.enumerateAttributes(in: NSRange(location: 0, length: a.length)) { attrs, range, _ in
            if let run = attrs[TextShaper.chipKey] as? MarkdownChipRun {
                out += run.chip.label
            } else {
                out += (a.string as NSString).substring(with: range).replacingOccurrences(of: "\u{2028}", with: "")
            }
        }
        return out
    }

    /// #PERF-9: what the view last painted; an update with the same inputs
    /// (a parent's re-render) shapes and re-sets nothing.
    final class Coordinator {
        var painted: (attributed: NSAttributedString, paint: TextPaint, rtl: Bool, wraps: Bool)?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> View {
        let view = View(usingTextLayoutManager: false)
        view.isEditable = false
        view.isSelectable = true
        view.isScrollEnabled = false
        view.backgroundColor = .clear
        view.clipsToBounds = false
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        view.textContainer.heightTracksTextView = false
        view.dataDetectorTypes = []
        view.linkTextAttributes = [:]
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let tap = UITapGestureRecognizer(target: view, action: #selector(View.tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = view
        view.addGestureRecognizer(tap)
        return view
    }

    func updateUIView(_ view: View, context: Context) {
        let rtl = context.environment.xuiRTL
        let paint = context.environment.xuiTextPaint
        view.onTap = onTap
        if let painted = context.coordinator.painted, painted.attributed === attributed,
           painted.paint == paint, painted.rtl == rtl, painted.wraps == wraps { return }
        context.coordinator.painted = (attributed, paint, rtl, wraps)
        let shaped = NSMutableAttributedString(attributedString: TextLabel.shaped(attributed, paint, rtl: rtl))
        let all = NSRange(location: 0, length: shaped.length)
        if shaped.length > 0, let half = shaped.attribute(.init("ExponentialUI.halfLeading"), at: 0, effectiveRange: nil) as? CGFloat, half > 0 {
            shaped.addAttribute(.baselineOffset, value: half, range: all)
        }
        if !wraps {
            shaped.enumerateAttribute(.paragraphStyle, in: all) { value, range, _ in
                let p = ((value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle) ?? NSMutableParagraphStyle()
                p.lineBreakMode = .byClipping
                shaped.addAttribute(.paragraphStyle, value: p, range: range)
            }
        }
        if view.attributedText != shaped { view.attributedText = shaped }
        view.semanticContentAttribute = rtl ? .forceRightToLeft : .forceLeftToRight
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: View, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? uiView.intrinsicContentSize.width, height: proposal.height ?? lineHeight)
    }
}

#elseif canImport(AppKit)
import AppKit

struct TextLabel: NSViewRepresentable {
    let attributed: NSAttributedString
    var lineHeight: CGFloat
    var lines: Int? = nil
    var wraps: Bool = true

    final class Label: NSTextField {
        var halfLeading: CGFloat = 0
        /// The runs and the break `lines` asks for; `fitBreak` paints them
        /// (without the ellipsis when the measured line fits).
        var source = NSAttributedString()
        var wantedLines = 0
        var wantedBreak: NSLineBreakMode = .byWordWrapping
        var wantedWraps = true
        private var fitted: (source: NSAttributedString, mode: NSLineBreakMode)?
        override var isFlipped: Bool { true }

        override func setFrameSize(_ newSize: NSSize) {
            super.setFrameSize(newSize)
            fitBreak()
        }

        /// VAPP-166: a line the measurer fitted in this box never truncates
        /// (the box = the frame less the field's alignment insets).
        func fitBreak() {
            let scale = window?.backingScaleFactor ?? 2
            let insets = alignmentRectInsets
            let fits = wantedBreak == .byTruncatingTail && TextLabel.fitsOneLine(source, width: bounds.width - insets.left - insets.right, scale: scale)
            let mode: NSLineBreakMode = fits ? .byClipping : wantedBreak
            if fitted?.source !== source || fitted?.mode != mode {
                fitted = (source, mode)
                attributedStringValue = TextLabel.breaking(source, mode)
            }
            let lines = fits ? 1 : wantedLines
            if maximumNumberOfLines != lines { maximumNumberOfLines = lines }
            // `wraps` first: setting it resets the cell's break mode.
            let wraps = !fits && wantedWraps
            if cell?.wraps != wraps { cell?.wraps = wraps }
            if lineBreakMode != mode { lineBreakMode = mode }
        }

        override class var cellClass: AnyClass? {
            get { Cell.self }
            set {}
        }
    }

    /// Draws in `TextLabel.paintRect` (see there).
    final class Cell: NSTextFieldCell {
        override func drawingRect(forBounds rect: NSRect) -> NSRect {
            let inner = super.drawingRect(forBounds: rect)
            let scale = controlView?.window?.backingScaleFactor ?? 2
            let rtl = (controlView as? NSTextField)?.baseWritingDirection == .rightToLeft
            return TextLabel.paintRect(inner, alignment: alignment, rtl: rtl, scale: scale)
        }
    }

    func makeNSView(context: Context) -> Label {
        let label = Label(labelWithAttributedString: attributed)
        label.isEditable = false
        label.isSelectable = false
        label.isBordered = false
        label.drawsBackground = false
        label.cell?.wraps = true
        label.cell?.isScrollable = false
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        label.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        return label
    }

    func updateNSView(_ label: Label, context: Context) {
        let paint = context.environment.xuiTextPaint
        let rtl = context.environment.xuiRTL
        // TextKit sits the glyphs at the BOTTOM of a pinned line; CSS
        // centres them. A baseline offset of half the leading does it.
        let shifted = NSMutableAttributedString(attributedString: TextLabel.shaped(attributed, paint, rtl: rtl))
        // (Negative only for a drop cap taller than its box, round 4.)
        if shifted.length > 0, let half = shifted.attribute(.init("ExponentialUI.halfLeading"), at: 0, effectiveRange: nil) as? CGFloat, half != 0 {
            shifted.addAttribute(.baselineOffset, value: half, range: NSRange(location: 0, length: shifted.length))
        }
        label.source = shifted
        label.wantedLines = wraps ? (lines ?? 0) : 1
        label.wantedBreak = wraps ? ((lines ?? 0) > 0 ? .byTruncatingTail : .byWordWrapping) : .byClipping
        label.wantedWraps = wraps
        label.fitBreak()
        label.baseWritingDirection = rtl ? .rightToLeft : .leftToRight
        label.alignment = (shifted.length > 0 ? (shifted.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?.alignment : nil) ?? .natural
        // `userSelect: text` opts a label into selection (contract §2);
        // labels are not selectable otherwise.
        label.isSelectable = paint.userSelect == "text"
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: Label, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? nsView.intrinsicContentSize.width, height: proposal.height ?? lineHeight)
    }
}
#endif

extension TextLabel {
    /// #EXP-2535: a selectable block's TextKit container: its bounds two
    /// device pixels TALLER (`labelPaintRect`'s slack). The box is the
    /// measurer's `n × lineHeight`, snapped to the pixel grid; a
    /// non-scrolling `UITextView` lays out only the lines that fit WHOLE in
    /// its container, so a wrapped list item a hair taller than its snapped
    /// box kept its first line and painted the second blank (the plan
    /// card's "…entry" / "chunk."). A line more than the box holds still
    /// never shows.
    static func selectableContainerSize(_ bounds: CGSize, scale: CGFloat) -> CGSize {
        CGSize(width: bounds.width, height: bounds.height + 2 / max(scale, 1))
    }

    /// VAPP-166: does the text fit `width` on ONE line, give or take the
    /// view system's pixel snapping (the `paintRect` slack)? The core sized
    /// the box to the measured width, so a fitting line must paint whole:
    /// TextKit's own fit test ceils and pads differently and tail-truncated
    /// a 24 px "spezl" to "spe…" in a box exactly its measured width.
    static func fitsOneLine(_ text: NSAttributedString, width: CGFloat, scale: CGFloat) -> Bool {
        guard text.length > 0, !text.string.contains(where: TextShaper.isNewline) else { return false }
        return TextShaper.lineWidth(text) <= width + 2 / max(scale, 1) + 0.001
    }

    /// #EXP-2227: `text` cut to ONE line of `width` the way CSS
    /// `text-overflow: ellipsis` cuts: the longest start (whole grapheme
    /// clusters, trailing spaces kept) whose width with a `…` in the cut's
    /// own attributes fits; nothing fits = the `…` alone. A fitting text
    /// comes back as it is.
    static func tailCut(_ text: NSAttributedString, width: CGFloat) -> NSAttributedString {
        if TextShaper.lineWidth(text) <= width + 0.001 { return text }
        let ns = text.string as NSString
        var ends: [Int] = []
        var i = 0
        while i < ns.length {
            i = NSMaxRange(ns.rangeOfComposedCharacterSequence(at: i))
            ends.append(i)
        }
        func candidate(_ end: Int) -> NSAttributedString {
            let out = NSMutableAttributedString(attributedString: text.attributedSubstring(from: NSRange(location: 0, length: end)))
            let attrs = text.length > 0 ? text.attributes(at: max(0, min(end, text.length) - 1), effectiveRange: nil) : [:]
            out.append(NSAttributedString(string: "\u{2026}", attributes: attrs))
            return out
        }
        // CSS measures the kept spaces too: the line's full advance.
        func advance(_ a: NSAttributedString) -> CGFloat {
            let line = CTLineCreateWithAttributedString(a)
            return CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        }
        var lo = 0, hi = ends.count - 1, best = -1
        while lo <= hi {
            let mid = (lo + hi) / 2
            if advance(candidate(ends[mid])) <= width + 0.001 { best = mid; lo = mid + 1 } else { hi = mid - 1 }
        }
        return candidate(best >= 0 ? ends[best] : 0)
    }

    /// `text` with every paragraph's break mode set to `mode` (TextKit
    /// truncates by the paragraph style, whatever the label's mode says).
    static func breaking(_ text: NSAttributedString, _ mode: NSLineBreakMode) -> NSAttributedString {
        let out = NSMutableAttributedString(attributedString: text)
        let all = NSRange(location: 0, length: out.length)
        out.enumerateAttribute(.paragraphStyle, in: all) { value, range, _ in
            guard let p = (value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle, p.lineBreakMode != mode else { return }
            p.lineBreakMode = mode
            out.addAttribute(.paragraphStyle, value: p, range: range)
        }
        return out
    }

    /// The rect a label lays its text out in: its bounds WIDENED by two
    /// device pixels on the side(s) the text grows towards. The frame is the
    /// measurer's width (1/64 px), but the view system snaps it to the
    /// pixel grid (54.781 → 54.667 at 3x) and TextKit ceils the text's own
    /// width to a pixel (54.770 → 55.000) before it decides to truncate or
    /// wrap, so a line that FITS as measured lost its tail ("Accou…").
    /// The slack only absorbs that rounding (≤ 2 px); a line genuinely wider
    /// than its box (a `lines` clamp, a shrunk native) still truncates.
    /// Labels never clip to bounds, so the slack paints like gpui, unclipped.
    /// #EXP-2229: the UILabel's rect: `paintRect`, also two device pixels
    /// TALLER, centred (UILabel centres its text block vertically, so the
    /// lines stay where they were). The frame is the measurer's height
    /// (`n × lineHeight`, fractional), snapped to the pixel grid; UILabel
    /// lays out only the lines that fit WHOLE in its rect, so a wrapped
    /// paragraph a hair taller than its snapped box kept its first line
    /// alone (a Markdown paragraph, a two-line table cell). A line more
    /// than the box holds still never shows (the slack is ≤ 2 px).
    static func labelPaintRect(_ rect: CGRect, alignment: NSTextAlignment, rtl: Bool, scale: CGFloat) -> CGRect {
        let slack = 2 / max(scale, 1)
        return paintRect(rect, alignment: alignment, rtl: rtl, scale: scale).insetBy(dx: 0, dy: -slack / 2)
    }

    static func paintRect(_ rect: CGRect, alignment: NSTextAlignment, rtl: Bool, scale: CGFloat) -> CGRect {
        let slack = 2 / max(scale, 1)
        var r = rect
        switch alignment {
        case .center:
            r.origin.x -= slack / 2
        case .right:
            r.origin.x -= slack
        case .natural where rtl, .justified where rtl:
            r.origin.x -= slack
        default:
            break
        }
        r.size.width += slack
        return r
    }

    /// Plain text in a text style. `align` is PHYSICAL (the core resolved
    /// `start`/`end`; `end` is still read as the trailing edge of the
    /// surface for older callers).
    /// #EDE-95: `marks` = fills behind UTF-16 ranges of `text` (search
    /// marks; paint only), dropped when the style's transform changes the
    /// text's length.
    init(_ text: String, _ ts: TextStyle, color: Color, align: String? = nil, lines: Int? = nil, underline: Bool = false, marks: [(range: NSRange, color: PlatformColor)] = []) {
        let alignment: NSTextAlignment = switch align {
        case "center": .center
        case "right", "end": .right
        case "left": .left
        case "justify": .justified
        default: .natural
        }
        var attrs = TextShaper.attributes(ts, align: alignment, lineBreak: (lines ?? 0) > 0 ? .byTruncatingTail : .byWordWrapping)
        if underline { attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue }
        #if canImport(UIKit)
        attrs[.foregroundColor] = UIColor(color)
        #else
        attrs[.foregroundColor] = NSColor(color)
        #endif
        let shown = ts.shown(text)
        let runs = NSMutableAttributedString(string: shown, attributes: attrs)
        if !marks.isEmpty, runs.length == (text as NSString).length {
            for m in marks where m.range.location >= 0 && m.range.length > 0 && NSMaxRange(m.range) <= runs.length {
                runs.addAttribute(.backgroundColor, value: m.color, range: m.range)
            }
        }
        self.init(attributed: runs, lineHeight: ts.lineHeight, lines: lines)
    }

    /// The runs with the inherited text keys applied (contract §2):
    /// `textTransform` per run (attributes kept), `letterSpacing` as kern,
    /// underline / line-through, italic (the run's font with the italic
    /// trait), and the paragraph's writing direction under rtl (a natural
    /// alignment then sits on the right).
    static func shaped(_ source: NSAttributedString, _ paint: TextPaint, rtl: Bool) -> NSAttributedString {
        if paint.isPlain && !rtl { return source }
        let out = NSMutableAttributedString()
        source.enumerateAttributes(in: NSRange(location: 0, length: source.length)) { attrs, range, _ in
            var a = attrs
            let raw = (source.string as NSString).substring(with: range)
            if let l = paint.letterSpacing, l != 0 { a[.kern] = l }
            switch paint.decoration {
            case .underline: a[.underlineStyle] = NSUnderlineStyle.single.rawValue
            case .lineThrough: a[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            case nil: break
            }
            if paint.italic == true, let f = a[.font] as? PlatformFont { a[.font] = italicFont(f) }
            if rtl, let p = a[.paragraphStyle] as? NSParagraphStyle, let m = p.mutableCopy() as? NSMutableParagraphStyle {
                m.baseWritingDirection = .rightToLeft
                if m.alignment == .natural { m.alignment = .right }
                a[.paragraphStyle] = m
            }
            out.append(NSAttributedString(string: TextPaint.transform(raw, paint.transform), attributes: a))
        }
        return out
    }

    static func italicFont(_ f: PlatformFont) -> PlatformFont {
        ExponentialUIFonts.italicized(f, size: f.pointSize)
    }
}
