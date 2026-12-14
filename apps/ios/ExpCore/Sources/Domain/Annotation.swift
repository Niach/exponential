import Foundation

/// #EXP-2740 (`packages/domain-contract/fixtures/annotation.json`, TS
/// reference `src/annotation.ts`): annotate a picture of an answerable card
/// ×4. ONE model (normalised marks on a source picture) and ONE transport
/// (a flattened PNG in the answer's attachments + `annotations`).
/// `AnnotationTests` replays every `*Cases` but `issueCases` (the server's)
/// and pins the constants below to the fixture. (The widget's screenshot
/// annotator, `AnnotationGeometry`, is another feature.)
public enum Annotations {
    // MARK: - Fixture constants

    public enum Copy {
        public static let annotate = "Annotate"
        public static let addToAnswer = "Add to answer"
        public static let cancel = "Cancel"
        public static let notes = "Notes"
        public static let notePlaceholder = "Note"
        public static let deleteNote = "Delete"
        public static let undo = "Undo"
        public static let redo = "Redo"
        public static let discardTitle = "Discard your drawing?"
        public static let discard = "Discard"
        public static let keep = "Keep drawing"
        public static let flattenFailed = "Couldn't add the drawing"

        public static func tool(_ tool: AnnotateTool) -> String {
            switch tool {
            case .pen: "Pen"
            case .arrow: "Arrow"
            case .box: "Box"
            case .note: "Note"
            }
        }
    }

    /// Icon concepts (`icons`).
    public enum Icons {
        public static let annotate = "annotate"
        public static let pen = "annotate-pen"
        public static let arrow = "annotate-arrow"
        public static let box = "annotate-box"
        public static let note = "annotate-note"
        public static let undo = "ui-undo"
        public static let redo = "ui-redo"
    }

    public enum TestIds {
        public static let annotate = "annotate-open"
        public static let toolbar = "annotate-toolbar"
        public static let tool = "annotate-tool"
        public static let swatch = "annotate-swatch"
        public static let undo = "annotate-undo"
        public static let redo = "annotate-redo"
        public static let done = "annotate-done"
        public static let cancel = "annotate-cancel"
        public static let notes = "annotate-notes"
        public static let note = "annotate-note"
        public static let badge = "annotate-badge"
        public static let closed = "annotate-closed"
    }

    public enum Limits {
        public static let maxAnnotations = 4
        public static let maxMarks = 64
        public static let maxPoints = 256
        public static let maxNoteChars = 500
        public static let maxLongSide = 2048.0
        public static let maxLabelFraction = 0.4
        public static let simplifyTolerance = 0.002
        public static let minExtent = 0.01
        public static let decimals = 4
    }

    /// `geometry`: the flattened drawing's proportions.
    public enum Geometry {
        public static let strokeFraction = 0.006
        public static let minStroke = 2.0
        public static let headFraction = 0.03
        public static let headStrokes = 4.0
        public static let headAngle = 28.0
        public static let pinFraction = 0.04
        public static let minPin = 20.0
        public static let pinRing = 2.0
        public static let fontScale = 0.5
        public static let labelPadFraction = 0.25
        public static let labelGapFraction = 0.25
        public static let labelRadiusFraction = 0.2
    }

    public enum Layout {
        public enum Toolbar {
            public static let button = 32.0
            public static let gap = 4.0
            public static let padding = 6.0
            public static let radius = 12.0
            public static let swatch = 18.0
            public static let swatchRing = 2.0
            public static let bottom = 24.0
        }

        public static let notesWidth = 290.0
        public static let notesMinWidth = 900.0
        public static let badge = 20.0
        public static let closedThumb = 120.0
    }

    public struct Swatch: Equatable, Sendable {
        public let name: String
        public let hex: String
        /// The text colour on it (a pin's number, a label).
        public let on: String
    }

    public static let swatches = [
        Swatch(name: "red", hex: "#ef4444", on: "#ffffff"),
        Swatch(name: "yellow", hex: "#facc15", on: "#111111"),
        Swatch(name: "blue", hex: "#3b82f6", on: "#ffffff"),
        Swatch(name: "white", hex: "#fafafa", on: "#111111"),
    ]

