import XCTest

/// #VAPP-358 (home-widgets.json APP): an app's widget on the real home screen
/// against a LOCAL stack. By hand only: skipped unless `EXP_E2E_WIDGETS` is
/// set (TEST_RUNNER_EXP_E2E_WIDGETS, the instance as
/// TEST_RUNNER_SNAPSHOT_INSTANCE_URL). The stack's demo account has one app
/// with the published widgets Walk (Done, `done` once a day), Weight (Log
/// weight, a number) and Protein (three buttons); nothing logged today.
final class AppWidgetLiveTests: XCTestCase {
    @MainActor private lazy var app = XCUIApplication()
    @MainActor private lazy var springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

    @MainActor
    func testAnAppWidgetLogsFromTheHomeScreen() throws {
        continueAfterFailure = false
        guard ProcessInfo.processInfo.environment["EXP_E2E_WIDGETS"] != nil else {
            throw XCTSkip("EXP_E2E_WIDGETS is not set (a local stack)")
        }
        let session = try XCTUnwrap(
            ScreenshotSession.payload(email: ScreenshotSeed.demoEmail, password: ScreenshotSeed.demoPassword),
            "could not sign in"
        )
        app.launchArguments = ["-uiTesting", "-uiTestingReset"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = session
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 60), "not signed in")
        XCUIDevice.shared.press(.home)

        // Small: the first widget offered (Walk). Done writes, the card says so.
        try addWidget(page: "small")
        XCTAssertTrue(text("day streak").waitForExistence(timeout: 30), "no card")
        sleep(2)
        keep("ios-app-widget-open")
        springboard.buttons["Done"].firstMatch.tap()
        XCTAssertTrue(text("Logged").waitForExistence(timeout: 30), "the tap did not land")
        sleep(1)
        keep("ios-app-widget-logged")

        // Medium: Protein's three buttons; the first adds 30 g.
        try addWidget(page: "medium")
        try pick("Protein", widgetShowing: "day streak", last: false)
        XCTAssertTrue(text("of 140 g today").waitForExistence(timeout: 30), "no medium card")
        springboard.buttons["+30 g shake"].firstMatch.tap()
        XCTAssertTrue(text("30 g").waitForExistence(timeout: 30), "nothing added")
        sleep(1)
        keep("ios-app-widget")

        // Small, typed: the app opens on the small input.
        try pick("Weight", widgetShowing: "day streak", last: false)
        let log = springboard.buttons["Log weight"].firstMatch
        XCTAssertTrue(log.waitForExistence(timeout: 30), "no typed button")
        log.tap()
        let field = app.textFields["app-widget-value"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 30), "no input")
        field.typeText("72.5")
        sleep(1)
        keep("ios-app-widget-typed")
        app.buttons["Log weight"].firstMatch.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 10))
        sleep(3)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(text("72.5 kg").waitForExistence(timeout: 30), "the value is not on the widget")
        keep("ios-app-widget-value")

        // A tap elsewhere: the app's screen.
        text("72.5 kg").tap()
        XCTAssertTrue(
            app.descendants(matching: .any)["app-run"].firstMatch.waitForExistence(timeout: 30), "no run view"
        )
    }

    /// Runs on the home screen the test above left (Protein, medium). The
    /// caller stops answering while `EXP_E2E_PUSH_DIR` holds a file `pause`.
    @MainActor
    func testAnUnansweredTapSaysSo() throws {
        continueAfterFailure = false
        guard let dir = ProcessInfo.processInfo.environment["EXP_E2E_PUSH_DIR"],
              ProcessInfo.processInfo.environment["EXP_E2E_WIDGETS_PAUSE"] != nil else {
            throw XCTSkip("EXP_E2E_WIDGETS_PAUSE is not set (a local stack)")
        }
        let pause = URL(fileURLWithPath: dir).appendingPathComponent("pause")
        // The app's start reloads the widgets: drawn by this build.
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 60), "not signed in")
        sleep(8)
        XCUIDevice.shared.press(.home)
        let snack = springboard.buttons["+20 g snack"].firstMatch
        // Home shows the first page; the widgets sit on the app's.
        if !snack.waitForExistence(timeout: 5) || !snack.isHittable { springboard.swipeLeft() }
        XCTAssertTrue(snack.waitForExistence(timeout: 20), "no Protein widget")
        try Data().write(to: pause)
        sleep(2)
        snack.tap()
        sleep(1)
        keep("running")
        let failed = text("Not saved, tap again")
        XCTAssertTrue(failed.waitForExistence(timeout: 45), "the failure is not said")
        sleep(1)
        keep("failed")
        try FileManager.default.removeItem(at: pause)
        sleep(3)
        snack.tap()
        XCTAssertTrue(failed.waitForNonExistence(timeout: 30), "the retry did not land")
        sleep(1)
        keep("retried")
    }

    // MARK: - The home screen

    @MainActor
    private func addWidget(page: String) throws {
        let empty = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        empty.press(forDuration: 2)
        let edit = springboard.buttons["Edit"].firstMatch
        XCTAssertTrue(edit.waitForExistence(timeout: 10), "no Edit")
        edit.tap()
        let add = springboard.buttons["Add Widget"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 10), "no Add Widget")
        add.tap()
        let search = springboard.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 15), "no gallery")
        search.tap()
        search.typeText("Exponential")
        let row = springboard.cells.containing(NSPredicate(format: "label CONTAINS 'Exponential'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15), "Exponential offers no widget")
        row.tap()
        let description = text("A value from one of your apps.")
        // Board, My issues and Needs you come first, three sizes each.
        for _ in 0..<(page == "small" ? 9 : 10) {
            sleep(1)
            springboard.swipeLeft()
        }
        XCTAssertTrue(description.waitForExistence(timeout: 10), "not the App page")
        sleep(1)
        keep("gallery-\(page)")
        springboard.buttons.matching(NSPredicate(format: "label CONTAINS 'Add Widget'")).allElementsBoundByIndex.last?.tap()
        sleep(2)
        let done = springboard.buttons["Done"].firstMatch
        if done.waitForExistence(timeout: 5) { done.tap() }
        sleep(2)
    }

    /// The edit sheet's pick.
    @MainActor
    private func pick(_ title: String, widgetShowing label: String, last: Bool) throws {
        let shown = springboard.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", label)).allElementsBoundByIndex
        let widget = try XCTUnwrap(last ? shown.last : shown.first, "no widget shows \(label)")
        widget.press(forDuration: 1.5)
        let edit = springboard.buttons["Edit Widget"].firstMatch
        XCTAssertTrue(edit.waitForExistence(timeout: 10), "no Edit Widget")
        edit.tap()
        // The sheet's App row: its value is the first widget offered, or the
        // placeholder when the system stored no default (the same card).
        let value = springboard.buttons
            .matching(NSPredicate(format: "label IN {'Walk', 'App', 'App, App'}")).firstMatch
        XCTAssertTrue(value.waitForExistence(timeout: 20), "no App parameter")
        value.tap()
        let choice = springboard.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", title)).firstMatch
        XCTAssertTrue(choice.waitForExistence(timeout: 20), "\(title) is not offered")
        keep("choose-\(title)")
        choice.tap()
        sleep(1)
        XCUIDevice.shared.press(.home)
        sleep(2)
    }

    @MainActor
    private func text(_ fragment: String) -> XCUIElement {
        springboard.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", fragment)).firstMatch
    }

    @MainActor
    private func keep(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
