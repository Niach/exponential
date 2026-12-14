import XCTest

/// #EXP-2746: the phone runner end to end against a LOCAL stack, by hand
/// only: skipped unless `EXP_E2E_SESSION` (the `EXP_UITEST_SESSION` JSON
/// for the stack's demo account; pass it as TEST_RUNNER_EXP_E2E_SESSION) is
/// set. Turns This phone on, downloads `EXP_E2E_MODEL` (default Qwen 3.5
/// 0.8B) through the consent dialog, waits for Ready, then keeps the app in
/// front until `EXP_E2E_DONE` (a file path) exists, so a session started
/// from the web runs here.
final class PhoneRunnerE2ETests: XCTestCase {
    @MainActor
    func testRunsASessionFromTheWeb() throws {
        let env = ProcessInfo.processInfo.environment
        guard let session = env["EXP_E2E_SESSION"], !session.isEmpty else {
            throw XCTSkip("EXP_E2E_SESSION is not set (a local stack's session)")
        }
        let model = env["EXP_E2E_MODEL"] ?? "Qwen 3.5 0.8B"
        let done = env["EXP_E2E_DONE"] ?? "/tmp/exp-e2e-done"

        let app = XCUIApplication()
        // No reset: the phone keeps its device id and its models between runs.
        app.launchArguments = ["-uiTesting"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = session
        app.launch()

        let more = app.buttons["tab-more"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 60), "no More tab")
        more.tap()
        let settings = app.buttons.matching(NSPredicate(format: "identifier == 'more-menu-row' AND label ==[c] 'Settings'")).firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout: 10), "no Settings row")
        settings.tap()

        let run = app.descendants(matching: .any)["this-phone-run"].firstMatch
        for _ in 0..<12 where !(run.exists && run.isHittable) { app.swipeUp() }
        XCTAssertTrue(run.waitForExistence(timeout: 10), "no This phone section")
        let toggle = run.switches.firstMatch.exists ? run.switches.firstMatch : run
        if (toggle.value as? String) != "1" { toggle.tap() }
        attach(app, "this-phone-on")

        let row = app.buttons.matching(NSPredicate(format: "label == %@", model)).firstMatch
        for _ in 0..<8 where !(row.exists && row.isHittable && row.frame.maxY < app.frame.maxY - 160) { app.swipeUp() }
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no \(model) row")
        // The row's own Download (each row has one, at the row's height).
        let downloads = app.buttons.matching(NSPredicate(format: "label ==[c] 'Download'")).allElementsBoundByIndex
        let download = downloads.first { abs($0.frame.midY - row.frame.midY) < 30 }
        // Already downloaded (an earlier run): nothing to consent to.
        if let download {
            download.tap()
            attach(app, "consent")
            let confirm = app.alerts.buttons["Download"].firstMatch
            XCTAssertTrue(confirm.waitForExistence(timeout: 10), "no consent dialog")
            confirm.tap()
        }

        let ready = app.staticTexts["Ready"].firstMatch
        XCTAssertTrue(ready.waitForExistence(timeout: 20 * 60), "never Ready")
        attach(app, "ready")

        let end = Date().addingTimeInterval(30 * 60)
        var shots = 0
        while Date() < end, !FileManager.default.fileExists(atPath: done) {
            sleep(10)
            shots += 1
            if shots % 6 == 0 { attach(app, "waiting-\(shots / 6)") }
        }
    }

    @MainActor
    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
