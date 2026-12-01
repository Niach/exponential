import Foundation
import XCTest
@testable import ExpCore

// The share-extension board mirror lives in app-group UserDefaults, outside the
// per-account GRDB files that sign-out / remove-server / delete-account wipe.
// Nothing but a *remaining* account's board observation ever rewrites it, so the
// teardown paths must evict a departing account themselves.
final class SharedBoardMirrorTests: XCTestCase {
    // Mirrors SharedBoardMirror's private keys (stable persisted names).
    private let boardsKey = "picker_boards_v1"
    private let lastUsedKey = "picker_last_used_board_v1"

    private var defaults: UserDefaults!

    override func setUpWithError() throws {
        defaults = try XCTUnwrap(SharedAppGroup.defaults)
        wipe()
    }

    override func tearDown() {
        wipe()
        defaults = nil
    }

    private func wipe() {
        defaults.removeObject(forKey: boardsKey)
        defaults.removeObject(forKey: lastUsedKey)
    }

    private func board(account: String, board: String) -> MirroredBoard {
        MirroredBoard(
            accountId: account,
            accountName: "server-\(account)",
            teamId: "team-\(account)",
            teamName: "Team \(account)",
            boardId: board,
            boardName: "Board \(board)",
            prefix: "B"
        )
    }

    // Removing one account leaves every other account's boards intact.
    func testRemoveDropsOnlyThatAccountsBoards() {
        SharedBoardMirror.write(boards: [
            board(account: "A", board: "a1"),
            board(account: "A", board: "a2"),
            board(account: "B", board: "b1"),
        ])

        SharedBoardMirror.remove(accountId: "A")

        let kept = SharedBoardMirror.readBoards()
        XCTAssertEqual(kept.map(\.boardId), ["b1"])
    }

    // Removing the last account must leave nothing at rest — not an encoded
    // empty array, which would still be a residue in device backups.
    func testRemoveLastAccountClearsTheStoredValue() {
        SharedBoardMirror.write(boards: [board(account: "A", board: "a1")])

        SharedBoardMirror.remove(accountId: "A")

        XCTAssertTrue(SharedBoardMirror.readBoards().isEmpty)
        XCTAssertNil(defaults.data(forKey: boardsKey))
    }

    private func recent(_ account: String, surface: ScopeRecents.Surface = .issue) -> [ScopePicker.Entry] {
        ScopeRecents.read(accountId: account, surface: surface, defaults: defaults)
    }

    private func wipeRecents() {
        for account in ["A", "B", "Z"] { ScopeRecents.remove(accountId: account, defaults: defaults) }
    }

    // #EXP-2263: the ScopePicker's recents must not survive their account…
    func testRemoveClearsThatAccountsRecents() {
        wipeRecents()
        ScopeRecents.record(ScopePicker.Entry(teamId: "t", boardId: "a1"), accountId: "A", surface: .issue, defaults: defaults)
        ScopeRecents.record(ScopePicker.Entry(teamId: "t"), accountId: "A", surface: .chat, defaults: defaults)

        SharedBoardMirror.remove(accountId: "A")

        XCTAssertEqual(recent("A"), [])
        XCTAssertEqual(recent("A", surface: .chat), [])
    }

    // …but another account's are untouched.
    func testRemoveKeepsOtherAccountsRecents() {
        wipeRecents()
        ScopeRecents.record(ScopePicker.Entry(teamId: "t", boardId: "b1"), accountId: "B", surface: .share, defaults: defaults)

        SharedBoardMirror.remove(accountId: "A")

        XCTAssertEqual(recent("B", surface: .share), [ScopePicker.Entry(teamId: "t", boardId: "b1")])
        wipeRecents()
    }

    // Recents are per account and per surface; a use leads (recordUse).
    func testRecordsPerAccountAndSurface() {
        wipeRecents()
        ScopeRecents.record(ScopePicker.Entry(teamId: "t1", boardId: "b1"), accountId: "A", surface: .issue, defaults: defaults)
        ScopeRecents.record(ScopePicker.Entry(teamId: "t2", boardId: "b3"), accountId: "A", surface: .issue, defaults: defaults)
        ScopeRecents.record(ScopePicker.Entry(teamId: "t1", boardId: "b1"), accountId: "A", surface: .issue, defaults: defaults)

        XCTAssertEqual(recent("A"), [ScopePicker.Entry(teamId: "t1", boardId: "b1"), ScopePicker.Entry(teamId: "t2", boardId: "b3")])
        XCTAssertEqual(recent("A", surface: .share), [])
        XCTAssertEqual(recent("B"), [])
        wipeRecents()
    }

    // The account-less legacy last-used board seeds the reading account's
    // `issue` recents once, then is gone.
    func testLegacyLastUsedSeedsTheActiveAccountOnce() throws {
        wipeRecents()
        defaults.set(try JSONEncoder().encode(["accountId": "A", "boardId": "a1"]), forKey: lastUsedKey)

        let seeded = ScopeRecents.read(accountId: "A", surface: .issue, defaults: defaults) { _ in "team-A" }

        XCTAssertEqual(seeded, [ScopePicker.Entry(teamId: "team-A", boardId: "a1")])
        XCTAssertNil(defaults.data(forKey: lastUsedKey))
        XCTAssertEqual(recent("A"), seeded)
        wipeRecents()
    }

    func testLegacyLastUsedOfAnotherAccountSeedsNobody() throws {
        wipeRecents()
        defaults.set(try JSONEncoder().encode(["accountId": "B", "boardId": "b1"]), forKey: lastUsedKey)

        XCTAssertEqual(ScopeRecents.read(accountId: "A", surface: .issue, defaults: defaults) { _ in "team-B" }, [])
        XCTAssertNil(defaults.data(forKey: lastUsedKey))
    }

    // Removing an account that was never mirrored is a no-op, not a wipe.
    func testRemoveUnknownAccountIsHarmless() {
        SharedBoardMirror.write(boards: [board(account: "A", board: "a1")])

        SharedBoardMirror.remove(accountId: "Z")
        SharedBoardMirror.remove(accountId: "")

        XCTAssertEqual(SharedBoardMirror.readBoards().map(\.boardId), ["a1"])
    }
}