    public static func swatch(_ color: String) -> Swatch {
        swatches.first { $0.name == color } ?? swatches[0]
    }

    /// `answerText`: the agent's `Annotations:` paragraph.
    public enum AnswerText {
        public static let header = "Annotations:"
        public static let pictureLabeled = "- Image #{n} = picture \"{label}\" ({count}):"
        public static let pictureUnlabeled = "- Image #{n} = picture /api/attachments/{source} ({count}):"
        public static let markOne = "1 mark"
        public static let markMany = "{n} marks"
        public static let markLine = "  - {mark}"
        public static let note = "note {n} at {x}%, {y}%: {text}"
        public static let pen = "{color} pen around {x0}–{x1}% × {y0}–{y1}%"
        public static let box = "{color} box {x0}–{x1}% × {y0}–{y1}%"
        public static let arrow = "{color} arrow from {x0}%, {y0}% to {x1}%, {y1}%"
    }

    // MARK: - Numbers

    /// Round half up (every client agrees on non-negative values).
    static func roundHalfUp(_ value: Double) -> Double { (value + 0.5).rounded(.down) }

    public static func pct(_ value: Double) -> Int { Int(roundHalfUp(value * 100)) }

    /// A coordinate clamped to the picture, `limits.decimals` places.
    public static func quantize(_ value: Double) -> Double {
        let scale = pow(10, Double(Limits.decimals))
        return roundHalfUp(min(1, max(0, value)) * scale) / scale
    }

    // MARK: - Points

    private static func segmentDistance(_ p: AnnotationPoint, _ a: AnnotationPoint, _ b: AnnotationPoint) -> Double {
        let dx = b.x - a.x
        let dy = b.y - a.y
        let length = (dx * dx + dy * dy).squareRoot()
        if length == 0 { return ((p.x - a.x) * (p.x - a.x) + (p.y - a.y) * (p.y - a.y)).squareRoot() }
        return abs(dx * (a.y - p.y) - (a.x - p.x) * dy) / length
    }

    /// Ramer–Douglas–Peucker, then at most `max` points evenly sampled.
    public static func simplifyPoints(
        _ points: [AnnotationPoint],
        tolerance: Double = Limits.simplifyTolerance,
        max: Int = Limits.maxPoints
    ) -> [AnnotationPoint] {
        if points.count < 3 { return points }
        var keep = Array(repeating: false, count: points.count)
        keep[0] = true
        keep[points.count - 1] = true
        var stack = [(0, points.count - 1)]
        while let (start, end) = stack.popLast() {
            var farthest = -1
            var distance = 0.0
            if start + 1 < end {
                for i in (start + 1)..<end {
                    let d = segmentDistance(points[i], points[start], points[end])
                    if d > distance {
                        distance = d
                        farthest = i
                    }
                }
            }
            if farthest >= 0, distance > tolerance {
                keep[farthest] = true
                stack.append((start, farthest))
                stack.append((farthest, end))
            }
        }
        let kept = points.indices.filter { keep[$0] }.map { points[$0] }
        if kept.count <= max { return kept }
        let n = kept.count
        return (0..<max).map { i in kept[(i * (n - 1)) / (max - 1)] }
    }

    /// [x0, y0, x1, y1] of a mark's points.
    public static func markBounds(_ mark: AnnotationMark) -> (x0: Double, y0: Double, x1: Double, y1: Double) {
        let points = mark.points
        let xs = points.map(\.x)
        let ys = points.map(\.y)
        return (xs.min() ?? 0, ys.min() ?? 0, xs.max() ?? 0, ys.max() ?? 0)
    }

    public static func isDegenerate(_ mark: AnnotationMark) -> Bool {
        if case .note = mark { return false }
        if case let .pen(_, points) = mark, points.count < 2 { return true }
        let b = markBounds(mark)
        return Swift.max(b.x1 - b.x0, b.y1 - b.y0) < Limits.minExtent
    }

    // MARK: - Geometry

