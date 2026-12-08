import XCTest
import SwiftUI
@testable import ExponentialUI

/// #EXP-2533: a `Chip` (or `Badge`) in a `Row`'s trailing slot sits on the
/// row's centre line with the real SwiftUI measure, as on web, Android and
/// desktop, not against the row's top (the Chip's own `alignSelf: flex-start`
/// now applies inside the Row's centred `trailing` wrapper).
@MainActor
final class RowTrailingChipTests: XCTestCase {
    func testATrailingChipAndBadgeAreCentredInTheirRows() throws {
        for theme in ["exponential", "neutral"] {
            let m = try makeModel("chip-row", theme: theme)
            try m.setNested(json: """
            {"id": "root", "component": "Stack", "props": {"direction": "vertical", "gap": "none", "align": "stretch"}, "children": [
              {"id": "r1", "component": "Row", "props": {"title": "ci"}, "slots": {"trailing": {"id": "c1", "component": "Chip", "props": {"label": "Passing", "dot": "$color.success"}}}},
              {"id": "r2", "component": "Row", "props": {"title": "nightly", "subtitle": "main · 0123456"}, "slots": {"trailing": {"id": "c2", "component": "Chip", "props": {"label": "Failing", "dot": "$color.destructive"}}}},
              {"id": "r3", "component": "Row", "props": {"title": "Inbox"}, "slots": {"trailing": {"id": "b3", "component": "Badge", "props": {"text": "3"}}}}
            ]}
            """)
            for (row, chip) in [("r1", "c1"), ("r2", "c2"), ("r3", "b3")] {
                let r = m.frame(try XCTUnwrap(m.index(of: row)))
                let c = m.frame(try XCTUnwrap(m.index(of: chip)))
                XCTAssertGreaterThan(c.height, 0, "\(theme) \(chip)")
                XCTAssertLessThan(c.height, r.height, "\(theme) \(chip) is shorter than its row")
                XCTAssertEqual(c.midY, r.midY, accuracy: 0.5, "\(theme) \(chip) centred in \(row): \(c) in \(r)")
            }
        }
    }
}
