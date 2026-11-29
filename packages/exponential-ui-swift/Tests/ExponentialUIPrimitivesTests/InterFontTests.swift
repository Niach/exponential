import CoreText
import XCTest
@testable import ExponentialUIPrimitives

/// #EXP-2215: the bundled Inter faces register and resolve by weight.
final class InterFontTests: XCTestCase {
    func testTheFiveFacesAreBundledAndRegister() {
        XCTAssertEqual(InterFont.urls.count, 5)
        XCTAssertTrue(InterFont.register())
        for (weight, name) in [(400, "Inter-Regular"), (500, "Inter-Medium"), (600, "Inter-SemiBold"), (700, "Inter-Bold"), (400, "Inter-Italic")] {
            XCTAssertEqual(InterFont.face(weight: weight, italic: name == InterFont.italicFace).postScriptName, name)
            let font = CTFontCreateWithName(name as CFString, 14, nil)
            XCTAssertEqual(CTFontCopyPostScriptName(font) as String, name)
            XCTAssertEqual(CTFontCopyFamilyName(font) as String, InterFont.family)
        }
    }

    func testPlatformInterPicksTheWeightsFace() {
        XCTAssertEqual(PlatformInter.font(size: 14).fontName, "Inter-Regular")
        XCTAssertEqual(PlatformInter.font(size: 14, weight: .medium).fontName, "Inter-Medium")
        XCTAssertEqual(PlatformInter.font(size: 14, weight: .semibold).fontName, "Inter-SemiBold")
        XCTAssertEqual(PlatformInter.font(size: 14, weight: .bold).fontName, "Inter-Bold")
    }

    /// #EXP-2221: italic under 500 = the Inter-Italic face; heavier = the
    /// weight's face slanted at Inter-Italic's angle, still read as italic.
    func testItalicIsTheItalicFaceElseTheWeightSlanted() {
        let regular = InterFont.ctFont(weight: 400, size: 14, italic: true)
        XCTAssertEqual(CTFontCopyPostScriptName(regular) as String, "Inter-Italic")
        XCTAssertEqual(CTFontGetMatrix(regular).c, 0)
        XCTAssertTrue(InterFont.isItalic(regular))
        XCTAssertEqual(CTFontGetSlantAngle(regular), -9.4, accuracy: 0.01)
        XCTAssertEqual(InterFont.slant.c, tan(9.4 * .pi / 180), accuracy: 0.001)
        for (weight, name) in [(500, "Inter-Medium"), (600, "Inter-SemiBold"), (700, "Inter-Bold"), (800, "Inter-Bold")] {
            let font = InterFont.ctFont(weight: weight, size: 14, italic: true)
            XCTAssertEqual(CTFontCopyPostScriptName(font) as String, name)
            XCTAssertEqual(CTFontGetMatrix(font).c, InterFont.slant.c)
            XCTAssertTrue(InterFont.isItalic(font))
            XCTAssertEqual(InterFont.style(of: font)?.weight, weight == 800 ? 700 : weight)
            XCTAssertEqual(InterFont.style(of: font)?.italic, true)
        }
        XCTAssertFalse(InterFont.isItalic(InterFont.ctFont(weight: 700, size: 14, italic: false)))
        XCTAssertEqual(PlatformInter.font(size: 14, italic: true).fontName, "Inter-Italic")
        let bold = PlatformInter.font(size: 14, weight: .bold, italic: true)
        XCTAssertEqual(bold.fontName, "Inter-Bold")
        XCTAssertTrue(InterFont.isItalic(bold as CTFont))
    }
}
