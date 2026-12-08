import Foundation
import XCTest
@testable import ExpCore

/// #EXP-2553 (P6b of #EXP-2408): the Chats list and its badges are the
/// shared core's (`ChatsIndex`, domain-ffi `session_index`); the Swift ports
/// of `Chats.chatList` and `NavBadges.chatsBadge` are gone. The rules replay
/// in Rust (`domain`: chat-list.json, chats.json, nav-badges.json;
/// `domain-ffi` `tests_session.rs`: the index against them, patched step by
/// step). This is the thin replay THROUGH the binding (Android
/// `ChatsIndexTest`, case for case): chat-list.json's trees (`cases`,
/// `recentCases`) list as the fixture groups them, chats.json's
/// `previewCases` preview as it says, a sync sends only what changed, and a
/// sealed digest entry opens here or crosses locked.
final class ChatsIndexTests: XCTestCase {
    private func fixture(_ name: String) throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("../../../../packages/domain-contract/fixtures/\(name)")
            .standardizedFileURL
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private func list(_ object: [String: Any], _ key: String) -> [[String: Any]] {
        object[key] as? [[String: Any]] ?? []
    }

    private func session(_ row: [String: Any]) throws -> TreeSession {
        let id = try XCTUnwrap(row["id"] as? String)
        return TreeSession(
            id: id,
            teamId: try XCTUnwrap(row["teamId"] as? String),
            parentId: row["parentId"] as? String,
            rootId: row["rootId"] as? String ?? id,
            userId: row["userId"] as? String ?? "",
            status: try XCTUnwrap(row["status"] as? String),
            busy: row["busy"] as? Bool ?? false,
            needsInput: row["needsInput"] as? Bool ?? false,
            blocked: (row["blocked"] as? [String: Any]).map {
                TreeSessionBlocked(kind: $0["kind"] as? String, resumeSince: $0["resumeSince"] as? String)
            },
            shared: row["shared"] as? Bool ?? false,
            title: row["title"] as? String,
            guide: nil,
            startedAt: row["startedAt"] as? String,
            endedAt: row["endedAt"] as? String,
            createdAt: try XCTUnwrap(row["createdAt"] as? String),
            updatedAt: try XCTUnwrap(row["updatedAt"] as? String),
            deviceId: row["deviceId"] as? String,
            agentId: row["agentId"] as? String,
            appId: row["appId"] as? String,
            watching: list(row, "watching").map {
                SessionWatching(id: $0["id"] as? String ?? "", kind: $0["kind"] as? String ?? "", subjectId: $0["subjectId"] as? String, label: $0["label"] as? String ?? "")
            }
        )
    }

    /// A fixture's messages as the digests holding them (each a `waits`
    /// entry: kept whole, once).
    private func digests(_ messages: [[String: Any]]) throws -> [ChatsIndex.Digest] {
        let bySession = Dictionary(grouping: messages.enumerated(), by: { $0.element["sessionId"] as? String ?? "" })
        return try bySession.keys.sorted().map { sessionId in
            let waits = (bySession[sessionId] ?? []).map { i, m -> [String: Any] in
                var entry: [String: Any] = [
                    "id": m["id"] as? String ?? "m-\(sessionId)-\(i)",
                    "authorKind": m["authorKind"] as? String ?? "",
                    "body": m["body"] as? String ?? "",
                    "createdAt": m["createdAt"] as? String ?? "",
                ]
                for key in ["authorId", "authorSessionId", "answeredAt", "locked"] { entry[key] = m[key] as? String }
                if let card = m["card"] as? [String: Any] { entry["card"] = card }
                return entry
            }
            let data = try JSONSerialization.data(withJSONObject: ["waits": waits], options: [.sortedKeys])
            return ChatsIndex.Digest(sessionId: sessionId, text: String(data: data, encoding: .utf8))
        }
    }

    private func rows(
        _ input: [String: Any], sessions: [TreeSession], viewer: String? = nil, members: [String: String] = [:]
    ) throws -> ChatsIndex.Rows {
        ChatsIndex.Rows(
            sessions: sessions,
            links: list(input, "sessionIssues").map {
                TreeSessionIssue(sessionId: $0["sessionId"] as? String ?? "", issueId: $0["issueId"] as? String ?? "", sortOrder: $0["sortOrder"] as? Double ?? 0)
            },
            issues: list(input, "issues").map {
                TreeIssue(id: $0["id"] as? String ?? "", identifier: $0["identifier"] as? String ?? "", title: $0["title"] as? String ?? "")
            },
            reads: list(input, "reads").map {
                TreeSessionRead(sessionId: $0["sessionId"] as? String ?? "", readAt: $0["readAt"] as? String ?? "", archivedAt: $0["archivedAt"] as? String)
            },
            pullRequests: [],
            digests: try digests(list(input, "messages")),
            members: members,
            devices: [:],
            viewer: viewer
        )
    }

