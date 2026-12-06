import Foundation
import XCTest
@testable import ExpCore

// Session 58cb32df: Chats, locked ×4 (TS `chats.test.ts`, Android `ChatsTest`,
// desktop `domain::chats`) against fixtures/chats.json: every case group
// (previewCases, timeCases, listCases, menuCases,
// agentMenuCases, replyCases, dividerCases, plainCases, windowCases, digestCases,
// selectionCases, rangeCases, dotCases, sectionCases, boardMineCases, marksCases) plus the copy, test
// ids, shell and surface-card constants. Whole expected objects are compared
// as JSON values.
final class ChatsTests: XCTestCase {
    private func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/chats.json")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]], key)
        XCTAssertFalse(list.isEmpty, key)
        return list
    }

    private func string(_ value: Any?) -> String? { value as? String }

    private func json(_ value: String?) -> Any { value.map { $0 as Any } ?? NSNull() }

    private func assertJSON(_ got: Any, _ expected: Any?, _ message: String, file: StaticString = #filePath, line: UInt = #line) {
        let lhs = try? JSONSerialization.data(withJSONObject: ["v": got], options: [.sortedKeys])
        let rhs = try? JSONSerialization.data(withJSONObject: ["v": expected ?? NSNull()], options: [.sortedKeys])
        XCTAssertEqual(
            lhs.flatMap { String(data: $0, encoding: .utf8) },
            rhs.flatMap { String(data: $0, encoding: .utf8) },
            message, file: file, line: line
        )
    }

    // MARK: - Inputs

    private func messages(_ value: Any?) throws -> [TreeMessage] {
        try ((value as? [[String: Any]]) ?? []).map {
            TreeMessage(
                id: try XCTUnwrap(string($0["id"])),
                sessionId: try XCTUnwrap(string($0["sessionId"])),
                authorKind: try XCTUnwrap(string($0["authorKind"])),
                authorId: string($0["authorId"]),
                body: try XCTUnwrap(string($0["body"])),
                card: ($0["card"] as? [String: Any]).map(TreeMessageCard.init(object:)),
                answeredAt: string($0["answeredAt"]),
                consumedAt: string($0["consumedAt"]),
                createdAt: try XCTUnwrap(string($0["createdAt"])),
                authorSessionId: string($0["authorSessionId"])
            )
        }
    }

    private func reads(_ value: Any?) throws -> [TreeSessionRead] {
        try ((value as? [[String: Any]]) ?? []).map {
            TreeSessionRead(
                sessionId: try XCTUnwrap(string($0["sessionId"])),
                readAt: try XCTUnwrap(string($0["readAt"])),
                archivedAt: string($0["archivedAt"])
            )
        }
    }

    private func sessions(_ value: Any?) throws -> [TreeSession] {
        try ((value as? [[String: Any]]) ?? []).map { row in
            TreeSession(
                id: try XCTUnwrap(string(row["id"])),
                teamId: try XCTUnwrap(string(row["teamId"])),
                parentId: string(row["parentId"]),
                rootId: try XCTUnwrap(string(row["rootId"])),
                userId: try XCTUnwrap(string(row["userId"])),
                status: try XCTUnwrap(string(row["status"])),
                busy: try XCTUnwrap(row["busy"] as? Bool),
                needsInput: try XCTUnwrap(row["needsInput"] as? Bool),
                blocked: nil,
                shared: try XCTUnwrap(row["shared"] as? Bool),
                title: string(row["title"]),
                guide: nil,
                startedAt: string(row["startedAt"]),
                endedAt: string(row["endedAt"]),
                createdAt: try XCTUnwrap(string(row["createdAt"])),
                updatedAt: try XCTUnwrap(string(row["updatedAt"])),
                deviceId: string(row["deviceId"]),
                agentId: string(row["agentId"]),
                appId: string(row["appId"])
            )
        }
    }

    private func groups(_ value: Any?) throws -> [ChatsListGroup] {
        try XCTUnwrap(value as? [[String: Any]]).map { group in
            ChatsListGroup(
                key: try XCTUnwrap(ChatsListGroup.Key(rawValue: try XCTUnwrap(string(group["key"])))),
                title: try XCTUnwrap(string(group["title"])),
                rows: try XCTUnwrap(group["rows"] as? [[String: Any]]).map { row in
                    ChatsListRow(
                        sessionId: try XCTUnwrap(string(row["sessionId"])),
                        teamId: try XCTUnwrap(string(row["teamId"])),
                        depth: (row["depth"] as? Int) ?? 0,
                        parentId: string(row["parentId"]),
                        rootId: string(row["rootId"]),
                        title: try XCTUnwrap(string(row["title"])),
                        busy: try XCTUnwrap(row["busy"] as? Bool),
                        needsYou: try XCTUnwrap(row["needsYou"] as? Bool),
                        unread: (row["unread"] as? Bool) ?? false,
                        activityAt: try XCTUnwrap(string(row["activityAt"])),
                        deviceId: string(row["deviceId"])
                    )
                }
            )
        }
    }

    private func agents(_ value: Any?) throws -> [AgentRow] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            AgentRow(
                agentId: try XCTUnwrap(string($0["agentId"])),
                teamId: try XCTUnwrap(string($0["teamId"])),
                name: try XCTUnwrap(string($0["name"])),
                icon: try XCTUnwrap(string($0["icon"])),
                color: try XCTUnwrap(string($0["color"])),
                busy: try XCTUnwrap($0["busy"] as? Bool),
                needsYou: try XCTUnwrap($0["needsYou"] as? Bool),
                assistant: ($0["assistant"] as? Bool) ?? false,
                groupChatId: string($0["groupChatId"])
            )
        }
    }

    private func apps(_ value: Any?) throws -> [Chats.ChatApp] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            Chats.ChatApp(
                appId: try XCTUnwrap(string($0["appId"])),
                slug: try XCTUnwrap(string($0["slug"])),
                name: try XCTUnwrap(string($0["name"])),
                icon: string($0["icon"]),
                color: string($0["color"])
            )
        }
    }

    // MARK: - Renders

    private func json(_ preview: Chats.ChatPreview) -> [String: Any] {
        ["kind": preview.kind.rawValue, "text": preview.text]
    }

    private func json(_ row: Chats.ChatRow) -> [String: Any] {
        [
            "sessionId": row.sessionId, "teamId": row.teamId, "title": row.title, "deviceId": json(row.deviceId),
            "group": row.group, "lead": row.lead.rawValue, "preview": json(row.preview),
            "activityAt": row.activityAt, "time": row.time, "unreadCount": row.unreadCount,
            "needsYou": row.needsYou, "busy": row.busy, "word": json(row.word?.rawValue), "dim": row.dim,
        ]
    }

    // MARK: - Cases

    func testPreviewCases() throws {
        for testCase in try cases("previewCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = Chats.chatPreview(
                rootId: try XCTUnwrap(string(input["rootId"])),
                messages: try messages(input["messages"]),
                needsYou: try XCTUnwrap(input["needsYou"] as? Bool),
                busy: try XCTUnwrap(input["busy"] as? Bool),
                visible: (input["visibleSessionIds"] as? [String]).map(Set.init),
                me: string(input["me"]),
                members: input["members"] as? [String: String]
            )
            assertJSON(json(got), testCase["expected"], name)
        }
    }

    func testTimeCases() throws {
        for testCase in try cases("timeCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            XCTAssertEqual(
                Chats.chatTimeLabel(
                    at: try XCTUnwrap(string(testCase["at"])),
                    now: try XCTUnwrap(string(testCase["now"])),
                    utcOffsetMinutes: try XCTUnwrap(testCase["utcOffsetMinutes"] as? Int)
                ),
                string(testCase["expected"]),
                name
            )
        }
    }

    func testListCases() throws {
        for testCase in try cases("listCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let prStates = (input["prStates"] as? [String: [String]]) ?? [:]
            var words: [String: ChatRowWord] = [:]
            for (id, raw) in (input["words"] as? [String: Any]) ?? [:] {
                if let raw = raw as? String { words[id] = try XCTUnwrap(ChatRowWord(rawValue: raw)) }
            }
            let view = try string(input["view"]).map { try XCTUnwrap(Chats.ChatListView(rawValue: $0)) } ?? .list
            let got = Chats.chatList(
                groups: try groups(input["groups"]),
                messages: try messages(input["messages"]),
                reads: try reads(input["reads"]),
                prStates: prStates,
                words: words,
                view: view,
                now: try XCTUnwrap(string(input["now"])),
                utcOffsetMinutes: try XCTUnwrap(input["utcOffsetMinutes"] as? Int),
                me: string(input["me"]),
                members: input["members"] as? [String: String]
            )
            assertJSON(["rows": got.rows.map(json), "archived": got.archived], testCase["expected"], name)
        }
    }

    /// S-3 `agentRowCases`: the pinned agent rows (the WHOLE expected row).
    func testAgentRowCases() throws {
        for testCase in try cases("agentRowCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let view = try string(input["view"]).map { try XCTUnwrap(Chats.ChatListView(rawValue: $0)) } ?? .list
            let got = Chats.agentChatRows(
                agents: try agents(input["agents"]),
                sessions: try sessions(input["sessions"]),
                messages: try messages(input["messages"]),
                reads: try reads(input["reads"]),
                me: string(input["me"]),
                members: input["members"] as? [String: String],
                view: view,
                now: try XCTUnwrap(string(input["now"])),
                utcOffsetMinutes: try XCTUnwrap(input["utcOffsetMinutes"] as? Int)
            )
            let rendered: [[String: Any]] = got.map { row in
                [
                    "agentId": row.agentId, "sessionId": json(row.sessionId), "name": row.name,
                    "icon": row.icon, "color": row.color, "assistant": row.assistant,
                    "preview": json(row.preview), "time": row.time, "activityAt": json(row.activityAt),
                    "unreadCount": row.unreadCount, "needsYou": row.needsYou, "busy": row.busy,
                ]
            }
            assertJSON(rendered, testCase["expected"], name)
        }
    }

    /// #EXP-1733 `appRowCases`: the Apps section's rows (the WHOLE expected row).
    func testAppRowCases() throws {
        for testCase in try cases("appRowCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let view = try string(input["view"]).map { try XCTUnwrap(Chats.ChatListView(rawValue: $0)) } ?? .list
            let got = Chats.appChatRows(
                apps: try apps(input["apps"]),
                sessions: try sessions(input["sessions"]),
                messages: try messages(input["messages"]),
                reads: try reads(input["reads"]),
                me: string(input["me"]),
                members: input["members"] as? [String: String],
                view: view,
                now: try XCTUnwrap(string(input["now"])),
                utcOffsetMinutes: try XCTUnwrap(input["utcOffsetMinutes"] as? Int)
            )
            let rendered: [[String: Any]] = got.map { row in
                [
                    "appId": row.appId, "slug": row.slug, "sessionId": json(row.sessionId), "name": row.name,
                    "icon": json(row.icon), "color": json(row.color),
                    "preview": json(row.preview), "time": row.time, "activityAt": json(row.activityAt),
                    "unreadCount": row.unreadCount, "needsYou": row.needsYou, "busy": row.busy,
                ]
            }
            assertJSON(rendered, testCase["expected"], name)
        }
    }

    func testMenuCases() throws {
        for testCase in try cases("menuCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = Chats.chatMenuEntries(
                rootStatus: try XCTUnwrap(string(input["rootStatus"])),
                canSteer: try XCTUnwrap(input["canSteer"] as? Bool),
                canDelete: try XCTUnwrap(input["canDelete"] as? Bool)
            )
            XCTAssertEqual(got.map(\.rawValue), testCase["expected"] as? [String], string(testCase["name"]) ?? "")
        }
    }

    func testSidebarAgentCases() throws {
        for testCase in try cases("sidebarAgentCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let agents = try XCTUnwrap(input["agents"] as? [[String: Any]], name).map { string($0["agentId"]) ?? "" }
            let apps = try XCTUnwrap(input["apps"] as? [[String: Any]], name).map { string($0["agentId"]) }
            let got = Chats.sidebarAgents(agents, agentId: { $0 }, appAgentIds: apps)
            XCTAssertEqual(got, testCase["expected"] as? [String], name)
        }
    }

    /// #EXP-1849 (chats.json): the member's chat with an app's agent is ONE
    /// root carrying `appId` AND `agentId`: the Agents section drops the
    /// app's agent (`sidebarAgents`), so the chat shows once, as the app row.
    func testAppAgentChatShowsOnceAsTheAppRow() {
        let root = TreeSession(
            id: "root-1", teamId: "t1", parentId: nil, rootId: "root-1", userId: "me",
            status: "idle", busy: false, needsInput: false, blocked: nil, shared: false,
            title: nil, guide: nil, startedAt: nil, endedAt: nil,
            createdAt: "2026-11-14T10:00:00.000Z", updatedAt: "2026-11-14T10:00:00.000Z",
            deviceId: "mint", agentId: "agent-app", appId: "app-1"
        )
        let agents = [
            AgentRow(agentId: "agent-app", teamId: "t1", name: "Ops desk", icon: "bot", color: "#fff", busy: false, needsYou: false),
            AgentRow(agentId: "agent-plain", teamId: "t1", name: "Triage", icon: "bot", color: "#fff", busy: false, needsYou: false),
        ]
        let apps = [Chats.ChatApp(appId: "app-1", slug: "ops-desk", name: "Ops desk", icon: nil, color: nil, agentId: "agent-app")]
        let agentRows = Chats.agentChatRows(
            agents: Chats.chatAgents(agents, apps: apps), sessions: [root], messages: [],
            me: "me", now: "2026-11-14T12:00:00.000Z", utcOffsetMinutes: 0
        )
        XCTAssertEqual(agentRows.map(\.agentId), ["agent-plain"])
        let appRows = Chats.appChatRows(
            apps: apps, sessions: [root], messages: [],
            me: "me", now: "2026-11-14T12:00:00.000Z", utcOffsetMinutes: 0
        )
        XCTAssertEqual(appRows.map(\.sessionId), ["root-1"])
        // Never a root session row either.
        XCTAssertTrue(SessionScreen.kind(agentId: "agent-app", appId: "app-1", assistant: false) == .app)
    }

    func testAgentMenuCases() throws {
        for testCase in try cases("agentMenuCases") {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let got = Chats.agentMenuEntries(
                busy: try XCTUnwrap(input["busy"] as? Bool),
                isOwner: try XCTUnwrap(input["isOwner"] as? Bool)
            )
            XCTAssertEqual(got.map(\.rawValue), testCase["expected"] as? [String], string(testCase["name"]) ?? "")
        }
        let sends = try XCTUnwrap((try fixture()["agentMenu"] as? [String: Any])?["sends"] as? [String: String])
        var mirrored: [String: String] = [:]
        for (entry, line) in Chats.agentMenuSends { mirrored[entry.rawValue] = line }
        XCTAssertEqual(mirrored, sends)
    }

    /// #EXP-1383 `agentHint`: the stamp compare and the banner row.
    func testAgentHintCases() throws {
        let hint = try XCTUnwrap(try fixture()["agentHint"] as? [String: Any])
        let cases = try XCTUnwrap(hint["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for testCase in cases {
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            XCTAssertEqual(
                Chats.agentInstructionsChanged(
                    sessionStamp: input["sessionStamp"] as? String,
                    agentStamp: input["agentStamp"] as? String
                ),
                try XCTUnwrap(testCase["expected"] as? Bool),
                string(testCase["name"]) ?? ""
            )
        }
        let banner = try XCTUnwrap(hint["banner"] as? [String: String])
        XCTAssertEqual(banner, [
            "id": Chats.AgentHint.id,
            "icon": Chats.AgentHint.icon,
            "label": Chats.AgentHint.label,
            "text": Chats.AgentHint.text,
            "tone": Chats.AgentHint.tone,
            "action": Chats.AgentHint.action,
        ])
        XCTAssertEqual(hint["sends"] as? String, Chats.AgentHint.sends)
        XCTAssertEqual(Chats.AgentHint.sends, Chats.agentMenuSends[.newConversation])
    }

    func testReplyCases() throws {
        for testCase in try cases("replyCases") {
            let name = try XCTUnwrap(string(testCase["name"]))
            let event = try XCTUnwrap(testCase["event"] as? [String: Any])
            let got = Chats.surfaceReply(name: string(event["name"]), context: event["context"])
            let expected = (testCase["expected"] as? [String: Any])?["text"] as? String
            XCTAssertEqual(got, expected, name)
            // The same off the card model's JSON (what a renderer hands back).
            let viaJSON = Chats.surfaceReply(name: string(event["name"]), context: CardJSON(any: event["context"]))
            XCTAssertEqual(viaJSON, expected, "\(name) (CardJSON)")
        }
    }

    func testDividerCases() throws {
        for testCase in try cases("dividerCases") {
            let body = try XCTUnwrap(string(testCase["body"]))
            XCTAssertEqual(Chats.commandDivider(body)?.rawValue, string(testCase["expected"]), body)
        }
    }

    func testPlainCases() throws {
        for testCase in try cases("plainCases") {
            let text = try XCTUnwrap(string(testCase["text"]))
            XCTAssertEqual(Chats.plainLine(text), string(testCase["expected"]), text)
        }
    }

    /// EXP-1686: `agentChat`, replaying TS `agentChatSubtitle`.
    func testAgentChatSubtitle() throws {
        let block = try XCTUnwrap(try fixture()["agentChat"] as? [String: Any])
        let subtitle = try XCTUnwrap(block["subtitle"] as? String)
        let separator = try XCTUnwrap(block["subtitleModelSeparator"] as? String)
        XCTAssertEqual(Chats.AgentChat.subtitle, subtitle)
        XCTAssertEqual(Chats.AgentChat.subtitleModelSeparator, separator)
        XCTAssertEqual(Chats.agentChatSubtitle(modelLabel: "Opus"), "\(subtitle)\(separator)Opus")
        XCTAssertEqual(Chats.agentChatSubtitle(modelLabel: nil), subtitle)
        XCTAssertEqual(Chats.agentChatSubtitle(modelLabel: ""), subtitle)
    }

    func testWindowCases() throws {
        for testCase in try cases("windowCases") {
            let name = string(testCase["name"]) ?? ""
            let start = Chats.Transcript.windowStart(
                rowCount: try XCTUnwrap(testCase["rowCount"] as? Int, name),
                waitingIndexes: try XCTUnwrap(testCase["waitingIndexes"] as? [Int], name),
                pinnedStart: testCase["pinnedStart"] as? Int,
                loadedSteps: try XCTUnwrap(testCase["loadedSteps"] as? Int, name)
            )
            XCTAssertEqual(start, testCase["start"] as? Int, name)
        }
    }

    /// #EXP-2520 `followCases`: every case through `Transcript.follow`, the
    /// whole decision compared.
    func testFollowCases() throws {
        let cases = try cases("followCases")
        XCTAssertEqual(cases.count, 24)
        for testCase in cases {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let expected = try XCTUnwrap(testCase["expected"] as? [String: Any], name)
            let event = try XCTUnwrap(string(input["event"]).flatMap(Chats.Transcript.FollowEvent.init(rawValue:)), name)
            let decision = Chats.Transcript.follow(
                distance: try XCTUnwrap((input["distance"] as? NSNumber)?.doubleValue, name),
                slack: (input["slack"] as? NSNumber)?.doubleValue ?? Chats.Transcript.followSlack,
                event: event,
                held: input["held"] as? Bool ?? false,
                unseen: input["unseen"] as? Int ?? 0,
                added: input["added"] as? Int ?? 1
            )
            XCTAssertEqual(decision, Chats.Transcript.FollowDecision(
                follow: try XCTUnwrap(expected["follow"] as? Bool, name),
                jump: try XCTUnwrap(expected["jump"] as? Bool, name),
                hint: try XCTUnwrap(expected["hint"] as? Bool, name),
                unseen: try XCTUnwrap(expected["unseen"] as? Int, name)
            ), name)
        }
    }

    /// #EXP-2520 regression: a new message while the reader is up in the
    /// history never moves the offset (the transcript reducer below drives
    /// the rule the way the session view does: rows arrive, the offset holds,
    /// the hint counts; the reader's send pins again).
    func testNewMessageWhileScrolledUpKeepsTheOffset() {
        var feed = TranscriptFollowFeed(contentHeight: 3000, viewport: 800, offset: 1200)
        let before = feed.offset
        feed.arrive(rows: 1, height: 120)
        XCTAssertEqual(feed.offset, before)
        XCTAssertTrue(feed.decision.jump)
        XCTAssertEqual(feed.decision.unseen, 1)
        feed.arrive(rows: 2, height: 240)
        XCTAssertEqual(feed.offset, before)
        XCTAssertEqual(feed.decision.unseen, 3)
        feed.send(height: 80)
        XCTAssertEqual(feed.offset, feed.contentHeight - feed.viewport)
        XCTAssertFalse(feed.decision.hint)
        // Back at the bottom, the next row follows.
        feed.arrive(rows: 1, height: 100)
        XCTAssertEqual(feed.offset, feed.contentHeight - feed.viewport)
        XCTAssertEqual(feed.decision.unseen, 0)
    }

    /// Session e4a04d22 `digestCases`: the digest back as messages, the WHOLE
    /// list compared (order + every field; the card as the parsed card).
    func testDigestCases() throws {
        for testCase in try cases("digestCases") {
            let name = string(testCase["name"]) ?? ""
            let sessionId = try XCTUnwrap(string(testCase["sessionId"]), name)
            let digest = testCase["digest"] as? [String: Any]
            let got = Chats.digestMessages(sessionId: sessionId, digest: digest, opener: nil)
            XCTAssertEqual(got, try messages(testCase["messages"]), name)
            // The synced JSON text reads the same as the object.
            let raw = try digest.map {
                String(decoding: try JSONSerialization.data(withJSONObject: $0), as: UTF8.self)
            }
            XCTAssertEqual(Chats.digestMessages(sessionId: sessionId, digest: raw, opener: nil), got, name)
        }
    }

    /// #EXP-1388 `selectionCases`: the selection bar's actions.
    func testSelectionCases() throws {
        for testCase in try cases("selectionCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let rows = try XCTUnwrap(input["rows"] as? [[String: Any]], name).map { row in
                Chats.ChatSelectionRow(
                    sessionId: try XCTUnwrap(string(row["sessionId"])),
                    rootStatus: try XCTUnwrap(string(row["rootStatus"])),
                    unreadCount: try XCTUnwrap(row["unreadCount"] as? Int),
                    canSteer: try XCTUnwrap(row["canSteer"] as? Bool),
                    canDelete: try XCTUnwrap(row["canDelete"] as? Bool)
                )
            }
            let view = try string(input["view"]).map { try XCTUnwrap(Chats.ChatListView(rawValue: $0)) } ?? .list
            let got = Chats.chatSelectionActions(rows: rows, view: view)
            assertJSON(got.map { ["action": $0.action.rawValue, "sessionIds": $0.sessionIds] }, testCase["expected"], name)
        }
    }

    /// #EXP-1388 `rangeCases`.
    func testRangeCases() throws {
        for testCase in try cases("rangeCases") {
            let name = string(testCase["name"]) ?? ""
            let got = Chats.chatSelectionRange(
                order: try XCTUnwrap(testCase["order"] as? [String], name),
                anchor: string(testCase["anchor"]),
                target: try XCTUnwrap(string(testCase["target"]), name)
            )
            XCTAssertEqual(got, testCase["expected"] as? [String], name)
        }
    }

    /// #EXP-1836 `boardMineCases`: the board's My issues (this board, the
    /// viewer's, input order kept; no viewer = none).
    func testBoardMineCases() throws {
        for testCase in try cases("boardMineCases") {
            let name = string(testCase["name"]) ?? ""
            let issues = try XCTUnwrap(testCase["issues"] as? [[String: Any]], name)
            let got = Chats.boardMineIssues(
                issues,
                boardId: try XCTUnwrap(string(testCase["boardId"]), name),
                me: string(testCase["me"]),
                boardIdOf: { string($0["boardId"]) ?? "" },
                assigneeIdOf: { string($0["assigneeId"]) }
            )
            XCTAssertEqual(got.compactMap { string($0["id"]) }, try XCTUnwrap(testCase["expected"] as? [String], name), name)
        }
    }

    /// #EXP-1388 `dotCases`: the Chats nav dot.
    func testDotCases() throws {
        for testCase in try cases("dotCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            XCTAssertEqual(
                Chats.chatsUnread(groups: try groups(input["groups"]), reads: try reads(input["reads"])),
                try XCTUnwrap(testCase["expected"] as? Bool),
                name
            )
        }
    }

    /// #EDE-98 `marksCases`: the chat marks, the WHOLE expected list.
    func testMarksCases() throws {
        for testCase in try cases("marksCases") {
            let name = string(testCase["name"]) ?? ""
            let input = try XCTUnwrap(testCase["input"] as? [String: Any], name)
            let got = Chats.chatMarks(
                shared: try XCTUnwrap(input["shared"] as? Bool, name),
                sealEpoch: input["sealEpoch"] as? Int
            )
            XCTAssertEqual(got.map(\.rawValue), try XCTUnwrap(testCase["expected"] as? [String], name), name)
        }
        for mark in Chats.ChatMark.allCases { XCTAssertFalse(mark.testId.isEmpty); XCTAssertFalse(mark.label.isEmpty) }
    }

    /// #FEED-191 `sectionCases`: the list's sections, the WHOLE expected array.
    func testSectionCases() throws {
        for testCase in try cases("sectionCases") {
            let name = string(testCase["name"]) ?? ""
            let rows = try XCTUnwrap(testCase["rows"] as? [[String: Any]], name).map { raw in
                Chats.ChatRow(
                    sessionId: string(raw["sessionId"]) ?? "",
                    teamId: "",
                    title: "",
                    deviceId: nil,
                    group: string(raw["group"]) ?? "",
                    lead: .waiting,
                    preview: Chats.ChatPreview(kind: .empty, text: ""),
                    activityAt: "",
                    time: "",
                    unreadCount: raw["unreadCount"] as? Int ?? 0,
                    needsYou: false,
                    busy: false,
                    word: nil,
                    dim: false
                )
            }
            let got = Chats.chatSections(rows).map { section -> [String: Any] in
                ["key": section.key.rawValue, "ids": section.rows.map(\.sessionId)]
            }
            assertJSON(got, testCase["expected"], name)
        }
        XCTAssertEqual(Chats.Copy.Sections.title(.needsYou), Chats.Copy.Sections.needsYou)
    }

    func testDeleteTitles() {
        XCTAssertEqual(Chats.chatDeleteTitle(1), Chats.Copy.ConfirmDelete.title)
        XCTAssertEqual(Chats.chatDeleteTitle(3), "Delete 3 chats?")
        XCTAssertEqual(Chats.chatSelectionFailedTitle(failed: 2, total: 5), "2 of 5 chats couldn't be updated")
        XCTAssertEqual(Chats.chatSelectionFailedTitle(failed: 5, total: 5), Chats.Copy.Toasts.selectionFailed)
    }

    // MARK: - Constants

    func testCopyMatchesTheFixture() throws {
        let copy = try XCTUnwrap(try fixture()["copy"] as? [String: Any])
        typealias C = Chats.Copy
        XCTAssertEqual(copy["title"] as? String, C.title)
        XCTAssertEqual(copy["tabs"] as? [String: String], [
            "chats": C.Tabs.chats, "teams": C.Tabs.teams, "assistant": C.Tabs.assistant, "new": C.Tabs.new,
            "more": C.Tabs.more,
        ])
        XCTAssertEqual(copy["headers"] as? [String: String], [
            "chats": C.Headers.chats, "teams": C.Headers.teams, "settings": C.Headers.settings, "devices": C.Headers.devices,
            "agent": C.Headers.agent,
        ])
        XCTAssertEqual(copy["newMenu"] as? [String: String], ["issue": C.NewMenu.issue, "chat": C.NewMenu.chat])
        XCTAssertEqual(copy["preview"] as? [String: String], [
            "working": C.Preview.working, "question": C.Preview.question, "plan": C.Preview.plan,
            "you": C.Preview.you, "member": C.Preview.member, "picture": C.Preview.picture, "surface": C.Preview.surface,
            "empty": C.Preview.empty, "askQuestionLead": C.Preview.askQuestionLead,
            "askPlanLead": C.Preview.askPlanLead,
            "askPrivateQuestionLead": C.Preview.askPrivateQuestionLead,
            "askPrivatePlanLead": C.Preview.askPrivatePlanLead,
            "questionPrivate": C.Preview.questionPrivate, "planPrivate": C.Preview.planPrivate,
            "privateReplyLead": C.Preview.privateReplyLead,
            "privateReportLead": C.Preview.privateReportLead,
            "privatePrLead": C.Preview.privatePrLead,
        ])
        let time = try XCTUnwrap(copy["time"] as? [String: Any])
        XCTAssertEqual(time["yesterday"] as? String, C.Time.yesterday)
        XCTAssertEqual(time["weekdaysShort"] as? [String], C.Time.weekdaysShort)
        XCTAssertEqual(time["monthsShort"] as? [String], C.Time.monthsShort)
        XCTAssertEqual(copy["menu"] as? [String: String], [
            "delete": C.Menu.delete,
            "compact": C.Menu.compact, "newConversation": C.Menu.newConversation, "settings": C.Menu.settings,
        ])
        XCTAssertEqual(copy["confirmDelete"] as? [String: String], [
            "title": C.ConfirmDelete.title, "body": C.ConfirmDelete.body,
        ])
        XCTAssertEqual(copy["toasts"] as? [String: String], [
            "deleteFailed": C.Toasts.deleteFailed, "selectionFailed": C.Toasts.selectionFailed,
            "selectionPartial": C.Toasts.selectionPartial,
        ])
        XCTAssertEqual(copy["stopTurn"] as? [String: String], [
            "failed": C.StopTurn.failed, "notDelivered": C.StopTurn.notDelivered,
        ])
        XCTAssertEqual(copy["dividers"] as? [String: String], ["new": C.Dividers.new, "compact": C.Dividers.compact])
        XCTAssertEqual(copy["superseded"] as? String, C.superseded)
        XCTAssertEqual(copy["boardChips"] as? [String: String], [
            "all": C.BoardChips.all, "mine": C.BoardChips.mine, "drafts": C.BoardChips.drafts,
        ])
        XCTAssertEqual(copy["inbox"] as? String, C.inbox)
        XCTAssertEqual(copy["loadEarlier"] as? String, C.loadEarlier)
        XCTAssertEqual(copy["working"] as? String, C.working)
        XCTAssertEqual(copy["selection"] as? [String: String], [
            "select": C.Selection.select, "count": C.Selection.count, "markRead": C.Selection.markRead,
            "markUnread": C.Selection.markUnread, "archive": C.Selection.archive, "unarchive": C.Selection.unarchive,
            "delete": C.Selection.delete, "confirmDeleteMany": C.Selection.confirmDeleteMany,
        ])
        XCTAssertEqual(C.Selection.countLine(2), "2")
        XCTAssertEqual(copy["archived"] as? [String: String], [
            "entry": C.Archived.entry, "title": C.Archived.title, "empty": C.Archived.empty,
        ])
        XCTAssertEqual(Set(copy.keys), [
            "title", "tabs", "headers", "newMenu", "preview", "time", "menu", "confirmDelete", "toasts", "stopTurn", "dividers",
            "superseded", "boardChips", "inbox", "loadEarlier", "working", "selection", "archived",
            "sections", "marks",
        ])
        XCTAssertEqual(copy["marks"] as? [String: String], [
            "team": C.Marks.team, "unencrypted": C.Marks.unencrypted,
        ])
        XCTAssertEqual(copy["sections"] as? [String: String], [
            "agents": C.Sections.agents, "apps": C.Sections.apps, "needs_you": C.Sections.needsYou, "working": C.Sections.working,
            "unread": C.Sections.unread, "chats": C.Sections.chats,
        ])
        XCTAssertEqual(AskDock.Copy.superseded, C.superseded)
    }

    func testTestIdsShellAndSurfaceMatchTheFixture() throws {
        let fixture = try fixture()
        typealias T = Chats.TestIds
        XCTAssertEqual(fixture["testIds"] as? [String: String], [
            "chatRow": T.chatRow,
            "inboxButton": T.inboxButton, "boardChip": T.boardChip,
            "surfaceCard": T.surfaceCard, "divider": T.divider,
            "pageHeader": T.pageHeader,
            "searchButton": T.searchButton,
            "loadEarlier": T.loadEarlier, "jumpToBottom": T.jumpToBottom,
            "chatArchived": T.chatArchived, "selectionBar": T.selectionBar, "appRow": T.appRow,
            "chatMarkTeam": T.chatMarkTeam, "chatMarkUnencrypted": T.chatMarkUnencrypted,
            "tabChats": T.tabChats, "tabTeams": T.tabTeams, "tabAssistant": T.tabAssistant, "tabNew": T.tabNew,
            "tabMore": T.tabMore, "newMenu": T.newMenu, "newMenuRow": T.newMenuRow,
            "moreMenu": T.moreMenu, "moreMenuRow": T.moreMenuRow,
        ])
        let transcript = try XCTUnwrap(fixture["transcript"] as? [String: Any])
        XCTAssertEqual(transcript["window"] as? Int, Chats.Transcript.window)
        XCTAssertEqual(transcript["windowStep"] as? Int, Chats.Transcript.windowStep)
        XCTAssertEqual(transcript["followSlack"] as? Double, Chats.Transcript.followSlack)
        XCTAssertEqual(transcript["hintMax"] as? Int, Chats.Transcript.hintMax)

        let shell = try XCTUnwrap(fixture["shell"] as? [String: Any])
        XCTAssertEqual(shell["tabs"] as? [String], Chats.Shell.tabs.map(\.rawValue))
        XCTAssertEqual(shell["tabIcons"] as? [String: String], Chats.Shell.tabIcons)
        for tab in Chats.Shell.tabs { XCTAssertEqual(tab.icon, Chats.Shell.tabIcons[tab.rawValue]) }
        XCTAssertEqual(shell["boardChips"] as? [String], Chats.Shell.boardChips.map(\.rawValue))
        typealias Sh = Chats.Shell
        let bar = try XCTUnwrap(shell["bar"] as? [String: Any])
        XCTAssertEqual(bar["height"] as? Double, Sh.Bar.height)
        XCTAssertEqual(bar["padding"] as? Double, Sh.Bar.padding)
        XCTAssertEqual(bar["gap"] as? Double, Sh.Bar.gap)
        XCTAssertEqual(bar["tabMinWidth"] as? Double, Sh.Bar.tabMinWidth)
        XCTAssertEqual(bar["tabPaddingX"] as? Double, Sh.Bar.tabPaddingX)
        let drag = try XCTUnwrap(bar["drag"] as? [String: Double])
        XCTAssertEqual(drag, ["lensScale": Sh.Bar.Drag.lensScale, "cancelDistance": Sh.Bar.Drag.cancelDistance])
        XCTAssertEqual(Set(bar.keys), ["height", "padding", "gap", "tabMinWidth", "tabPaddingX", "drag"])
        XCTAssertEqual(shell["dock"] as? [String: Double], [
            "height": Sh.Dock.height, "icon": Sh.Dock.icon, "label": Sh.Dock.label, "gap": Sh.Dock.gap,
            "disc": Sh.Dock.disc, "mark": Sh.Dock.mark, "raise": Sh.Dock.raise, "ring": Sh.Dock.ring,
            "glow": Sh.Dock.glow,
        ])
        let newMenu = try XCTUnwrap(shell["newMenu"] as? [String: Any])
        XCTAssertEqual(newMenu["items"] as? [String], Sh.NewMenu.items.map(\.rawValue))
        XCTAssertEqual(newMenu["icons"] as? [String: String], Dictionary(
            uniqueKeysWithValues: Sh.NewMenu.items.map { ($0.rawValue, $0.icon) }
        ))
        XCTAssertEqual(newMenu["openIcon"] as? String, Sh.NewMenu.openIcon)
        XCTAssertEqual(newMenu["width"] as? Double, Sh.NewMenu.width)
        XCTAssertEqual(newMenu["rowHeight"] as? Double, Sh.NewMenu.rowHeight)
        XCTAssertEqual(newMenu["radius"] as? Double, Sh.NewMenu.radius)
        XCTAssertEqual(newMenu["gap"] as? Double, Sh.NewMenu.gap)
        XCTAssertEqual(Set(newMenu.keys), ["items", "icons", "openIcon", "width", "rowHeight", "radius", "gap"])
        let pages = try XCTUnwrap(shell["pages"] as? [String: [String: Any]])
        XCTAssertEqual(Set(pages.keys), Set(Sh.Page.allCases.map(\.rawValue)))
        for (id, want) in pages {
            let got = Sh.phonePage(id)
            XCTAssertEqual(want["tab"] as? String, got.tab?.rawValue, id)
            XCTAssertEqual(want["bar"] as? Bool, got.bar, id)
        }
        XCTAssertNil(Sh.phonePage("issue").tab)
        XCTAssertFalse(Sh.phonePage("issue").bar)
        XCTAssertEqual(Sh.tabs.map(\.testId), ["tab-chats", "tab-teams", "tab-assistant", "tab-new", "tab-more"])
        // #EXP-2171 `moreMenu`: items, icons, badges, copy.
        let more = try XCTUnwrap(shell["moreMenu"] as? [String: Any])
        XCTAssertEqual(more["items"] as? [String], Sh.MoreMenu.all.map(\.rawValue))
        XCTAssertEqual(more["icons"] as? [String: String], Dictionary(
            uniqueKeysWithValues: Sh.MoreMenu.all.map { ($0.rawValue, $0.icon) }
        ))
        XCTAssertEqual(more["copy"] as? [String: String], Dictionary(
            uniqueKeysWithValues: Sh.MoreMenu.all.map { ($0.rawValue, $0.label) }
        ))
        let badges = try XCTUnwrap(more["badges"] as? [String: Any])
        for item in Sh.MoreMenu.all { XCTAssertEqual(badges[item.rawValue] as? String, item.badge, item.rawValue) }
        XCTAssertEqual(Set(more.keys), ["items", "icons", "badges", "copy"])
        XCTAssertEqual(Sh.MoreMenu.items(available: [.settings, .devices]), [.devices, .settings])
        let header = try XCTUnwrap(shell["header"] as? [String: Any])
        XCTAssertEqual(header["pages"] as? [String], Sh.Header.pages.map(\.rawValue))
        XCTAssertEqual(header["buttons"] as? [String], Sh.Header.buttons)
        XCTAssertEqual(header["circle"] as? Double, Sh.Header.circle)
        XCTAssertEqual(Set(header.keys), ["pages", "buttons", "circle"])
        let chatHeader = try XCTUnwrap(shell["chatHeader"] as? [String: Double])
        XCTAssertEqual(chatHeader, [
            "row": Sh.ChatHeader.row, "paddingX": Sh.ChatHeader.paddingX, "gap": Sh.ChatHeader.gap,
            "button": Sh.ChatHeader.button, "glyph": Sh.ChatHeader.glyph, "disc": Sh.ChatHeader.disc,
            "discGlyph": Sh.ChatHeader.discGlyph, "discGap": Sh.ChatHeader.discGap,
            "title": Sh.ChatHeader.title, "subtitle": Sh.ChatHeader.subtitle,
        ])
        XCTAssertEqual(Set(shell.keys), [
            "tabs", "tabIcons", "dock", "newMenu", "pages", "bar", "header", "boardChips", "chatHeader", "leadDisc",
            "selectBadge", "selectBadgeRing", "selectBadgeGlyph", "selectBadgeRadius", "archivedGlyph",
            "dimOpacity", "chatLead", "markGlyph", "markGap", "moreMenu",
        ])
        XCTAssertEqual(shell["chatLead"] as? String, Chats.Shell.chatLead)
        XCTAssertEqual(shell["leadDisc"] as? Double, Chats.Shell.leadDisc)
        XCTAssertEqual(shell["selectBadge"] as? Double, Chats.Shell.selectBadge)
        XCTAssertEqual(shell["selectBadgeRing"] as? Double, Chats.Shell.selectBadgeRing)
        XCTAssertEqual(shell["selectBadgeGlyph"] as? Double, Chats.Shell.selectBadgeGlyph)
        XCTAssertEqual(shell["selectBadgeRadius"] as? Double, Chats.Shell.selectBadgeRadius)
        XCTAssertEqual(shell["archivedGlyph"] as? Double, Chats.Shell.archivedGlyph)
        XCTAssertEqual(shell["dimOpacity"] as? Double, Chats.Shell.dimOpacity)
        XCTAssertEqual(shell["markGlyph"] as? Double, Chats.Shell.markGlyph)
        XCTAssertEqual(shell["markGap"] as? Double, Chats.Shell.markGap)

        let surface = try XCTUnwrap(fixture["surfaceCard"] as? [String: Any])
        typealias S = Chats.SurfaceEnter
        XCTAssertEqual(surface["replyEvent"] as? String, S.replyEvent)
        XCTAssertEqual(surface["surfaceMaxBytes"] as? Int, S.surfaceMaxBytes)
        XCTAssertEqual(surface["surfaceMaxComponents"] as? Int, S.surfaceMaxComponents)
        let enter = try XCTUnwrap(surface["enter"] as? [String: [String: Any]])
        let frame = try XCTUnwrap(enter["frame"])
        XCTAssertEqual(frame["fromOpacity"] as? Double, S.Frame.fromOpacity)
        XCTAssertEqual(frame["fromTranslateY"] as? Double, S.Frame.fromTranslateY)
        XCTAssertEqual(frame["fromScale"] as? Double, S.Frame.fromScale)
        XCTAssertEqual(frame["duration"] as? String, S.Frame.duration)
        XCTAssertEqual(frame["ease"] as? String, S.Frame.ease)
        let children = try XCTUnwrap(enter["children"])
        XCTAssertEqual(children["fromOpacity"] as? Double, S.Children.fromOpacity)
        XCTAssertEqual(children["fromTranslateY"] as? Double, S.Children.fromTranslateY)
        XCTAssertEqual(children["duration"] as? String, S.Children.duration)
        XCTAssertEqual(children["ease"] as? String, S.Children.ease)
        XCTAssertEqual(children["staggerMs"] as? Double, S.Children.staggerMs)
        XCTAssertEqual(children["maxStaggered"] as? Int, S.Children.maxStaggered)
        XCTAssertEqual(children["startAfterMs"] as? Double, S.Children.startAfterMs)
        let glow = try XCTUnwrap(enter["glow"])
        XCTAssertEqual(glow["fromOpacity"] as? Double, S.Glow.fromOpacity)
        XCTAssertEqual(glow["duration"] as? String, S.Glow.duration)
        XCTAssertEqual(glow["ease"] as? String, S.Glow.ease)
        XCTAssertEqual(S.childDelayMs(0), 90)
        XCTAssertEqual(S.childDelayMs(2), 180)
        XCTAssertEqual(S.childDelayMs(20), 90 + 45 * 7)
    }

    // MARK: - sealed-content.json `placeholder` (EXP-1459)

    func testLockedPreviewCases() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/sealed-content.json")
        let sealed = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let placeholder = try XCTUnwrap(sealed["placeholder"] as? [String: Any])
        XCTAssertEqual(placeholder["icon"] as? String, SealedPlaceholder.icon)
        let copy = try XCTUnwrap(placeholder["copy"] as? [String: String])
        XCTAssertEqual(copy, ["noKey": SealedPlaceholder.copy(.noKey), "unreadable": SealedPlaceholder.copy(.unreadable)])
        let reasons = try XCTUnwrap(placeholder["reasons"] as? [String: String])
        for (status, reason) in reasons {
            XCTAssertEqual(SealedPlaceholder.reason(try XCTUnwrap(SealStatus(rawValue: status)))?.rawValue, reason, status)
        }
        XCTAssertNil(SealedPlaceholder.reason(.plain))
        XCTAssertNil(SealedPlaceholder.reason(.opened))

        for testCase in try XCTUnwrap(placeholder["previewCases"] as? [[String: Any]]) {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let messages = try XCTUnwrap(testCase["messages"] as? [[String: Any]]).map { m -> TreeMessage in
                let reason = (m["locked"] as? String).flatMap(LockedReason.init(rawValue:))
                return TreeMessage(
                    id: m["id"] as? String ?? "", sessionId: "r", authorKind: m["authorKind"] as? String ?? "",
                    authorId: nil, body: m["body"] as? String ?? "",
                    card: (m["card"] as? [String: Any]).map(TreeMessageCard.init(object:)),
                    answeredAt: nil, consumedAt: nil, createdAt: m["createdAt"] as? String ?? "",
                    sealStatus: reason.map { $0 == .noKey ? .noKey : .refused } ?? .plain
                )
            }
            let got = Chats.chatPreview(
                rootId: "r", messages: messages,
                needsYou: testCase["needsYou"] as? Bool ?? false, busy: testCase["busy"] as? Bool ?? false
            )
            let expected = try XCTUnwrap(testCase["expected"] as? [String: String])
            XCTAssertEqual(got.kind.rawValue, expected["kind"], name)
            XCTAssertEqual(got.text, expected["text"], name)
        }
    }

}

/// A bottom-anchored feed's scroll model for the regression test: content
/// height, viewport, offset; every arrival asks `Transcript.follow` with the
/// distance as it stood before the rows laid out, as the session view does.
private struct TranscriptFollowFeed {
    var contentHeight: Double
    let viewport: Double
    var offset: Double
    var decision = Chats.Transcript.follow(distance: 0, event: .scrollDown)

    var distance: Double { max(0, contentHeight - viewport - offset) }

    mutating func arrive(rows: Int, height: Double) {
        decision = Chats.Transcript.follow(distance: distance, event: .rows, unseen: decision.unseen, added: rows)
        contentHeight += height
        if decision.follow { offset = contentHeight - viewport }
    }

    mutating func send(height: Double) {
        decision = Chats.Transcript.follow(distance: distance, event: .send, unseen: decision.unseen)
        contentHeight += height
        if decision.follow { offset = contentHeight - viewport }
    }
}
