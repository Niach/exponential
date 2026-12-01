import XCTest
@testable import ExpCore

/// #EXP-2265: `issues.movePreview` decodes, and the move dialog's
/// "What changes" rows read it in the fixed order.
final class IssueMoveTests: XCTestCase {
    private let crossTeam = """
    {"issueId":"i1","allowed":false,"refusal":"openPr","message":"Close or merge this issue's open pull requests before moving it to another team",
     "crossTeam":true,"fromIdentifier":"EXP-12","identifier":"OPS-3",
     "status":{"mapped":"builtin","from":{"id":"s1","name":"In Review"},"to":{"id":"s2","name":"In Review"},"anchor":"in_review"},
     "labels":{"kept":[{"fromId":"l1","toId":"l9","name":"Bug"}],"created":[{"name":"Design","color":"#00ff00"}]},
     "assignee":{"userId":"u2","change":"kept"},"agent":{"agentId":"a1","change":"cleared"},
     "droppedSubscribers":[{"userId":"u3","name":"Cleo"}],
     "droppedRelations":[{"id":"r1","type":"blocks","direction":"outgoing","issueId":"i2","identifier":"EXP-2","title":"x"}],
     "clearsDuplicateOf":{"issueId":"i9","identifier":"EXP-9"},"clearedDuplicates":[{"id":"i8"}],
     "blockers":{"sessions":[],"pullRequests":[{"id":"p1"}]}}
    """

    func testDecodesAndListsEveryChange() throws {
        let preview = try JSONDecoder().decode(IssueMovePreview.self, from: Data(crossTeam.utf8))
        XCTAssertFalse(preview.allowed)
        XCTAssertEqual(preview.refusal, "openPr")
        let rows = IssueMove.rows(preview, userName: { $0 == "u2" ? "Ada" : nil }, agentName: { _ in "Reviewer" })
        XCTAssertEqual(rows.map(\.id), ["identifier", "status", "labels", "assignee", "agent", "subscribers", "relations"])
        XCTAssertEqual(rows.map(\.value), [
            "EXP-12 → OPS-3", "In Review", "Bug, Design (new)", "Ada", "Reviewer → Unassigned", "1 dropped", "3 dropped",
        ])
        XCTAssertEqual(rows.filter(\.loses).map(\.id), ["agent", "subscribers", "relations"])
    }

    func testMissingTargetStatusFallsBackToTheAnchor() throws {
        let json = crossTeam
            .replacingOccurrences(of: #""to":{"id":"s2","name":"In Review"}"#, with: #""to":null"#)
            .replacingOccurrences(of: #""from":{"id":"s1","name":"In Review"}"#, with: #""from":{"id":"s1","name":"QA"}"#)
        let preview = try JSONDecoder().decode(IssueMovePreview.self, from: Data(json.utf8))
        XCTAssertEqual(IssueMove.rows(preview).first { $0.id == "status" }?.value, "QA → In Review")
    }

    func testQuietRowsAreLeftOut() throws {
        let json = """
        {"allowed":true,"refusal":null,"message":null,"crossTeam":true,"fromIdentifier":"EXP-1","identifier":"OPS-1",
         "status":{"mapped":"builtin","from":null,"to":null,"anchor":"backlog"},"labels":{"kept":[],"created":[]},
         "assignee":{"userId":"u1","change":"cleared"},"agent":{"agentId":null,"change":"none"},
         "droppedSubscribers":[],"droppedRelations":[],"clearsDuplicateOf":null,"clearedDuplicates":[]}
        """
        let preview = try JSONDecoder().decode(IssueMovePreview.self, from: Data(json.utf8))
        let rows = IssueMove.rows(preview)
        XCTAssertEqual(rows.map(\.id), ["identifier", "status", "assignee"])
        XCTAssertEqual(rows.last?.value, "Cleared")
        XCTAssertEqual(IssueMove.submit(team: "Ops"), "Move to Ops")
    }
}
