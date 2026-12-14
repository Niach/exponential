import SwiftUI
import UIKit
import XCTest
import ExpCore
@testable import ExpUI
import ExponentialUIPrimitives

// #EXP-2766 (team-setup.json BOARD, phones): the New team board step's
// repository choice is ONE column of `GlassChoiceTiles` at the `row` size;
// each option is a whole-row target at least 48 pt tall (the 16 pt ring with
// 6 pt padding it replaced was ~28 pt).
@MainActor
final class GlassChoiceTilesRowTests: XCTestCase {
    private func height(_ tiles: [GlassChoiceTile], size: GlassChoiceTilesSize) -> CGFloat {
        let host = UIHostingController(rootView: GlassChoiceTiles(
            tiles, selected: [0], multiple: false, columns: 1, size: size, onToggle: { _ in }
        ) { _ in EmptyView() })
        return host.sizeThatFits(in: CGSize(width: 360, height: CGFloat.greatestFiniteMagnitude)).height
    }

    func testARowIsAtLeastA48ptTarget() {
        XCTAssertGreaterThanOrEqual(height([GlassChoiceTile(label: "No code yet", hasPicture: false)], size: .row), 48)
        XCTAssertGreaterThanOrEqual(
            height([GlassChoiceTile(label: "New repository on Exponential", description: "api", hasPicture: false)], size: .row),
            48
        )
        // Four options = four rows, each ≥ 48 (the gap between them aside).
        let four = (0..<4).map { GlassChoiceTile(label: "Option \($0)", hasPicture: false) }
        XCTAssertGreaterThanOrEqual(height(four, size: .row), 4 * 48)
    }

    func testTheRowSizeIsThePhoneSpec() {
        let style = GlassChoiceTiles<EmptyView>.style(columns: 1, size: .row)
        XCTAssertEqual(style.columns, 1)
        XCTAssertEqual(style.padding, 14)
        XCTAssertEqual(style.labelLineHeight, 22)
        XCTAssertEqual(style.descriptionGap, 2)
        // The plan card keeps its own scale.
        XCTAssertEqual(GlassChoiceTiles<EmptyView>.style(columns: 2).padding, CGFloat(PlanCard.Tiles.padding))
    }
}
