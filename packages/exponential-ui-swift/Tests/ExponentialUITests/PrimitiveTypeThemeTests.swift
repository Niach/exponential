import XCTest
import SwiftUI
@testable import ExponentialUI
import ExponentialUIPrimitives

/// #EXP-2421: the painter hands the primitives the theme's sans and type
/// scale; #EDE-301: it draws the keyboard focus recipe (`FocusRecipe`).
final class PrimitiveTypeThemeTests: XCTestCase {
    func testThemeFillsTheTypeScale() throws {
        let theme = try XCTUnwrap(ThemeHandle.builtin("exponential"))
        let t = theme.primitiveTokens(mode: .dark)
        XCTAssertEqual(t.sansFamily, "Inter")
        XCTAssertEqual(t.type.xs, theme.typeSize("xs"))
        XCTAssertEqual(t.type.sm, theme.typeSize("sm"))
        XCTAssertEqual(t.type.lg, theme.typeSize("lg"))
        XCTAssertEqual([t.type.xs, t.type.sm, t.type.lg], [12, 14, 18])
        XCTAssertEqual(t.type.medium, theme.fontWeight("medium"))
        XCTAssertEqual(t.type.semibold, theme.fontWeight("semibold"))
    }

    /// #EDE-301: the recipe (fixtures/focus-ring.json): 1 pt of `ring` at
    /// 1 pt outside, no opacity; 2 pt of `foreground` under high contrast.
    func testFocusRingIsTheRecipe() {
        let frame = CGRect(x: 20, y: 20, width: 120, height: 36)
        XCTAssertEqual(FocusRecipe.outline(target: .button, origin: .keyboard, highContrast: false, frame: frame, radius: 8), .init(frame: CGRect(x: 18, y: 18, width: 124, height: 40), radius: 10, strokeWidth: 1, token: "ring"))
        XCTAssertEqual(FocusRecipe.outline(target: .buttonDestructive, origin: .keyboard, highContrast: false, frame: frame, radius: 8)?.token, "destructive")
        XCTAssertEqual(FocusRecipe.outline(target: .buttonDestructive, origin: .keyboard, highContrast: true, frame: frame, radius: 8), .init(frame: CGRect(x: 17, y: 17, width: 126, height: 42), radius: 11, strokeWidth: 2, token: "foreground"))
        XCTAssertEqual(FocusRecipe.outline(target: .box, origin: .keyboard, highContrast: false, frame: frame, radius: 0)?.radius, 0)
        XCTAssertEqual(FocusRecipe.outline(target: .row, origin: .keyboard, highContrast: false, frame: frame, radius: 6), .init(frame: frame, radius: 6, strokeWidth: 1, token: "ring"), "a list row's outline sits inside its edge")
        XCTAssertNil(FocusRecipe.outline(target: .field, origin: .autofocus, highContrast: false, frame: frame, radius: 8))
        XCTAssertNil(FocusRecipe.outline(target: .field, origin: .pointer, highContrast: false, frame: frame, radius: 8))
        XCTAssertEqual(FocusRecipe.marker(target: .row, selected: true, rtl: true, frame: frame), .init(frame: CGRect(x: 137, y: 20, width: 3, height: 36), token: "primary"))
        XCTAssertNil(FocusRecipe.marker(target: .box, selected: true, rtl: false, frame: frame))
    }
}
