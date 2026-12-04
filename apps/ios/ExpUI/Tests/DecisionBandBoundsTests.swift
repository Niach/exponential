import ExpCore
import SwiftUI
import UIKit
import XCTest
@testable import ExpUI

/// #EXP-2379 (decision-card.json BAND BOUNDS): an iPhone SE class screen with
/// the keyboard up: the screen header, the transcript, then THE band (a tall
/// paged plan card over the composer). The composer gets its height first,
/// the card's body shrinks and scrolls; neither the composer nor the header
/// leaves the screen.
@MainActor
final class DecisionBandBoundsTests: XCTestCase {
    /// iPhone SE (3rd gen) 375×667, the status bar and a 260 pt keyboard off.
    private let screen = CGSize(width: 375, height: 667 - 20 - 260)
    private let headerHeight: CGFloat = 44
    private let composerHeight: CGFloat = 120

    func testTheComposerAndHeaderStayOnScreenUnderATallCard() throws {
        let frames = Frames()
        let window = UIWindow(frame: CGRect(origin: .zero, size: screen))
        let host = UIHostingController(rootView: band(frames).environment(\.colorScheme, .dark))
        host.view.backgroundColor = .black
        window.rootViewController = host
        window.isHidden = false
        defer { window.isHidden = true }
        for _ in 0..<4 {
            host.view.setNeedsLayout()
            host.view.layoutIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        }
        if let out = ProcessInfo.processInfo.environment["EXP2379_SHOT"] {
            let image = UIGraphicsImageRenderer(bounds: host.view.bounds).image { context in
                host.view.layer.render(in: context.cgContext)
            }
            try image.pngData()?.write(to: URL(fileURLWithPath: out))
        }
        let header = try XCTUnwrap(frames.values["header"])
        let card = try XCTUnwrap(frames.values["card"])
        let composer = try XCTUnwrap(frames.values["composer"])
        XCTAssertEqual(header.minY, 0, accuracy: 0.5, "the header stays at the top")
        XCTAssertEqual(header.height, headerHeight, accuracy: 0.5)
        XCTAssertGreaterThanOrEqual(card.minY, header.maxY - 0.5, "the card never reaches the header")
        XCTAssertEqual(composer.height, composerHeight, accuracy: 0.5, "the composer keeps its height")
        XCTAssertLessThanOrEqual(composer.maxY, screen.height + 0.5, "the composer stays on screen")
        XCTAssertLessThanOrEqual(card.maxY, composer.minY + 0.5)
    }

    private func band(_ frames: Frames) -> some View {
        let row = Dock.Row(
            id: "plan", kind: .plan, tint: .plan, icon: "coding-plan", label: "Needs you · Plan",
            caption: nil, meta: nil, title: "Lazy-load the markdown editor", expandable: false, action: nil
        )
        return VStack(spacing: 0) {
            Text("Session header")
                .frame(maxWidth: .infinity, minHeight: headerHeight, maxHeight: headerHeight)
                .background(Color.gray.opacity(0.3))
                .record("header", in: frames)
            Color.clear.frame(maxHeight: .infinity)
            DockView(
                rows: [row], openId: .constant(nil),
                renderSheet: { _, _ in nil },
                renderDecision: { _, _ in AnyView(Self.tallCard().record("card", in: frames)) }
            ) {
                RoundedRectangle(cornerRadius: 20)
                    .fill(Color.gray.opacity(0.5))
                    .frame(height: composerHeight)
                    .record("composer", in: frames)
            }
            .layoutPriority(1)
        }
        .coordinateSpace(name: "screen")
    }

    /// THE card on a long first page (the face's `maxBodyHeight`: half the
    /// screen, at least 160).
    private static func tallCard() -> some View {
        DecisionCardFrame(
            header: DecisionCardHeader(
                caption: "Needs you · Plan",
                headline: DecisionCard.headline(kind: .plan, title: "Lazy-load the markdown editor", folded: false),
                counter: "1 / 5"
            ),
            maxBodyHeight: max(160, 667 * CGFloat(DecisionCard.Layout.maxBodyFraction)),
            stepKey: 0,
            onSwipe: { _ in }
        ) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(1...8, id: \.self) { index in
                    Text("Paragraph \(index): cold start is at 740 ms on the Pixel 6a, under the 800 ms target; lazy-loading the editor saves another ~90 ms but touches the entry point.")
                        .foregroundStyle(.secondary)
                }
            }
        } footer: {
            HStack {
                Spacer()
                Text("Next").padding(.horizontal, 12).frame(height: 32).background(Capsule().fill(Color.white.opacity(0.9))).foregroundStyle(.black)
            }
        }
    }
}

private final class Frames {
    var values: [String: CGRect] = [:]
}

private extension View {
    func record(_ key: String, in frames: Frames) -> some View {
        onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named("screen")) }) { frames.values[key] = $0 }
    }
}
