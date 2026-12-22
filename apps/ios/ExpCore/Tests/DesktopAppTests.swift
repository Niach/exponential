import XCTest

@testable import ExpCore

/// #EXP-2919: the cases of `apps/web/src/lib/device-merge.test.ts`.
final class DesktopAppTests: XCTestCase {
    func testAServiceBesideTheDesktopAppCountsAsADesktop() {
        XCTAssertTrue(DesktopApp.isOn(kind: "desktop", caps: []))
        XCTAssertTrue(DesktopApp.isOn(kind: "server", caps: ["desktop-app"]))
        XCTAssertFalse(DesktopApp.isOn(kind: "server", caps: ["ci-runner"]))
        XCTAssertFalse(DesktopApp.isOn(kind: "phone", caps: ["desktop-app"]))
        XCTAssertTrue(DesktopApp.isOn(kind: "server", capsJSON: #"["acp","desktop-app"]"#))
        XCTAssertFalse(DesktopApp.isOn(kind: "server", capsJSON: nil))
        XCTAssertEqual(DesktopApp.pickerKind("server", caps: ["desktop-app"]), "desktop")
        XCTAssertEqual(DesktopApp.pickerKind("server", capsJSON: "[]"), "server")
    }
}
