import XCTest
@testable import ExponentialUI

/// #EXP-2220: a Table cell breaks a word wider than its column inside the
/// word (the web's `overflow-wrap: anywhere`, Compose's line breaker), where
/// the measured lines keep it whole; a `truncate` column stays one line.
final class TableCellWrapTests: XCTestCase {
    let ts = TextStyle(fontSize: 14, fontWeight: 400, lineHeight: 20, fontFamily: "Inter")

    func testAnOverlongWordBreaksInsideTheWord() {
        TextFonts.install(nil)
        let limit = TextShaper.width("Performanc", ts) + 1
        XCTAssertEqual(TextShaper.lines("Performance", ts, wrap: limit), ["Performance"])
        let lines = TextShaper.lines("Performance", ts, wrap: limit, anywhere: true)
        XCTAssertEqual(lines, ["Performanc", "e"])
        // The last piece shares its line with what follows; a word that fits
        // still wraps whole.
        XCTAssertEqual(TextShaper.lines("Performance a b", ts, wrap: limit, anywhere: true), ["Performanc", "e a b"])
        XCTAssertEqual(TextShaper.lines("Mobile Sync", ts, wrap: limit, anywhere: true), TextShaper.lines("Mobile Sync", ts, wrap: limit))
        for line in TextShaper.lines("Supercalifragilistic", ts, wrap: 30, anywhere: true) {
            XCTAssertLessThanOrEqual(TextShaper.width(line, ts), 30.5)
        }
    }

    func testATruncateColumnStaysOneLine() {
        XCTAssertEqual(TextLeaf.shown("Performance", ts, width: 40, clamp: 1, anywhere: true), ["Performance"])
        XCTAssertEqual(TextLeaf.shown("Performance", ts, width: TextShaper.width("Performanc", ts) + 1, clamp: nil, anywhere: true), ["Performanc", "e"])
    }
}
