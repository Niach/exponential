import Foundation
import GRDB
import XCTest
@testable import ExpCore

// #EXP-2275: the iOS glue of scope-picker.json's live cues: `LiveScope`
// (web `useLiveScope`) over `follow`, and the synced rows a cue reads.
final class ScopeLiveCuesTests: XCTestCase {
    private let recent = ScopePicker.Default(teamId: "t1", boardId: "b1", reason: "recent")
    private let cue = ScopePicker.Default(teamId: "t2", boardId: "b3", reason: "cue:issue")

    func testACueMovesThePickOnceAndItsLossReturnsToTheOpening() {
        var live = ScopePicker.LiveScope(scope: recent)
        XCTAssertFalse(live.update(opened: recent, fresh: recent, picked: false))
        XCTAssertTrue(live.update(opened: recent, fresh: cue, picked: false))
        XCTAssertEqual(live.scope, cue)
        XCTAssertFalse(live.update(opened: recent, fresh: cue, picked: false))
        XCTAssertEqual(live.flash, 1)
        XCTAssertFalse(live.update(opened: recent, fresh: recent, picked: false))
        XCTAssertEqual(live.scope, recent)
        XCTAssertEqual(live.flash, 1)
    }

    func testAHandPickHoldsWhatShows() {
        var live = ScopePicker.LiveScope(scope: recent)
        XCTAssertFalse(live.update(opened: recent, fresh: cue, picked: true))
        XCTAssertEqual(live.scope, recent)
        XCTAssertEqual(live.flash, 0)
    }

    func testNoDefaultThenACuePlacesTheDraftForGood() {
        let none = ScopePicker.Default()
        var live = ScopePicker.LiveScope(scope: none)
        XCTAssertTrue(live.update(opened: none, fresh: cue, picked: false))
        XCTAssertFalse(live.update(opened: none, fresh: none, picked: false))
        XCTAssertEqual(live.scope, cue)
    }

    func testTheSyncedRowsACueReads() throws {
        let queue = try DatabaseQueue()
        try queue.write { db in
            try db.execute(sql: """
                CREATE TABLE issues (id TEXT PRIMARY KEY, identifier TEXT, board_id TEXT);
                CREATE TABLE devices (id TEXT PRIMARY KEY, device_id TEXT);
                CREATE TABLE device_worktrees (id TEXT PRIMARY KEY, device_row_id TEXT, repo_full_name TEXT);
                INSERT INTO issues VALUES ('i1', 'SITE-4', 'b3'), ('i2', 'EXP-1', 'b1');
                INSERT INTO devices VALUES ('row1', 'dev-a'), ('row2', 'dev-b');
                INSERT INTO device_worktrees VALUES ('w1', 'row1', 'niach/site'), ('w2', 'row2', 'niach/ops');
                """)
        }
        let issues = try queue.read { db in try ScopeWorld.issues(db, identifiers: ["site-4", "NOPE-1"]) }
        XCTAssertEqual(issues, [ScopePicker.Issue(identifier: "SITE-4", boardId: "b3")])
        XCTAssertEqual(try queue.read { db in try ScopeWorld.issues(db, identifiers: []) }, [])
        let repos = try queue.read { db in try ScopeWorld.deviceRepositories(db, deviceId: "dev-a") }
        XCTAssertEqual(repos, ["niach/site"])
    }
}
