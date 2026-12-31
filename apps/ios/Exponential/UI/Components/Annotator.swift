import ExpCore
import ExpUI
import ImageIO
import SwiftUI
import UIKit

// #EXP-2740 (annotation.json): THE viewer's annotate mode, phone form (web
// packages/ui annotator.tsx). The marks are drawn by ONE routine
// (`AnnotationDrawing.draw`) in the flattened picture's pixel space: the
// canvas's overlay scales it to the picture on screen, Add to answer runs it
// over the full-size picture (`UIGraphicsImageRenderer`), so what you see is
// what the agent gets. One finger draws with the tool, two fingers pinch and
// pan; a note's text is typed in THE note row over the toolbar.

// MARK: - The drawing

enum AnnotationDrawing {
    static func color(_ hex: String) -> UIColor {
        let digits = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        let value = UInt32(digits, radix: 16) ?? 0
        return UIColor(
            red: CGFloat((value >> 16) & 0xff) / 255,
            green: CGFloat((value >> 8) & 0xff) / 255,
            blue: CGFloat(value & 0xff) / 255,
            alpha: 1
        )
    }

    private static func font(_ size: Double) -> UIFont { UIFont.systemFont(ofSize: size, weight: .semibold) }

    /// A note's label fitted to `max` px (`…` when cut) and its width.
    private static func fitLabel(_ text: String, font: UIFont, max: Double) -> (text: String, width: Double) {
        func width(_ s: String) -> Double { Double((s as NSString).size(withAttributes: [.font: font]).width) }
        let flat = Annotations.flatText(text)
        if width(flat) <= max { return (flat, width(flat)) }
        var cut = flat
        while cut.count > 1, width("\(cut)…") > max { cut.removeLast() }
        let out = "\(cut.trimmingCharacters(in: .whitespaces))…"
        return (out, width(out))
    }

