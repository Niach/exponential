import XCTest
import SwiftUI
@testable import ExponentialUI
import ExponentialUIPrimitives

/// #EXP-2421: the painter hands the primitives the theme's sans and type
/// scale, and draws the web's keyboard focus ring (3 pt, `ring` at 50 %; a
/// destructive Button in `destructive` at 20 % light / 40 % dark).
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

    func testFocusRingIsTheWebs() {
        XCTAssertEqual(FocusRing.width, 3)
        XCTAssertEqual(FocusRing.ringOpacity, 0.5)
        XCTAssertEqual(FocusRing.color(ring: .blue, destructive: .red, ink: .white, destructiveButton: false, mode: .dark), Color.blue.opacity(0.5))
        XCTAssertEqual(FocusRing.color(ring: nil, destructive: .red, ink: .white, destructiveButton: false, mode: .light), Color.white.opacity(0.5))
        XCTAssertEqual(FocusRing.color(ring: .blue, destructive: .red, ink: .white, destructiveButton: true, mode: .light), Color.red.opacity(0.2))
        XCTAssertEqual(FocusRing.color(ring: .blue, destructive: .red, ink: .white, destructiveButton: true, mode: .dark), Color.red.opacity(0.4))
    }
}
