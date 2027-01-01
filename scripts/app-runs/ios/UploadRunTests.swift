import XCTest

/// Filing issues with pictures in the real app and its share extension,
/// against server.sh (made-up data). `run.sh` copies this file in, puts three
/// pictures into Photos and hands over the RUN_ values.
final class UploadRunTests: XCTestCase {
    private var env: [String: String] { ProcessInfo.processInfo.environment }
    private var out: String { env["RUN_OUT"]! }
    override func setUpWithError() throws { try XCTSkipIf(env["RUN_OUT"] == nil, "only through scripts/app-runs/ios/run.sh") }
    override func tearDownWithError() throws { if env["RUN_OUT"] != nil { mode("ok") } }

    private func say(_ line: String) {
        let path = out + "/result.txt"
        let old = (try? String(contentsOfFile: path, encoding: .utf8)) ?? ""
        try? (old + line + "\n").write(toFile: path, atomically: true, encoding: .utf8)
    }
    private func check(_ ok: Bool, _ what: String) { say("\(ok ? "PASS" : "FAIL") \(what)"); XCTAssertTrue(ok, what) }
    private func mode(_ s: String) { try? s.write(toFile: env["RUN_MODE"]!, atomically: true, encoding: .utf8) }
    @MainActor private func keep(_ app: XCUIApplication, _ name: String) {
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(out)/\(name).png"))
        try? app.debugDescription.write(toFile: "\(out)/\(name).txt", atomically: true, encoding: .utf8)
    }
    @MainActor private func has(_ app: XCUIApplication, _ text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    @MainActor private func start() -> XCUIApplication {
        continueAfterFailure = false
        mode("ok")
        let app = makeScreenshotApp()
        launchSignedIn(app)
        return app
    }

    // MARK: - The New composer

    @MainActor private func composer(_ app: XCUIApplication, _ title: String) {
        func open() {
            let new = app.buttons["tab-new"]
            expect(new, within: Wait.sync, "The bar has no New")
            new.tap()
            let row = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == 'Issue'")).firstMatch
            expect(row, within: Wait.nav, "The New popup has no Issue")
            row.tap()
            expect(anyElement(app, identified: "new-composer"), within: Wait.sync, "No composer")
        }
        open()
        // A draft kept from an earlier test would restore over this one.
        let more = anyElement(app, identified: "new-composer-more")
        if more.waitForExistence(timeout: Wait.nav) {
            more.tap()
            let discard = app.buttons["Discard draft"].firstMatch
            if discard.waitForExistence(timeout: Wait.nav) { discard.tap() }
            settle(1)
        }
        if !anyElement(app, identified: "new-composer").exists { open() }
        let field = app.textFields["new-composer-title"]
        expect(field, within: Wait.nav, "The Issue tab has no title")
        field.tap(); field.typeText(title)
        dismissKeyboard(app)
    }

    /// Takes the newest `count` pictures in the system's photo picker.
    @MainActor private func pick(_ app: XCUIApplication, _ count: Int) {
        let pictures = app.images.matching(NSPredicate(format: "label BEGINSWITH 'Photo'"))
        expect(pictures.firstMatch, within: 20, "The photo picker shows no pictures")
        settle(1)
        for i in 0..<count { pictures.element(boundBy: i).tap(); usleep(300_000) }
        keep(app, "picker")
        let add = app.buttons.matching(NSPredicate(format: "label == 'Add' OR label == 'Done'")).firstMatch
        if add.waitForExistence(timeout: 4) { add.tap() }
        settle(2)
    }

    @MainActor private func addPhotos(_ app: XCUIApplication, _ count: Int) {
        anyElement(app, identified: "new-composer-plus").tap()
        let row = anyElement(app, identified: "agent-composer-menu-add-file")
        expect(row, within: Wait.nav, "The + menu has no file row")
        row.tap()
        let photos = anyElement(app, identified: "composer-attach-photo")
        expect(photos, within: Wait.nav, "No Photos choice")
        photos.tap()
        pick(app, count)
    }

    @MainActor private func landed(_ app: XCUIApplication, _ title: String) {
        check(anyElement(app, identified: "new-composer").waitForNonExistence(timeout: 30), "\(title): the composer is gone")
        let page = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", title, title)).firstMatch
        check(page.waitForExistence(timeout: Wait.sync), "\(title): its issue is open")
    }

    /// The second of three can't be stored: it is named as it uploads, Retry
    /// sends it alone, and Create takes all three along.
    @MainActor func testOneOfThree() {
        let app = start(), title = "Run one of three"
        composer(app, title); mode("refuse 2"); addPhotos(app, 3)
        check(has(app, "Couldn't upload").waitForExistence(timeout: 20), "the toast names what failed")
        keep(app, "three-failed")
        check(tiles(app) == 3, "the strip keeps all three")
        mode("ok")
        app.buttons["Retry"].firstMatch.tap(); settle(3)
        anyElement(app, identified: "new-composer-action").tap()
        landed(app, title); settle(3); keep(app, "three-filed")
    }

    /// No network, then Create pressed twice.
    @MainActor func testOffline() {
        let app = start(), title = "Run offline"
        composer(app, title); mode("down"); addPhotos(app, 2)
        let create = anyElement(app, identified: "new-composer-action")
        create.tap()
        check(has(app, "Couldn't upload").waitForExistence(timeout: 60), "the toast says so"); keep(app, "offline-failed")
        check(anyElement(app, identified: "new-composer").exists, "the composer stays")
        mode("ok"); settle(3)
        create.tap(); if create.exists, create.isHittable { create.tap() }
        landed(app, title); settle(2); keep(app, "offline-filed")
    }

    // MARK: - A saved draft and its files

    @MainActor private func tiles(_ app: XCUIApplication) -> Int {
        app.buttons.matching(NSPredicate(format: "label == 'Remove attachment'")).count
    }

    @MainActor private func close(_ app: XCUIApplication) {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.06)).tap()
        check(anyElement(app, identified: "new-composer").waitForNonExistence(timeout: 10), "the composer closed")
    }

    @MainActor private func reopen(_ app: XCUIApplication) {
        let new = app.buttons["tab-new"]
        expect(new, within: Wait.sync, "The bar has no New"); new.tap()
        let row = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == 'Issue'")).firstMatch
        expect(row, within: Wait.nav, "The New popup has no Issue"); row.tap()
        expect(anyElement(app, identified: "new-composer"), within: Wait.sync, "No composer")
    }

    @MainActor private func waitForTiles(_ app: XCUIApplication, _ count: Int, _ what: String) {
        let end = Date().addingTimeInterval(40)
        while tiles(app) != count, Date() < end { settle(1) }
        check(tiles(app) == count, what)
    }

    /// Two pictures come back after the app was closed, also when the first
    /// opening has no network; the issue takes them along.
    @MainActor func testDraft() {
        let app = start(), title = "Run draft"
        composer(app, title); addPhotos(app, 2); settle(4); close(app)
        check(has(app, "Draft saved").waitForExistence(timeout: 20), "draft: saved, with its files"); keep(app, "draft-saved")
        settle(3); app.terminate(); mode("down"); app.launch(); settle(4)
        reopen(app); settle(6); keep(app, "draft-offline")
        let field = app.textFields["new-composer-title"]
        if field.exists { field.tap(); field.typeText(" again") }
        dismissKeyboard(app); close(app); settle(3)
        app.terminate(); mode("ok"); app.launch(); settle(4)
        reopen(app); waitForTiles(app, 2, "draft: both pictures are back"); keep(app, "draft-back")
        anyElement(app, identified: "new-composer-action").tap()
        landed(app, title); settle(3); keep(app, "draft-filed")
    }

    /// Closed before its picture could be stored: no "Draft saved" until it is.
    @MainActor func testDraftUploadFails() {
        let app = start(), title = "Run draft refused"
        composer(app, title); mode("down"); addPhotos(app, 1); close(app)
        check(has(app, "Couldn't upload").waitForExistence(timeout: 60), "draft: the toast names the file"); keep(app, "draft-failed")
        check(!has(app, "Draft saved").exists, "draft: it does not say saved")
        mode("ok"); app.buttons["Retry"].firstMatch.tap()
        check(has(app, "Draft saved").waitForExistence(timeout: 20), "draft: saved after Retry")
        reopen(app); waitForTiles(app, 1, "draft: the picture is there")
        anyElement(app, identified: "new-composer-action").tap(); landed(app, title)
    }

    // MARK: - A sub-issue with a picture in its text

    @MainActor func testSubIssue() {
        let app = start(), title = "Run sub-issue"
        let tab = shellEntry(app, "tab-issues", within: 20)
        if tab.exists, tab.isHittable { tab.tap() }
        let row = has(app, "APP-2")
        expect(row, within: 30, "APP-2 isn't listed"); row.tap(); settle(2)
        let add = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'sub-issues-add'")).firstMatch
        for _ in 0..<8 where !(add.exists && add.isHittable) { app.swipeUp() }
        keep(app, "sub-parent"); add.tap()
        let field = anyElement(app, identified: "issue-title-field")
        expect(field, within: Wait.nav, "No new sub-issue page")
        field.tap(); field.typeText(title)
        let text = anyElement(app, identified: "issue-description")
        text.tap(); app.typeText("With a picture."); keep(app, "sub-typed")
        app.buttons["Insert image"].firstMatch.tap(); settle(1); keep(app, "sub-menu")
        let photo = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'photo'")).firstMatch
        if photo.waitForExistence(timeout: 3) { photo.tap() }
        pick(app, 1)
        mode("refuse 1")
        anyElement(app, identified: "issue-draft-create").tap()
        check(has(app, "Couldn't upload").waitForExistence(timeout: 20), "sub-issue: the toast names it"); keep(app, "sub-failed")
        check(anyElement(app, identified: "issue-draft-create").exists, "sub-issue: the page stays")
        mode("ok"); app.buttons["Retry"].firstMatch.tap()
        check(anyElement(app, identified: "issue-draft-create").waitForNonExistence(timeout: 30), "sub-issue: filed")
        settle(3); keep(app, "sub-filed")
    }

    // MARK: - Sharing out of Photos

    @MainActor func testShare() {
        let app = start(); settle(4); app.terminate()
        let photos = XCUIApplication(bundleIdentifier: "com.apple.mobileslideshow")
        photos.terminate(); photos.launch(); settle(4)
        for label in ["Continue", "Not Now"] where photos.buttons[label].exists { photos.buttons[label].tap(); settle(1) }
        if !photos.buttons["Share"].exists { photos.coordinate(withNormalizedOffset: CGVector(dx: 0.17, dy: 0.25)).tap() }
        settle(2); keep(photos, "share-photo")
        photos.buttons["Share"].firstMatch.tap(); settle(4); keep(photos, "share-sheet")
        let target = photos.descendants(matching: .any).matching(NSPredicate(format: "label == 'Exponential'")).firstMatch
        if !target.waitForExistence(timeout: 5), photos.cells["More"].exists { photos.cells["More"].tap(); settle(2) }
        expect(target, within: 10, "Exponential isn't in the share sheet"); target.tap(); settle(6); keep(photos, "share-to")
        has(photos, "New issue").tap(); settle(3); keep(photos, "share-issue")
        if photos.textFields["Issue title"].exists { photos.textFields["Issue title"].tap(); photos.typeText("Run share ") }
        mode("refuse 1")
        let create = photos.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Create' AND label ENDSWITH 'issue'")).firstMatch
        for _ in 0..<4 where !(create.exists && create.isHittable) { photos.swipeUp() }
        create.tap()
        check(has(photos, "Couldn't upload").waitForExistence(timeout: 20), "share: the toast names it"); keep(photos, "share-failed")
        mode("ok"); photos.buttons["Retry"].firstMatch.tap()
        check(create.waitForNonExistence(timeout: 30), "share: the sheet closed"); settle(2); keep(photos, "share-done")
    }
}