    /// THE drawing of `marks` on a `width` × `height` picture (its pixels),
    /// into the CURRENT UIKit context.
    static func draw(_ marks: [AnnotationMark], width: Double, height: Double) {
        let g = Annotations.geometry(width: width, height: height)
        func px(_ p: AnnotationPoint) -> CGPoint { CGPoint(x: p.x * width, y: p.y * height) }
        for mark in marks {
            let path = UIBezierPath()
            path.lineWidth = g.stroke
            path.lineCapStyle = .round
            path.lineJoinStyle = .round
            switch mark {
            case .note:
                continue
            case let .pen(_, points):
                let shown = points.map(px)
                guard let first = shown.first else { continue }
                path.move(to: first)
                for point in shown.dropFirst() { path.addLine(to: point) }
                if shown.count == 1 { path.addLine(to: CGPoint(x: first.x + 0.01, y: first.y)) }
            case let .arrow(_, from, to):
                let a = px(from)
                let b = px(to)
                let (left, right) = Annotations.arrowHead(
                    from: AnnotationPoint(a.x, a.y), to: AnnotationPoint(b.x, b.y), head: g.head
                )
                path.move(to: a)
                path.addLine(to: b)
                path.move(to: CGPoint(x: left.x, y: left.y))
                path.addLine(to: b)
                path.addLine(to: CGPoint(x: right.x, y: right.y))
            case let .box(_, from, to):
                let a = px(from)
                let b = px(to)
                path.append(UIBezierPath(rect: CGRect(
                    x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y)
                )))
                path.lineWidth = g.stroke
                path.lineJoinStyle = .round
            }
            color(Annotations.swatch(mark.color).hex).setStroke()
            path.stroke()
        }
        let labelFont = font(g.font)
        for mark in marks {
            guard case let .note(colorName, n, at, text) = mark else { continue }
            let swatch = Annotations.swatch(colorName)
            let fill = color(swatch.hex)
            let on = color(swatch.on)
            let center = px(at)
            if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                let label = fitLabel(text, font: labelFont, max: Annotations.Limits.maxLabelFraction * width)
                let rect = Annotations.labelRect(
                    pin: AnnotationPoint(center.x, center.y), text: (label.width, g.font), picture: (width, height),
                    pinSize: g.pin, labelPad: g.labelPad, labelGap: g.labelGap
                )
                let box = CGRect(x: rect.x, y: rect.y, width: rect.width, height: rect.height)
                fill.setFill()
                UIBezierPath(roundedRect: box, cornerRadius: g.labelRadius).fill()
                let attributes: [NSAttributedString.Key: Any] = [.font: labelFont, .foregroundColor: on]
                let line = (label.text as NSString).size(withAttributes: attributes).height
                (label.text as NSString).draw(
                    at: CGPoint(x: box.minX + g.labelPad, y: box.midY - line / 2),
                    withAttributes: attributes
                )
            }
            let pin = CGRect(x: center.x - g.pin / 2, y: center.y - g.pin / 2, width: g.pin, height: g.pin)
            let disc = UIBezierPath(ovalIn: pin)
            fill.setFill()
            disc.fill()
            disc.lineWidth = Annotations.Geometry.pinRing
            UIColor.white.setStroke()
            disc.stroke()
            let number = "\(n)" as NSString
            let attributes: [NSAttributedString.Key: Any] = [.font: labelFont, .foregroundColor: on]
            let size = number.size(withAttributes: attributes)
            number.draw(at: CGPoint(x: center.x - size.width / 2, y: center.y - size.height / 2), withAttributes: attributes)
        }
    }

    /// Add to answer: the source at its flattened size with the marks on
    /// top, as PNG bytes (nil = it failed).
    static func flatten(_ image: UIImage, source: CGSize, marks: [AnnotationMark]) -> Data? {
        let (width, height) = Annotations.flattenSize(width: source.width, height: source.height)
        guard width > 0, height > 0 else { return nil }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = false
        let renderer = UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format)
        let data = renderer.pngData { _ in
            image.draw(in: CGRect(x: 0, y: 0, width: width, height: height))
            draw(marks, width: width, height: height)
        }
        return data.isEmpty ? nil : data
    }

    /// The picture decoded for annotating: its source pixel size (oriented)
    /// and a bitmap whose long side is at most the flattened one.
    static func decode(_ data: Data) -> (image: UIImage, size: CGSize)? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let rawWidth = properties[kCGImagePropertyPixelWidth] as? Int,
              let rawHeight = properties[kCGImagePropertyPixelHeight] as? Int,
              rawWidth > 0, rawHeight > 0
        else { return nil }
        let swapped = (5...8).contains(properties[kCGImagePropertyOrientation] as? Int ?? 1)
        let size = CGSize(width: swapped ? rawHeight : rawWidth, height: swapped ? rawWidth : rawHeight)
        let flat = Annotations.flattenSize(width: size.width, height: size.height)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: Int(max(flat.width, flat.height)),
        ]
        guard let cgImage = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        return (UIImage(cgImage: cgImage), size)
    }
}

// MARK: - The model

/// One annotate session: the marks and their history, the tool, the colour,
/// the note being edited, the stroke in flight.
@MainActor
@Observable
final class AnnotateModel {
    private(set) var marks: [AnnotationMark]
    private var undoStack: [[AnnotationMark]] = []
    private var redoStack: [[AnnotationMark]] = []
    var tool: AnnotateTool
    var color: String
    var editing: Int?
    var draft: AnnotationMark?
    /// The picture's flattened size (its drawing space).
    let size: CGSize
    let initial: [AnnotationMark]

    init(marks: [AnnotationMark], size: CGSize, tool: AnnotateTool = .pen, color: String? = nil, editing: Int? = nil) {
        self.marks = marks
        initial = marks
        let flat = Annotations.flattenSize(width: size.width, height: size.height)
        self.size = CGSize(width: flat.width, height: flat.height)
        self.tool = tool
        self.color = color ?? Annotations.swatches[0].name
        self.editing = editing
    }

