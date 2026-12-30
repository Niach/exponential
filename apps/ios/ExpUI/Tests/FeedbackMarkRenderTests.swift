import ExpCore
import SwiftUI
import XCTest
@testable import ExpUI

// EXP-1259 D8.4: the mark's pixels. The loop's phase 0 is the faint logo alone, so a
// mark that does not move (Reduce Motion, `animated: false`, a capture, a
// timeline frozen on its first frame) must paint the static logo instead.
@MainActor
final class FeedbackMarkRenderTests: XCTestCase {
    private static let size: CGFloat = 100

    /// Solid pixels of a view, rendered at 1x. ImageRenderer now and then
    /// hands back a blank image for a Canvas (release-suite run 47663299703);
    /// a blank render is drawn again, up to three times.
    private func solidPixels(_ view: some View) throws -> Int {
        var solid = 0
        for _ in 0..<3 {
            solid = try renderSolidPixels(view)
            if solid > 0 { break }
        }
        return solid
    }

    private func renderSolidPixels(_ view: some View) throws -> Int {
        let renderer = ImageRenderer(content: view.frame(width: Self.size, height: Self.size))
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        let width = image.width
        let height = image.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let context = try XCTUnwrap(CGContext(
            data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return stride(from: 3, to: bytes.count, by: 4).filter { bytes[$0] >= 128 }.count
    }

    func testPhaseZeroIsTheFaintLogoAlone() throws {
        XCTAssertEqual(try solidPixels(MarkCanvas(color: .white, spans: FeedbackStates.Mark.spans(phase: 0))), 0)
    }

    func testANonAnimatingMarkIsTheStaticLogo() throws {
        let logo = try solidPixels(MarkCanvas(color: .white))
        // Both blades: about a third of the square.
        XCTAssertGreaterThan(logo, 2500)
        XCTAssertLessThan(logo, 4500)
        XCTAssertEqual(try solidPixels(FeedbackMark(size: Self.size, animated: false)), logo)
    }

    /// A snapshot of an animating mark is its first frame, which is the loop
    /// at rest: the static logo, never the faint track alone.
    func testTheAnimatedMarksFirstFrameIsTheStaticLogo() throws {
        let logo = try solidPixels(MarkCanvas(color: .white))
        XCTAssertEqual(try solidPixels(FeedbackMark(size: Self.size)), logo)
    }
}
