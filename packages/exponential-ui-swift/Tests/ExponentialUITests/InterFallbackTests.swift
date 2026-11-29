import CoreText
import XCTest
@testable import ExponentialUI

/// #EXP-2215: the theme's `Inter`, never registered by the host, resolves to
/// the faces `ExponentialUIPrimitives` bundles (it was the system font).
final class InterFallbackTests: XCTestCase {
    func testInterResolvesToTheBundledFacesByCssWeight() {
        TextFonts.install(nil)
        for (weight, name) in [(400, "Inter-Regular"), (500, "Inter-Medium"), (600, "Inter-SemiBold"), (700, "Inter-Bold"), (800, "Inter-Bold")] {
            let font = TextFonts.font(family: "Inter", weight: weight, size: 14)
            XCTAssertEqual(CTFontCopyPostScriptName(font) as String, name, "weight \(weight)")
        }
        XCTAssertEqual(TextFonts.resolve("Inter, system-ui").family, "Inter")
    }

    /// #EXP-2221: genUI's italic Inter = Inter-Italic at 400, the weight's
    /// face slanted above (a bold italic stays bold, measured as bold).
    func testItalicInterIsTheItalicFaceElseTheWeightSlanted() {
        TextFonts.install(nil)
        let regular = TextFonts.font(family: "Inter", weight: 400, size: 14, italic: true)
        XCTAssertEqual(CTFontCopyPostScriptName(regular) as String, "Inter-Italic")
        let bold = TextFonts.font(family: "Inter", weight: 700, size: 14, italic: true)
        XCTAssertEqual(CTFontCopyPostScriptName(bold) as String, "Inter-Bold")
        XCTAssertNotEqual(CTFontGetMatrix(bold).c, 0)
        let painted = TextLabel.italicFont(TextFonts.platformFont(family: "Inter", weight: 600, size: 14))
        XCTAssertEqual(CTFontCopyPostScriptName(painted as CTFont) as String, "Inter-SemiBold")
        XCTAssertNotEqual(CTFontGetMatrix(painted as CTFont).c, 0)
    }
}
