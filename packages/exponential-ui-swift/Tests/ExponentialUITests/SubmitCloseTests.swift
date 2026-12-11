import XCTest
import SwiftUI
import ExponentialUICore
@testable import ExponentialUI

/// `round4-contract.json` `closeOnSubmit` on SwiftUI: a valid Form submit
/// closes the nearest dismissible Dialog or Drawer; #VAPP-330: a submit that
/// calls a host function closes only once the host's FunctionOutcome came
/// back without failing, so a rollback keeps the overlay open with the
/// typed input.
@MainActor
final class SubmitCloseTests: XCTestCase {
    override func setUp() async throws {
        try XCTSkipUnless(Fixtures.available(), "fixtures not in this checkout")
    }

    /// Answers every function call with `outcome` on a later turn, running
    /// `then` only when it did not fail (`ExponentialHost`'s rule).
    private final class Answering: HostPlugin {
        let outcome: JSONValue?
        var calls: [String] = []
        var actions: [String] = []
        init(outcome: JSONValue?) { self.outcome = outcome }
        func onAction(_ event: SurfaceActionEvent) { actions.append(event.name) }
        func onFunctionCall(_ call: SurfaceFunctionCall) { calls.append(call.name) }
        func onFunctionCallThen(_ call: SurfaceFunctionCall, then: @escaping @MainActor () -> Void) {
            calls.append(call.name)
            let failed = outcome?["error"] != nil || ["deny", "not_found"].contains(outcome?["decision"]?.string ?? "")
            if !failed { Task { @MainActor in then() } }
        }
    }

    func testCloseOnSubmitWaitsForTheHostFunctionsOutcome() async throws {
        let cases = try XCTUnwrap(Fixtures.json("round4-contract.json")["closeOnSubmit"]?.array)
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"]!.string!
            let form = c["form"]!.string!
            let host = Answering(outcome: c["outcome"])
            let m = try makeModel("cs", theme: "neutral")
            m.host = host
            m.setData(path: "", value: c["data"])
            try m.setNested(json: c["input"]!.json)
            m.pass()
            XCTAssertNotNil(m.node(id: form), "\(name): the form shows")
            m.press(id: "\(form)_go")
            m.pass()
            for _ in 0..<5 { await Task.yield() }
            m.pass()
            XCTAssertEqual(host.calls.count, c["outcome"] == nil ? 0 : 1, "\(name): the host call")
            XCTAssertEqual(host.actions, c["actions"]!.array!.compactMap(\.string), "\(name): actions")
            XCTAssertEqual(m.node(id: form) != nil, c["expected"]!["overlay"]?.string == nil, "\(name): open")
            let data = JSONValue.parse(m.surface.dataJson())
            for (k, want) in c["expected"]!["data"]!.object! {
                XCTAssertEqual(data[k], want, "\(name): /\(k)")
            }
        }
    }

    #if canImport(AppKit)
    /// #VAPP-330's review picture: the rollback case after its submit (the
    /// Dialog still open, the typed input kept), painted through the macOS
    /// test runner at 3x like `VAPP289_SHOTS`. `VAPP330_SHOTS=<dir>` writes
    /// `ios-rollback.png`; unset = skipped.
    func testRollbackPicture() async throws {
        guard let dir = ProcessInfo.processInfo.environment["VAPP330_SHOTS"] else { throw XCTSkip("VAPP330_SHOTS unset") }
        let cases = try XCTUnwrap(Fixtures.json("round4-contract.json")["closeOnSubmit"]?.array)
        let c = try XCTUnwrap(cases.first { $0["outcome"]?["error"] != nil })
        let host = Answering(outcome: c["outcome"])
        let m = try makeModel("rollback", theme: "neutral", width: 390)
        m.host = host
        m.setViewport(width: 390, height: 844)
        m.setData(path: "", value: c["data"])
        try m.setNested(json: c["input"]!.json)
        m.pass()
        m.press(id: "f_go")
        for _ in 0..<5 { await Task.yield() }
        m.pass()
        XCTAssertNotNil(m.node(id: "f"), "still open")
        let root = ExponentialSurface(model: m).frame(width: 390, height: 844, alignment: .topLeading).background(m.color("background") ?? .black)
        let view = NSHostingView(rootView: root)
        view.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        view.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 390 * 3, pixelsHigh: 844 * 3, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        rep.size = view.bounds.size
        view.cacheDisplay(in: view.bounds, to: rep)
        try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("ios-rollback.png"))
    }
    #endif
}
