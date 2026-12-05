import SwiftUI
import UIKit
import XCTest
@testable import ExpUI

// EXP-2426: the call sites that swapped a system `ProgressView` for
// `InlineSpinner` keep its box and its untinted colour.
@MainActor
final class InlineSpinnerParityTests: XCTestCase {
    private func fit(_ view: some View) -> CGSize {
        UIHostingController(rootView: view.fixedSize()).sizeThatFits(in: CGSize(width: 500, height: 500))
    }

    func testTheSizesAreTheProgressViewBoxes() {
        let compact = CGSize(width: InlineSpinner.compact, height: InlineSpinner.compact)
        let regular = CGSize(width: InlineSpinner.regular, height: InlineSpinner.regular)
        XCTAssertEqual(fit(ProgressView().controlSize(.mini)), compact)
        XCTAssertEqual(fit(ProgressView().controlSize(.small)), compact)
        XCTAssertEqual(fit(ProgressView().controlSize(.regular)), regular)
        XCTAssertEqual(fit(InlineSpinner(size: InlineSpinner.compact)), compact)
        XCTAssertEqual(fit(InlineSpinner(size: InlineSpinner.regular)), regular)
    }

    func testTheSystemColorIsTheUntintedIndicatorColor() {
        let dark = UITraitCollection(userInterfaceStyle: .dark)
        XCTAssertEqual(
            UIColor(InlineSpinner.systemColor).resolvedColor(with: dark),
            UIActivityIndicatorView(style: .medium).color.resolvedColor(with: dark)
        )
    }
}
