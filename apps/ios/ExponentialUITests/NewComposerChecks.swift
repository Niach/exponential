import XCTest

/// #EXP-2696: the New composer's hand checks against a seeded backend, run
/// on demand only (skipped unless `EXP_CHECKS_DIR` is set, bridged as
/// `TEST_RUNNER_EXP_CHECKS_DIR`; the instance is `SNAPSHOT_INSTANCE_URL` like
/// the capture suites). Each check leaves a screenshot of its outcome in
/// `EXP_CHECKS_DIR/ios-<check>.png`:
///   (a) a send from the Assistant tab opens its chat with the message;
///   (b) Create on the Issue tab opens the new issue;
///   (c) Back with text keeps the draft (toast + the New button's dot) and
///       reopening restores the tab, the title and the text.
final class NewComposerChecks: XCTestCase {
    private var dir: String? { ProcessInfo.processInfo.environment["EXP_CHECKS_DIR"] }

    override func setUpWithError() throws {
        try XCTSkipIf(dir == nil, "EXP_CHECKS_DIR unset: hand checks run on demand")
        continueAfterFailure = false
    }

    private func save(_ name: String) {
        guard let dir else { return }
        let url = URL(fileURLWithPath: dir).appendingPathComponent("ios-\(name).png")
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: url)
    }

    @MainActor
    private func open(_ app: XCUIApplication, _ item: String) {
        let new = app.buttons["tab-new"]
        expect(new, within: Wait.sync, "The bar has no New")
        new.tap()
        let row = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == %@", item)).firstMatch
        expect(row, within: Wait.nav, "The New popup has no \(item)")
        row.tap()
        expect(anyElement(app, identified: "new-composer"), within: Wait.sync, "New › \(item) opened no composer")
    }

    @MainActor
    private func type(_ app: XCUIApplication, into element: XCUIElement, _ text: String) {
        element.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.05)).tap()
        for dy in [0.1, 0.3, 0.5] where !app.keyboards.firstMatch.waitForExistence(timeout: 2) {
            element.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: dy)).tap()
        }
        expect(app.keyboards.firstMatch, within: Wait.nav, "The field never took focus")
        app.typeText(text)
    }

    @MainActor
    private func discard(_ app: XCUIApplication) {
        let more = anyElement(app, identified: "new-composer-more")
        guard more.waitForExistence(timeout: Wait.nav) else { return }
        more.tap()
        let discard = app.buttons["Discard draft"].firstMatch
        if discard.waitForExistence(timeout: Wait.nav) { discard.tap() }
        settle(1)
    }

    @MainActor
    func testSendFromTheAssistantTab() throws {
        let app = makeScreenshotApp()
        _ = launchSignedIn(app)
        open(app, "Chat")
        discard(app)
        open(app, "Chat")
        let message = "Hand check from iOS \(Int(Date().timeIntervalSince1970) % 100_000)"
        type(app, into: anyElement(app, identified: "new-composer-field"), message)
        dismissKeyboard(app)
        save("send-ready")
        anyElement(app, identified: "new-composer-action").tap()
        settle(4)
        save("send-after")
        let sent = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", message)).firstMatch
        expect(sent, within: Wait.sync, "The send opened no chat showing the message")
        settle(2)
        save("send")
    }

    @MainActor
    func testCreateFromTheIssueTab() throws {
        let app = makeScreenshotApp()
        _ = launchSignedIn(app)
        // A kept `new:` draft (another client's too) would restore over the seed.
        open(app, "Issue")
        discard(app)
        open(app, "Issue")
        let title = "Hand check issue \(Int(Date().timeIntervalSince1970) % 100_000)"
        let titleField = app.textFields["new-composer-title"]
        expect(titleField, within: Wait.nav, "The Issue tab has no title field")
        titleField.tap()
        titleField.typeText(title)
        type(app, into: anyElement(app, identified: "new-composer-field"), "Filed from the iOS New composer.")
        dismissKeyboard(app)
        let create = anyElement(app, identified: "new-composer-action")
        expect(create, within: Wait.nav, "No Create")
        save("create-ready")
        create.tap()
        settle(4)
        save("create-after")
        // The composer page is replaced by the issue's.
        XCTAssertTrue(anyElement(app, identified: "new-composer").waitForNonExistence(timeout: Wait.sync), "Create left the composer up")
        let opened = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", title, title)).firstMatch
        expect(opened, within: Wait.sync, "Create opened no issue page")
        expect(
            app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "Filed from the iOS New composer", "Filed from the iOS New composer")).firstMatch,
            within: Wait.sync, "The new issue has no description"
        )
        settle(2)
        save("create")
    }

    @MainActor
    func testBackKeepsTheDraftAndReopenRestoresIt() throws {
        let app = makeScreenshotApp()
        _ = launchSignedIn(app)
        open(app, "Issue")
        let title = "Draft kept across Back"
        let titleField = app.textFields["new-composer-title"]
        expect(titleField, within: Wait.nav, "The Issue tab has no title field")
        titleField.tap()
        titleField.typeText(title)
        type(app, into: anyElement(app, identified: "new-composer-field"), "and its description")
        dismissKeyboard(app)
        app.buttons["BackButton"].firstMatch.tap()
        expect(app.staticTexts["Draft saved"].firstMatch, within: Wait.nav, "Back showed no Draft saved toast")
        expect(anyElement(app, identified: "new-button-draft-dot"), within: Wait.nav, "The New button has no draft dot")
        save("draft-saved")
        // New › Chat names no tab: the draft's own (Issue) comes back with
        // its title and text.
        settle(4)
        open(app, "Chat")
        expect(app.textFields["new-composer-title"].firstMatch, within: Wait.sync, "Reopening did not restore the Issue tab")
        XCTAssertEqual(app.textFields["new-composer-title"].firstMatch.value as? String, title)
        expect(
            app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "and its description", "and its description")).firstMatch,
            within: Wait.nav, "Reopening did not restore the text"
        )
        save("draft-reopened")
        discard(app)
    }
}
