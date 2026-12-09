import Foundation
import XCTest
@testable import ExpCore

// #EXP-2583: fixtures/board-flow.json `viewCases`, the Flow page's genUI tree
// node for node like web's `boardFlowTree`.
final class BoardFlowViewTests: XCTestCase {
    func testTreesAreWebs() throws {
        let fixture = try ciFixture("board-flow.json")
        let cases = try XCTUnwrap(fixture["viewCases"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(cases.count, 3)
        for c in cases {
            let flow = try JSONDecoder().decode(
                [BoardFlowView.Week].self, from: try JSONSerialization.data(withJSONObject: try XCTUnwrap(c["flow"]))
            )
            let tree = BoardFlowView.tree(
                flow, weeks: try XCTUnwrap(c["weeks"] as? Int), phone: c["phone"] as? Bool ?? false
            )
            XCTAssertEqual(try XCTUnwrap(CardJSON(any: c["tree"])), tree, c["name"] as? String ?? "")
        }
    }

    func testConstantsAreTheFixtures() throws {
        let fixture = try ciFixture("board-flow.json")
        XCTAssertEqual(fixture["weekOptions"] as? [Int], BoardFlowView.weekOptions)
        XCTAssertEqual(fixture["defaultWeeks"] as? Int, BoardFlowView.defaultWeeks)
        XCTAssertEqual(fixture["chartHeight"] as? Int, BoardFlowView.chartHeight)
        XCTAssertEqual(fixture["phoneLabelEvery"] as? Int, BoardFlowView.phoneLabelEvery)
        XCTAssertEqual(fixture["months"] as? [String], BoardFlowView.months)
        XCTAssertEqual((fixture["events"] as? [String: String])?["weeks"], BoardFlowView.Events.weeks)
        let copy = try XCTUnwrap(fixture["copy"] as? [String: String])
        XCTAssertEqual(copy["title"], BoardFlowView.Copy.title)
        XCTAssertEqual(copy["weeks"], BoardFlowView.Copy.weeks)
        XCTAssertEqual(copy["created"], BoardFlowView.Copy.created)
        XCTAssertEqual(copy["closed"], BoardFlowView.Copy.closed)
        XCTAssertEqual(copy["open"], BoardFlowView.Copy.open)
    }

    func testWeeksEvent() {
        XCTAssertEqual(BoardFlowView.weeks(from: ["value": .string("26")]), 26)
        XCTAssertNil(BoardFlowView.weeks(from: ["value": .string("7")]))
        XCTAssertNil(BoardFlowView.weeks(from: nil))
    }
}
