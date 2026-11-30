import SwiftUI
import XCTest
import ExponentialUICore
import ExponentialUIPrimitives
@testable import ExponentialUI

/// #EXP-2229: a plain Markdown paragraph that wraps (the code view's
/// `docs/hosting.md`, the README's table cell "The TypeScript twin the web
/// server runs") kept only its first line on iOS. Its box is `n ×
/// lineHeight` (fractional), the view system snaps it to the pixel grid, and
/// UILabel lays out only the lines that fit whole in its rect: the label
/// draws in `TextLabel.labelPaintRect`, two device pixels taller, centred.
@MainActor
final class MarkdownWrapTests: XCTestCase {
    static let hosting = "# Hosting\n\nRepositories live on the team bucket as packs; refs move by compare-and-swap.\n"

    /// `v` floored to a device pixel (the worst snap).
    private func floorPx(_ v: CGFloat, _ scale: CGFloat) -> CGFloat { (v * scale + 0.0001).rounded(.down) / scale }

    /// The paragraph wraps to two lines at a phone's width, measured as
    /// painted: its block is two line boxes tall.
    func testTheHostingParagraphIsTwoLinesTall() throws {
        let m = try makeModel(width: 390)
        try m.setComponents(json: JSONValue.array([
            .object(["id": .string("root"), "component": .string("Markdown"), "text": .string(Self.hosting)]),
        ]).json)
        m.setViewport(width: 390, height: 900)
        let node = try XCTUnwrap(m.nodes.first { $0.id == "root" })
        let width = m.frame(node.index).width
        let styles = MarkdownPainter.styles(theme: m.theme, mode: m.mode, body: m.textStyle(node.index), props: node.props)
        let blocks = MarkdownPainter.painted(Self.hosting, model: m)
        let laid = Markdown.layout(blocks, styles, width: width, text: MarkdownShaper(mono: m.theme?.monoFamily, chip: styles.chip))
        let line = styles.spec(of: .paragraph).lineHeight
        XCTAssertEqual(laid.blocks[1].height, 2 * line, accuracy: 0.01)
        XCTAssertEqual(m.frame(node.index).height, laid.height, accuracy: 0.5)
    }

    /// Every line of an `n`-line box fits whole in the label's rect after the
    /// box snaps down a pixel, and the rect stays centred on the box.
    func testEveryMeasuredLineFitsAfterPixelSnapping() {
        for lineHeight: CGFloat in [20, 22.75, 18.2, 24.5] {
            for lines in 1...6 {
                for scale: CGFloat in [1, 2, 3] {
                    let height = CGFloat(lines) * lineHeight
                    let snapped = CGRect(x: 0, y: 0, width: 300, height: floorPx(height, scale))
                    let box = TextLabel.labelPaintRect(snapped, alignment: .natural, rtl: false, scale: scale)
                    XCTAssertGreaterThanOrEqual(box.height + 0.0001, height, "\(lines) × \(lineHeight) @\(scale)x")
                    XCTAssertLessThan(box.height, height + lineHeight, "never a line more")
                    XCTAssertEqual(box.midY, snapped.midY, accuracy: 0.0001)
                    XCTAssertEqual(box.width, TextLabel.paintRect(snapped, alignment: .natural, rtl: false, scale: scale).width)
                }
            }
        }
    }
}