    /// Stroke, arrow head, pin and label sizes in pixels of the FLATTENED size.
    public static func geometry(width: Double, height: Double) -> AnnotationMetrics {
        let g = Geometry.self
        let short = min(width, height)
        let stroke = max(g.minStroke, roundHalfUp(short * g.strokeFraction))
        let pin = max(g.minPin, roundHalfUp(short * g.pinFraction))
        return AnnotationMetrics(
            stroke: stroke,
            head: roundHalfUp(max(stroke * g.headStrokes, short * g.headFraction)),
            pin: pin,
            font: roundHalfUp(pin * g.fontScale),
            labelPad: roundHalfUp(pin * g.labelPadFraction),
            labelGap: roundHalfUp(pin * g.labelGapFraction),
            labelRadius: roundHalfUp(pin * g.labelRadiusFraction)
        )
    }

    /// The PNG's size: the source scaled so its long side ≤ `maxLongSide`.
    public static func flattenSize(width: Double, height: Double) -> (width: Double, height: Double) {
        let scale = min(1, Limits.maxLongSide / max(width, height))
        return (roundHalfUp(width * scale), roundHalfUp(height * scale))
    }

    /// The arrow head's two line ends (pixels), the `+headAngle` one first.
    public static func arrowHead(from: AnnotationPoint, to: AnnotationPoint, head: Double) -> (AnnotationPoint, AnnotationPoint) {
        let theta = atan2(to.y - from.y, to.x - from.x)
        let a = Geometry.headAngle * .pi / 180
        func end(_ angle: Double) -> AnnotationPoint {
            AnnotationPoint(to.x - head * cos(angle), to.y - head * sin(angle))
        }
        return (end(theta + a), end(theta - a))
    }

    /// Where a note's burned-in label goes (pixels): right of its pin, else
    /// left, else right clamped inside; vertically centred, clamped inside.
    public static func labelRect(
        pin: AnnotationPoint,
        text: (width: Double, height: Double),
        picture: (width: Double, height: Double),
        pinSize: Double, labelPad: Double, labelGap: Double
    ) -> AnnotationRect {
        let width = text.width + 2 * labelPad
        let height = max(text.height + 2 * labelPad, pinSize)
        let right = pin.x + pinSize / 2 + labelGap
        let left = pin.x - pinSize / 2 - labelGap - width
        let x = right + width <= picture.width
            ? right
            : left >= 0 ? left : min(max(right, 0), max(0, picture.width - width))
        let y = min(max(pin.y - height / 2, 0), max(0, picture.height - height))
        return AnnotationRect(x: x, y: y, width: width, height: height)
    }

    // MARK: - Notes

    public static func nextNote(_ marks: [AnnotationMark]) -> Int {
        marks.reduce(0) { highest, mark in
            if case let .note(_, n, _, _) = mark { return max(highest, n) }
            return highest
        } + 1
    }

    /// Note `n` removed; the later notes renumber down by one.
    public static func removeNote(_ marks: [AnnotationMark], n: Int) -> [AnnotationMark] {
        marks.compactMap { mark in
            guard case let .note(color, number, at, text) = mark else { return mark }
            if number == n { return nil }
            return number > n ? .note(color: color, n: number - 1, at: at, text: text) : mark
        }
    }

    /// The note whose pin a press at `point` hits (radius in picture pixels).
    public static func noteAt(
        _ marks: [AnnotationMark], point: AnnotationPoint, picture: (width: Double, height: Double), radius: Double
    ) -> Int? {
        var best: (n: Int, d: Double)?
        for mark in marks {
            guard case let .note(_, n, at, _) = mark else { continue }
            let d = hypot((at.x - point.x) * picture.width, (at.y - point.y) * picture.height)
            if d > radius { continue }
            if best == nil || d < best!.d || (d == best!.d && n > best!.n) { best = (n, d) }
        }
        return best?.n
    }

    /// The marks as sent: degenerate marks and blank notes dropped, note
    /// texts trimmed, notes renumbered 1… in order.
    public static func finalMarks(_ marks: [AnnotationMark]) -> [AnnotationMark] {
        var n = 0
        var out: [AnnotationMark] = []
        for mark in marks where !isDegenerate(mark) {
            if case let .note(color, _, at, text) = mark {
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { continue }
                n += 1
                out.append(.note(color: color, n: n, at: at, text: trimmed))
            } else {
                out.append(mark)
            }
        }
        return out
    }