    var canUndo: Bool { !undoStack.isEmpty }
    var canRedo: Bool { !redoStack.isEmpty }
    var finalMarks: [AnnotationMark] { Annotations.finalMarks(marks) }
    var changed: Bool { !marks.isEmpty && marks != initial }

    var notes: [(n: Int, color: String, text: String)] {
        marks.compactMap { mark in
            if case let .note(color, n, _, text) = mark { return (n, color, text) }
            return nil
        }
    }

    func commit(_ next: [AnnotationMark]) {
        undoStack.append(marks)
        redoStack = []
        marks = next
    }

    func undo() {
        guard let last = undoStack.popLast() else { return }
        redoStack.append(marks)
        marks = last
        if let editing, !notes.contains(where: { $0.n == editing }) { self.editing = nil }
    }

    func redo() {
        guard let next = redoStack.popLast() else { return }
        undoStack.append(marks)
        marks = next
    }

    /// A note's text edit: not an undo step.
    func setText(_ n: Int, _ text: String) {
        marks = marks.map { mark in
            if case let .note(color, number, at, _) = mark, number == n { return .note(color: color, n: n, at: at, text: text) }
            return mark
        }
    }

    func deleteNote(_ n: Int) {
        commit(Annotations.removeNote(marks, n: n))
        editing = nil
    }

    /// A press with the note tool at a normalised point: an existing pin
    /// edits its note, else a new pin is placed there.
    func press(_ point: AnnotationPoint, hitRadius: Double) {
        if let hit = Annotations.noteAt(marks, point: point, picture: (size.width, size.height), radius: hitRadius) {
            editing = hit
            return
        }
        let n = Annotations.nextNote(marks)
        commit(marks + [.note(color: color, n: n, at: AnnotationPoint(Annotations.quantize(point.x), Annotations.quantize(point.y)), text: "")])
        editing = n
    }

    // A stroke: begin → move… → end (or cancel when a second finger lands).
    private var raw: [AnnotationPoint] = []

    func begin(_ point: AnnotationPoint) {
        let at = AnnotationPoint(Annotations.quantize(point.x), Annotations.quantize(point.y))
        raw = [point]
        switch tool {
        case .pen: draft = .pen(color: color, points: [at])
        case .arrow: draft = .arrow(color: color, from: at, to: at)
        case .box: draft = .box(color: color, from: at, to: at)
        case .note: draft = nil
        }
    }

    func move(_ point: AnnotationPoint) {
        let at = AnnotationPoint(Annotations.quantize(point.x), Annotations.quantize(point.y))
        switch draft {
        case let .pen(color, _)?:
            raw.append(point)
            draft = .pen(color: color, points: raw.map { AnnotationPoint(Annotations.quantize($0.x), Annotations.quantize($0.y)) })
        case let .arrow(color, from, _)?: draft = .arrow(color: color, from: from, to: at)
        case let .box(color, from, _)?: draft = .box(color: color, from: from, to: at)
        default: break
        }
    }

    func end() {
        guard var mark = draft else { return }
        draft = nil
        if case let .pen(color, points) = mark { mark = .pen(color: color, points: Annotations.simplifyPoints(points)) }
        if !Annotations.isDegenerate(mark) { commit(marks + [mark]) }
    }

    func cancelStroke() {
        draft = nil
        raw = []
    }
}

// MARK: - The mode

/// THE annotate mode over one picture: the header (the picture's label,
/// Cancel, Add to answer), the canvas, the note row and THE toolbar.
struct AnnotateEditor: View {
    let image: UIImage
    /// The source picture's pixels.
    let source: CGSize
    let label: String
    @State var model: AnnotateModel
    let onCancel: () -> Void
    /// The flattened PNG and the marks as sent.
    let onDone: (Data, [AnnotationMark]) -> Void

    @State private var confirm = false
    @State private var busy = false
    @FocusState private var noteFocused: Bool

