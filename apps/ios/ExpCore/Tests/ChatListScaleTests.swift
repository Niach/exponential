import XCTest
@testable import ExpCore

/// #PERF-25: `Chats.chatList` on a large account. The phone's Chats tab
/// builds it on the main thread, and a per-row scan of every digest message
/// made it rows × messages (seconds on an iPhone 11 with 1,500 chats).
final class ChatListScaleTests: XCTestCase {
    private let now = "2026-12-03T06:00:00.000Z"

    private func account(roots: Int, messagesPerRoot: Int) -> ([ChatsListGroup], [TreeMessage], [TreeSessionRead]) {
        var rows: [ChatsListRow] = []
        var messages: [TreeMessage] = []
        var reads: [TreeSessionRead] = []
        for r in 0..<roots {
            let id = "root-\(r)"
            rows.append(ChatsListRow(
                sessionId: id, teamId: "t1", title: "Chat \(r)", busy: r % 7 == 0, needsYou: r % 5 == 0,
                activityAt: "2026-12-0\(1 + r % 3)T05:\(10 + r % 50):00.000Z"
            ))
            for m in 0..<messagesPerRoot {
                messages.append(TreeMessage(
                    id: "m-\(r)-\(m)", sessionId: id, authorKind: m % 2 == 0 ? "user" : "agent", authorId: "u1",
                    body: "Message \(m) of chat \(r)",
                    card: m == messagesPerRoot - 1 && r % 5 == 0 ? TreeMessageCard(object: ["kind": "question", "question": "Ship it?"]) : nil,
                    answeredAt: nil, consumedAt: nil,
                    createdAt: "2026-12-02T0\(m % 10):00:00.000Z"
                ))
            }
            if r % 3 == 0 {
                // Two reads of one root: the first one counts.
                reads.append(TreeSessionRead(sessionId: id, readAt: "2026-12-02T04:00:00.000Z", archivedAt: r % 9 == 0 ? "2026-12-02T04:00:00.000Z" : nil))
                reads.append(TreeSessionRead(sessionId: id, readAt: "2026-12-02T09:00:00.000Z", archivedAt: nil))
            }
        }
        return ([ChatsListGroup(key: .recent, title: "Recent", rows: rows)], messages, reads)
    }

    func testEachRowReadsItsOwnRootLikeTheWholeList() {
        let (groups, messages, reads) = account(roots: 60, messagesPerRoot: 6)
        for view in [Chats.ChatListView.list, .archived] {
            let list = Chats.chatList(groups: groups, messages: messages, reads: reads, view: view, now: now, utcOffsetMinutes: 60)
            XCTAssertFalse(list.rows.isEmpty)
            for row in list.rows {
                let source = groups[0].rows.first { $0.sessionId == row.sessionId }!
                XCTAssertEqual(row.preview, Chats.chatPreview(
                    rootId: row.sessionId, messages: messages, needsYou: source.needsYou, busy: source.busy
                ), row.sessionId)
                XCTAssertEqual(row.unreadCount, Chats.unreadCount(rootId: row.sessionId, messages: messages, reads: reads), row.sessionId)
            }
        }
    }

    func testALargeAccountBuildsInLinearTime() {
        let (groups, messages, reads) = account(roots: 2_000, messagesPerRoot: 6)
        let start = Date()
        let list = Chats.chatList(groups: groups, messages: messages, reads: reads, now: now, utcOffsetMinutes: 60)
        let elapsed = Date().timeIntervalSince(start)
        XCTAssertEqual(list.rows.count + list.archived, 2_000)
        // Per-row scans took ~14 s here (debug build); grouped once, well under one.
        XCTAssertLessThan(elapsed, 2, "chatList took \(elapsed) s")
    }
}
