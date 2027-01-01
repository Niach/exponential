import XCTest

/// Files of encrypted chats in the real app, against server.sh (made-up data).
/// `run.sh` copies this file in and hands over the RUN_ values.
final class FileRunTests: XCTestCase {
    private var env: [String: String] { ProcessInfo.processInfo.environment }
    override func setUpWithError() throws { try XCTSkipIf(env["RUN_OUT"] == nil, "only through scripts/app-runs/ios/run.sh") }
    private var out: String { env["RUN_OUT"]! }
    private var dir: String { env["RUN_DIR"]! }
    private func say(_ line: String) {
        let url = URL(fileURLWithPath: out + "/result.txt")
        let old = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        try? (old + line + "\n").write(to: url, atomically: true, encoding: .utf8)
    }
    private func check(_ ok: Bool, _ what: String) { say("\(ok ? "PASS" : "FAIL") \(what)"); XCTAssertTrue(ok, what) }
    private func keep(_ name: String) {
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(out)/\(name).png"))
    }
    @MainActor private func dump(_ app: XCUIApplication, _ name: String) {
        try? app.debugDescription.write(toFile: "\(out)/\(name).txt", atomically: true, encoding: .utf8)
    }
    @MainActor private func has(_ app: XCUIApplication, _ text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }
    private func cmd(_ s: String) { try? s.write(toFile: dir + "/cmd", atomically: true, encoding: .utf8) }
    private func mode(_ s: String) { try? s.write(toFile: env["RUN_MODE"]!, atomically: true, encoding: .utf8) }
    private func log() -> String { (try? String(contentsOfFile: dir + "/log", encoding: .utf8)) ?? "" }
    private func waitLog(_ s: String, _ t: Double = 30) -> Bool {
        let end = Date().addingTimeInterval(t)
        while Date() < end { if log().contains(s) { return true }; usleep(100_000) }
        return false
    }
    /// The opened copies on this simulator's disk, read past the sandbox.
    private func copies() -> [String] {
        let root = env["RUN_CONTAINERS"]!, fm = FileManager.default
        var found: [String] = []
        for app in (try? fm.contentsOfDirectory(atPath: root)) ?? [] {
            let base = "\(root)/\(app)/Library/Caches/opened-files"
            guard let e = fm.enumerator(atPath: base) else { continue }
            for case let f as String in e {
                var isDir: ObjCBool = false
                if fm.fileExists(atPath: "\(base)/\(f)", isDirectory: &isDir), !isDir.boolValue { found.append(f) }
            }
        }
        return found
    }
    private func noCopies(_ t: Double = 5) -> Bool {
        let end = Date().addingTimeInterval(t)
        while Date() < end { if copies().isEmpty { return true }; usleep(100_000) }
        return copies().isEmpty
    }
    @MainActor private func start() -> XCUIApplication {
        continueAfterFailure = true
        mode("ok")
        let app = makeScreenshotApp()
        app.launchEnvironment["EXP_RUN_KEYS"] = env["RUN_KEYS"]
        app.launchEnvironment["EXP_RUN_DIR"] = dir
        if let size = env["RUN_TEXT"] { app.launchArguments += ["-UIPreferredContentSizeCategoryName", size] }
        launchSignedIn(app)
        return app
    }
    @MainActor private func open(_ app: XCUIApplication, _ title: String) {
        let tab = shellEntry(app, "tab-chats", within: 20)
        if tab.exists, tab.isHittable { tab.tap() }
        let row = has(app, title)
        XCTAssertTrue(row.waitForExistence(timeout: 30), "no chat \(title)")
        for _ in 0..<8 where !row.isHittable { app.swipeUp() }
        row.tap()
        _ = anyElement(app, identified: "chat-screen").waitForExistence(timeout: 15)
        settle(3)
    }
    @MainActor private func back(_ app: XCUIApplication) { if !isSplitLayout { goBack(app); settle(1) } }

    @MainActor func testWalk() {
        let app = start()
        for (i, t) in ["Files that don't open", "Pictures from the site visit", "Clip, note and report", "Removed and damaged files", "Pick a front page", "Plan for the front page", "Plain files as today", "Large files", "Long page"].enumerated() {
            open(app, t); keep("\(i + 1)"); dump(app, "\(i + 1)"); say("\(t): \(copies().count) copies on disk"); back(app)
        }
        check(noCopies(), "nothing opened is left once the chats are closed: \(copies().count)")
    }

