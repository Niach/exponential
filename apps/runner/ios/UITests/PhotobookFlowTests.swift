// #VAPP-271: THE (format 7) Photobook flow on the iOS runner, end to end on a
// simulator: Albums (empty) → a new album → Export PDF without a page (the
// app's own answer) → Add photos (the picker closed, then 3 picked) → a page
// of thumbnails → Export PDF → Share and Save. Installing the app is the yes:
// no consent sheet, no Permissions entry. Drives the INSTALLED bundle by its id (check-flow.sh installs it and
// adds the photos with `simctl addmedia`, then checks the PDF in the app's
// container). Screenshots go to $FLOW_SHOTS (TEST_RUNNER_FLOW_SHOTS).
import XCTest

final class PhotobookFlowTests: XCTestCase {
    let env = ProcessInfo.processInfo.environment
    lazy var app = XCUIApplication(bundleIdentifier: env["FLOW_BUNDLE_ID"] ?? "at.exponential.samples.photobook")
    let wait: TimeInterval = 20

    override func setUp() {
        continueAfterFailure = false
    }

    func testPhotobookFlow() throws {
        app.terminate()
        app.launch()

        // Albums, empty.
        XCTAssertTrue(app.staticTexts["No albums yet"].waitForExistence(timeout: wait), dump("no empty Albums"))
        shot("ios-albums-empty")

        XCTAssertFalse(app.buttons["Permissions"].exists, dump("a Permissions entry"))

        // A new album.
        let title = app.textFields.firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: wait), dump("no title field"))
        title.tap()
        title.typeText("Summer")
        app.buttons["New album"].firstMatch.tap()
        let row = app.descendants(matching: .any)["Summer"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: wait), dump("the album did not appear"))
        row.tap()

        let add = app.buttons["Add photos"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: wait), dump("no album screen"))
        XCTAssertTrue(app.staticTexts["No pages yet"].waitForExistence(timeout: wait), dump("no empty album"))

        // Without a page there is nothing to export: the app's own answer.
        let export = app.buttons["Export PDF"].firstMatch
        export.tap()
        let refusal = app.staticTexts["Add a page first"]
        XCTAssertTrue(refusal.waitForExistence(timeout: wait), dump("no answer to an export without a page"))
        XCTAssertTrue(refusal.waitForNonExistence(timeout: wait), dump("the toast stays"))

        // Add photos: the system picker, closed (nothing lands), then 3 photos.
        add.tap()
        let cancel = app.buttons["Cancel"].firstMatch
        // The bar shows before the picker takes touches: its photos first.
        XCTAssertTrue(app.images.matching(identifier: "PXGGridLayout-Info").firstMatch.waitForExistence(timeout: wait), dump("no photo picker"))
        sleep(1)
        cancel.tap()
        XCTAssertTrue(cancel.waitForNonExistence(timeout: wait), dump("the picker stays"))
        XCTAssertTrue(app.staticTexts["No pages yet"].exists, dump("a closed picker landed a page"))
        let caption = app.textFields.firstMatch
        caption.tap()
        caption.typeText("At the lake\n")
        add.tap()
        pickPhotos(3)

        // A page with the thumbnails (the app-file images loaded).
        XCTAssertTrue(app.staticTexts["No pages yet"].waitForNonExistence(timeout: wait), dump("no page appeared"))
        let thumbnails = app.images.matching(identifier: "Photo")
        XCTAssertTrue(thumbnails.firstMatch.waitForExistence(timeout: wait), dump("no thumbnails"))
        XCTAssertEqual(thumbnails.count, 3, dump("not the 3 picked photos"))
        sleep(2)
        shot("ios-album-pages")

        // Export PDF: the file's name appears with Save and Share.
        export.tap()
        let pdf = app.staticTexts.matching(NSPredicate(format: "label ENDSWITH[c] '.pdf'")).firstMatch
        XCTAssertTrue(pdf.waitForExistence(timeout: wait), dump("no exported PDF"))
        XCTAssertTrue(app.buttons["Share"].exists && app.buttons["Save"].exists, dump("no Save / Share"))
        sleep(1)
        shot("ios-album-pdf")

        // Share: the system's sheet, closed again. Save: the system's file dialog, saved.
        app.buttons["Share"].firstMatch.tap()
        let sheet = app.otherElements["ActivityListView"].firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: wait), dump("no share sheet"))
        sleep(1)
        shot("ios-share")
        app.otherElements["PopoverDismissRegion"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap() // outside it
        XCTAssertTrue(sheet.waitForNonExistence(timeout: wait), dump("the share sheet stays"))
        app.buttons["Save"].firstMatch.tap()
        saveFile("ios-save")
        XCTAssertTrue(pdf.waitForExistence(timeout: wait), dump("the album is gone after the save"))
    }

    /// Dialogs in a row, no pause between them (check-flow.sh adds the action
    /// `finish` to a copy of the Photobook): save, share, save, then the toast.
    func testDialogsInARow() throws {
        app.terminate()
        app.launch()
        let finish = app.buttons["Finish"].firstMatch
        XCTAssertTrue(finish.waitForExistence(timeout: wait), dump("no Finish"))
        finish.tap()
        saveFile("ios-row-save")
        let copy = app.staticTexts.matching(NSPredicate(format: "identifier == 'cellTitleLabel' AND label == 'Copy'")).firstMatch
        XCTAssertTrue(copy.waitForExistence(timeout: wait), dump("no share sheet after the save"))
        sleep(1)
        copy.tap()
        saveFile("ios-row-save-again")
        XCTAssertTrue(app.staticTexts["Done"].waitForExistence(timeout: wait), dump("the action never ended"))
    }

    /// The system's file dialog: Save.
    func saveFile(_ name: String) {
        let dialog = app.navigationBars["FullDocumentManagerViewControllerNavigationBar"].firstMatch
        XCTAssertTrue(dialog.waitForExistence(timeout: wait), dump("no file dialog (\(name))"))
        sleep(1)
        shot(name)
        dialog.buttons["Save"].firstMatch.tap()
        XCTAssertTrue(dialog.waitForNonExistence(timeout: wait), dump("the file dialog stays (\(name))"))
    }

    /// PHPicker (out of process, reached through the app's tree): the first
    /// `count` images, then Add.
    func pickPhotos(_ count: Int) {
        let images = app.images.matching(identifier: "PXGGridLayout-Info") // the grid cells, newest first
        XCTAssertTrue(images.firstMatch.waitForExistence(timeout: wait), dump("no photo picker"))
        if env["FLOW_DEBUG"] != nil { print("PICKER TREE\n\(app.debugDescription)") }
        for i in 0..<count { images.element(boundBy: i).tap() }
        let done = app.buttons.matching(NSPredicate(format: "label IN {'Add', 'Done'} OR identifier IN {'Add', 'Done'}")).firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: wait), dump("no Add in the picker"))
        done.tap()
    }

    func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        if let dir = env["FLOW_SHOTS"] {
            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(name).png"))
        }
    }

    /// The failure message plus the app's tree (the run's log).
    func dump(_ message: String) -> String {
        "\(message)\n\(app.debugDescription)"
    }
}
