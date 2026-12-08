import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the transcript's follow-scroll geometry (moved out of AgentSessionView.swift).

/// Derives "pinned to the bottom" from the feed's scroll geometry. iOS 18+
/// reads onScrollGeometryChange — the supported scroll-observation API; the
/// EXP-70 content-frame preference (still emitted by the feed's background)
/// stopped re-evaluating during scrolls on current iOS, leaving `atBottom`
/// stuck true so the "Jump to bottom" pill never appeared and follow-scroll
/// couldn't be escaped (EXP-212). Pre-18 keeps the preference path.
/// EXP-1316 (1n): the chat Conversation follows with the same tracker.
/// steer-enet.json REPLAY TAIL — the reader scrolling within ONE viewport
/// of the transcript's top pages older rows in: the same action as the Load
/// earlier button above the rows (it stays, for a transcript too short to
/// scroll and for iOS 17). Fires on ENTERING the band, once per entry, and
/// off the scroll's layout pass (the EXP-943 re-entrancy rule).
struct LoadEarlierNearTop: ViewModifier {
    /// Main transcript, scrolled away from the bottom, something to load.
    let enabled: Bool
    let load: () -> Void
    @State private var nearTop = false

    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .onScrollGeometryChange(for: Bool.self) { geo in
                    geo.contentOffset.y + geo.contentInsets.top < geo.containerSize.height
                } action: { _, near in
                    nearTop = near
                    guard near, enabled else { return }
                    Task { @MainActor in load() }
                }
                // Still in the band when the gate opens (a page landed and
                // there is more): one more step, never a loop of them.
                .onChange(of: enabled) { _, on in
                    guard on, nearTop else { return }
                    Task { @MainActor in load() }
                }
        } else {
            content
        }
    }
}

/// #EXP-2520: the feed's latest distance from the bottom (px between the
/// visible rect's bottom and the content's end), the FOLLOW rule's
/// `distance`. A reference box the scroll observer writes without
/// invalidating the view: the arrival handlers read it as it stood before
/// their rows lay out.
final class FeedDistance {
    var value: Double = 0
}

struct FollowPinTracker: ViewModifier {
    @Binding var atBottom: Bool
    /// #EXP-2520: written on every geometry sample (iOS 18+).
    var distance: FeedDistance?
    /// Within this many points of the bottom still counts as pinned.
    let slack: CGFloat
    /// waiting-cards.json DEEP LINKS: a pending link holds the pin off — no
    /// re-arm, no repin, whatever arrives or measures under it.
    var hold = false
    /// Re-assert the bottom pin (a scrollTo) after the CONTENT grew while
    /// pinned — in-place feed mutations (a question card filling in, a tool
    /// group's live tail) change no row count, so the feed-count follow
    /// misses them. Without this the growth pushed the bottom out from
    /// under a pinned viewer, `atBottom` flipped false with no user gesture,
    /// and the "Jump to bottom" pill sat on screen permanently (EXP-272).
    let repin: () -> Void

    /// A user scroll gesture is driving the offset (drag or its momentum).
    @State private var userScrolling = false
    /// The latest geometry sample's pin verdict — lets the phase observer
    /// re-pin once a user scroll ends with `atBottom` still true but the
    /// viewport left short of the end (content grew under the finger).
    @State private var lastPinned = true
    /// A growth repin is already queued for the next run-loop turn.
    @State private var repinQueued = false
    /// Growth repins issued inside the CURRENT burst window. Bounded: a repin
    /// that keeps landing short (lazy rows realising under it, an OS layout
    /// bug) must not become a relayout storm — build 94 was watchdog-killed
    /// with the main thread 100% in lazy-stack layout and +380MB of view-list
    /// copies in 84s.
    @State private var growthRepins = 0
    /// When the current burst window opened. The budget is a RATE (n per
    /// window), never a count reset by the geometry: a repin is what puts the
    /// feed's end back in view, so "the end is in view" is the storm's own
    /// output — re-arming the budget there let the loop re-arm itself and spin
    /// the main thread for good (EXP-943: a live run streaming into the feed
    /// wedged the layout, so rows drew at stale positions over one another and
    /// the transcript could not be scrolled to its end).
    @State private var burstOpenedAt = Date.distantPast
    private static let maxGrowthRepins = 8
    /// Long enough that one layout storm cannot outlast it, short enough that
    /// a streaming run keeps following (8 repins per window is far more than
    /// the eye resolves).
    private static let growthBurstWindow: TimeInterval = 2

