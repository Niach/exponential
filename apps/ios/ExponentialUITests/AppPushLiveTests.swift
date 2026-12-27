import XCTest

/// #VAPP-356 (inbox-route.json `app`): an app's own push, delivered and
/// tapped, against a LOCAL seeded stack (`seed-screenshots.ts`: the CRM
/// sample app). By hand only: skipped unless `EXP_E2E_PUSH_DIR` (pass it as
/// TEST_RUNNER_EXP_E2E_PUSH_DIR, the instance as
/// TEST_RUNNER_SNAPSHOT_INSTANCE_URL) names a directory whose every new
/// `*.apns` file the caller delivers with
/// `xcrun simctl push <sim> at.exponential <file>`, then deletes. Also needs
/// `EXP_E2E_PUSH_USER`, `EXP_E2E_PUSH_TEAM` and `EXP_E2E_PUSH_APP` (row ids).
final class AppPushLiveTests: XCTestCase {
    @MainActor private lazy var app = XCUIApplication()
    @MainActor private lazy var springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    private var env: [String: String] { ProcessInfo.processInfo.environment }

    @MainActor
    func testATappedAppPushOpensItsScreen() throws {
        continueAfterFailure = false
        guard env["EXP_E2E_PUSH_DIR"] != nil else { throw XCTSkip("EXP_E2E_PUSH_DIR is not set (a local stack)") }
        try signInAndAllow()

        // In the background: the banner; its tap opens the screen it names.
        XCUIDevice.shared.press(.home)
        try push("Call Ben Ortiz back", screen: "contacts")
        let banner = notification("Call Ben Ortiz back")
        XCTAssertTrue(banner.waitForExistence(timeout: 20), "no banner")
        keep("ios-app-push")
        banner.tap()
        try expectScreen("contacts")
        sleep(3)
        keep("ios-app-push-opened")

        // The app already running: the next one moves it in place, so one
        // Back leaves it.
        XCUIDevice.shared.press(.home)
        try push("Two companies went quiet", screen: "companies")
        let second = notification("Two companies went quiet")
        XCTAssertTrue(second.waitForExistence(timeout: 20), "no second banner")
        second.tap()
        try expectScreen("companies")

        // On screen: its own thread shows nothing.
        try push("Quiet while the app runs", screen: "contacts")
        XCTAssertFalse(text("Quiet while the app runs").waitForExistence(timeout: 6), "a toast over the running app")
        try expectScreen("companies")

        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 10), "Back did not leave the app")

        // Another screen in front: the toast, whose Open routes like a tap.
        app.buttons["tab-chats"].tap()
        try push("Deal closes today", screen: nil)
        XCTAssertTrue(text("Deal closes today").waitForExistence(timeout: 15), "no toast")
        app.buttons["Open"].firstMatch.tap()
        try expectScreen("pipeline")

        // Not running: a cold launch lands there too.
        app.terminate()
        try push("Cold start", screen: "contacts", params: ["ref": "mia"])
        let cold = notification("Cold start")
        XCTAssertTrue(cold.waitForExistence(timeout: 20), "no banner for the closed app")
        cold.tap()
        try expectScreen("contacts")
    }

    /// The Inbox row of an app's own notification (the caller seeds one titled
    /// `CRM: Inbox row` on the `contacts` screen) opens the same screen.
    @MainActor
    func testAnInboxRowOpensTheAppsScreen() throws {
        continueAfterFailure = false
        guard env["EXP_E2E_PUSH_DIR"] != nil else { throw XCTSkip("EXP_E2E_PUSH_DIR is not set (a local stack)") }
        let session = try XCTUnwrap(
            ScreenshotSession.payload(email: ScreenshotSeed.demoEmail, password: ScreenshotSeed.demoPassword),
            "could not sign in"
        )
        app.launchArguments = ["-uiTesting", "-uiTestingReset"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = session
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 60), "not signed in")
        app.buttons["tab-chats"].tap()
        let inbox = app.descendants(matching: .any)["chats-inbox"].firstMatch
        XCTAssertTrue(inbox.waitForExistence(timeout: 30), "no Inbox entry")
        inbox.tap()
        let row = text("CRM: Inbox row")
        XCTAssertTrue(row.waitForExistence(timeout: 60), "no row for the app's notification")
        row.tap()
        try expectScreen("contacts")
    }

    /// #VAPP-357: the app's actions on its notification. The caller seeds two
    /// notification rows (`EXP_E2E_PUSH_DONE`, `EXP_E2E_PUSH_TYPED`) of the app
    /// `EXP_E2E_PUSH_APP`, whose `app_actions` are the ones pushed here, and
    /// reads the written records afterwards. `simctl push` starts no
    /// notification service extension, so the app registers its category
    /// (`UITestingSession.registerPushActions`) and the push names it.
    @MainActor
    func testAppActionsRunFromTheNotification() throws {
        continueAfterFailure = false
        guard let done = env["EXP_E2E_PUSH_DONE"], let typed = env["EXP_E2E_PUSH_TYPED"] else {
            throw XCTSkip("EXP_E2E_PUSH_DONE is not set (a local stack)")
        }
        let actions: [[String: Any]] = [["title": "Done"], ["title": "Weight", "text": true, "placeholder": "kg"]]
        try signInAndAllow()
        app.terminate()
        app.launchArguments = ["-uiTesting"]
        app.launchEnvironment = [
            "EXP_UITEST_PUSH_ACTIONS": String(decoding: try JSONSerialization.data(withJSONObject: actions), as: UTF8.self),
        ]
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 30), "not signed in after the relaunch")
        XCUIDevice.shared.press(.home)

        try push("Evening walk", screen: "today", notificationId: done, actions: actions)
        try expand("Evening walk")
        keep("ios-app-push-actions")
        springboard.buttons["Done"].firstMatch.tap()
        XCTAssertTrue(notification("Evening walk").waitForNonExistence(timeout: 20), "the notification stayed")

        try push("Weigh in", screen: "today", notificationId: typed, actions: actions)
        try expand("Weigh in")
        springboard.buttons["Weight"].firstMatch.tap()
        let field = springboard.textViews.matching(NSPredicate(format: "placeholderValue == 'kg'")).firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "no field")
        field.typeText("72.5")
        keep("ios-app-push-typed")
        springboard.buttons["Send"].firstMatch.tap()
        XCTAssertTrue(notification("Weigh in").waitForNonExistence(timeout: 20), "the notification stayed")

        // Already done (the server's CONFLICT): the failed line, its tap
        // opens the app's screen.
        try push("Evening walk again", screen: "today", notificationId: done, actions: actions)
        try expand("Evening walk again")
        springboard.buttons["Done"].firstMatch.tap()
        let failed = notification("Couldn")
        XCTAssertTrue(failed.waitForExistence(timeout: 20), "no failed notification")
        failed.tap()
        XCTAssertTrue(
            app.descendants(matching: .any)["app-run"].firstMatch.waitForExistence(timeout: 30), "no run view"
        )
    }

    /// #VAPP-356 + #VAPP-357: a push the app's own SCHEDULE wrote. The caller
    /// ran the server's tick and passes the row's push (`{title, body, data}`)
    /// as the file `EXP_E2E_PUSH_PAYLOAD`; only APNs is replaced here. Done
    /// runs the first action; the caller reads the record afterwards.
    @MainActor
    func testDoneOnAScheduledPush() throws {
        continueAfterFailure = false
        guard let file = env["EXP_E2E_PUSH_PAYLOAD"] else {
            throw XCTSkip("EXP_E2E_PUSH_PAYLOAD is not set (a local stack)")
        }
        let sent = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: file))) as? [String: Any]
        )
        let title = try XCTUnwrap(sent["title"] as? String)
        let data = try XCTUnwrap(sent["data"] as? [String: Any])
        let raw = try XCTUnwrap(data["appActions"] as? String, "the row offers no action")
        let actions = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [[String: Any]])
        try signInAndAllow()
        app.terminate()
        app.launchArguments = ["-uiTesting"]
        app.launchEnvironment = ["EXP_UITEST_PUSH_ACTIONS": raw]
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 30), "not signed in after the relaunch")
        XCUIDevice.shared.press(.home)

        var payload = data
        payload["aps"] = [
            "alert": ["title": title, "body": sent["body"] as? String ?? title], "sound": "default", "mutable-content": 1,
            "category": Self.category(actions),
        ] as [String: Any]
        let push = URL(fileURLWithPath: try XCTUnwrap(env["EXP_E2E_PUSH_DIR"])).appendingPathComponent("scheduled.apns")
        try JSONSerialization.data(withJSONObject: payload).write(to: push, options: .atomic)
        try expand(title)
        keep("ios-app-push-scheduled")
        springboard.buttons["Done"].firstMatch.tap()
        XCTAssertTrue(notification(title).waitForNonExistence(timeout: 20), "the notification stayed")
        sleep(3)
    }

    // MARK: - Helpers

    /// Long-presses the banner: the expanded notification with its actions.
    @MainActor
    private func expand(_ title: String) throws {
        let banner = notification(title)
        XCTAssertTrue(banner.waitForExistence(timeout: 20), "no banner")
        banner.press(forDuration: 1.2)
        XCTAssertTrue(springboard.buttons["Done"].firstMatch.waitForExistence(timeout: 10), "no actions")
        sleep(1)
    }

    /// Signs in on the local stack and answers the notification permission.
    @MainActor
    private func signInAndAllow() throws {
        let session = try XCTUnwrap(
            ScreenshotSession.payload(email: ScreenshotSeed.demoEmail, password: ScreenshotSeed.demoPassword),
            "could not sign in"
        )
        app.launchArguments = ["-uiTesting", "-uiTestingReset"]
        app.launchEnvironment["EXP_UITEST_SESSION"] = session
        app.launch()
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 60), "not signed in")
        // The apps shape (a local stack long-polls over HTTP/1.1).
        sleep(20)

        // A plain launch keeps the account and asks for the permission.
        app.terminate()
        app.launchArguments = []
        app.launchEnvironment = [:]
        app.launch()
        // The alert's second button is Allow, whatever the simulator's language.
        let alert = springboard.alerts.firstMatch
        if alert.waitForExistence(timeout: 15) { alert.buttons.element(boundBy: 1).tap() }
        XCTAssertTrue(app.buttons["tab-chats"].waitForExistence(timeout: 30), "not signed in after the relaunch")
    }

    /// Hands the caller one push, its data shaped as inbox-route.json
    /// `pushAppCases` plus the keys every push carries.
    @MainActor
    private func push(
        _ title: String, screen: String?, params: [String: String] = [:], notificationId: String? = nil,
        actions: [[String: Any]] = []
    ) throws {
        let dir = try XCTUnwrap(env["EXP_E2E_PUSH_DIR"])
        let appId = try XCTUnwrap(env["EXP_E2E_PUSH_APP"])
        var payload: [String: Any] = [
            "aps": ["alert": ["title": "CRM: \(title)", "body": "Globex pilot closes this week."], "sound": "default"],
            "type": "agent_message",
            "teamId": try XCTUnwrap(env["EXP_E2E_PUSH_TEAM"]),
            "userId": try XCTUnwrap(env["EXP_E2E_PUSH_USER"]),
            "notificationId": notificationId ?? UUID().uuidString.lowercased(),
            "thread": "app:\(appId)",
            "source": "app:\(appId)",
            "sourceName": "CRM",
            "appId": appId,
        ]
        if let screen { payload["appScreen"] = screen }
        if !params.isEmpty {
            payload["appParams"] = String(decoding: try JSONSerialization.data(withJSONObject: params), as: UTF8.self)
        }
        if !actions.isEmpty {
            payload["aps"] = [
                "alert": ["title": title, "body": "Tap when it is done."], "sound": "default", "mutable-content": 1,
                "category": Self.category(actions),
            ] as [String: Any]
            payload["appActions"] = String(decoding: try JSONSerialization.data(withJSONObject: actions), as: UTF8.self)
        }
        let file = URL(fileURLWithPath: dir).appendingPathComponent("\(UUID().uuidString).apns")
        try JSONSerialization.data(withJSONObject: payload).write(to: file, options: .atomic)
    }

    /// `NotificationActions.categoryIdentifier` of these app actions.
    private static func category(_ actions: [[String: Any]]) -> String {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        let drawn = actions.enumerated().map { index, action in
            let kind = action["text"] as? Bool == true ? "text" : "button"
            return "app:\(index)\u{1}\(kind)\u{1}\(action["title"] ?? "")\u{1}\(action["placeholder"] ?? "")"
        }
        for byte in drawn.joined(separator: "\u{2}").utf8 {
            hash ^= UInt64(byte)
            hash = hash &* 0x0000_0100_0000_01b3
        }
        return "exp-actions-" + String(hash, radix: 16)
    }

    /// The run view with `screen`'s tab selected.
    @MainActor
    private func expectScreen(_ screen: String) throws {
        XCTAssertTrue(app.descendants(matching: .any)["app-run"].firstMatch.waitForExistence(timeout: 30), "no run view")
        let tab = app.descendants(matching: .any)["app-editor-preview-screens-\(screen)"].firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 20), "no \(screen) tab")
        let selected = expectation(for: NSPredicate(format: "isSelected == true"), evaluatedWith: tab)
        wait(for: [selected], timeout: 15)
    }

    @MainActor
    private func notification(_ title: String) -> XCUIElement {
        springboard.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
    }

    @MainActor
    private func text(_ fragment: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", fragment)).firstMatch
    }

    @MainActor
    private func keep(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
