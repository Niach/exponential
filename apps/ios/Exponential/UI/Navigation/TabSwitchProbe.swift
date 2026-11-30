import os
import QuartzCore
import SwiftUI

/// #EXP-2243: the tab-switch timing probe: switch start → the first frame
/// that draws a root's real content (no skeleton). OFF unless the app is
/// launched with `-tabSwitchProbe`; then every switch logs one line per mark
/// (`tab-switch tab=chats mark=content ms=12.4`, subsystem `at.exponential`,
/// category `TabSwitchProbe`). No UI.
@MainActor
enum TabSwitchProbe {
    static let enabled = ProcessInfo.processInfo.arguments.contains("-tabSwitchProbe")

    private static let log = Logger(subsystem: "at.exponential", category: "TabSwitchProbe")
    private static var pending: (tab: MainTab, start: CFTimeInterval, seq: Int)?
    private static var logged = Set<String>()
    private static var seq = 0
    private static var frames: [FrameWaiter] = []

    /// A switch to `tab` starts now (the tap's handler).
    static func begin(_ tab: MainTab) {
        guard enabled else { return }
        seq += 1
        pending = (tab, CACurrentMediaTime(), seq)
        logged = []
    }

    /// `tab`'s `mark` holds real content as of this render pass: timed to
    /// the frame that shows it. Once per switch and mark.
    static func ready(_ tab: MainTab, mark: String) {
        guard enabled, let pending, pending.tab == tab, logged.insert(mark).inserted else { return }
        let waiter = FrameWaiter { shown in
            log.notice("tab-switch tab=\(String(describing: tab), privacy: .public) seq=\(pending.seq, privacy: .public) mark=\(mark, privacy: .public) ms=\(String(format: "%.1f", (shown - pending.start) * 1000), privacy: .public)")
        }
        frames.append(waiter)
        waiter.start { frames.removeAll { $0 === waiter } }
    }

    /// One display-link tick: the frame the current render pass lands in.
    @MainActor
    private final class FrameWaiter: NSObject {
        private let report: (CFTimeInterval) -> Void
        private var link: CADisplayLink?
        private var done: (() -> Void)?

        init(report: @escaping (CFTimeInterval) -> Void) {
            self.report = report
        }

        func start(done: @escaping () -> Void) {
            self.done = done
            let link = CADisplayLink(target: self, selector: #selector(tick(_:)))
            link.add(to: .main, forMode: .common)
            self.link = link
        }

        @objc private func tick(_ link: CADisplayLink) {
            report(link.targetTimestamp)
            link.invalidate()
            self.link = nil
            done?()
            done = nil
        }
    }
}

extension View {
    /// #EXP-2243: reports `tab`'s `mark` to the probe while `ready` holds
    /// (on appear and when it turns true). The view itself when the probe is off.
    @ViewBuilder
    func tabSwitchContent(_ tab: MainTab, mark: String = "content", ready: @autoclosure () -> Bool) -> some View {
        if TabSwitchProbe.enabled {
            let ready = ready()
            self
                .onAppear { if ready { TabSwitchProbe.ready(tab, mark: mark) } }
                .onChange(of: ready) { _, ready in
                    if ready { TabSwitchProbe.ready(tab, mark: mark) }
                }
        } else {
            self
        }
    }
}