    // MARK: - The agent's text

    /// A note's text on one line (every whitespace run = one space).
    public static func flatText(_ text: String) -> String {
        text.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }

    /// One mark as the agent reads it.
    public static func markText(_ mark: AnnotationMark) -> String {
        let t = AnswerText.self
        func fill(_ template: String, _ values: [(String, String)]) -> String {
            values.reduce(template) { $0.replacingOccurrences(of: "{\($1.0)}", with: $1.1) }
        }
        switch mark {
        case let .note(_, n, at, text):
            // `{text}` last: a note's own braces stay as typed.
            return fill(t.note, [("n", "\(n)"), ("x", "\(pct(at.x))"), ("y", "\(pct(at.y))")])
                .replacingOccurrences(of: "{text}", with: flatText(text))
        case let .arrow(color, from, to):
            return fill(t.arrow, [
                ("color", color), ("x0", "\(pct(from.x))"), ("y0", "\(pct(from.y))"),
                ("x1", "\(pct(to.x))"), ("y1", "\(pct(to.y))"),
            ])
        case .pen, .box:
            let b = markBounds(mark)
            let template = mark.kind == .pen ? t.pen : t.box
            return fill(template, [
                ("color", mark.color), ("x0", "\(pct(b.x0))"), ("x1", "\(pct(b.x1))"),
                ("y0", "\(pct(b.y0))"), ("y1", "\(pct(b.y1))"),
            ])
        }
    }

    /// The answer text's `Annotations:` paragraph ("" = none). `Image #n` =
    /// the PNG's 1-based place among the answer's images.
    public static func paragraph(_ annotations: [Annotation], attachments: [PlanCard.AnswerAttachment]) -> String {
        let t = AnswerText.self
        let images = attachments.filter(\.image).map(\.id)
        var blocks: [String] = []
        for annotation in annotations {
            guard let index = images.firstIndex(of: annotation.attachmentId), !annotation.marks.isEmpty else { continue }
            let count = annotation.marks.count == 1
                ? t.markOne
                : t.markMany.replacingOccurrences(of: "{n}", with: "\(annotation.marks.count)")
            let head = ((annotation.source.label ?? "").isEmpty ? t.pictureUnlabeled : t.pictureLabeled)
                .replacingOccurrences(of: "{n}", with: "\(index + 1)")
                .replacingOccurrences(of: "{source}", with: annotation.source.attachmentId)
                .replacingOccurrences(of: "{count}", with: count)
                .replacingOccurrences(of: "{label}", with: annotation.source.label ?? "")
            let lines = annotation.marks.map { t.markLine.replacingOccurrences(of: "{mark}", with: markText($0)) }
            blocks.append(([head] + lines).joined(separator: "\n"))
        }
        return blocks.isEmpty ? "" : ([t.header] + blocks).joined(separator: "\n")
    }

    // MARK: - Reading

    private static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        let double = number.doubleValue
        return double.isFinite ? double : nil
    }

    private static func point(_ value: Any?) -> AnnotationPoint? {
        guard let list = value as? [Any], list.count == 2, let x = number(list[0]), let y = number(list[1]) else { return nil }
        return AnnotationPoint(x, y)
    }

    static func readMark(_ raw: Any?) -> AnnotationMark? {
        guard let object = raw as? [String: Any], let color = object["color"] as? String else { return nil }
        switch object["kind"] as? String {
        case "pen":
            let points = (object["points"] as? [Any] ?? []).compactMap(point)
            return points.isEmpty ? nil : .pen(color: color, points: points)
        case "arrow", "box":
            guard let from = point(object["from"]), let to = point(object["to"]) else { return nil }
            return object["kind"] as? String == "arrow" ? .arrow(color: color, from: from, to: to) : .box(color: color, from: from, to: to)
        case "note":
            guard let at = point(object["at"]), let n = number(object["n"]), let text = object["text"] as? String else { return nil }
            return .note(color: color, n: Int(n), at: at, text: text)
        default:
            return nil
        }
    }

    /// A stored card's `answerAnnotations`, read tolerantly.
    public static func read(_ value: Any?) -> [Annotation] {
        guard let list = value as? [Any] else { return [] }
        return list.compactMap { raw in
            guard let object = raw as? [String: Any],
                  let attachmentId = object["attachmentId"] as? String,
                  let source = object["source"] as? [String: Any],
                  let sourceId = source["attachmentId"] as? String,
                  let width = number(object["width"]), let height = number(object["height"])
            else { return nil }
            return Annotation(
                attachmentId: attachmentId,
                source: AnnotationSource(attachmentId: sourceId, label: source["label"] as? String),
                width: width,
                height: height,
                marks: (object["marks"] as? [Any] ?? []).compactMap(readMark)
            )
        }
    }
}

