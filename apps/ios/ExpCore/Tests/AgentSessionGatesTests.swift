import Foundation
import XCTest

@testable import ExpCore

// #EXP-2488: characterization of the session screen's decisions as they were
// before `AgentSessionView.swift` was split — the composer's state, the band's
// card selection and the bottom band's visibility.
final class AgentSessionGatesTests: XCTestCase {

    // MARK: - Composer state

    func testAVanishedOrEndedRowIsEnded() {
        XCTAssertTrue(AgentSessionGates.sessionEnded(rowLive: nil))
        XCTAssertTrue(AgentSessionGates.sessionEnded(rowLive: false))
        XCTAssertFalse(AgentSessionGates.sessionEnded(rowLive: true))
    }

    func testOverIsAByeOrAnEndedRow() {
        XCTAssertFalse(AgentSessionGates.isOver(phaseEnded: false, sessionEnded: false))
        XCTAssertTrue(AgentSessionGates.isOver(phaseEnded: true, sessionEnded: false))
        XCTAssertTrue(AgentSessionGates.isOver(phaseEnded: false, sessionEnded: true))
    }

    func testSteeringNeedsALiveConnectedRun() {
        XCTAssertTrue(AgentSessionGates.canSteer(live: true, connected: true, sessionEnded: false))
        XCTAssertFalse(AgentSessionGates.canSteer(live: true, connected: false, sessionEnded: false))
        XCTAssertFalse(AgentSessionGates.canSteer(live: false, connected: true, sessionEnded: false))
        XCTAssertFalse(AgentSessionGates.canSteer(live: true, connected: true, sessionEnded: true))
    }

    func testOwnOrSharedLiveRowsMayPost() {
        XCTAssertTrue(AgentSessionGates.mayPost(sessionEnded: false, shared: false, ownerId: "u1", viewerId: "u1"))
        XCTAssertTrue(AgentSessionGates.mayPost(sessionEnded: false, shared: true, ownerId: "u1", viewerId: "u2"))
        XCTAssertTrue(AgentSessionGates.mayPost(sessionEnded: false, shared: true, ownerId: "u1", viewerId: nil))
        XCTAssertFalse(AgentSessionGates.mayPost(sessionEnded: false, shared: false, ownerId: "u1", viewerId: "u2"))
        XCTAssertFalse(AgentSessionGates.mayPost(sessionEnded: false, shared: false, ownerId: "u1", viewerId: nil))
        XCTAssertFalse(AgentSessionGates.mayPost(sessionEnded: true, shared: true, ownerId: "u1", viewerId: "u1"))
    }

    func testSendingBlocksASecondSend() {
        XCTAssertTrue(AgentSessionGates.canSend(mayPost: true, sending: false))
        XCTAssertFalse(AgentSessionGates.canSend(mayPost: true, sending: true))
        XCTAssertFalse(AgentSessionGates.canSend(mayPost: false, sending: false))
    }

    func testTheComposerStaysOpenOverADraftOrAnAttachment() {
        XCTAssertFalse(AgentSessionGates.composerOpen(expanded: false, trimmedDraft: "", pendingImages: 0, pendingFiles: 0))
        XCTAssertTrue(AgentSessionGates.composerOpen(expanded: true, trimmedDraft: "", pendingImages: 0, pendingFiles: 0))
        XCTAssertTrue(AgentSessionGates.composerOpen(expanded: false, trimmedDraft: "hi", pendingImages: 0, pendingFiles: 0))
        XCTAssertTrue(AgentSessionGates.composerOpen(expanded: false, trimmedDraft: "", pendingImages: 1, pendingFiles: 0))
        XCTAssertTrue(AgentSessionGates.composerOpen(expanded: false, trimmedDraft: "", pendingImages: 0, pendingFiles: 2))
    }

    func testOneComposerMenuAtATimeAndNoneWhenFolded() {
        XCTAssertEqual(AgentSessionGates.composerMenu(open: false, slashVisible: true, autocompleteVisible: true), .none)
        XCTAssertEqual(AgentSessionGates.composerMenu(open: true, slashVisible: true, autocompleteVisible: true), .slash)
        XCTAssertEqual(AgentSessionGates.composerMenu(open: true, slashVisible: false, autocompleteVisible: true), .autocomplete)
        XCTAssertEqual(AgentSessionGates.composerMenu(open: true, slashVisible: false, autocompleteVisible: false), .none)
    }

    // MARK: - Card selection

    func testACardIsPendingOnlyOnALiveRun() {
        XCTAssertTrue(AgentSessionGates.cardPending(live: true, sessionEnded: false, activeQuestions: 1))
        XCTAssertFalse(AgentSessionGates.cardPending(live: true, sessionEnded: false, activeQuestions: 0))
        XCTAssertFalse(AgentSessionGates.cardPending(live: false, sessionEnded: false, activeQuestions: 2))
        XCTAssertFalse(AgentSessionGates.cardPending(live: true, sessionEnded: true, activeQuestions: 1))
        XCTAssertTrue(AgentSessionGates.awaitingInput(live: true, activeQuestions: 3))
        XCTAssertFalse(AgentSessionGates.awaitingInput(live: false, activeQuestions: 3))
        XCTAssertFalse(AgentSessionGates.awaitingInput(live: true, activeQuestions: 0))
    }

    func testTheBandPicksWaitingAsksTreeFirstEachOnce() {
        let tree: [SessionChatRow] = [
            .plan(ChatPlanRow(id: "p1", sessionId: "s", plan: "# Plan")),
            .question(question("q1")),
            .message(id: "m1", author: "agent", authorId: nil, body: "hi", queued: false, authorSessionId: nil),
        ]
        let tool: [SessionChatRow] = [
            .question(question("q1")),
            .question(question("q2")),
            .plan(ChatPlanRow(id: "p2", sessionId: "s", plan: "# Done", decision: "approved")),
            .question(question("q3", answered: true)),
            .question(question("q4", elicitation: ElicitationCard.Sidecar(server: "linear", mode: .form))),
        ]
        let ids = AgentSessionGates.bandAsks(treeAsks: tree, toolAsks: tool, onAgentTab: false).map(\.id)
        XCTAssertEqual(ids, ["p1", "q1", "q2"])
        XCTAssertTrue(AgentSessionGates.bandAsks(treeAsks: tree, toolAsks: tool, onAgentTab: true).isEmpty)
    }

    // MARK: - Dock visibility

    func testTheBandRetiresWhenOverOrReadOnly() {
        XCTAssertFalse(AgentSessionGates.bandRetired(isOver: false, mayPost: true))
        XCTAssertTrue(AgentSessionGates.bandRetired(isOver: true, mayPost: true))
        XCTAssertTrue(AgentSessionGates.bandRetired(isOver: false, mayPost: false))
    }

    func testRepliesYieldToTheSlashMenuAndGoWithTheBand() {
        XCTAssertTrue(AgentSessionGates.showsReplies(bandRetired: false, menu: .none))
        XCTAssertTrue(AgentSessionGates.showsReplies(bandRetired: false, menu: .autocomplete))
        XCTAssertFalse(AgentSessionGates.showsReplies(bandRetired: false, menu: .slash))
        XCTAssertFalse(AgentSessionGates.showsReplies(bandRetired: true, menu: .none))
    }

    private func question(_ id: String, answered: Bool = false, elicitation: ElicitationCard.Sidecar? = nil) -> ChatQuestionRow {
        ChatQuestionRow(id: id, sessionId: "s", question: "?", options: [], answered: answered, elicitation: elicitation)
    }
}
