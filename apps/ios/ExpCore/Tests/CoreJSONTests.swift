import Foundation
import XCTest
@testable import ExpCore

// #EXP-2453: `CardJSON(coreJSON:)` (the core's trees, parsed from bytes) gives
// exactly what `CardJSON(jsonText:)` (`JSONSerialization`) gives, over every
// contract fixture and the escapes a tree can carry. One known difference:
// `JSONSerialization` drops a string's LEADING U+FEFF (it reads it as a byte
// order mark); the core keeps it, as JSON says.
final class CoreJSONTests: XCTestCase {
    private func dropLeadingBOM(_ value: CardJSON?) -> CardJSON? {
        switch value {
        case let .string(text)?: .string(text.hasPrefix("\u{FEFF}") ? String(text.dropFirst()) : text)
        case let .array(items)?: .array(items.map { dropLeadingBOM($0)! })
        case let .object(fields)?: .object(fields.mapValues { dropLeadingBOM($0)! })
        default: value
        }
    }

    func testEveryFixtureParsesAsJSONSerialization() throws {
        let dir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures")
        let files = try XCTUnwrap(FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil))
            .compactMap { $0 as? URL }.filter { $0.pathExtension == "json" }
        XCTAssertGreaterThan(files.count, 50)
        for file in files {
            let text = try String(contentsOf: file, encoding: .utf8)
            XCTAssertEqual(dropLeadingBOM(CardJSON(coreJSON: text)), CardJSON(jsonText: text), file.lastPathComponent)
        }
    }

    func testEscapesNumbersAndRejects() {
        for text in [
            #"{"a":"x\"y\\z\/\b\f\n\r\t\u00e9\ud83d\ude00 é","n":[0,-1,1.5,2e3,-0.25E-2],"b":[true,false,null],"e":{},"l":[]}"#,
            " [ 1 , \"two\" ] ", "\"🙂\"", "3",
        ] {
            XCTAssertEqual(CardJSON(coreJSON: text), CardJSON(jsonText: text), text)
            XCTAssertNotNil(CardJSON(coreJSON: text), text)
        }
        for bad in ["", "{", "[1,]x", "{\"a\" 1}", "tru", "\"\\q\"", "[1] 2"] {
            XCTAssertNil(CardJSON(coreJSON: bad), bad)
        }
    }
}