    @MainActor private func toast(_ app: XCUIApplication, _ text: String, _ t: Double = 10) -> Bool { has(app, text).waitForExistence(timeout: t) }
    @MainActor private func tapFile(_ app: XCUIApplication, _ name: String) {
        let e = has(app, name); XCTAssertTrue(e.waitForExistence(timeout: 15), "no \(name)")
        for _ in 0..<5 where !e.isHittable { app.swipeUp() }
        e.tap()
    }

    /// A video with its poster, a sound, a report under its cleaned name, a file that only claims to be a picture.
    @MainActor func testOpen() {
        let app = start(); open(app, "Clip, note and report"); keep("open-0"); dump(app, "open-0")
        tapFile(app, "clip.mp4"); settle(3); keep("open-video"); dump(app, "open-video")
        check(copies().contains { $0.hasSuffix("clip.mp4") }, "the clip's copy is there while it plays: \(copies().count)")
        let done = app.buttons.matching(NSPredicate(format: "label IN {'Close', 'Done'}")).firstMatch
        if done.waitForExistence(timeout: 3) { done.tap() } else { app.tap(); settle(1); done.tap() }
        settle(2)
        check(!copies().contains { $0.hasSuffix("clip.mp4") }, "the clip's copy is gone once the player closed")
        tapFile(app, "note.m4a"); settle(3); keep("open-audio")
        if done.waitForExistence(timeout: 3) { done.tap() } else { app.tap(); settle(1); done.tap() }
        settle(2)
        tapFile(app, "Report"); settle(3); keep("open-share"); dump(app, "open-share"); say("share copy: \(copies())")
        app.swipeDown(velocity: .fast); settle(2)
        if has(app, "Close").isHittable { has(app, "Close").tap() }
        settle(2); keep("open-end"); say("left: \(copies().count)")
    }

    @MainActor func testDamaged() {
        let app = start(); open(app, "Removed and damaged files"); keep("bad-0"); dump(app, "bad-0")
        tapFile(app, "damaged.pdf"); settle(2); keep("bad-1"); dump(app, "bad-1")
        check(noCopies(2), "a damaged file leaves nothing: \(copies().count)")
    }

    @MainActor func testOffline() {
        let app = start(); open(app, "Clip, note and report"); mode("down"); settle(1)
        tapFile(app, "Report"); settle(3); keep("off-1"); dump(app, "off-1")
        check(noCopies(2), "no network: nothing on disk")
        mode("ok"); settle(6); tapFile(app, "Report"); settle(4); keep("off-2")
        check(!copies().isEmpty, "network back: it opens")
    }

    /// Signing out while 50 MB are on their way.
    @MainActor func testSignOut() {
        let app = start(); open(app, "Large files"); settle(2); mode("slow 4000000")
        tapFile(app, "archive.zip"); settle(3); keep("out-1")
        say("while opening: \(copies().count) files on disk")
        check(!copies().isEmpty, "the open is running")
        cmd("signout"); check(waitLog("signout", 20), "signed out")
        check(noCopies(3), "nothing is left after signing out: \(copies())")
        mode("ok"); settle(5); keep("out-2"); check(noCopies(1), "and nothing comes back")
    }

    /// The app goes away and comes back while a file opens.
    @MainActor func testBackground() {
        let app = start(); open(app, "Large files"); settle(2); mode("slow 8000000")
        tapFile(app, "archive.zip"); settle(2)
        XCUIDevice.shared.press(.home); settle(4); app.activate(); settle(10); keep("bg-1"); dump(app, "bg-1")
        say("back: \(copies().count) files on disk"); mode("ok")
    }

    /// Killed while a file opens: the next start leaves nothing.
    @MainActor func testKill() {
        let app = start(); open(app, "Large files"); settle(2); mode("slow 4000000")
        tapFile(app, "archive.zip"); settle(3); check(!copies().isEmpty, "the open is running")
        app.terminate(); say("killed: \(copies().count) files on disk"); mode("ok")
        app.launch(); settle(4); check(noCopies(5), "nothing is left after the next start: \(copies().count)")
    }

    @MainActor func testMeasure() {
        let app = start(); open(app, "Large files"); settle(2)
        for id in (env["RUN_BIG"] ?? "").split(separator: ",") {
            for n in 1...3 { cmd("measure \(id)"); check(waitLogCount("measure", n), "measured"); settle(1) }
        }
        say(log())
    }
    private func waitLogCount(_ s: String, _ n: Int) -> Bool {
        let end = Date().addingTimeInterval(30)
        while Date() < end { if log().components(separatedBy: s).count > n { return true }; usleep(100_000) }
        return false
    }

