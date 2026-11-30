import CoreText
import Foundation
import XCTest
@testable import ExponentialUI

// #EXP-2227 (#EXP-2173 done-when): a one-line Text cuts like CSS
// `text-overflow: ellipsis` (the CI row's duration `7m 6s` → `7m …`).
final class TextTailCutTests: XCTestCase {
    private func text(_ s: String) -> NSAttributedString {
        NSAttributedString(string: s, attributes: [.font: TextFonts.platformFont(family: nil, weight: 400, size: 14)])
    }

    private func advance(_ a: NSAttributedString) -> CGFloat {
        CGFloat(CTLineGetTypographicBounds(CTLineCreateWithAttributedString(a), nil, nil, nil))
    }

    func testKeepsTheSpaceBeforeTheEllipsis() {
        let width = advance(text("7m \u{2026}")) + 0.5
        XCTAssertLessThan(width, advance(text("7m 6\u{2026}")))
        XCTAssertEqual(TextLabel.tailCut(text("7m 6s"), width: width).string, "7m \u{2026}")
    }

    func testAFittingLineStaysWhole() {
        let t = text("7m 6s")
        XCTAssertEqual(TextLabel.tailCut(t, width: advance(t) + 1).string, "7m 6s")
    }

    func testNoRoomIsTheEllipsisAlone() {
        XCTAssertEqual(TextLabel.tailCut(text("7m 6s"), width: 1).string, "\u{2026}")
    }

    func testCutsWholeGraphemes() {
        let width = advance(text("a\u{1F44D}\u{1F3FD}\u{2026}")) + 0.5
        XCTAssertEqual(TextLabel.tailCut(text("a\u{1F44D}\u{1F3FD}bcdefgh"), width: width).string, "a\u{1F44D}\u{1F3FD}\u{2026}")
    }
}