public enum AnnotateTool: String, CaseIterable, Sendable {
    case pen, arrow, box, note
}

/// A normalised point (0…1 of the source picture), `[x, y]` on the wire.
public struct AnnotationPoint: Equatable, Hashable, Sendable {
    public var x: Double
    public var y: Double

    public init(_ x: Double, _ y: Double) {
        self.x = x
        self.y = y
    }

    var json: [Double] { [x, y] }
}

public enum AnnotationMark: Equatable, Hashable, Sendable {
    case pen(color: String, points: [AnnotationPoint])
    case arrow(color: String, from: AnnotationPoint, to: AnnotationPoint)
    case box(color: String, from: AnnotationPoint, to: AnnotationPoint)
    case note(color: String, n: Int, at: AnnotationPoint, text: String)

    public var kind: AnnotateTool {
        switch self {
        case .pen: .pen
        case .arrow: .arrow
        case .box: .box
        case .note: .note
        }
    }

    public var color: String {
        switch self {
        case let .pen(color, _), let .arrow(color, _, _), let .box(color, _, _), let .note(color, _, _, _): color
        }
    }

    /// Every point the mark is drawn through.
    public var points: [AnnotationPoint] {
        switch self {
        case let .pen(_, points): points
        case let .arrow(_, from, to), let .box(_, from, to): [from, to]
        case let .note(_, _, at, _): [at]
        }
    }

    /// The wire / card JSON object.
    public var jsonObject: [String: Any] {
        switch self {
        case let .pen(color, points): ["kind": "pen", "color": color, "points": points.map(\.json)]
        case let .arrow(color, from, to): ["kind": "arrow", "color": color, "from": from.json, "to": to.json]
        case let .box(color, from, to): ["kind": "box", "color": color, "from": from.json, "to": to.json]
        case let .note(color, n, at, text): ["kind": "note", "color": color, "n": n, "at": at.json, "text": text]
        }
    }
}

public struct AnnotationSource: Equatable, Hashable, Sendable {
    public let attachmentId: String
    /// The card's `pictures` label of that attachment (nil = none).
    public let label: String?

    public init(attachmentId: String, label: String?) {
        self.attachmentId = attachmentId
        self.label = label
    }
}

/// One annotated picture as sent and stored (`answerAnnotations`).
public struct Annotation: Equatable, Hashable, Sendable {
    /// The flattened PNG: one of the answer's `attachmentIds`.
    public let attachmentId: String
    public let source: AnnotationSource
    /// The source picture's pixels.
    public let width: Double
    public let height: Double
    public let marks: [AnnotationMark]

    public init(attachmentId: String, source: AnnotationSource, width: Double, height: Double, marks: [AnnotationMark]) {
        self.attachmentId = attachmentId
        self.source = source
        self.width = width
        self.height = height
        self.marks = marks
    }

    public var jsonObject: [String: Any] {
        [
            "attachmentId": attachmentId,
            "source": ["attachmentId": source.attachmentId, "label": source.label ?? NSNull()] as [String: Any],
            "width": width,
            "height": height,
            "marks": marks.map(\.jsonObject),
        ]
    }
}

/// `geometry(w, h)`'s sizes (pixels of the flattened picture).
public struct AnnotationMetrics: Equatable, Sendable {
    public let stroke: Double
    public let head: Double
    public let pin: Double
    public let font: Double
    public let labelPad: Double
    public let labelGap: Double
    public let labelRadius: Double
}

public struct AnnotationRect: Equatable, Sendable {
    public let x: Double
    public let y: Double
    public let width: Double
    public let height: Double
}
