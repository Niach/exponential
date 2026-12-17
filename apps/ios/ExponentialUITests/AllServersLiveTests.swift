import XCTest

/// #EXP-2782 (no active account): the screens that read every signed-in
/// server, against TWO seeded local stacks (`seed-screenshots.ts` on both;
/// the second's teams named `Second server · …` and its issue titles led by
/// `[B]`). Skipped unless `EXP_E2E_SERVER_A` and `EXP_E2E_SERVER_B` (their
/// instance URLs; pass them as TEST_RUNNER_…) are set. Every step keeps a
/// picture (`xcresulttool export attachments`).
final class AllServersLiveTests: XCTestCase {
    private var app: XCUIApplication!

    @MainActor
    private func launch() throws {
        continueAfterFailure = true
        let env = ProcessInfo.processInfo.environment
        guard let serverA = env["EXP_E2E_SERVER_A"], let serverB = env["EXP_E2E_SERVER_B"] else {
            throw XCTSkip("EXP_E2E_SERVER_A / EXP_E2E_SERVER_B are not set (two local stacks)")
        }
        let home = ScreenshotSession.payload(
            email: ScreenshotSeed.demoEmail, password: ScreenshotSeed.demoPassword, instanceUrl: serverA
        )
        let second = ScreenshotSession.payload(
            email: ScreenshotSeed.demoEmail, password: ScreenshotSeed.demoPassword, instanceUrl: serverB
        )
        guard let home, let second else { throw XCTSkip("could not sign in on both stacks") }
        app = XCUIApplication()
        app.launchArguments = ["-uiTesting", "-uiTestingReset"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = home
        app.launchEnvironment["EXP_UITEST_SESSION_2"] = second
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 60), "not signed in")
    }

    /// Chats: the second server's block under its name; ONE Needs you entry
    /// over both servers; then the Needs you page lists both servers' cards.
    @MainActor
    func testChatsAndNeedsYou() throws {
        try launch()
        app.buttons["tab-chats"].tap()
        let header = element(matching: "identifier BEGINSWITH 'server-section-'")
        XCTAssertTrue(header.waitForExistence(timeout: 90), "no second server's block on Chats")
        // Both stacks' rows synced (local stacks long-poll over HTTP/1.1).
        sleep(20)
        keep("chats")
        let entry = element(matching: "identifier == 'nav-needs-you'")
        XCTAssertTrue(entry.waitForExistence(timeout: 30), "no Needs you entry")
        entry.tap()
        XCTAssertTrue(text("Second server").waitForExistence(timeout: 60), "no second server's card under Needs you")
        XCTAssertTrue(
            element(matching: "label BEGINSWITH 'Acme' OR label BEGINSWITH 'Northwind'").waitForExistence(timeout: 30),
            "no home server's card under Needs you"
        )
        sleep(3)
        keep("needs-you")
        app.swipeUp()
        sleep(1)
        keep("needs-you scrolled")
    }

    /// Search: both servers' issues for one query.
    @MainActor
    func testSearch() throws {
        try launch()
        app.buttons["tab-chats"].tap()
        sleep(20)
        let search = element(matching: "identifier == 'header-search'")
        XCTAssertTrue(search.waitForExistence(timeout: 30), "no Search entry")
        search.tap()
        let field = element(matching: "identifier == 'search-field'")
        XCTAssertTrue(field.waitForExistence(timeout: 10), "no search field")
        field.tap()
        field.typeText("onboarding")
        XCTAssertTrue(text("[B] ").waitForExistence(timeout: 30), "no second server's issue in Search")
        XCTAssertTrue(text("Ship onboarding flow v2").waitForExistence(timeout: 10), "no home server's issue in Search")
        sleep(2)
        keep("search")
    }

    /// The Inbox: both servers' rows, one Mark all read over them.
    @MainActor
    func testInbox() throws {
        try launch()
        app.buttons["tab-chats"].tap()
        let inbox = element(matching: "identifier == 'chats-inbox'")
        XCTAssertTrue(inbox.waitForExistence(timeout: 30), "no Inbox entry")
        sleep(20)
        inbox.tap()
        XCTAssertTrue(
            element(matching: "identifier BEGINSWITH 'server-section-'").waitForExistence(timeout: 60),
            "no second server's rows in the Inbox"
        )
        XCTAssertTrue(element(matching: "label == 'Mark all read'").waitForExistence(timeout: 10), "no Mark all read")
        sleep(2)
        keep("inbox")
    }

    /// New › Issue: the team filter lists the second server's teams under its
    /// name; picking one moves the composer there.
    @MainActor
    func testNewComposerTeams() throws {
        try launch()
        sleep(20)
        app.buttons["tab-new"].tap()
        let issue = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == 'Issue'")).firstMatch
        XCTAssertTrue(issue.waitForExistence(timeout: 10), "no New › Issue")
        issue.tap()
        XCTAssertTrue(element(matching: "identifier == 'new-composer'").waitForExistence(timeout: 30), "no composer")
        sleep(3)
        keep("new-composer issue")
        let plus = element(matching: "identifier == 'new-composer-plus'")
        XCTAssertTrue(plus.waitForExistence(timeout: 10), "no +")
        plus.tap()
        let teamRow = element(matching: "label CONTAINS 'Teams' OR label CONTAINS 'All teams'")
        XCTAssertTrue(teamRow.waitForExistence(timeout: 10), "no Teams row in the + menu")
        teamRow.tap()
        let other = text("Second server · Acme")
        XCTAssertTrue(other.waitForExistence(timeout: 15), "the team filter lists no second server's team")
        sleep(1)
        keep("new-composer teams")
        other.tap()
        sleep(3)
        keep("new-composer moved")
    }

    // MARK: - Helpers

    @MainActor
    private func element(matching format: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: format)).firstMatch
    }

    @MainActor
    private func text(_ fragment: String) -> XCUIElement {
        element(matching: "label CONTAINS '\(fragment)'")
    }

    @MainActor
    private func keep(_ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "ios all-servers \(name)"
        shot.lifetime = .keepAlways
        add(shot)
    }
}
