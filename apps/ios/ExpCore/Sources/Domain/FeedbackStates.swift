import Foundation

/// EXP-1275 / EXP-1271 / FEED-79 (EXP-1259 D8-D11): THE feedback-states
/// system — inline, pending, placeholder, the mark, blocking, errors — as the
/// pure constants and the mark's timeline every iOS view paints from. Locked
/// against `packages/domain-contract/fixtures/feedback-states.json` by
/// `FeedbackStatesTests`; the mark timeline is a port of the TS reference
/// `packages/domain-contract/src/feedback-mark.ts` (desktop
/// `ui::feedback::mark`, Android `components/FeedbackMark.kt`, web `@exp/ui`
/// `<FeedbackMark>`).
public enum FeedbackStates {
    public enum TestId {
        public static let spinner = "feedback-spinner"
        public static let pending = "feedback-pending"
        public static let skeleton = "feedback-skeleton"
        public static let mark = "feedback-mark"
        public static let blocking = "feedback-blocking"
        public static let starting = "composer-starting"
    }

    /// (1) INLINE: a 10pt spinner + a progressive word in a band or caption.
    public enum Inline {
        public static let spinner: Double = 10
        public static let gap: Double = 6
        public static let saving = "Saving"
        public static let saved = "Saved"
        public static let loading = "Loading"
    }

    /// (2) PENDING: the icon slot becomes the spinner, the label the
    /// progressive word, width fixed, and nothing changes before `delayMs`.
    public enum Pending {
        public static let delayMs = 150
        public static let spinner: Double = 12
        public static let start = "Starting"
        public static let connect = "Connecting"
        public static let save = "Saving"
        public static let delete = "Deleting"
        public static let send = "Sending"
        public static let merge = "Merging"
        public static let invite = "Inviting"
    }

    /// (3) PLACEHOLDER: skeleton rows in the real row geometry.
    public enum Placeholder {
        public static let rows = 3
        public static let barHeight: Double = 8
        public static let radius: Double = 4
        public static let dot: Double = 12
        public static let pulseMs = 1600
        public static let opacity: (low: Double, high: Double) = (0.45, 0.9)
        public static let reducedOpacity = 0.6
    }

    /// (4) THE MARK: the logo's two blades sweep in turn over a faint copy of it.
    public enum Mark {
        public static let loopMs = 1200
        public static let samples = 24
        /// The whole logo under the sweeping blades.
        public static let trackOpacity: Double = 0.2
        public static let inlineSize: Double = 16
        public static let statusSize: Double = 16
        public static let styleguideSize: Double = 40

        public struct Timing: Equatable, Sendable {
            public let draw: ClosedRange<Double>
            public let erase: ClosedRange<Double>
        }

        /// Per blade of `LogoMark.blades` (the small one first).
        public static let timings: [Timing] = [
            Timing(draw: 0...0.3, erase: 0.55...0.8),
            Timing(draw: 0.15...0.5, erase: 0.7...1),
        ]

        /// The visible part of blade `index` at loop `phase` (0..1, wrapped), in
        /// its edges' shared parameter t: it DRAWS IN from t=0 over its draw
        /// window, stays whole, ERASES from t=0 over its erase window, and is
        /// absent outside them. Rounded to 4 decimals. nil = not drawn.
        public static func bladeSpan(_ index: Int, phase: Double) -> ClosedRange<Double>? {
            guard timings.indices.contains(index) else { return nil }
            let (draw, erase) = (timings[index].draw, timings[index].erase)
            let p = (phase.truncatingRemainder(dividingBy: 1) + 1).truncatingRemainder(dividingBy: 1)
            if p < draw.lowerBound || p >= erase.upperBound { return nil }
            if p < draw.upperBound {
                return 0...round(ease((p - draw.lowerBound) / (draw.upperBound - draw.lowerBound)))
            }
            if p < erase.lowerBound { return 0...1 }
            return round(ease((p - erase.lowerBound) / (erase.upperBound - erase.lowerBound)))...1
        }

        /// A point on one edge (`LogoMark.Blade` `inner` or `outer`) at
        /// parameter t, on the 100×100 grid.
        public static func point(on p: [(x: Double, y: Double)], t: Double) -> (x: Double, y: Double) {
            let u = 1 - t
            let a = u * u * u
            let b = 3 * u * u * t
            let c = 3 * u * t * t
            let d = t * t * t
            return (
                a * p[0].x + b * p[1].x + c * p[2].x + d * p[3].x,
                a * p[0].y + b * p[1].y + c * p[2].y + d * p[3].y
            )
        }

