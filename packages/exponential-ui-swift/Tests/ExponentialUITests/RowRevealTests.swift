import XCTest
import ExponentialUICore
@testable import ExponentialUI

/// #EXP-2685: `fixtures/row-reveal.json` replayed through `SurfaceModel`
/// (the core hides a reveal Row's controls as `display: none`, the painter
/// reads it as `invisible`), plus the pointer and keyboard on the model:
/// a hover shows the gear, Tab lands on the row then its gear, a hidden
/// gear is no Tab stop, an open Menu keeps its trigger.
@MainActor
final class RowRevealTests: XCTestCase {
    private func model(_ tree: JSONValue) throws -> SurfaceModel {
        let m = try makeModel("reveal", theme: "exponential", mode: .light, width: 480)
        m.setViewport(width: 480, height: 900)
        try m.setNested(json: tree.json)
        return m
    }

    private func shown(_ m: SurfaceModel, _ id: String) -> Bool {
        guard let i = m.byId[id] else { return false }
        return !m.inDisplayNone(i)
    }

    func testEveryRowRevealCaseReplays() throws {
        try XCTSkipUnless(Fixtures.available())
        let cases = try Fixtures.json("row-reveal.json")["cases"]?.array ?? []
        XCTAssertGreaterThanOrEqual(cases.count, 7)
        for c in cases {
            let name = c["name"]?.string ?? "?"
            let m = try model(c["tree"]!)
            for step in c["steps"]?.array ?? [] {
                if let forced = step["forced"]?.object {
                    _ = m.setForcedStates(forced.mapValues { ($0.array ?? []).compactMap(\.string) })
                }
                if let h = step["host"] {
                    _ = m.surface.setStates(id: h["id"]?.string ?? "", states: (h["states"]?.array ?? []).compactMap(\.string))
                    m.invalidate(structure: false)
                }
            }
            for id in (c["expect"]?["shown"]?.array ?? []).compactMap(\.string) {
                XCTAssertNotNil(m.byId[id], "\(name): no node \(id)")
                XCTAssertTrue(shown(m, id), "\(name): \(id) shown")
            }
            for id in (c["expect"]?["hidden"]?.array ?? []).compactMap(\.string) {
                XCTAssertNotNil(m.byId[id], "\(name): no node \(id)")
                XCTAssertFalse(shown(m, id), "\(name): \(id) hidden")
            }
        }
    }

    func testThePointerAndTheKeyboardRevealLikeTheWeb() throws {
        try XCTSkipUnless(Fixtures.available())
        let tree = try XCTUnwrap(Fixtures.json("row-reveal.json")["cases"]?.array?.first?["tree"])
        let m = try model(tree)
        XCTAssertFalse(shown(m, "s_gear"))
        m.setHover(id: "s", true)
        XCTAssertTrue(shown(m, "s_gear") && shown(m, "s_dot"), "hovered")
        m.setHover(id: "s", false)
        XCTAssertFalse(shown(m, "s_gear"), "the pointer left")
        m.setHover(id: "d", true)
        XCTAssertTrue(shown(m, "d_gear") && !shown(m, "d_mark"), "swapped")
        m.setHover(id: "d", false)

        // Tab: the row, then its gear, then the next row; Shift+Tab: back on
        // the row (its hidden gear is no stop).
        var at: String?
        for _ in 0..<12 where at != "s" {
            at = m.focusNext().flatMap { m.node($0)?.id }
        }
        XCTAssertEqual(at, "s", "Tab reaches the row")
        XCTAssertTrue(shown(m, "s_gear"), "the keyboard on the row")
        XCTAssertEqual(m.focusNext().flatMap { m.node($0)?.id }, "s_gear")
        XCTAssertTrue(shown(m, "s_gear"), "the keyboard on the gear")
        XCTAssertEqual(m.focusNext().flatMap { m.node($0)?.id }, "t")
        XCTAssertFalse(shown(m, "s_gear"), "Tab left the row")
        XCTAssertEqual(m.focusNext(backwards: true).flatMap { m.node($0)?.id }, "s")
        m.blur()

        // An open Menu keeps its trigger with the pointer gone.
        m.setHover(id: "t", true)
        m.setOpen("t_more", true)
        m.invalidate(structure: true)
        m.setHover(id: "t", false)
        XCTAssertTrue(shown(m, "t_more"), "the open Menu holds the reveal")
        m.setOpen("t_more", false)
        m.invalidate(structure: true)
        XCTAssertFalse(shown(m, "t_more"))
    }
}