    private func ms(_ iso: String) -> Int64 { Int64(SessionTree.ms(iso) ?? 0) }

    func testTheFixturesTreesListAsTheFixtureGroupsThem() throws {
        let chatList = try fixture("chat-list.json")
        let cases = list(chatList, "cases") + list(chatList, "recentCases")
        XCTAssertGreaterThan(cases.count, 5)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let input = try XCTUnwrap(c["input"] as? [String: Any])
            // The index lists every team: a team's case holds its team's trees.
            let team = input["teamId"] as? String
            let sessions = try list(input, "sessions").map(session).filter { team == nil || $0.teamId == team || $0.parentId != nil }
            let now = (input["now"] as? String).map(ms) ?? ms("2030-01-01T00:00:00Z")
            let index = ChatsIndex()
            try index.sync(rows(input, sessions: sessions))
            let rows = (try index.chats(view: .list, nowMs: now, utcOffsetMinutes: 0).rows
                + index.chats(view: .archived, nowMs: now, utcOffsetMinutes: 0).rows)
                .sorted { a, b in ms(a.activityAt) != ms(b.activityAt) ? ms(a.activityAt) > ms(b.activityAt) : a.sessionId < b.sessionId }
            let expected = try XCTUnwrap(c["expected"] as? [Any])
            // `recentCases`: the Recent band's ids.
            if let ids = expected as? [String] {
                XCTAssertEqual(rows.filter { $0.group == "recent" }.map(\.sessionId), ids, name)
                continue
            }
            let groups = try XCTUnwrap(expected as? [[String: Any]])
            for group in groups {
                let key = group["key"] as? String ?? ""
                func text(_ v: Any?) -> String { v.map { "\($0)" } ?? "nil" }
                let want = list(group, "rows").map { r -> [String] in
                    [
                        text(r["sessionId"] as? String), text(r["teamId"] as? String), text(r["title"] as? String),
                        text(r["deviceId"] as? String), text(r["busy"] as? Bool ?? false), text(r["needsYou"] as? Bool ?? false),
                        text(r["unread"] as? Bool ?? false), text(r["activityAt"] as? String),
                        text((r["wall"] as? [String: Any])?["kind"] as? String),
                    ]
                }
                let got = rows.filter { $0.group == key }.map { r -> [String] in
                    [
                        text(r.sessionId), text(r.teamId), text(r.title), text(r.deviceId), text(r.busy), text(r.needsYou),
                        text(r.unreadCount > 0), text(r.activityAt), text(r.wallKind),
                    ]
                }
                XCTAssertEqual(got, want, "\(name): \(key)")
            }
            XCTAssertEqual(rows.count, groups.reduce(0) { $0 + list($1, "rows").count }, name)
        }
    }

    func testThePreviewCasesPreviewThroughTheCore() throws {
        let cases = list(try fixture("chats.json"), "previewCases")
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let input = try XCTUnwrap(c["input"] as? [String: Any])
            let root = try XCTUnwrap(input["rootId"] as? String)
            func base(_ id: String, live: Bool) -> TreeSession {
                TreeSession(
                    id: id, teamId: "t", parentId: nil, rootId: id, userId: "u", status: live ? "idle" : "ended",
                    busy: live && input["busy"] as? Bool ?? false, needsInput: live && input["needsYou"] as? Bool ?? false,
                    blocked: nil, shared: true, title: nil, guide: nil, startedAt: nil, endedAt: nil,
                    createdAt: "2026-10-13T10:00:00.000Z", updatedAt: "2026-10-13T10:00:00.000Z"
                )
            }
            let messages = list(input, "messages")
            // The sessions the viewer holds: the case's list, else (no check) every origin it names.
            let held = (input["visibleSessionIds"] as? [String])
                ?? messages.flatMap { m in [(m["card"] as? [String: Any])?["sessionId"] as? String, m["authorSessionId"] as? String].compactMap { $0 } }
            var others: [TreeSession] = []
            for id in held where id != root && !others.contains(where: { $0.id == id }) { others.append(base(id, live: false)) }
            let index = ChatsIndex()
            try index.sync(rows(
                ["messages": messages.filter { $0["sessionId"] as? String == root }], sessions: [base(root, live: true)] + others,
                viewer: input["me"] as? String, members: input["members"] as? [String: String] ?? [:]
            ))
            let row = try XCTUnwrap(try index.chats(view: .list, nowMs: ms("2026-10-14T10:00:00Z"), utcOffsetMinutes: 0).rows.first { $0.sessionId == root }, name)
            let expected = try XCTUnwrap(c["expected"] as? [String: Any])
            XCTAssertEqual(row.preview.kind.rawValue, expected["kind"] as? String, name)
            XCTAssertEqual(row.preview.text, expected["text"] as? String, name)
        }
    }

    /// A sync after a one-row change sends that row; the kept rows come back
    /// equal, the changed one fresh; the badges follow.
    func testAChangeCrossesAloneAndTheBadgesFollow() throws {
        let t = "2026-11-27T10:00:00.000Z"
        func s(_ id: String, _ title: String, asks: Bool = false) -> TreeSession {
            TreeSession(
                id: id, teamId: "t", parentId: nil, rootId: id, userId: "u", status: "idle", busy: false, needsInput: asks,
                blocked: nil, shared: true, title: title, guide: nil, startedAt: nil, endedAt: nil, createdAt: t, updatedAt: t
            )
        }
        func rows(_ sessions: [TreeSession]) -> ChatsIndex.Rows {
            ChatsIndex.Rows(sessions: sessions, links: [], issues: [], reads: [], pullRequests: [], digests: [], members: [:], devices: [:], viewer: "u")
        }
        let a = s("a", "Alpha"), b = s("b", "Beta")
        let index = ChatsIndex()
        let v1 = try index.sync(rows([a, b]))
        XCTAssertEqual(try index.sync(rows([a, b])), v1)
        let first = try index.chats(view: .list, nowMs: ms(t), utcOffsetMinutes: 0)
        try index.sync(rows([a, s("b", "Beta 2", asks: true)]))
        let second = try index.chats(view: .list, nowMs: ms(t), utcOffsetMinutes: 0)
        XCTAssertEqual(second.rows.first { $0.sessionId == "a" }, first.rows.first { $0.sessionId == "a" })
        XCTAssertEqual(second.rows.first { $0.sessionId == "b" }?.title, "Beta 2")
        let badges = try index.badges(nowMs: ms(t))
        XCTAssertEqual(badges.chats, NavBadges.Value(count: 1, tone: .attention))
        XCTAssertEqual(badges.rows, ["b": NavBadges.Value(count: 1, tone: .attention)])
        try index.sync(rows([a]))
        XCTAssertEqual(try index.chats(view: .list, nowMs: ms(t), utcOffsetMinutes: 0).rows.map(\.sessionId), ["a"])
        XCTAssertEqual(try index.badges(nowMs: ms(t)), ChatsIndex.Badges())
    }

    /// EXP-1459: a digest without a sealed entry crosses verbatim; a sealed
    /// one this install holds no key for crosses locked and previews the
    /// placeholder (sealed-content.json `placeholder`).
    func testASealedDigestEntryCrossesLocked() throws {
        let plain = #"{"preview":{"id":"m1","authorKind":"agent","body":"Hi","createdAt":"2026-11-27T10:00:00.000Z"}}"#
        XCTAssertEqual(ChatsIndex.digestText(plain, rootId: "a"), plain)
        let sealed = #"{"preview":{"id":"m1","authorKind":"agent","body":"exp-sealed:v1.AAAA","createdAt":"2026-11-27T10:00:00.000Z"}}"#
        let text = try XCTUnwrap(ChatsIndex.digestText(sealed, rootId: "a"))
        XCTAssertFalse(text.contains("exp-sealed:"))
        let t = "2026-11-27T10:00:00.000Z"
        let index = ChatsIndex()
        try index.sync(ChatsIndex.Rows(
            sessions: [TreeSession(
                id: "a", teamId: "t", parentId: nil, rootId: "a", userId: "u", status: "idle", busy: false, needsInput: false,
                blocked: nil, shared: true, title: "A", guide: nil, startedAt: nil, endedAt: nil, createdAt: t, updatedAt: t
            )],
            links: [], issues: [], reads: [], pullRequests: [], digests: [ChatsIndex.Digest(sessionId: "a", text: text)],
            members: [:], devices: [:], viewer: "u"
        ))
        let row = try XCTUnwrap(try index.chats(view: .list, nowMs: ms(t), utcOffsetMinutes: 0).rows.first)
        XCTAssertEqual(row.preview.kind, .locked)
        XCTAssertEqual(row.preview.text, SealedPlaceholder.copy(.noKey))
    }
}
