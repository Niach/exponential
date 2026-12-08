import XCTest
import SwiftUI
@testable import ExponentialUI

#if canImport(AppKit)
import AppKit
#endif

/// #EXP-2623: a pill (`$radius.full`: a Chip or Badge in a Row's trailing
/// slot) keeps round ends at phone widths. Its continuous corners at half
/// the box height left the ends' straight edges standing beside the
/// curves: the pill read as cut flat at both ends (375 / 390 pt). The
/// frames were right all along; the shape was not.
@MainActor
final class RowTrailingFitTests: XCTestCase {
    #if canImport(AppKit)
    /// The Row specimen's `children · slots` case painted at 375 and 390 pt:
    /// no ink beside the Chip's round ends.
    func testATrailingChipKeepsItsRoundEndsAtPhoneWidths() throws {
        try XCTSkipUnless(Fixtures.available(), "fixtures not in this checkout")
        let specimens = try Fixtures.json("specimens.json")["specimens"]?.array ?? []
        let row = try XCTUnwrap(specimens.first { $0["id"]?.string == "exponential-ui-row" })
        for width in [CGFloat(375), 390] {
            let m = try makeModel("row-pill", width: width)
            try m.setNested(json: row["node"]!.json)
            let height = m.surfaceSize.height
            let root = ExponentialSurface(model: m).frame(width: width, height: height, alignment: .topLeading).background(m.color("background") ?? .black)
            let view = NSHostingView(rootView: root)
            view.frame = CGRect(x: 0, y: 0, width: width, height: height)
            view.layoutSubtreeIfNeeded()
            _ = view.fittingSize
            view.layoutSubtreeIfNeeded()
            // A 2x bitmap whatever the runner's screen (a 1x CI display
            // snaps the ends to whole points).
            let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(width * 2), pixelsHigh: Int((height * 2).rounded(.up)), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
            rep.size = view.bounds.size
            view.cacheDisplay(in: view.bounds, to: rep)
            if let prefix = ProcessInfo.processInfo.environment["EXP2623_SHOTS"] {
                try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(prefix)-\(Int(width)).png"))
            }
            let chip = m.frame(try XCTUnwrap(m.index(of: "c9_pr_ci")))
            let label = m.frame(try XCTUnwrap(m.index(of: "c9_pr_ci.label")))
            XCTAssertLessThanOrEqual(chip.minX, label.minX, "\(width): the label sits inside the pill")
            XCTAssertGreaterThanOrEqual(chip.maxX, label.maxX, "\(width): the label sits inside the pill")
            let s = CGFloat(rep.pixelsWide) / width
            let bg = try XCTUnwrap(rep.colorAt(x: 1, y: 1)?.usingColorSpace(.deviceRGB))
            /// Any ink in the pixel columns from `x0` to `x1` (points) on row `y`.
            func inked(_ x0: CGFloat, _ x1: CGFloat, _ y: CGFloat) -> Bool {
                (Int((x0 * s).rounded(.down))...Int((x1 * s).rounded(.down))).contains { x in
                    guard let c = rep.colorAt(x: x, y: Int(y * s))?.usingColorSpace(.deviceRGB) else { return false }
                    return abs(c.redComponent - bg.redComponent) + abs(c.greenComponent - bg.greenComponent) + abs(c.blueComponent - bg.blueComponent) > 0.3
                }
            }
            let h = chip.height / 2
            // Half the half height off the centre line the round end is 1.6 pt
            // in; the flat end stood at the frame's edge (+ the pixel snap).
            for dy in [-0.5 * h, 0.5 * h] {
                XCTAssertFalse(inked(chip.minX - 0.25, chip.minX + 0.75, chip.midY + dy), "\(width): no flat left end beside the curve")
                XCTAssertFalse(inked(chip.maxX - 0.25, chip.maxX + 0.75, chip.midY + dy), "\(width): no flat right end beside the curve")
            }
            XCTAssertTrue(inked(chip.minX, chip.minX + 1.5, chip.midY), "\(width): the outline reaches the left end")
            XCTAssertTrue(inked(chip.maxX - 1.5, chip.maxX, chip.midY), "\(width): the outline reaches the right end")
        }
    }
    #endif
}