    @MainActor func testViewer() {
        let app = start(); open(app, "Pictures from the site visit"); keep("view-0"); dump(app, "view-0")
        let pic = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Büro 1' OR label CONTAINS 'photo.jpg'")).firstMatch
        XCTAssertTrue(pic.waitForExistence(timeout: 10)); pic.tap(); settle(2); keep("view-1"); dump(app, "view-1")
    }

    @MainActor func testAnswer() {
        let app = start(); open(app, "Pick a front page"); keep("ask-0"); dump(app, "ask-0")
        has(app, "Draft B").tap(); settle(2); keep("ask-1"); dump(app, "ask-1")
        back(app); open(app, "Plan for the front page"); keep("plan-0"); dump(app, "plan-0")
    }

    private func shareLeft() -> [String] {
        let root = env["RUN_CONTAINERS"]!, fm = FileManager.default
        return ((try? fm.contentsOfDirectory(atPath: root)) ?? []).flatMap { app in
            (fm.enumerator(atPath: "\(root)/\(app)/tmp/image-share")?.allObjects as? [String]) ?? []
        }
    }
    @MainActor private func sharePicture(_ app: XCUIApplication) {
        open(app, "Pictures from the site visit")
        let pic = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Büro 1' OR label CONTAINS 'photo.jpg'")).firstMatch
        XCTAssertTrue(pic.waitForExistence(timeout: 10)); pic.press(forDuration: 1.0); settle(1); keep("share-menu"); dump(app, "share-menu")
        has(app, "Share").tap(); settle(3); keep("share-sheet"); dump(app, "share-sheet")
        check(copies().contains { $0.hasSuffix(".png") }, "the shared picture is in the private folder: \(copies())")
        check(shareLeft().isEmpty, "nothing in tmp/image-share: \(shareLeft())")
    }
    @MainActor func testSharePicture() {
        let app = start(); sharePicture(app)
        app.swipeDown(velocity: .fast); settle(2)
        let close = app.buttons["Close"]; if close.exists, close.isHittable { close.tap() }
        settle(2); keep("share-closed"); say("after the sheet: \(copies())")
        back(app); settle(2); check(noCopies(3), "nothing is left: \(copies())"); check(shareLeft().isEmpty, "nor in tmp")
    }
    @MainActor func testSignOutWhileSharing() {
        let app = start(); sharePicture(app); cmd("signout"); check(waitLog("signout", 20), "signed out")
        settle(2); keep("share-out"); check(noCopies(3), "nothing is left: \(copies())"); check(shareLeft().isEmpty, "nor in tmp")
    }
    @MainActor func testSignOutWhilePlaying() {
        let app = start(); open(app, "Clip, note and report"); tapFile(app, "clip.mp4"); settle(2)
        check(!copies().isEmpty, "playing"); cmd("signout"); check(waitLog("signout", 20), "signed out")
        settle(2); keep("play-out"); check(noCopies(3), "nothing is left: \(copies())")
    }
    /// A long result picture, then a second person of the same team on this phone.
    @MainActor func testSecondAccount() {
        let app = start(); open(app, "Long page"); settle(3); keep("second-1"); dump(app, "second-1")
        cmd("signout"); check(waitLog("signout", 20), "signed out"); settle(2); keep("second-2")
        signIn(app, email: ScreenshotSeed.starterEmail, password: ScreenshotSeed.starterPassword)
        dismissSavePasswordSheet(timeout: 5)
        open(app, "Long page"); settle(4); keep("second-3"); dump(app, "second-3")
        check(noCopies(1), "the second person's app opened nothing: \(copies().count)")
    }
    @MainActor func testLock() {
        let app = start(); open(app, "Large files"); settle(2); mode("slow 8000000")
        tapFile(app, "archive.zip"); settle(2)
        XCUIDevice.shared.perform(NSSelectorFromString("pressLockButton")); settle(10); keep("lock-1")
        say("locked: \(copies().count) files on disk"); mode("ok")
        XCUIDevice.shared.press(.home); settle(1); app.activate(); settle(8); keep("lock-2"); dump(app, "lock-2")
        say("unlocked: \(copies())")
    }
}
