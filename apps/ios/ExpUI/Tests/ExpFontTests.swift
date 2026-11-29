import SwiftUI
import UIKit
import XCTest
import CoreText
@testable import ExpUI

/// #EXP-2215: every text style is Inter on the shared token scale (web's
/// text-xs…2xl, Android's pairs), from the SDK's bundled faces.
final class ExpFontTests: XCTestCase {
    func testTextStylesMapOntoTheTokenScale() {
        typealias S = DesignTokens.Typography.Size
        let expected: [(Font.TextStyle, CGFloat)] = [
            (.largeTitle, S.xl2), (.title, S.xl), (.title2, S.xl), (.title3, S.xl),
            (.headline, S.base), (.body, S.base), (.callout, S.base),
            (.subheadline, S.sm), (.footnote, S.xs), (.caption, S.xs), (.caption2, S.xs),
        ]
        for (style, size) in expected { XCTAssertEqual(ExpType.size(style), size, "\(style)") }
    }

    func testUIKitFontsAreTheBundledInterFaces() {
        let large = UITraitCollection(preferredContentSizeCategory: .large)
        let body = UIFont.exp(.body)
        XCTAssertEqual(body.familyName, "Inter")
        XCTAssertEqual(UIFont.exp(.subheadline, weight: .semibold).fontName, "Inter-SemiBold")
        XCTAssertEqual(UIFont.inter(size: 13, weight: .medium).fontName, "Inter-Medium")
        XCTAssertEqual(UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont.inter(size: 16), compatibleWith: large).pointSize, 16)
    }

    func testMarkdownMarksSurviveOnInter() {
        let body = MarkdownStyle.bodyFont
        XCTAssertEqual(body.familyName, "Inter")
        let bold = expBoldFont(body)
        XCTAssertTrue(expFontHasBold(bold))
        XCTAssertEqual(bold.familyName, "Inter")
        // #EXP-2221: italic = the bundled Inter-Italic; a bold italic = the
        // bold face slanted, both still read as `*` by the serializer.
        let italic = expItalicFont(body)
        XCTAssertEqual(italic.fontName, "Inter-Italic")
        XCTAssertEqual(italic.pointSize, body.pointSize)
        XCTAssertTrue(expFontHasItalic(italic) && !expFontHasBold(italic))
        for boldItalic in [expItalicFont(bold), expBoldFont(italic)] {
            XCTAssertEqual(boldItalic.fontName, "Inter-Bold")
            XCTAssertNotEqual(CTFontGetMatrix(boldItalic as CTFont).c, 0)
            XCTAssertTrue(expFontHasItalic(boldItalic) && expFontHasBold(boldItalic))
        }
        XCTAssertEqual(expFont(traits: [.traitItalic], size: 14)?.fontName, "Inter-Italic")
    }

    /// #EXP-2221: toggling marks off an Inter run rebuilds the right face.
    func testMarksComeOffInterRuns() {
        let boldItalic = expItalicFont(expBoldFont(MarkdownStyle.bodyFont))
        let text = NSMutableAttributedString(string: "word", attributes: [.font: boldItalic])
        let all = NSRange(location: 0, length: text.length)
        MarkdownFormatOps.setItalic(false, in: text, range: all)
        let bold = text.attribute(.font, at: 0, effectiveRange: nil) as! UIFont
        XCTAssertEqual(bold.fontName, "Inter-Bold")
        XCTAssertFalse(expFontHasItalic(bold))
        MarkdownFormatOps.setItalic(true, in: text, range: all)
        XCTAssertTrue(MarkdownFormatOps.isItalic(text, range: all))
    }
}