        /// The outline of blade `index` over `span`: out along its inner edge
        /// and back along the outer one, `samples` steps each.
        public static func outline(_ index: Int, span: ClosedRange<Double>) -> [(x: Double, y: Double)] {
            let blade = LogoMark.blades[index]
            let steps = (0...samples).map {
                span.lowerBound + (span.upperBound - span.lowerBound) * Double($0) / Double(samples)
            }
            return steps.map { point(on: blade.inner, t: $0) } + steps.reversed().map { point(on: blade.outer, t: $0) }
        }

        /// Every blade's span at loop `phase`.
        public static func spans(phase: Double) -> [ClosedRange<Double>?] {
            timings.indices.map { bladeSpan($0, phase: phase) }
        }

        /// The static logo: both blades whole. What the mark draws whenever
        /// it does not animate (Reduce Motion, `animated: false`, a capture, a
        /// paused or slowed timeline) — never the loop's phase 0, which is the
        /// faint track alone and reads as a disabled mark.
        public static let staticSpans: [ClosedRange<Double>?] = timings.map { _ in 0...1 }

        /// The middle of the window where every blade is whole (each drawn in,
        /// none erasing yet): the loop at rest, identical to `staticSpans`.
        public static let restPhase: Double = {
            let drawn = timings.map(\.draw.upperBound).max() ?? 0
            let erasing = timings.map(\.erase.lowerBound).min() ?? 0
            return (drawn + erasing) / 2
        }()

        /// The loop phase at `elapsed` seconds — linear.
        public static func phase(elapsed: TimeInterval) -> Double {
            let loop = Double(loopMs) / 1000
            return (elapsed.truncatingRemainder(dividingBy: loop)) / loop
        }

        /// The phase `elapsed` seconds after the mark's FIRST frame: the loop
        /// is entered at `restPhase`, so that frame is the static logo and the
        /// sweep continues from it without a jump (erase, then draw in again).
        /// A timeline that never advances past its first frame shows the logo.
        public static func phase(sinceStart elapsed: TimeInterval) -> Double {
            phase(elapsed: max(0, elapsed) + restPhase * Double(loopMs) / 1000)
        }

        static func ease(_ x: Double) -> Double {
            x < 0.5 ? 4 * x * x * x : 1 - pow(-2 * x + 2, 3) / 2
        }

        static func round(_ value: Double) -> Double {
            (value * 10_000).rounded() / 10_000
        }
    }

    /// (5) BLOCKING: a full-window backdrop + the mark + ONE muted line —
    /// only switching team, switching account and signing out.
    public enum Blocking {
        public static let backdropOpacity = 0.85
        public static let markSize: Double = 40
        public static let gap: Double = 16

        public static func switchTeam(_ team: String) -> String { "Switching to \(team)" }
        public static func switchAccount(_ account: String) -> String { "Switching to \(account)" }
        public static let signOut = "Signing out"
    }

    /// The composer after Start: the mark + "Starting on <device>" + elapsed,
    /// until the session row lands or `timeoutMs` passes (then a toast).
    public enum Starting {
        public static func label(device: String) -> String { "Starting on \(device)" }
        public static let timeoutMs = 30_000
        /// How long the watch keeps looking for a late row after the send.
        public static let watchMs = 1_800_000
        /// The server and device dedupe a (deviceId, startId) this long.
        public static let dedupeMs = 1_800_000
        public static let timeoutTitle = "The session did not start"
        public static func timeoutDescription(device: String) -> String { "\(device) did not answer." }
        public static let timeoutAction = "Retry"
    }

    /// (6) ERRORS (FEED-79): a failed action is a toast titled
    /// `Couldn't <verb> <thing>`; invalid input stays inline under its field;
    /// automatic or background work (sync, polling, a load on appear or
    /// focus) never toasts.
    public enum Errors {
        public static let retry = "Retry"
        public static let inlineSize: Double = 13

        public static func title(verb: String, thing: String) -> String { "Couldn't \(verb) \(thing)" }

        /// EXP-1391: `errors.mergeRefusal`. A refused merge is the
        /// failed-action toast with Retry; the server also posts it into the
        /// chat. No client reads the tRPC code.
        public enum MergeRefusal {
            public static let handoff = "Sent to the chat."
        }

        /// Where a failure renders, by who started the work (the fixture's
        /// `kind` → `render`): `action` = toast, `input` = inline,
        /// `background` (and anything unknown) = quiet.
        public static func surface(kind: String) -> String {
            switch kind {
            case "action": return "toast"
            case "input": return "inline"
            default: return "quiet"
            }
        }
    }
}
