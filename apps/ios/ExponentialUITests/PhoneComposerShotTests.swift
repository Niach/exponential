import XCTest

/// #EXP-2746: the New composer (#EXP-2696) with an online phone picked, by
/// hand only: skipped unless `EXP_E2E_SESSION` (a local stack's
/// `EXP_UITEST_SESSION` JSON; pass it as TEST_RUNNER_EXP_E2E_SESSION) is set.
/// New › Chat, then the device tab `EXP_E2E_PHONE` (default Alex's iPhone;
/// a tab, or a row of the device picker's menu), the bottom row (the Model alone), the `+`,
/// then the Model Select's rows; every step attached.
final class PhoneComposerShotTests: XCTestCase {
    @MainActor
    func testComposerOnAPhone() throws {
        let env = ProcessInfo.processInfo.environment
        guard let session = env["EXP_E2E_SESSION"], !session.isEmpty else {
            throw XCTSkip("EXP_E2E_SESSION is not set (a local stack's session)")
        }
        let phone = env["EXP_E2E_PHONE"] ?? "Alex's iPhone"

        let app = XCUIApplication()
        app.launchArguments = ["-uiTesting"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = session
        app.launch()

        let new = app.buttons["tab-new"].firstMatch
        XCTAssertTrue(new.waitForExistence(timeout: 60), "no New in the bar")
        new.tap()
        let chat = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == 'Chat'")).firstMatch
        XCTAssertTrue(chat.waitForExistence(timeout: 10), "no New › Chat")
        chat.tap()
        XCTAssertTrue(any(app, "new-composer").waitForExistence(timeout: 30), "New › Chat opened no composer")
        XCTAssertTrue(any(app, "new-composer-tabs").waitForExistence(timeout: 30), "the composer drew no tabs")
        sleep(2)
        attach(app, "composer-default")

        // The phone's device tab, else its row in the device picker (#EXP-2974).
        let named = NSPredicate(format: "label CONTAINS %@", phone)
        let place = any(app, "new-composer-devices")
        let tab = any(app, "new-composer-tabs").descendants(matching: .any).matching(named).firstMatch
        if !place.waitForExistence(timeout: 20) {
            XCTAssertTrue(tab.waitForExistence(timeout: 20), "neither a device picker nor a tab for \(phone)")
            tab.tap()
        } else {
            place.tap()
            let item = app.descendants(matching: .any).matching(named).firstMatch
            if !item.waitForExistence(timeout: 10) {
                attach(app, "tabs-no-phone")
                XCTFail("the device picker does not list \(phone)")
                return
            }
            attach(app, "device-menu")
            item.tap()
        }
        sleep(2)
        attach(app, "composer-on-phone")

        // The bottom row: the Model alone (no Account, no Repository).
        let row = any(app, "new-composer-row")
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no bottom row")
        for word in ["Account", "Repository", "Last used"] {
            let hit = row.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", word)).firstMatch
            XCTAssertFalse(hit.exists, "the phone's row shows \(word)")
        }

        openPlus(app)
        sleep(1)
        attach(app, "plus-on-phone")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
        sleep(1)

        // The Model Select (the row's only value): the local models, the
        // ones the phone does not hold disabled.
        let model = row.buttons.firstMatch
        XCTAssertTrue(model.waitForExistence(timeout: 10), "no Model Select")
        model.tap()
        sleep(2)
        attach(app, "model-select")
        print("PHONE-SHOT tree:\n\(app.debugDescription)")
    }

    @MainActor
    private func openPlus(_ app: XCUIApplication) {
        let plus = any(app, "new-composer-plus")
        XCTAssertTrue(plus.waitForExistence(timeout: 10), "no +")
        plus.tap()
        XCTAssertTrue(any(app, "agent-composer-menu").waitForExistence(timeout: 10), "the + menu did not open")
    }

    @MainActor
    private func any(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    @MainActor
    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
