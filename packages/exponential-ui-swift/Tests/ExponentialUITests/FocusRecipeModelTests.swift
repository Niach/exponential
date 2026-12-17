import XCTest
@testable import ExponentialUI

/// #EDE-301: which focus rings (`FocusRecipe`): Tab rings a field, a tap or
/// a programmatic focus does not; a selected Row root carries the marker.
@MainActor
final class FocusRecipeModelTests: XCTestCase {
    func testOnlyTabRingsAField() throws {
        let m = try makeModel(fixed: true)
        _ = try m.setNested(json: #"{"id":"root","component":"Box","style":{"display":"flex","flexDirection":"column"},"children":[{"id":"b","component":"Button","props":{"label":"B"}},{"id":"inp","component":"Input","props":{"label":"Name"}}]}"#)
        let field = try XCTUnwrap(m.focusOrder().compactMap { m.node($0) }.first { $0.isTextField })
        m.handleKey(key: "tab")
        XCTAssertEqual(m.focusedId, "b")
        m.handleKey(key: "tab")
        XCTAssertEqual(m.focusedId, field.id)
        XCTAssertTrue(m.focusVisible(field.id), "Tab into a field rings")
        m.fieldFocused(field.index, true)
        XCTAssertTrue(m.focusVisible(field.id), "the platform's echo keeps it")
        m.fieldFocused(field.index, false)
        XCTAssertNil(m.focusedId)
        XCTAssertTrue(m.keyboardFocus)
        m.fieldFocused(field.index, true)
        XCTAssertEqual(m.focusedId, field.id)
        XCTAssertFalse(m.focusVisible(field.id), "a tap into a field never rings")
        m.requestFocus("b", keyboard: true, visible: false)
        XCTAssertFalse(m.focusVisible("b"), "a programmatic focus never rings")
    }

    func testASelectedRowRootCarriesTheMarker() throws {
        let m = try makeModel(fixed: true)
        _ = try m.setNested(json: #"{"id":"root","component":"Box","style":{"display":"flex","flexDirection":"column"},"children":[{"id":"on","component":"Row","props":{"title":"On","selected":true,"pressable":true}},{"id":"off","component":"Row","props":{"title":"Off","pressable":true}}]}"#)
        let on = try XCTUnwrap(m.node(id: "on"))
        let off = try XCTUnwrap(m.node(id: "off"))
        XCTAssertTrue(m.rowSelected(on))
        XCTAssertFalse(m.rowSelected(off))
        XCTAssertFalse(m.nodes.filter { $0.id.hasPrefix("on.") }.contains { m.rowSelected($0) }, "only the root")
    }

    func testHighContrastFollowsTheSurface() throws {
        let m = try makeModel(fixed: true)
        XCTAssertFalse(m.highContrast)
        m.setContrast(.high)
        XCTAssertTrue(m.highContrast)
    }
}
