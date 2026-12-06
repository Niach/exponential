import XCTest
import ExponentialUICore
import ExponentialUIPrimitives
@testable import ExponentialUI
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// #EXP-2535: on iOS a plan card's wrapped list item ("1. Split the TipTap
/// bundle out of the board route's entry chunk.") painted its second line
/// blank. The page text is selectable, a non-scrolling TextKit text view
/// whose container was the item's box snapped to the pixel grid: a hair
/// shorter than the measured `n × lineHeight`, so TextKit laid out only the
/// lines that fit whole and dropped the last one.
@MainActor
final class MarkdownListWrapTests: XCTestCase {
    static let plan = """
    ## Plan: lazy-load the markdown editor

    1. Split the TipTap bundle out of the board route's entry chunk.
    2. Load it on the first focus of a description or comment field.
    3. Keep a plain-text fallback painting until the editor is ready.
    4. Re-measure cold start on the Pixel 6a and the CI device.
    5. Open the PR with the before/after numbers.
    """

    /// `v` floored to a device pixel (the worst snap).
    private func floorPx(_ v: CGFloat, _ scale: CGFloat) -> CGFloat { (v * scale + 0.0001).rounded(.down) / scale }

    /// The lines TextKit lays out of `runs` in a container of `size`.
    private func laidLines(_ runs: NSAttributedString, in size: CGSize) -> (lines: Int, all: Bool) {
        let storage = NSTextStorage(attributedString: runs)
        let manager = NSLayoutManager()
        let container = NSTextContainer(size: size)
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        let glyphs = manager.glyphRange(for: container)
        var lines = 0
        manager.enumerateLineFragments(forGlyphRange: glyphs) { _, _, _, _, _ in lines += 1 }
        return (lines, NSMaxRange(glyphs) == manager.numberOfGlyphs)
    }

    /// Every wrapped item, at every phone width, lays out ALL its measured
    /// lines in the selectable view's container after its box snaps down a
    /// device pixel; the bare snapped box drops one.
    func testEveryWrappedItemLaysOutAllItsMeasuredLines() throws {
        let m = try makeModel(width: 390)
        try m.setComponents(json: JSONValue.array([
            .object(["id": .string("root"), "component": .string("Markdown"), "text": .string(Self.plan)]),
        ]).json)
        m.setViewport(width: 390, height: 900)
        let node = try XCTUnwrap(m.nodes.first { $0.id == "root" })
        let styles = MarkdownPainter.styles(theme: m.theme, mode: m.mode, body: m.textStyle(node.index), props: node.props)
        let blocks = MarkdownPainter.painted(Self.plan, model: m)
        let shaper = MarkdownShaper(mono: m.theme?.monoFamily, chip: styles.chip)
        var wrapped = 0, dropped = 0
        for width in stride(from: CGFloat(280), through: 440, by: 3.25) {
            let laid = Markdown.layout(blocks, styles, width: width, text: shaper)
            for (i, block) in blocks.enumerated() {
                guard case .listItem = block.kind else { continue }
                let spec = styles.spec(of: block.kind)
                let inner = max(width - styles.listInset(block), 1)
                let runs = TextShaper.runs(block.inlines, spec, mono: m.theme?.monoFamily, ink: .white, link: .white, codeBackground: nil, chip: styles.chip, wrap: inner)
                let measured = Int((laid.blocks[i].height / spec.lineHeight).rounded())
                guard measured > 1 else { continue }
                wrapped += 1
                for scale: CGFloat in [2, 3] {
                    let snapped = CGSize(width: inner, height: floorPx(laid.blocks[i].height, scale))
                    let painted = laidLines(runs, in: TextLabel.selectableContainerSize(snapped, scale: scale))
                    XCTAssertEqual(painted.lines, measured, "item \(i) at \(width) @\(scale)x")
                    XCTAssertTrue(painted.all, "item \(i) at \(width) @\(scale)x: every glyph laid out")
                    if !laidLines(runs, in: snapped).all { dropped += 1 }
                }
            }
        }
        XCTAssertGreaterThan(wrapped, 0, "the plan's items wrap at phone widths")
        XCTAssertGreaterThan(dropped, 0, "the bare snapped box drops a line (the bug)")
    }

    /// The container is the box plus two device pixels: never a line more.
    func testTheContainerSlackIsUnderALine() {
        for scale: CGFloat in [1, 2, 3] {
            let box = CGSize(width: 300, height: 45.33)
            let size = TextLabel.selectableContainerSize(box, scale: scale)
            XCTAssertEqual(size.width, box.width)
            XCTAssertEqual(size.height - box.height, 2 / scale, accuracy: 0.0001)
        }
    }
}
