@testable import ExpCore
import XCTest

/// #EXP-2782: every signed-in server's rows fold into one list, each row
/// keeping the account it opens in.
final class AllAccountsTests: XCTestCase {
    private func tagged<T>(_ accountId: String, _ rows: [T]) -> AllAccounts.Tagged<[T]> {
        AllAccounts.Tagged(accountId: accountId, value: rows)
    }

    func testHomeFirst() {
        XCTAssertEqual(AllAccounts.homeFirst(["a", "b", "c"], home: "b"), ["b", "a", "c"])
        XCTAssertEqual(AllAccounts.homeFirst(["a", "b"], home: nil), ["a", "b"])
        // A home account that is not signed in changes nothing.
        XCTAssertEqual(AllAccounts.homeFirst(["a", "b"], home: "z"), ["a", "b"])
    }

    func testInterleaveTakesEachServerInTurn() {
        let merged = AllAccounts.interleave(
            [tagged("home", ["h1", "h2", "h3"]), tagged("other", ["o1"])], id: { $0 }
        )
        XCTAssertEqual(merged.map(\.value), ["h1", "o1", "h2", "h3"])
        XCTAssertEqual(merged.map(\.accountId), ["home", "other", "home", "home"])
    }

    func testInterleaveCapsAndKeepsARepeatedIdOnce() {
        let merged = AllAccounts.interleave(
            [tagged("home", ["x", "h2"]), tagged("other", ["x", "o2", "o3"])], limit: 3, id: { $0 }
        )
        XCTAssertEqual(merged.map(\.value), ["x", "h2", "o2"])
        XCTAssertEqual(merged.first?.accountId, "home")
        XCTAssertTrue(AllAccounts.interleave([AllAccounts.Tagged<[String]>](), id: { $0 }).isEmpty)
    }

    private func row(_ id: String, at createdAt: String) -> NeedsYou.Row {
        NeedsYou.Row(
            messageId: id, sessionId: "s-\(id)", rootId: "r-\(id)", kind: .question, opens: .card, title: id,
            chat: "", meta: "", age: "", createdAt: createdAt
        )
    }

    func testNeedsYouMergesNewestFirstAcrossServers() {
        let merged = AllAccounts.needsYou([
            tagged("home", [row("h2", at: "2026-12-15T10:00:00.000Z"), row("h1", at: "2026-12-15T08:00:00.000Z")]),
            tagged("other", [row("o1", at: "2026-12-15T09:00:00.000Z"), row("o0", at: "2026-12-15T11:00:00.000Z")]),
        ])
        XCTAssertEqual(merged.map(\.value.messageId), ["o0", "h2", "o1", "h1"])
        XCTAssertEqual(merged.map(\.accountId), ["other", "home", "other", "home"])
    }

    func testNeedsYouTieBreaksOnTheMessageId() {
        let at = "2026-12-15T10:00:00.000Z"
        let merged = AllAccounts.needsYou([tagged("home", [row("a", at: at)]), tagged("other", [row("b", at: at)])])
        XCTAssertEqual(merged.map(\.value.messageId), ["b", "a"])
    }

    func testAppShortcutsKeepTheStaticsOnceThenEachServersChats() {
        func statics() -> [AppShortcuts.Entry] {
            AppShortcuts.statics.map { AppShortcuts.Entry(id: $0, title: $0, icon: "x") }
        }
        let home = statics() + [AppShortcuts.Entry(id: "recent-chat:h", title: "h", icon: "x")]
        let other = statics() + [AppShortcuts.Entry(id: "recent-chat:o", title: "o", icon: "x")]
        let merged = AllAccounts.appShortcuts([home, other])
        XCTAssertEqual(merged.map(\.id), AppShortcuts.statics + ["recent-chat:h"])
        XCTAssertEqual(merged.count, AppShortcuts.maxEntries)
        // One server alone = its own menu.
        XCTAssertEqual(AllAccounts.appShortcuts([home]).map(\.id), home.map(\.id))
        XCTAssertTrue(AllAccounts.appShortcuts([]).isEmpty)
    }

