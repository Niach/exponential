#if !SHARE_EXTENSION
import ExpCore
#endif
import SwiftUI

/// (4) THE MARK (#EXP-3002, EXP-1259 D8.4): the logo's two blades sweep in
/// turn over a faint copy of the whole, from the logo's own edges
/// (`LogoMark.blades`, which `ExpLogoMark` draws too) on the shared timeline
/// (`FeedbackStates.Mark.bladeSpan`, replayed against `feedback-states.json`
/// `mark.cases`). A 1.2 s linear loop entered at its rest
/// (`phase(sinceStart:)`): the first frame is the static logo, so a timeline
/// that never advances still shows the logo, never the loop's faint phase 0.
/// Reduce Motion, `animated: false`, a paused or slowed timeline and the
/// UI-test capture seam (`-uiTesting`, so a shot never freezes a random
/// frame) = the static logo.
///
/// Used for `starting` (the composer after Start, a run's status row before
/// its first turn) and `blocking` (`BlockingOverlay`).
public struct FeedbackMark: View {
    let size: CGFloat
    var color: Color
    var animated: Bool
    /// A frozen frame of the loop (0...1), for the styleguide's four-phase
    /// row (web `FeedbackMark phase`); nil = live.
    var phase: Double?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The mark's first frame: the loop is timed from here, not the clock.
    @State private var start = Date()

    /// Screenshot runs draw the static logo: an animating mark would freeze a
    /// different frame in every capture.
    static let capturing = ProcessInfo.processInfo.arguments.contains("-uiTesting")

    public init(
        size: CGFloat = CGFloat(FeedbackStates.Mark.inlineSize),
        color: Color = .white,
        animated: Bool = true,
        phase: Double? = nil
    ) {
        self.size = size
        self.color = color
        self.animated = animated
        self.phase = phase
    }

    public var body: some View {
        Group {
            if let phase {
                MarkCanvas(color: color, spans: FeedbackStates.Mark.spans(phase: phase))
            } else if animated && !reduceMotion && !Self.capturing {
                TimelineView(.animation) { context in
                    MarkCanvas(color: color, spans: Self.spans(context, since: start))
                }
            } else {
                MarkCanvas(color: color, spans: FeedbackStates.Mark.staticSpans)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
        .accessibilityIdentifier(FeedbackStates.TestId.mark)
    }

    /// The live frame's spans; a paused or slowed timeline (low power, the
    /// Always-On display) shows the static logo instead of a stale frame.
    static func spans(_ context: TimelineViewDefaultContext, since start: Date) -> [ClosedRange<Double>?] {
        guard context.cadence == .live else { return FeedbackStates.Mark.staticSpans }
        return FeedbackStates.Mark.spans(
            phase: FeedbackStates.Mark.phase(sinceStart: context.date.timeIntervalSince(start))
        )
    }
}

/// The logo with the given part of each blade filled, the rest faint.
public struct MarkCanvas: View {
    let color: Color
    /// Per blade, its visible part; nil = not drawn.
    let spans: [ClosedRange<Double>?]

    public init(color: Color, spans: [ClosedRange<Double>?] = FeedbackStates.Mark.staticSpans) {
        self.color = color
        self.spans = spans
    }

    private static let grid: CGFloat = 100
    private static let blades: [Path] = LogoMark.blades.map { blade in
        let point = { (p: (x: Double, y: Double)) in CGPoint(x: p.x, y: p.y) }
        var path = Path()
        path.move(to: point(blade.inner[0]))
        path.addCurve(to: point(blade.inner[3]), control1: point(blade.inner[1]), control2: point(blade.inner[2]))
        path.addLine(to: point(blade.outer[3]))
        path.addCurve(to: point(blade.outer[0]), control1: point(blade.outer[2]), control2: point(blade.outer[1]))
        path.closeSubpath()
        return path
    }

    public var body: some View {
        Canvas { context, canvasSize in
            let scale = min(canvasSize.width, canvasSize.height) / Self.grid
            let transform = CGAffineTransform(scaleX: scale, y: scale)
            for (index, blade) in Self.blades.enumerated() {
                let span = spans[index]
                if span == 0...1 {
                    context.fill(blade.applying(transform), with: .color(color))
                    continue
                }
                context.fill(blade.applying(transform), with: .color(color.opacity(FeedbackStates.Mark.trackOpacity)))
                guard let span, span.upperBound > span.lowerBound else { continue }
                var path = Path()
                path.addLines(FeedbackStates.Mark.outline(index, span: span).map { CGPoint(x: $0.x, y: $0.y) })
                path.closeSubpath()
                context.fill(path.applying(transform), with: .color(color))
            }
        }
    }
}

// MARK: - Blocking

/// (5) BLOCKING — the window ground at `backdropOpacity` over everything, the
/// mark at 40 and ONE muted line. ONLY switching team, switching account and
/// signing out; never for a single list or button. Hosted once at the app
/// root (`blockingOverlayHost`), driven by `BlockingFeedback`.
public struct BlockingOverlay: View {
    let line: String
    /// False = the mark still (the static logo): the styleguide specimen
    /// (web `BlockingSurface still`).
    var animated: Bool

    public init(_ line: String, animated: Bool = true) {
        self.line = line
        self.animated = animated
    }

    public var body: some View {
        ZStack {
            GlassTokens.backgroundBottom
                .opacity(FeedbackStates.Blocking.backdropOpacity)
                .ignoresSafeArea()
            VStack(spacing: CGFloat(FeedbackStates.Blocking.gap)) {
                FeedbackMark(size: CGFloat(FeedbackStates.Blocking.markSize), animated: animated)
                Text(line)
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
            }
        }
        // It blocks: nothing under it takes a tap while it is up.
        .contentShape(Rectangle())
        .onTapGesture {}
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(FeedbackStates.TestId.blocking)
    }
}

/// The app's ONE blocking state. `run(_:work:)` raises the overlay at once,
/// awaits the work and keeps it up for at least `minimumVisible` (a local
/// team switch is instant: without the floor the overlay would strobe).
@MainActor @Observable
public final class BlockingFeedback {
    public static let shared = BlockingFeedback()

    /// The line on screen, nil = no overlay.
    public private(set) var line: String?
    /// The floor that keeps a fast switch from flashing the overlay.
    public static let minimumVisible: Duration = .milliseconds(450)

    public init() {}

    public func run(_ line: String, work: @MainActor () async -> Void) async {
        self.line = line
        let clock = ContinuousClock()
        let started = clock.now
        await work()
        let elapsed = clock.now - started
        if elapsed < Self.minimumVisible {
            try? await Task.sleep(for: Self.minimumVisible - elapsed)
        }
        if self.line == line { self.line = nil }
    }

    /// Fire-and-forget form for a synchronous switch.
    public func show(_ line: String, during work: @escaping @MainActor () -> Void) {
        Task { await run(line) { work() } }
    }
}

private struct BlockingOverlayHost: ViewModifier {
    let feedback: BlockingFeedback
    @Environment(\.motion) private var motion

    func body(content: Content) -> some View {
        content.overlay {
            if let line = feedback.line {
                BlockingOverlay(line)
                    .transition(.opacity)
            }
        }
        .animation(motion.fast, value: feedback.line)
    }
}

public extension View {
    /// Mounts the blocking overlay over this whole view (the app root).
    func blockingOverlayHost(_ feedback: BlockingFeedback = .shared) -> some View {
        modifier(BlockingOverlayHost(feedback: feedback))
    }
}
