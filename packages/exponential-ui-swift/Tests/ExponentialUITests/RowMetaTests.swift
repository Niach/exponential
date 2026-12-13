import XCTest
import ExponentialUICore
@testable import ExponentialUI

/// #EXP-2202: `fixtures/row-meta.json` replayed through `SurfaceModel` with
/// the real text measurer: a Row's `meta` keeps its natural width at a
/// phone width (a long title or subtitle takes the ellipsis) and ends
/// inside the row.
@MainActor
final class RowMetaTests: XCTestCase {
    private func model(_ tree: JSONValue, width: CGFloat) throws -> SurfaceModel {
        let m = try makeModel("row-meta", theme: "exponential", mode: .dark, width: width)
        try m.setNested(json: tree.json)
        return m
    }

    func testEveryRowMetaCaseReplays() throws {
        try XCTSkipUnless(Fixtures.available())
        let fixture = try Fixtures.json("row-meta.json")
        let wide = CGFloat(fixture["wide"]?.number ?? 1200)
        let cases = fixture["cases"]?.array ?? []
        XCTAssertGreaterThanOrEqual(cases.count, 3)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let width = CGFloat(c["width"]?.number ?? 390)
            let narrow = try model(c["tree"]!, width: width)
            let natural = try model(c["tree"]!, width: wide)
            let row = narrow.frame(try XCTUnwrap(narrow.index(of: c["row"]?.string ?? ""), "\(name): no row"))
            for id in (c["natural"]?.array ?? []).compactMap(\.string) {
                let at = narrow.frame(try XCTUnwrap(narrow.index(of: id), "\(name): no node \(id)"))
                let free = natural.frame(try XCTUnwrap(natural.index(of: id), "\(name): no node \(id) at \(wide)"))
                XCTAssertEqual(at.width, free.width, accuracy: 0.5, "\(name): \(id) keeps its natural width")
                XCTAssertLessThanOrEqual(at.maxX, row.maxX + 0.5, "\(name): \(id) ends inside the row")
            }
            // #EXP-2622: `sameEnd` pairs end at the same inline position.
            for pair in (c["sameEnd"]?.array ?? []).map({ ($0.array ?? []).compactMap(\.string) }) where pair.count == 2 {
                let a = narrow.frame(try XCTUnwrap(narrow.index(of: pair[0]), "\(name): no node \(pair[0])"))
                let b = narrow.frame(try XCTUnwrap(narrow.index(of: pair[1]), "\(name): no node \(pair[1])"))
                XCTAssertEqual(a.maxX, b.maxX, accuracy: 0.5, "\(name): \(pair[0]) ends where \(pair[1]) does")
            }
        }
    }
}