    func testTeamFilterPickMovesToAnotherServersTeam() {
        let teams = [
            AllAccounts.Tagged(accountId: "home", value: "t1"),
            AllAccounts.Tagged(accountId: "home", value: "t2"),
            AllAccounts.Tagged(accountId: "other", value: "t3"),
        ]
        // Its own server's team = the filter's own rule.
        let own = AllAccounts.teamFilterPick(.all, pick: "t1", teams: teams, accountId: "home")
        XCTAssertEqual(own.accountId, "home")
        XCTAssertEqual(own.filter, .teams(["t1"]))
        // Checking every team of its server returns to All.
        let all = AllAccounts.teamFilterPick(.teams(["t1"]), pick: "t2", teams: teams, accountId: "home")
        XCTAssertEqual(all.filter, .all)
        // Another server's team moves the composer there, on that team alone.
        let moved = AllAccounts.teamFilterPick(.teams(["t1"]), pick: "t3", teams: teams, accountId: "home")
        XCTAssertEqual(moved.accountId, "other")
        XCTAssertEqual(moved.filter, .teams(["t3"]))
        // All teams stays on the composer's server.
        let back = AllAccounts.teamFilterPick(.teams(["t3"]), pick: NewComposer.allTeamsValue, teams: teams, accountId: "other")
        XCTAssertEqual(back.accountId, "other")
        XCTAssertEqual(back.filter, .all)
    }

    // MARK: - The widgets' snapshot

    private func snapshot(me: String?, team: String, issues: [HomeWidgets.Issue], needsYou: [(String, Double)]) -> HomeWidgets.Snapshot {
        HomeWidgets.Snapshot(
            me: me,
            teams: [HomeWidgets.Snapshot.Team(id: team, name: team)],
            boards: [HomeWidgets.Snapshot.Board(id: "b-\(team)", teamId: team, name: "B", glyph: "", color: nil, sortOrder: 0)],
            statuses: [HomeWidgets.Status(id: "started", category: "started", color: "#fff", sortOrder: 0)],
            issues: issues,
            statusGlyphs: ["started": "clock"],
            needsYou: needsYou.map { id, at in
                HomeWidgets.Snapshot.NeedsYouItem(
                    row: HomeWidgets.NeedsYouInput(
                        messageId: id, sessionId: "s", rootId: "r-\(id)", kind: "plan", opens: "plan", title: id, age: ""
                    ),
                    createdAtMs: at
                )
            },
            sealedRootIds: ["r-\(team)"],
            glyphs: nil
        )
    }

    private func issue(_ id: String, team: String, assignee: String?) -> HomeWidgets.Issue {
        HomeWidgets.Issue(
            id: id, identifier: id.uppercased(), title: id, statusId: "started", boardId: "b-\(team)", teamId: team,
            priority: "none", sortOrder: 0, assigneeId: assignee, updatedAt: "2026-12-15T10:00:00.000Z"
        )
    }

    func testWidgetSnapshotsMergeEveryServer() {
        let home = snapshot(me: "me-home", team: "t1", issues: [issue("a", team: "t1", assignee: "me-home")], needsYou: [("h", 1)])
        let other = snapshot(
            me: "me-other", team: "t2",
            issues: [issue("b", team: "t2", assignee: "me-other"), issue("c", team: "t2", assignee: "someone")],
            needsYou: [("o", 2)]
        )
        let merged = HomeWidgets.merged([home, other])
        XCTAssertEqual(merged.me, "me-home")
        XCTAssertEqual(merged.teams.map(\.id), ["t1", "t2"])
        XCTAssertEqual(merged.boards.map(\.id), ["b-t1", "b-t2"])
        XCTAssertEqual(merged.statuses.count, 1)
        // My issues lists the viewer's rows on both servers, nobody else's.
        let mine = HomeWidgets.myIssuesWidget(me: "me-home", teamIds: [], statuses: merged.statuses, issues: merged.issues, max: 8)
        XCTAssertEqual(Set(mine.rows.map(\.id)), ["a", "b"])
        XCTAssertEqual(merged.needsYou.map(\.row.messageId), ["o", "h"])
        XCTAssertEqual(merged.sealedRootIds, ["r-t1", "r-t2"])
    }

    func testWidgetSnapshotsSkipSignedOutParts() {
        XCTAssertEqual(HomeWidgets.merged([]), .signedOut)
        XCTAssertEqual(HomeWidgets.merged([.signedOut]), .signedOut)
        let other = snapshot(me: "me-other", team: "t2", issues: [], needsYou: [])
        XCTAssertEqual(HomeWidgets.merged([.signedOut, other]).me, "me-other")
    }
}
