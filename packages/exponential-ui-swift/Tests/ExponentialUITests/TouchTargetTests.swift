import XCTest
import SwiftUI
@testable import ExponentialUI

/// #EXP-2303 (catalog/layout.json `touchTarget`, fixtures/touch-targets.json):
/// on a phone an interactive control smaller than 44 pt keeps its painted
/// box and is HIT over 44 on each short axis, centred (the content shape);
/// a wide surface keeps the box's own shape.
@MainActor
final class TouchTargetTests: XCTestCase {
    /// fixtures/touch-targets.json: `touchHitArea` per case, the target and
    /// the exempt components are the fixture's.
    func testTouchTargetsFixture() throws {
        let fixture = try Fixtures.json("touch-targets.json")
        XCTAssertEqual(fixture["target"]?.number.map { CGFloat($0) }, touchTargetSize)
        XCTAssertEqual((fixture["exempt"]?.array ?? []).compactMap(\.string), touchTargetExempt)
        let cases = fixture["cases"]?.array ?? []
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]?.string ?? ""
            let form = try XCTUnwrap(c["formFactor"]?.string.flatMap(SurfaceSettings.FormFactor.init(rawValue:)), name)
            let got = touchHitArea(width: CGFloat(c["width"]?.number ?? 0), height: CGFloat(c["height"]?.number ?? 0), formFactor: form)
            let want = c["expected"]?.object.map { TouchOutsets(horizontal: CGFloat($0["horizontal"]?.number ?? -1), vertical: CGFloat($0["vertical"]?.number ?? -1)) }
            XCTAssertEqual(got, want, name)
        }
    }

    /// The mirrored target equals `catalog/layout.json` (generated).
    func testTouchTargetIsTheLayoutJson() throws {
        let generated = try String(contentsOf: Fixtures.dir.deletingLastPathComponent().appendingPathComponent("generated/ExponentialUICatalog.generated.swift"), encoding: .utf8)
        func array(_ name: String) -> [String] {
            guard let line = generated.split(separator: "\n").first(where: { $0.contains("static let \(name):") }), let eq = line.firstIndex(of: "=") else { return [] }
            return (JSONValue.parse(String(line[line.index(after: eq)...]).trimmingCharacters(in: .whitespaces)).array ?? []).compactMap(\.string)
        }
        let layout = Dictionary(uniqueKeysWithValues: zip(array("layoutConstantNames"), array("layoutConstantValues"))).compactMapValues(Double.init)
        XCTAssertEqual(layout["touchTarget"].map { CGFloat($0) }, touchTargetSize)
    }

    /// A 72×32 Button: on a phone its content shape is 72×44, centred (6 pt
    /// above and below); on a wide surface it is the box's own shape.
    func testTheShapeGrowsOnAPhoneOnly() {
        let box = CGRect(x: 0, y: 0, width: 72, height: 32)
        let base = RoundedRectangle(cornerRadius: 6)
        let phone = TouchTargetShape(base: base, outsets: touchHitArea(width: 72, height: 32, formFactor: .phone)).path(in: box)
        XCTAssertEqual(phone.boundingRect, CGRect(x: 0, y: -6, width: 72, height: 44))
        XCTAssertTrue(phone.contains(CGPoint(x: 36, y: -5)))
        XCTAssertTrue(phone.contains(CGPoint(x: 1, y: 37)), "the grown rect, not the box's rounded corner")
        XCTAssertFalse(phone.contains(CGPoint(x: 36, y: -7)))
        let wide = TouchTargetShape(base: base, outsets: touchHitArea(width: 72, height: 32, formFactor: .wide)).path(in: box)
        XCTAssertEqual(wide, base.path(in: box))
        XCTAssertEqual(wide.boundingRect, box)
    }

    /// Another control's painted box is a direct hit: the grown area gives
    /// it up, the control's own box stays whole.
    func testAnotherControlWinsOverTheGrownArea() {
        let box = CGRect(x: 0, y: 0, width: 72, height: 32)
        // The next row 2 pt below.
        let next = CGRect(x: 0, y: 34, width: 72, height: 32)
        let path = TouchTargetShape(base: Rectangle(), outsets: TouchOutsets(horizontal: 0, vertical: 6), exclusions: [next]).path(in: box)
        XCTAssertTrue(path.contains(CGPoint(x: 36, y: 33)), "the gap is still this control's")
        XCTAssertFalse(path.contains(CGPoint(x: 36, y: 36)), "the next control's box is its own")
        XCTAssertTrue(path.contains(CGPoint(x: 36, y: -5)))
        XCTAssertTrue(path.contains(CGPoint(x: 36, y: 16)))
    }

    /// The form factor: the host's when set, else phone below the theme's
    /// `$breakpoint.md` (768), else wide (src/style.ts `formFactorOf`).
    func testTheFormFactor() throws {
        XCTAssertEqual(ThemeHandle.builtin("exponential")?.breakpoint("md"), 768)
        let phone = try makeModel(width: 390)
        XCTAssertEqual(phone.formFactor, .phone)
        let wide = try makeModel(width: 1024)
        XCTAssertEqual(wide.formFactor, .wide)
        var s = wide.settings
        s.formFactor = .phone
        wide.setSettings(s)
        XCTAssertEqual(wide.formFactor, .phone, "the host's form factor wins")
    }

    /// A pressable Button on a phone gets the grown shape; on a wide
    /// surface (the same box) none.
    func testAPressableButtonGrowsOnAPhone() throws {
        let surface = #"{"id":"root","component":"Stack","children":[{"id":"b","component":"Button","props":{"label":"Save","size":"sm"},"on":{"press":{"event":{"name":"save"}}}}]}"#
        for (width, grows) in [(CGFloat(390), true), (CGFloat(1024), false)] {
            let m = try makeModel(width: width)
            try m.setNested(json: surface)
            let i = try XCTUnwrap(m.index(of: "b"))
            let size = m.frame(i).size
            XCTAssertLessThan(size.height, 44)
            let shape = m.touchShape(i, size: size, base: Rectangle())
            XCTAssertEqual(shape.outsets != nil, grows, "\(width)")
            if grows { XCTAssertEqual(shape.path(in: CGRect(origin: .zero, size: size)).boundingRect.height, 44, accuracy: 0.001) }
        }
    }
}