    /// Queue ONE repin for the next run-loop turn. The growth observer runs
    /// inside the scroll view's layout transaction; calling scrollTo there
    /// re-enters layout synchronously (seen in the build 92 watchdog
    /// stack: onScrollGeometryChange action → scrollTo → LazyStack layout),
    /// and every scrollTo that realises more lazy rows changes the content
    /// height, which fires the observer again before the run loop ever
    /// turns. Deferring breaks the re-entrancy and coalesces a burst of
    /// growth samples into a single scroll.
    ///
    /// EXP-975: `stranded` is the one caller that skips the `atBottom` gate.
    /// A viewport past the content's end shows nothing whoever scrolled
    /// where, so the pin's state is no reason to leave it there; the scroll
    /// it issues lands within slack of the end and the pin metrics re-arm
    /// follow off that movement like any other arrival.
    private func queueGrowthRepin(stranded: Bool = false) {
        guard !repinQueued else { return }
        let now = Date()
        if now.timeIntervalSince(burstOpenedAt) >= Self.growthBurstWindow {
            burstOpenedAt = now
            growthRepins = 0
        }
        guard growthRepins < Self.maxGrowthRepins else { return }
        repinQueued = true
        growthRepins += 1
        Task { @MainActor in
            repinQueued = false
            guard stranded || atBottom, !userScrolling, !hold else { return }
            repin()
        }
    }

    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .onScrollPhaseChange { _, newPhase in
                    userScrolling = newPhase == .tracking
                        || newPhase == .interacting
                        || newPhase == .decelerating
                    // A gesture is the one input the storm cannot fake, so it
                    // opens a fresh window (EXP-943).
                    if userScrolling {
                        growthRepins = 0
                        burstOpenedAt = Date()
                    }
                    // The growth observer skips repins during user scrolls
                    // (EXP-306); catch up once the gesture settles so a
                    // followed feed never idles a few points shy of its end.
                    if newPhase == .idle, atBottom, !lastPinned, !hold {
                        repin()
                    }
                }
                .onScrollGeometryChange(for: FeedPinMetrics.self) { geometry in
                    // Pinned ⇔ the content's bottom edge is within slack of
                    // the visible rect's bottom edge (Android parity: last
                    // item bottom vs viewport end). `visibleRect` already
                    // accounts for the content insets, so nothing is
                    // reconstructed from contentOffset/containerSize/insets —
                    // the EXP-212 max-offset formula overstated the reachable
                    // maximum whenever an inset (nav bar, keyboard, safe area)
                    // didn't line up, and the true bottom then read as "not
                    // pinned", stranding the "Jump to bottom" pill (EXP-591).
                    // A feed shorter than the viewport and a bounce past the
                    // end both come out negative, i.e. pinned (EXP-242).
                    let below = geometry.contentSize.height - geometry.visibleRect.maxY
                    return FeedPinMetrics(
                        pinned: below <= slack,
                        offset: geometry.contentOffset.y,
                        height: geometry.contentSize.height
                    )
                } action: { old, new in
                    lastPinned = new.pinned
                    // The rule itself is pure (ExpCore's FeedFollowPolicy):
                    // reaching the bottom re-arms follow, LEAVING it is the
                    // user's alone (Android parity: only drags flip `follow`),
                    // and a pin the CONTENT produced under a stationary reader
                    // holds — EXP-656, where a staged replay committing a
                    // shorter history pulled the bottom edge into slack range
                    // and scrolled a reader out of the plan they were reading.
                    switch FeedFollowPolicy.decide(
                        pinned: new.pinned,
                        atBottom: atBottom,
                        userScrolling: userScrolling,
                        offsetDelta: Double(new.offset - old.offset),
                        heightDelta: Double(new.height - old.height)
                    ) {
                    case .rearm:
                        if !atBottom, !hold { atBottom = true }
                    case .unpin:
                        atBottom = false
                    case .hold:
                        break
                    }
                }
                .onScrollGeometryChange(for: FeedGrowthMetrics.self) { geometry in
                    FeedGrowthMetrics(
                        height: geometry.contentSize.height,
                        below: geometry.contentSize.height - geometry.visibleRect.maxY
                    )
                } action: { old, new in
                    distance?.value = Double(max(0, new.below))
                    // NOTHING re-arms the budget here: `below <= 0` is what a
                    // repin PRODUCES, so re-arming on it handed the storm its
                    // own escape hatch (EXP-943). The rate window in
                    // `queueGrowthRepin` re-arms on time alone, and a user
                    // gesture re-arms in the phase observer.
                    // Only chase growth that actually pushed the bottom out
                    // of view; a scrollTo whose target is already visible is
                    // pure layout churn.
                    if new.height > old.height, new.below > 0, atBottom, !userScrolling {
                        queueGrowthRepin()
                    } else if FeedFollowPolicy.stranded(
                        below: Double(new.below), slack: Double(slack), userScrolling: userScrolling
                    ) {
                        // EXP-975: the content SHRANK under the offset — a
                        // lazy estimate collapsing after the first burst of a
                        // fresh run pinned against it, a shorter history
                        // committing, the window sliding a tall row out — and
                        // the viewport now hangs past the end over nothing
                        // but the background. UIKit clamps that offset only
                        // on the next gesture; the reader saw a black screen
                        // until they dragged. Same deferred, rate-limited
                        // scroll as growth, so a strand that keeps re-forming
                        // can no more storm the layout than growth can.
                        queueGrowthRepin(stranded: true)
                    }
                }
        } else {
            content.onPreferenceChange(FeedBottomOverflowKey.self) { [atBottom = $atBottom] overflow in
                // Points of content extending below the viewport; ≤ slack
                // counts as pinned. Only the flip writes state.
                let pinned = overflow <= slack
                distance?.value = Double(max(0, overflow))
                if atBottom.wrappedValue != pinned {
                    atBottom.wrappedValue = pinned
                }
            }
        }
    }
}