    private typealias T = Annotations.Layout.Toolbar
    private static var toolbarHeight: CGFloat { T.button + 2 * T.padding }

    var body: some View {
        VStack(spacing: 0) {
            header
            ZStack(alignment: .bottom) {
                AnnotateCanvas(
                    image: image, model: model, marks: model.marks, draft: model.draft, tool: model.tool,
                    bottomInset: Self.toolbarHeight + T.bottom
                )
                .ignoresSafeArea(.keyboard)
                VStack(spacing: 12) {
                    if let n = model.editing, let note = model.notes.first(where: { $0.n == n }) {
                        noteRow(n: n, color: note.color, text: note.text)
                    }
                    AnnotateToolbar(model: model)
                }
                .padding(.bottom, T.bottom)
            }
        }
        .background(Color.black.ignoresSafeArea())
        .glassAlert(
            isPresented: $confirm,
            title: Annotations.Copy.discardTitle,
            actions: [
                GlassAlertAction(Annotations.Copy.keep, role: .outline, isCancel: true) {},
                GlassAlertAction(Annotations.Copy.discard, role: .destructive) { onCancel() },
            ]
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("annotator")
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text(label)
                .font(.expSubheadline)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            DecisionGhostButton(Annotations.Copy.cancel) { cancel() }
                .accessibilityIdentifier(Annotations.TestIds.cancel)
            Button { done() } label: {
                Text(Annotations.Copy.addToAnswer)
                    .font(.expCaption.weight(.medium))
                    .foregroundStyle(DesignTokens.Palette.primaryForeground)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, GlassPillTokens.horizontalPaddingSm)
                    .frame(height: GlassPillTokens.heightSm)
                    .background(DesignTokens.Palette.primary, in: Capsule())
                    .contentShape(Capsule())
            }
            .buttonStyle(PressScaleButtonStyle(dims: true))
            .disabled(busy || model.finalMarks.isEmpty)
            .opacity(busy || model.finalMarks.isEmpty ? 0.5 : 1)
            .accessibilityIdentifier(Annotations.TestIds.done)
        }
        .padding(.horizontal, 16)
        .frame(height: 52)
    }

    /// THE note row: the pin, the input, Delete; the keyboard up.
    private func noteRow(n: Int, color: String, text: String) -> some View {
        HStack(spacing: 10) {
            AnnotationNotePin(n: n, color: color)
            TextField(
                Annotations.Copy.notePlaceholder,
                text: Binding(
                    get: { text },
                    set: { model.setText(n, String($0.prefix(Annotations.Limits.maxNoteChars))) }
                )
            )
            .font(.expBody)
            .foregroundStyle(DesignTokens.Palette.foreground)
            .focused($noteFocused)
            .submitLabel(.done)
            .onSubmit { noteFocused = false }
            .accessibilityIdentifier(Annotations.TestIds.note)
            Button(Annotations.Copy.deleteNote) { model.deleteNote(n) }
                .font(.expCaption)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
                .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(GlassTokens.opaqueCardFill, in: RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline))
        .padding(.horizontal, 12)
        .id(n)
        .onAppear { if text.isEmpty { noteFocused = true } }
    }

    private func cancel() {
        noteFocused = false
        if model.changed { confirm = true } else { onCancel() }
    }

    private func done() {
        let marks = model.finalMarks
        guard !marks.isEmpty else { return onCancel() }
        noteFocused = false
        busy = true
        let image = image
        let source = source
        Task {
            let png = await Task.detached(priority: .userInitiated) {
                AnnotationDrawing.flatten(image, source: source, marks: marks)
            }.value
            busy = false
            guard let png else {
                Toaster.shared.show(ToastItem(kind: .error, title: Annotations.Copy.flattenFailed))
                return
            }
            onDone(png, marks)
        }
    }
}

/// A note's pin in its swatch (the note row, a closed card's notes).
struct AnnotationNotePin: View {
    let n: Int
    let color: String
    var size: CGFloat = 20

