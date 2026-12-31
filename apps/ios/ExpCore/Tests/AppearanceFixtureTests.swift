@testable import ExpCore
import Foundation
import XCTest

// #EXP-2976: packages/domain-contract/fixtures/appearance.json, the setting's
// constants, every mode case and every ink case.
final class AppearanceFixtureTests: XCTestCase {
    private struct Fixture: Decodable {
        struct Option: Decodable { let value: String; let label: String }
        struct NearWhite: Decodable { let min: Int; let spread: Int }
        struct Ink: Decodable { let contrast: Double; let stepPercent: Int; let nearWhite: NearWhite }
        struct TestIds: Decodable { let row: String; let option: String }
        struct ModeCase: Decodable { let stored: String?; let systemDark: Bool; let choice: String; let mode: String }
        struct InkCase: Decodable { let hex: String; let light: String? }
        let storageKey: String
        let label: String
        let options: [Option]
        let `default`: String
        let available: [String: Bool]
        let testIds: TestIds
        let ink: Ink
        let modeCases: [ModeCase]
        let inkCases: [InkCase]
    }

    private func fixture() throws -> Fixture {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/appearance.json")
        return try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }

    func testTheConstants() throws {
        let f = try fixture()
        XCTAssertEqual(Appearance.storageKey, f.storageKey)
        XCTAssertEqual(Appearance.label, f.label)
        XCTAssertEqual(Appearance.allCases.map(\.rawValue), f.options.map(\.value))
        XCTAssertEqual(Appearance.allCases.map(\.label), f.options.map(\.label))
        XCTAssertEqual(Appearance.parse(nil).rawValue, f.default)
        XCTAssertEqual(Appearance.available, f.available["ios"])
        XCTAssertEqual(Appearance.rowTestId, f.testIds.row)
        for choice in Appearance.allCases {
            XCTAssertEqual(choice.optionTestId, f.testIds.option.replacingOccurrences(of: "{value}", with: choice.rawValue))
        }
        XCTAssertEqual(Appearance.inkContrast, f.ink.contrast)
        XCTAssertEqual(Appearance.inkStepPercent, f.ink.stepPercent)
        XCTAssertEqual(Appearance.nearWhiteMin, f.ink.nearWhite.min)
        XCTAssertEqual(Appearance.nearWhiteSpread, f.ink.nearWhite.spread)
    }

    func testTheModeCases() throws {
        let cases = try fixture().modeCases
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let choice = Appearance.parse(c.stored)
            XCTAssertEqual(choice.rawValue, c.choice, "\(c)")
            XCTAssertEqual(choice.isLight(systemDark: c.systemDark) ? "light" : "dark", c.mode, "\(c)")
        }
    }

    func testTheInkCases() throws {
        let cases = try fixture().inkCases
        XCTAssertFalse(cases.isEmpty)
        for c in cases { XCTAssertEqual(Appearance.inkOnLight(c.hex), c.light, c.hex) }
    }
}