/// Scroll-geometry sample the iOS 18+ pin tracker acts on: pinned-to-bottom
/// plus the raw offset and content height, so the action can tell a user
/// scroll AWAY from the bottom (offset moved up) apart from content growth
/// un-pinning the geometry under a stationary finger (EXP-306) and from
/// content SHRINKING into a pin nobody scrolled into (EXP-656).
private struct FeedPinMetrics: Equatable {
    var pinned: Bool
    var offset: CGFloat
    var height: CGFloat
}

/// Content height plus how far the content's bottom edge sits below the
/// visible rect (≤ 0 when the end is on screen) — the growth observer's
/// sample.
private struct FeedGrowthMetrics: Equatable {
    var height: CGFloat
    var below: CGFloat
}

/// Points of feed content extending below the visible viewport — 0 when the
/// feed is pinned to the bottom, negative while bouncing past it. Pre-iOS-18
/// fallback input to FollowPinTracker.
struct FeedBottomOverflowKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = nextValue()
    }
}

/// iOS 18+: `defaultScrollAnchor(.bottom, for: .initialOffset)`.
struct InitialBottomOffset: ViewModifier {
    /// #EXP-1976: size changes keep the bottom edge too (a send settling).
    var keepBottom = false

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(keepBottom ? .bottom : nil, for: .sizeChanges)
        } else {
            content
        }
    }
}
