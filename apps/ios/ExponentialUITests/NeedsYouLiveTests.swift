import XCTest

/// #EXP-2776 / #EXP-2779 (needs-you.json LIST, decision-card.json): THE list
/// against the seeded backend (`seed-screenshots.ts`), not the styleguide:
/// the question's corner opens its chat, the plan's the full plan page, and
/// an answer, a plan's Approve and a Dismiss each take the card off the list.
/// Every step keeps a picture (`xcresulttool export attachments`).
final class NeedsYouLiveTests: XCTestCase {
    @MainActor
    func testNeedsYouAgainstTheSeededBackend() throws {
        continueAfterFailure = false
        let app = makeScreenshotApp()
        launchSignedIn(app)
        openList(app)
        let cards = app.descendants(matching: .any).matching(identifier: "needs-you-row")
        expect(cards.firstMatch, within: 30, "No card under Needs you")
        settle(2)
        keep("01 list")

        // The question's corner: its chat at the card.
        let openChat = anyElement(app, identified: "decision-card-open-chat")
        expect(openChat, within: 10, "No question card with its Open chat corner")
        openChat.tap()
        XCTAssertTrue(anyElement(app, identified: "needs-you").waitForNonExistence(timeout: 10) || !anyElement(app, identified: "needs-you").isHittable, "Open chat stayed on the list")
        settle(2)
        keep("02 question corner = its chat")
        goBack(app)
        expect(cards.firstMatch, within: 15, "Back did not return to the list")

        // The plan's corner: the full plan page.
        let openFull = anyElement(app, identified: "decision-card-open-full")
        expect(openFull, within: 10, "No plan card with its Open full plan corner")
        openFull.tap()
        XCTAssertTrue(anyElement(app, identified: "needs-you").waitForNonExistence(timeout: 10) || !anyElement(app, identified: "needs-you").isHittable, "Open full plan stayed on the list")
        settle(2)
        keep("03 plan corner = plan page")
        // The plan page sits over its chat (plan-page.json: the Plan tab of
        // the chat): Back = the chat, Back again = the list.
        for _ in 0..<3 where !cards.firstMatch.waitForExistence(timeout: 3) { goBack(app) }
        expect(cards.firstMatch, within: 15, "Back did not return to the list")

        // Answer a question in place.
        var before = cards.count
        let option = anyElement(app, identified: "decision-card-option")
        expect(option, within: 10, "No question option")
        option.tap()
        let send = app.buttons.matching(identifier: "decision-card-answer").firstMatch
        expect(send, within: 5, "No Send answer")
        send.tap()
        XCTAssertTrue(waitFor(count: before - 1, of: cards), "The answered question stayed (\(cards.count) of \(before))")
        settle(1)
        keep("04 question answered in place")

        // A plan: Next to its last page, then Approve (Send).
        before = cards.count
        for _ in 0..<8 {
            let next = app.buttons.matching(identifier: "decision-card-next").firstMatch
            if app.buttons.matching(identifier: "decision-card-approve").firstMatch.exists { break }
            guard next.exists else { break }
            next.tap()
            usleep(400_000)
        }
        let approve = app.buttons.matching(identifier: "decision-card-approve").firstMatch
        expect(approve, within: 5, "No Approve on the plan's last page")
        keep("05 plan review page")
        approve.tap()
        XCTAssertTrue(waitFor(count: before - 1, of: cards), "The approved plan stayed (\(cards.count) of \(before))")
        settle(1)
        keep("06 plan approved in place")

        // Dismiss.
        before = cards.count
        let dismiss = app.buttons.matching(identifier: "decision-card-dismiss").firstMatch
        expect(dismiss, within: 5, "No Dismiss")
        dismiss.tap()
        XCTAssertTrue(waitFor(count: before - 1, of: cards), "The dismissed card stayed (\(cards.count) of \(before))")
        settle(1)
        keep("07 dismissed")
    }

    @MainActor
    private func openList(_ app: XCUIApplication) {
        showTab(app, "tab-chats", root: "chats-inbox")
        let entry = anyElement(app, identified: "nav-needs-you")
        expect(entry, within: 30, "No Needs you entry on Chats")
        entry.tap()
    }

    @MainActor
    /// A local stack serves plain HTTP/1.1, where the app's 44 long-polls
    /// share 32 connections and a queued shape waits out a live poll (prod
    /// multiplexes them over HTTP/2): up to a minute here.
    private func waitFor(count: Int, of query: XCUIElementQuery, timeout: TimeInterval = 60) -> Bool {
        let start = Date()
        while Date().timeIntervalSince(start) < timeout {
            if query.count == count {
                NSLog("EXP-2776 needs-you: card left after %.1fs", Date().timeIntervalSince(start))
                return true
            }
            usleep(300_000)
        }
        return false
    }

    @MainActor
    private func keep(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = "ios needs-you live \(name)"
        shot.lifetime = .keepAlways
        add(shot)
    }
}
