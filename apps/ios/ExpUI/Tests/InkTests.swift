import SwiftUI
import UIKit
import XCTest
@testable import ExpUI

/// #EXP-2976: every colour is one value that resolves by the trait it is drawn under.
final class InkTests: XCTestCase {
    private let light = UITraitCollection(userInterfaceStyle: .light)
    private let dark = UITraitCollection(userInterfaceStyle: .dark)

    private func hex(_ color: UIColor, _ traits: UITraitCollection) -> String {
        var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
        color.resolvedColor(with: traits).getRed(&r, green: &g, blue: &b, alpha: &a)
        return String(format: "%02x%02x%02x/%.2f", Int((r * 255).rounded()), Int((g * 255).rounded()), Int((b * 255).rounded()), a)
    }

    func testInkResolvesPerLook() {
        XCTAssertEqual(hex(.ink, dark), "ffffff/1.00")
        XCTAssertEqual(hex(.ink, light), "0a0a0a/1.00")
        XCTAssertEqual(hex(.ink(0.5), dark), "ffffff/0.50")
        XCTAssertEqual(hex(.ink(0.5), light), "0a0a0a/0.62")
    }

    /// Through SwiftUI and back (chips, attributed strings) it stays one value.
    func testDynamicSurvivesConversion() {
        let color = UIColor(Color(hex: "#eab308")!)
        XCTAssertEqual(hex(color, dark), "eab308/1.00")
        XCTAssertNotEqual(hex(color, light), "eab308/1.00")
        let token = UIColor(Color(dark: .white, light: .black))
        XCTAssertEqual(hex(token, dark), "ffffff/1.00")
        XCTAssertEqual(hex(token, light), "000000/1.00")
    }

    /// Attributed strings compare colours: an equal ink must stay equal, or a
    /// decorator that rewrites on a difference never settles.
    func testSameColourIsEqual() {
        XCTAssertEqual(UIColor.ink(0.7), UIColor.ink(0.7))
        XCTAssertEqual(Color(hex: "#3b82f6"), Color(hex: "#3b82f6"))
        XCTAssertEqual(UIColor(Color(hex: "#3b82f6")!), UIColor(Color(hex: "#3b82f6")!))
        XCTAssertEqual(Color.ink(0.7), Color.ink(0.7))
    }

    func testPlainNearWhiteTurnsToInk() {
        XCTAssertEqual(hex(UIColor(Color(hex: "#fafafa")!), light), "0a0a0a/1.00")
    }
}

/// A colour as one look draws it.
extension UIColor {
    var inDark: UIColor { resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark)) }
    var inLight: UIColor { resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)) }
}
