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
    /// What the rest of a test stands on: without it the test ends here.
    @MainActor private func must(_ ok: Bool, _ what: String) {
        if ok { return }
        say("STOP \(what)"); keep("stop"); dump(XCUIApplication(), "stop"); copyStore("stop"); continueAfterFailure = false; XCTFail("not reached: \(what)")
    }
    private func keep(_ name: String) {
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(out)/\(name).png"))
    }
    /// The app's own database as it is now (made-up data), for a closer look.
    private func copyStore(_ name: String) {
        guard env["RUN_STORE"] != nil else { return }
        let root = env["RUN_CONTAINERS"]!, fm = FileManager.default
        for app in (try? fm.contentsOfDirectory(atPath: root)) ?? [] {
            let dir = "\(root)/\(app)/Library/Application Support/Exponential"
            for f in (try? fm.contentsOfDirectory(atPath: dir)) ?? [] where f.contains("-v5.sqlite") {
                try? fm.createDirectory(atPath: "\(out)/\(name)-store", withIntermediateDirectories: true)
                try? fm.copyItem(atPath: "\(dir)/\(f)", toPath: "\(out)/\(name)-store/\(f)")
            }
        }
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
    private func noCopies(_ t: Double = 5) -> Bool { until(t) { copies().isEmpty } }
    private func until(_ t: Double, _ ok: () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(t)
        while Date() < end { if ok() { return true }; usleep(100_000) }
        return ok()
    }
    /// Folders of files that are opening or open.
    private func opens() -> Int {
        let root = env["RUN_CONTAINERS"]!, fm = FileManager.default
        func sub(_ path: String) -> [String] {
            ((try? fm.contentsOfDirectory(atPath: path)) ?? []).map { "\(path)/\($0)" }.filter { var d: ObjCBool = false; return fm.fileExists(atPath: $0, isDirectory: &d) && d.boolValue }
        }
        return sub(root).flatMap { sub("\($0)/Library/Caches/opened-files") }.flatMap(sub).flatMap(sub).count
    }
    private func nothingLeft(_ t: Double = 5) -> Bool { until(t) { copies().isEmpty && opens() == 0 } }
    private func left() -> String { "\(copies().count) files, \(opens()) folders" }
    @MainActor private func start() -> XCUIApplication {
        continueAfterFailure = true
        mode("ok")
        let app = makeScreenshotApp()
        app.launchEnvironment["EXP_RUN_KEYS"] = env["RUN_KEYS"]
        app.launchEnvironment["EXP_RUN_DIR"] = dir
        _ = launchSignedIn(app, extraArguments: env["RUN_TEXT"].map { ["-UIPreferredContentSizeCategoryName", $0] } ?? [])
        return app
    }
    /// Drags the page under `x` by about a third of the screen, without a throw.
    @MainActor private func drag(_ app: XCUIApplication, _ x: CGFloat, up: Bool, step: CGFloat = 0.32) {
        let h = app.frame.height, zero = app.coordinate(withNormalizedOffset: .zero)
        let low = zero.withOffset(CGVector(dx: x, dy: h * (0.36 + step))), high = zero.withOffset(CGVector(dx: x, dy: h * 0.36))
        (up ? low : high).press(forDuration: 0.02, thenDragTo: up ? high : low, withVelocity: XCUIGestureVelocity(350), thenHoldForDuration: 0.25)
    }
    /// Scrolls until the element stands clear of the bars.
    @MainActor private func reach(_ app: XCUIApplication, _ e: XCUIElement, x: CGFloat, up first: Bool) -> Bool {
        let h = app.frame.height; var up = first, misses = 0, last: CGFloat?, step: CGFloat = 0.32
        var trail: [String] = []; defer { if trail.count >= 15 { say("searched: \(trail.joined(separator: " | "))") } }
        for _ in 0..<45 {
            if e.exists {
                let y = e.frame.midY
                if y > 165, y < h - 170 { return true }
                if let last, abs(last - y) < 2 { return e.isHittable }
                if let last, (last > h / 2) != (y > h / 2) { step = max(0.08, step / 2) }
                last = y; drag(app, x, up: y > h / 2, step: step)
            } else {
                misses += 1; last = nil
                trail.append("\(up ? "up" : "down") \(app.buttons.matching(identifier: "chat-row").allElementsBoundByIndex.last?.label.prefix(28) ?? "-")")
                // The list's end, or long enough one way: the other way.
                if misses == 15 || (misses < 15 && trail.count > 2 && trail.suffix(3).allSatisfy { $0 == trail.last }) { up.toggle(); misses = max(misses, 15) }
                drag(app, x, up: up)
            }
        }
        return false
    }
    /// The chat rows on the screen and where they stand.
    @MainActor private func places(_ app: XCUIApplication) -> String {
        guard let all = try? app.snapshot() else { return "-" }
        var found: [String] = []
        func walk(_ e: XCUIElementSnapshot) {
            if e.identifier == "chat-row", e.frame.maxY > 0, e.frame.minY < app.frame.height { found.append("\(e.label.prefix(22))@\(Int(e.frame.minY))") }
            e.children.forEach(walk)
        }
        walk(all); return found.joined(separator: " | ")
    }
    @MainActor private func open(_ app: XCUIApplication, _ title: String) {
        let tab = shellEntry(app, "tab-chats", within: 20)
        if tab.exists, tab.isHittable { tab.tap() }
        let rows = app.buttons.matching(identifier: "chat-row")
        let at = Date()
        must(rows.firstMatch.waitForExistence(timeout: 90), "the chat list")
        if Date().timeIntervalSince(at) > 10 { say("the chat list took \(Int(Date().timeIntervalSince(at))) s") }
        let row = rows.matching(NSPredicate(format: "label BEGINSWITH %@ OR label CONTAINS %@", "\(title),", ", \(title),")).firstMatch
        must(reach(app, row, x: rows.firstMatch.frame.midX, up: true), "\(title) in the list")
        let named = app.staticTexts.matching(NSPredicate(format: "identifier == 'chat-title' AND label == %@", title)).firstMatch
        let before = places(app)
        row.tap()
        var shown = named.waitForExistence(timeout: 15)
        if !shown {
            let other = app.staticTexts.matching(identifier: "chat-title").firstMatch, now = places(app)
            say("tapped \(title), open: \(other.exists ? other.label : "nothing")")
            say("rows before: \(before)"); say("rows after: \(now)"); keep("other-chat")
            // The run's server lets its "running" chats rest within the first
            // minutes, which sorts the list anew: under the tap as well. Once more then.
            if isSplitLayout, other.exists, before != now {
                say("the list had changed meanwhile, once more")
                let tab = shellEntry(app, "tab-chats", within: 20); if tab.exists, tab.isHittable { tab.tap() }
                must(reach(app, row, x: rows.firstMatch.frame.midX, up: true), "\(title) in the list"); row.tap()
                shown = named.waitForExistence(timeout: 15)
            }
        }
        must(shown, "\(title) is open")
        settle(3)
    }
    /// A file of a message, by the name it shows ("image" for every picture).
    @MainActor private func file(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier IN {'user-message-bubble', 'chat-bubble'} AND label BEGINSWITH %@", name)).firstMatch
    }
    /// Taps an element where it stood a moment ago: what goes away by itself
    /// (the player's controls) fails no query in between.
    @MainActor private func tapNow(_ app: XCUIApplication, _ e: XCUIElement) -> Bool {
        guard let at = try? e.snapshot().frame, at.width > 0 else { return false }
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: at.midX, dy: at.midY)).tap()
        return true
    }
    /// The player covers the chat, so the chat's page is back once it closed.
    @MainActor private func closePlayer(_ app: XCUIApplication) {
        let close = app.buttons["Close Button"], page = anyElement(app, identified: "chat-screen")
        check(!page.exists, "the player covers the chat")
        for _ in 0..<10 where !page.exists {
            if !tapNow(app, close) { app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.25)).tap(); usleep(300_000) }
            else { _ = page.waitForExistence(timeout: 3) }
        }
        must(page.exists, "the player is closed")
    }
    /// How long the player's controls stay by themselves.
    @MainActor func testControls() {
        let app = start(); open(app, "Clip, note and report")
        tapFile(app, "note.m4a"); let at = Date(), close = app.buttons["Close Button"], page = anyElement(app, identified: "chat-screen")
        while Date().timeIntervalSince(at) < 14 {
            let c = close.exists, p = page.exists
            say("\(String(format: "%.1f", Date().timeIntervalSince(at))) s: close button \(c), chat \(p)"); usleep(400_000)
        }
        keep("controls"); closePlayer(app)
    }
    /// The system's sheet takes a while on a fresh simulator: three pictures.
    @MainActor private func sheet(_ app: XCUIApplication, _ name: String) {
        for (i, wait) in [2, 4, 8].enumerated() { settle(UInt32(wait)); keep("\(name)-\(i + 1)") }
        dump(app, name)
    }
    /// A slow simulator fills the sheet late, and until then it stays where
    /// it is: dragged down until it has gone.
    @MainActor private func closeSheet(_ app: XCUIApplication) {
        let open = anyElement(app, identified: "ActivityListView"), at = Date()
        check(open.exists, "the sheet is open")
        // The system reports the sheet with its own place or as the whole screen,
        // and its button with or without the sheet's place: both are tried.
        let zero = app.coordinate(withNormalizedOffset: .zero), h = app.frame.height; var n = 0
        repeat {
            n += 1; guard let at = try? open.snapshot().frame else { break }
            let button = (try? app.buttons["header.closeButton"].snapshot().frame).flatMap { $0.width > 0 ? $0 : nil }
            let top = at.minY > 0 ? at.minY + 42 : max(button?.midY ?? 0, 104)
            switch n % 3 {
            case 1: zero.withOffset(CGVector(dx: at.maxX - 42, dy: top)).tap()
            case 2: if let button { zero.withOffset(CGVector(dx: button.midX, dy: button.midY)).tap() }
            default: zero.withOffset(CGVector(dx: at.midX, dy: top)).press(forDuration: 0.05, thenDragTo: zero.withOffset(CGVector(dx: at.midX, dy: h * 0.95)))
            }
        } while !open.waitForNonExistence(timeout: 4) && Date().timeIntervalSince(at) < 90
        say("the sheet took \(Int(Date().timeIntervalSince(at))) s to close"); must(!open.exists, "the sheet is closed")
    }
    @MainActor private func back(_ app: XCUIApplication) { if !isSplitLayout { goBack(app); settle(1) } }

    @MainActor func testWalk() {
        let app = start()
        for (i, t) in ["Files that don't open", "Pictures from the site visit", "Clip, note and report", "Removed and damaged files", "Pick a front page", "Plan for the front page", "Plain files as today", "Large files", "Long page"].enumerated() {
            open(app, t); keep("\(i + 1)"); dump(app, "\(i + 1)"); say("\(t): \(copies().count) copies on disk"); back(app)
        }
        check(noCopies(), "nothing opened is left once the chats are closed: \(copies().count)")
    }

    /// The chats with the most files, again and again.
    @MainActor func testChats() {
        let app = start()
        for _ in 0..<2 { for t in ["Clip, note and report", "Pictures from the site visit", "Large files"] { open(app, t); back(app) } }
    }

    @MainActor private func toast(_ app: XCUIApplication, _ text: String, _ t: Double = 10) -> Bool { has(app, text).waitForExistence(timeout: t) }
    @MainActor private func tapFile(_ app: XCUIApplication, _ name: String) {
        let e = file(app, name)
        must(reach(app, e, x: app.frame.width * 0.65, up: false), "\(name) in the chat")
        e.tap()
    }

    /// A video with its poster, a sound, a report under its cleaned name, a file that only claims to be a picture.
    @MainActor func testOpen() {
        let app = start(); open(app, "Clip, note and report"); keep("open-0"); dump(app, "open-0")
        tapFile(app, "clip.mp4"); settle(3); keep("open-video"); dump(app, "open-video")
        check(copies().contains { $0.hasSuffix("clip.mp4") }, "the clip's copy is there while it plays: \(copies().count)")
        closePlayer(app); keep("open-video-closed")
        check(until(5) { !copies().contains { $0.hasSuffix("clip.mp4") } }, "the clip's copy is gone once the player closed")
        tapFile(app, "note.m4a"); settle(3); keep("open-audio")
        check(copies().contains { $0.hasSuffix("note.m4a") }, "the note's copy is there while it plays")
        closePlayer(app)
        check(until(5) { !copies().contains { $0.hasSuffix("note.m4a") } }, "the note's copy is gone once the player closed")
    }

    /// A report in the system's sheet, and the same for a plain file.
    @MainActor func testShareFile() {
        let app = start(); open(app, "Clip, note and report"); tapFile(app, "Report"); sheet(app, "sheet")
        check(copies().contains { $0.hasSuffix("Report_.pdf") }, "the report's copy is there under its cleaned name: \(copies().count)")
        closeSheet(app); keep("sheet-closed")
        check(until(8) { !copies().contains { $0.hasSuffix("Report_.pdf") } }, "the report's copy is gone once the sheet closed")
        back(app); open(app, "Plain files as today"); tapFile(app, "report.pdf"); sheet(app, "plain")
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
        mode("ok"); settle(6); tapFile(app, "Report"); sheet(app, "off-2")
        check(!copies().isEmpty, "network back: it opens")
    }

    /// Opens the 51 MB archive slowly; the test goes on while it is under way.
    @MainActor private func openLarge(_ speed: Int) -> XCUIApplication {
        let app = start(); open(app, "Large files"); must(nothingLeft(15), "the posters are done")
        mode("slow \(speed)"); tapFile(app, "archive.zip")
        must(until(5) { opens() > 0 }, "the archive is opening"); settle(2)
        say("opening: \(left())"); must(!copies().contains { $0.hasSuffix("archive.zip") }, "still under way")
        return app
    }
    /// Signing out while 50 MB are on their way.
    @MainActor func testSignOut() {
        let app = openLarge(4_000_000); keep("out-1"); dump(app, "out-1")
        cmd("signout"); check(waitLog("signout", 20), "signed out")
        check(nothingLeft(3), "nothing is left after signing out: \(left())")
        mode("ok"); settle(6); keep("out-2"); check(nothingLeft(1), "and nothing comes back: \(left())")
    }

    /// The app goes away and comes back while a file opens: it opens, or says it couldn't.
    @MainActor func testBackground() {
        let app = openLarge(6_000_000)
        XCUIDevice.shared.press(.home); settle(5); say("away: \(left())"); app.activate(); settle(1); keep("bg-1"); mode("ok")
        ended(app, "bg")
    }
    @MainActor private func ended(_ app: XCUIApplication, _ name: String) {
        var opened = false, told = false; let at = Date()
        _ = until(100) {
            opened = copies().contains { $0.hasSuffix("archive.zip") }
            told = !opened && has(app, "Couldn't download the file").exists
            return opened || told
        }
        sheet(app, name); say("back: \(opened ? "opened" : told ? "said it couldn't" : "neither") after \(Int(Date().timeIntervalSince(at))) s, \(left())")
        check(opened || told, "the file opened, or the app said it couldn't")
        if opened { closeSheet(app) }
        check(nothingLeft(10), "nothing is left afterwards: \(left())")
    }

    /// Killed while a file opens: the next start leaves nothing.
    @MainActor func testKill() {
        let app = openLarge(4_000_000)
        app.terminate(); say("killed: \(left())"); mode("ok")
        app.launchArguments.removeAll { $0 == "-uiTestingReset" }
        app.launch(); settle(4); check(nothingLeft(8), "nothing is left after the next start: \(left())")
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
        tapFile(app, "image"); settle(2); keep("view-1"); dump(app, "view-1")
    }

    @MainActor func testAnswer() {
        let app = start(); open(app, "Pick a front page"); keep("ask-0"); dump(app, "ask-0")
        let b = app.buttons.matching(NSPredicate(format: "identifier == 'decision-card-option' AND label == 'Draft B'")).firstMatch
        must(b.waitForExistence(timeout: 10), "the card's choices"); b.tap(); settle(1); keep("ask-1")
        let send = app.buttons["decision-card-answer"]
        send.tap(); settle(2); keep("ask-2"); dump(app, "ask-2")
        check((try? send.snapshot())?.isEnabled != true, "the answer is sent once: the card takes no other")
        settle(20); say("20 s later: \(send.exists ? "the card still waits" : "the card is done")"); keep("ask-3"); dump(app, "ask-3")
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
        let pic = file(app, "image"); must(reach(app, pic, x: app.frame.width * 0.65, up: false), "a picture in the chat")
        pic.press(forDuration: 1.0); settle(1); keep("share-menu"); dump(app, "share-menu")
        let share = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Share' AND elementType IN {9, 54, 56}")).firstMatch
        must(share.waitForExistence(timeout: 5), "Share in the picture's menu"); share.tap(); sheet(app, "share-sheet")
        check(copies().contains { $0.hasSuffix(".png") }, "the shared picture is in the private folder: \(copies())")
        check(shareLeft().isEmpty, "nothing in tmp/image-share: \(shareLeft())")
    }
    @MainActor func testSharePicture() {
        let app = start(); sharePicture(app)
        closeSheet(app); keep("share-closed"); say("after the sheet: \(copies())")
        back(app); settle(2); check(noCopies(3), "nothing is left: \(copies())"); check(shareLeft().isEmpty, "nor in tmp")
    }
    @MainActor func testSignOutWhileSharing() {
        let app = start(); sharePicture(app); cmd("signout"); check(waitLog("signout", 20), "signed out")
        settle(2); keep("share-out"); check(noCopies(3), "nothing is left: \(copies())"); check(shareLeft().isEmpty, "nor in tmp")
    }
    @MainActor func testSignOutWhilePlaying() {
        let app = start(); open(app, "Clip, note and report"); tapFile(app, "clip.mp4")
        check(until(30) { !copies().isEmpty }, "playing"); settle(1); cmd("signout"); check(waitLog("signout", 20), "signed out")
        settle(2); keep("play-out"); check(noCopies(3), "nothing is left: \(copies())")
    }
    @MainActor private func results(_ app: XCUIApplication) {
        let tab = app.buttons["session-tabs-results"]
        must(tab.waitForExistence(timeout: 10), "the Results tab")
        let at = Date(), counted = until(90) { tab.exists && tab.label != "Results" }
        say("results tab: \(counted ? tab.label : "no count") after \(Int(Date().timeIntervalSince(at))) s")
        for _ in 0..<4 where !tab.isSelected { tab.tap(); settle(1) }
        must(tab.isSelected, "the Results tab is selected"); settle(4)
    }
    /// One fresh look at a chat with a result: how long its count takes.
    @MainActor func testLongPage() {
        let app = start(), tab = app.buttons["session-tabs-results"]
        open(app, "Long page"); let at = Date(), counted = until(40) { tab.label != "Results" }
        say("\(counted ? tab.label : "no count") after \(Int(Date().timeIntervalSince(at))) s"); keep("long"); dump(app, "long"); copyStore("long")
    }
    /// When the Results tab counts a chat's result: at once, later, on a second visit.
    @MainActor func testResults() {
        let app = start(), tab = app.buttons["session-tabs-results"]
        func look(_ when: String) { say("\(when): \(tab.label), \(tab.isSelected ? "selected" : "not selected")") }
        open(app, "Long page"); look("first visit"); settle(10); look("10 s later"); dump(app, "results-1")
        tab.tap(); settle(2); look("tapped"); keep("results-1")
        back(app); open(app, "Long page"); look("second visit"); tab.tap(); settle(3); look("tapped"); keep("results-2")
        back(app); open(app, "Plan for the front page"); back(app); open(app, "Long page"); look("after another chat"); tab.tap(); settle(3); look("tapped"); keep("results-3"); dump(app, "results-3")
    }
    /// A long result picture, then a second person of the same team on this phone.
    @MainActor func testSecondAccount() { secondAccount(keys: true) }
    /// The same with the keys gone: nothing of the first person's pictures shows.
    @MainActor func testSecondAccountNoKeys() { secondAccount(keys: false) }
    @MainActor private func secondAccount(keys: Bool) {
        let app = start(); open(app, "Long page"); results(app); keep("second-1"); dump(app, "second-1")
        cmd("signout"); check(waitLog("signout", 20), "signed out")
        if !keys { cmd("forget"); check(waitLog("forgot", 10), "the keys are gone") }
        settle(2); keep("second-2")
        signIn(app, email: ScreenshotSeed.starterEmail, password: ScreenshotSeed.starterPassword)
        // A teammate's chat isn't in their list: through a link in their own.
        open(app, "Where the long page is"); keep("second-link"); dump(app, "second-link")
        // The link is the last words of its line, not an element of its own.
        let link = app.textViews.matching(NSPredicate(format: "label ENDSWITH 'the long page'")).firstMatch
        let page = app.staticTexts.matching(NSPredicate(format: "identifier == 'chat-title' AND label == 'Long page'")).firstMatch
        must(link.waitForExistence(timeout: 10), "the link")
        for _ in 0..<3 where !page.exists { if link.exists { link.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5)).tap() }; _ = page.waitForExistence(timeout: 15) }
        must(page.exists, "Long page is open for the second person")
        if !keys {
            settle(12); let tab = app.buttons["session-tabs-results"]; say("results tab: \(tab.label)")
            if tab.isEnabled { tab.tap(); settle(4) }
            keep("second-3"); dump(app, "second-3")
            check(noCopies(1), "nothing was opened without a key: \(copies().count)")
            return
        }
        results(app); keep("second-3"); dump(app, "second-3")
        check(noCopies(1), "the second person's app opened nothing: \(copies().count)")
    }
    @MainActor func testLock() {
        let app = openLarge(6_000_000)
        XCUIDevice.shared.perform(NSSelectorFromString("pressLockButton")); settle(12); keep("lock-1")
        say("locked: \(left())"); mode("ok")
        XCUIDevice.shared.press(.home); settle(1); app.activate(); settle(1)
        ended(app, "lock")
    }
}