    var body: some View {
        let swatch = Annotations.swatch(color)
        Text("\(n)")
            .font(.exp(size: 11, weight: .semibold))
            .foregroundStyle(Color(AnnotationDrawing.color(swatch.on)))
            .frame(width: size, height: size)
            .background(Circle().fill(Color(AnnotationDrawing.color(swatch.hex))))
            .overlay(Circle().strokeBorder(.white, lineWidth: 1.5))
            .accessibilityHidden(true)
    }
}

/// THE toolbar: the four tools, the four swatches, Undo and Redo.
struct AnnotateToolbar: View {
    let model: AnnotateModel

    private typealias T = Annotations.Layout.Toolbar
    /// A swatch's cell (narrower than a tool button so the bar fits a phone).
    private static let swatchCell: CGFloat = 26

    var body: some View {
        HStack(spacing: T.gap) {
            ForEach(AnnotateTool.allCases, id: \.self) { tool in
                button(icon: Self.icon(tool), label: Annotations.Copy.tool(tool), id: Annotations.TestIds.tool, active: model.tool == tool) {
                    model.tool = tool
                    if tool != .note { model.editing = nil }
                }
            }
            divider
            ForEach(Annotations.swatches, id: \.name) { swatch in
                Button { model.color = swatch.name } label: {
                    Circle()
                        .fill(Color(AnnotationDrawing.color(swatch.hex)))
                        .frame(width: T.swatch, height: T.swatch)
                        .padding(model.color == swatch.name ? T.swatchRing : 0)
                        .overlay {
                            if model.color == swatch.name {
                                Circle().strokeBorder(DesignTokens.Palette.foreground, lineWidth: T.swatchRing)
                            }
                        }
                        .frame(width: Self.swatchCell, height: T.button)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(swatch.name)
                .accessibilityAddTraits(model.color == swatch.name ? .isSelected : [])
                .accessibilityIdentifier(Annotations.TestIds.swatch)
            }
            divider
            button(icon: AppIcons.uiUndo, label: Annotations.Copy.undo, id: Annotations.TestIds.undo, active: false, enabled: model.canUndo) {
                model.undo()
            }
            button(icon: AppIcons.uiRedo, label: Annotations.Copy.redo, id: Annotations.TestIds.redo, active: false, enabled: model.canRedo) {
                model.redo()
            }
        }
        .padding(T.padding)
        .background(GlassTokens.opaqueCardFill, in: RoundedRectangle(cornerRadius: T.radius))
        .overlay(RoundedRectangle(cornerRadius: T.radius).strokeBorder(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Annotations.TestIds.toolbar)
    }

    static func icon(_ tool: AnnotateTool) -> String {
        switch tool {
        case .pen: AppIcons.annotatePen
        case .arrow: AppIcons.annotateArrow
        case .box: AppIcons.annotateBox
        case .note: AppIcons.annotateNote
        }
    }

    private var divider: some View {
        Rectangle()
            .fill(GlassTokens.strokeCard)
            .frame(width: 1, height: 20)
            .padding(.horizontal, 2)
    }

    private func button(
        icon: String, label: String, id: String, active: Bool, enabled: Bool = true, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            AppIcon(icon, size: 18, weight: .medium)
                .foregroundStyle(DesignTokens.Palette.foreground.opacity(enabled ? (active ? 1 : 0.8) : 0.4))
                .frame(width: T.button, height: T.button)
                .background(active ? DesignTokens.Palette.accent : .clear, in: RoundedRectangle(cornerRadius: 8))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(label)
        .accessibilityAddTraits(active ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

// MARK: - The canvas

/// The picture in a zoomable scroll view (two fingers pinch and pan), its
/// marks drawn over it; one finger draws with the tool, a press with the
/// note tool places or picks a pin.
private struct AnnotateCanvas: UIViewRepresentable {
    let image: UIImage
    let model: AnnotateModel
    /// Read here so a change repaints (the overlay draws the model's).
    let marks: [AnnotationMark]
    let draft: AnnotationMark?
    let tool: AnnotateTool
    let bottomInset: CGFloat

    func makeUIView(context: Context) -> AnnotateScrollView {
        let view = AnnotateScrollView(image: image, model: model)
        view.bottomInset = bottomInset
        return view
    }

    func updateUIView(_ view: AnnotateScrollView, context: Context) {
        view.bottomInset = bottomInset
        view.overlay.setNeedsDisplay()
    }
}

private final class AnnotateOverlayView: UIView {
    weak var model: AnnotateModel?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        backgroundColor = .clear
        isUserInteractionEnabled = false
        contentMode = .redraw
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ rect: CGRect) {
        guard let model, bounds.width > 0, let context = UIGraphicsGetCurrentContext() else { return }
        let size = model.size
        let marks = model.marks + (model.draft.map { [$0] } ?? [])
        context.saveGState()
        context.scaleBy(x: bounds.width / size.width, y: bounds.height / size.height)
        AnnotationDrawing.draw(marks, width: size.width, height: size.height)
        context.restoreGState()
    }
}

private final class AnnotateScrollView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    let content = UIView()
    let imageView: UIImageView
    let overlay = AnnotateOverlayView()
    private let model: AnnotateModel
    private let aspect: CGSize
    var bottomInset: CGFloat = 0 {
        didSet { if oldValue != bottomInset { setNeedsLayout() } }
    }
    private var laidOut: CGSize = .zero

    init(image: UIImage, model: AnnotateModel) {
        imageView = UIImageView(image: image)
        self.model = model
        aspect = model.size
        super.init(frame: .zero)
        delegate = self
        minimumZoomScale = 1
        maximumZoomScale = 4
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        contentInsetAdjustmentBehavior = .never
        bouncesZoom = true
        // Two fingers pan; one finger is the pen's.
        panGestureRecognizer.minimumNumberOfTouches = 2
        imageView.contentMode = .scaleToFill
        imageView.layer.cornerRadius = 6
        imageView.clipsToBounds = true
        overlay.model = model
        content.addSubview(imageView)
        content.addSubview(overlay)
        addSubview(content)
        let draw = UIPanGestureRecognizer(target: self, action: #selector(drawing(_:)))
        draw.maximumNumberOfTouches = 1
        draw.delegate = self
        content.addGestureRecognizer(draw)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
        tap.delegate = self
        content.addGestureRecognizer(tap)
        pinchGestureRecognizer?.addTarget(self, action: #selector(pinched(_:)))
        drawRecognizer = draw
    }

    private weak var drawRecognizer: UIPanGestureRecognizer?

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// The picture at fit (never upscaled past the screen), centred.
    override func layoutSubviews() {
        super.layoutSubviews()
        let area = CGSize(width: bounds.width - 24, height: bounds.height - bottomInset - 16)
        guard area.width > 0, area.height > 0, aspect.width > 0 else { return }
        if laidOut != area, zoomScale == 1 {
            laidOut = area
            let scale = min(area.width / aspect.width, area.height / aspect.height)
            let fit = CGSize(width: (aspect.width * scale).rounded(), height: (aspect.height * scale).rounded())
            content.frame = CGRect(origin: .zero, size: fit)
            imageView.frame = content.bounds
            overlay.frame = content.bounds
            contentSize = fit
            overlay.setNeedsDisplay()
        }
        centre()
    }

    private func centre() {
        let visible = CGSize(width: bounds.width, height: bounds.height - bottomInset)
        let x = max(0, (visible.width - contentSize.width) / 2)
        let y = max(0, (visible.height - contentSize.height) / 2)
        contentInset = UIEdgeInsets(top: y, left: x, bottom: y + bottomInset, right: x)
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { content }

    func scrollViewDidZoom(_ scrollView: UIScrollView) { centre() }

    func scrollViewDidEndZooming(_ scrollView: UIScrollView, with view: UIView?, atScale scale: CGFloat) {
        // Sharp marks at any zoom.
        overlay.contentScaleFactor = (window?.screen.scale ?? 3) * scale
        overlay.setNeedsDisplay()
    }

    private func point(_ recognizer: UIGestureRecognizer) -> AnnotationPoint? {
        let location = recognizer.location(in: content)
        guard content.bounds.width > 0, content.bounds.height > 0 else { return nil }
        return AnnotationPoint(location.x / content.bounds.width, location.y / content.bounds.height)
    }

    private func inside(_ p: AnnotationPoint) -> Bool { (0...1).contains(p.x) && (0...1).contains(p.y) }

    @objc private func drawing(_ recognizer: UIPanGestureRecognizer) {
        guard model.tool != .note, let p = point(recognizer) else { return }
        switch recognizer.state {
        case .began:
            if inside(p) { model.begin(p) }
        case .changed:
            model.move(p)
        case .ended:
            model.end()
        default:
            model.cancelStroke()
        }
        overlay.setNeedsDisplay()
    }

    @objc private func tapped(_ recognizer: UITapGestureRecognizer) {
        guard model.tool == .note, let p = point(recognizer), inside(p) else { return }
        // The pin's radius in picture pixels, at least a finger's 22 pt.
        let g = Annotations.geometry(width: model.size.width, height: model.size.height)
        let finger = 22 * model.size.width / max(1, content.frame.width)
        model.press(p, hitRadius: max(g.pin / 2 + 4, finger))
        overlay.setNeedsDisplay()
    }

    /// A second finger landing drops the stroke in flight.
    @objc private func pinched(_ recognizer: UIPinchGestureRecognizer) {
        guard recognizer.state == .began else { return }
        model.cancelStroke()
        if let drawRecognizer {
            drawRecognizer.isEnabled = false
            drawRecognizer.isEnabled = true
        }
        overlay.setNeedsDisplay()
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        other === pinchGestureRecognizer
    }
}

// MARK: - The host

/// Annotate mode over a viewer item: loads the picture at its flattened
/// size, then THE editor.
struct AnnotatePictureHost: View {
    let item: PictureViewerItem
    let marks: [AnnotationMark]
    var tool: AnnotateTool = .pen
    var color: String?
    var editing: Int?
    let onCancel: () -> Void
    /// The PNG, the marks as sent, the source's pixel size.
    let onDone: (Data, [AnnotationMark], CGSize) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var picture: (image: UIImage, size: CGSize)?
    @State private var failed = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let picture {
                AnnotateEditor(
                    image: picture.image,
                    source: picture.size,
                    label: item.label,
                    model: AnnotateModel(marks: marks, size: picture.size, tool: tool, color: color, editing: editing),
                    onCancel: onCancel,
                    onDone: { onDone($0, $1, picture.size) }
                )
            } else if failed {
                VStack(spacing: 12) {
                    Text("Image unavailable")
                        .font(.expCallout)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    DecisionGhostButton(Annotations.Copy.cancel, action: onCancel)
                }
            } else {
                InlineSpinner(size: InlineSpinner.regular, color: .white)
            }
        }
        .preferredColorScheme(.dark)
        .darkStatusBarGround()
        .environment(\.colorScheme, .dark)
        .task(id: item.id) { await load() }
    }

    private func load() async {
        var data = item.data
        if data == nil, let tile = SpecimenPicture.image(item.src) { data = tile.pngData() }
        if data == nil {
            let loader = AttachmentImageLoader(
                baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                accountId: accountId,
                httpClient: deps.httpClient,
                pendingImages: [:]
            )
            data = try? await loader.data(item.src)
        }
        guard let data,
              let decoded = await Task.detached(priority: .userInitiated, operation: { AnnotationDrawing.decode(data) }).value
        else {
            failed = true
            return
        }
        picture = decoded
    }
}
