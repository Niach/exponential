import Foundation
import XCTest
@testable import ExpCore

// EXP-1291: the session tree's view models, locked ×4 (TS
// `session-tree.test.ts`, desktop `domain::session_tree`, Android
// `SessionTreeTest`) against the contract fixtures session-card.json,
// session-chat.json and chat-list.json. Every case compares the WHOLE
// expected object: the Swift result is rendered back into the reference's
// JSON shape and compared as a JSON value.
final class SessionTreeTests: XCTestCase {
    // MARK: - Fixture plumbing

    /// The committed contract fixture, read through `#filePath` because the
    /// unit-test bundle carries no repo resources.
    private func fixture(_ name: String) throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()          // ExpCore/Tests/
            .deletingLastPathComponent()          // ExpCore/
            .deletingLastPathComponent()          // apps/ios/
            .deletingLastPathComponent()          // apps/
            .deletingLastPathComponent()          // the repo root
            .appendingPathComponent("packages/domain-contract/fixtures/\(name)")
        let json = try JSONSerialization.jsonObject(with: try Data(contentsOf: url))
        return try XCTUnwrap(json as? [String: Any])
    }

    private func cases(_ object: [String: Any], _ key: String = "cases") throws -> [[String: Any]] {
        let list = try XCTUnwrap(object[key] as? [[String: Any]])
        XCTAssertFalse(list.isEmpty)
        return list
    }

    private func string(_ value: Any?) -> String? { value as? String }

    private func date(_ value: Any?) throws -> Date {
        try XCTUnwrap(WireTimestamps.parse(try XCTUnwrap(value as? String)))
    }

    private func session(_ object: Any?) throws -> TreeSession {
        let row = try XCTUnwrap(object as? [String: Any])
        let blocked = (row["blocked"] as? [String: Any]).map {
            TreeSessionBlocked(
                kind: $0["kind"] as? String, window: $0["window"] as? String, resetsAt: $0["resetsAt"] as? String,
                resume: $0["resume"] as? Bool, resumeSince: $0["resumeSince"] as? String
            )
        }
        let guide = (row["guide"] as? [[String: Any]]).map { entries in
            entries.map { TreeGuideEntry(text: $0["text"] as? String, label: $0["label"] as? String) }
        }
        return TreeSession(
            id: try XCTUnwrap(string(row["id"])),
            teamId: try XCTUnwrap(string(row["teamId"])),
            parentId: string(row["parentId"]),
            rootId: try XCTUnwrap(string(row["rootId"])),
            userId: try XCTUnwrap(string(row["userId"])),
            status: try XCTUnwrap(string(row["status"])),
            busy: try XCTUnwrap(row["busy"] as? Bool),
            needsInput: try XCTUnwrap(row["needsInput"] as? Bool),
            blocked: blocked,
            shared: try XCTUnwrap(row["shared"] as? Bool),
            title: string(row["title"]),
            guide: guide,
            startedAt: string(row["startedAt"]),
            endedAt: string(row["endedAt"]),
            createdAt: try XCTUnwrap(string(row["createdAt"])),
            updatedAt: try XCTUnwrap(string(row["updatedAt"])),
            deviceId: string(row["deviceId"]),
            agentId: string(row["agentId"]),
            background: (row["background"] as? Bool) ?? false,
            startedByAgentId: string(row["startedByAgentId"]),
            // #EXP-1943: a call session's call.
            voiceCall: (row["voiceCall"] as? [String: Any]).flatMap(TreeVoiceCall.parse(object:))
        )
    }

    private func reads(_ value: Any?) throws -> [TreeSessionRead] {
        try ((value as? [[String: Any]]) ?? []).map {
            TreeSessionRead(
                sessionId: try XCTUnwrap(string($0["sessionId"])),
                readAt: try XCTUnwrap(string($0["readAt"]))
            )
        }
    }

    private func listRow(_ row: [String: Any]) throws -> ChatsListRow {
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
            deviceId: string(row["deviceId"]),
            wall: try wall(row["wall"])
        )
    }

    private func sessionIssues(_ value: Any?) throws -> [TreeSessionIssue] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            TreeSessionIssue(
                sessionId: try XCTUnwrap(string($0["sessionId"])),
                issueId: try XCTUnwrap(string($0["issueId"])),
                sortOrder: try XCTUnwrap($0["sortOrder"] as? Double)
            )
        }
    }

    private func issues(_ value: Any?) throws -> [TreeIssue] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            TreeIssue(
                id: try XCTUnwrap(string($0["id"])),
                identifier: try XCTUnwrap(string($0["identifier"])),
                title: try XCTUnwrap(string($0["title"])),
                parentId: string($0["parentId"])
            )
        }
    }

    private func messages(_ value: Any?) throws -> [TreeMessage] {
        try XCTUnwrap(value as? [[String: Any]]).map {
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
                authorSessionId: string($0["authorSessionId"]),
                // EXP-1459: a fixture's `locked` reason = content this install can't open.
                sealStatus: string($0["locked"]).map { $0 == LockedReason.noKey.rawValue ? .noKey : .refused } ?? .plain,
                attachmentIds: ($0["attachmentIds"] as? [String]) ?? []
            )
        }
    }

    private func pullRequests(_ value: Any?) throws -> [TreePullRequest] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            TreePullRequest(
                id: try XCTUnwrap(string($0["id"])),
                number: try XCTUnwrap($0["number"] as? Int),
                state: string($0["state"])
            )
        }
    }

    // MARK: - Back into the reference's JSON shape

    private func json(_ value: String?) -> Any { value ?? NSNull() }
    private func json(_ value: Double?) -> Any { value ?? NSNull() }

    private func json(_ card: SessionCard) -> [String: Any] {
        var object: [String: Any] = [
            "sessionId": card.sessionId,
            "icon": card.icon,
            "name": card.name,
            "kindWord": card.kindWord,
            "state": card.state.rawValue,
            "tone": card.tone,
            "elapsed": json(card.elapsed),
            "running": card.running,
            "testId": card.testId,
        ]
        // #EXP-1943: only call cards carry the key.
        if card.isCall { object["caption"] = json(card.caption) }
        return object
    }

    /// EXP-1374: nil = the reference's `null`.
    private func json(_ banner: SessionBanner?) -> Any {
        guard let banner else { return NSNull() }
        return [
            "id": banner.id,
            "icon": banner.icon,
            "label": banner.label,
            "text": banner.text,
            "tone": banner.tone,
            "action": json(banner.action),
        ] as [String: Any]
    }

    private func json(_ tab: ChatTab) -> [String: Any] {
        switch tab {
        case .conversation: ["kind": "conversation"]
        case let .issue(issueId, identifier, nested):
            [
                "kind": "issue", "issueId": issueId, "identifier": identifier,
                "nested": nested.map { ["issueId": $0.issueId, "identifier": $0.identifier, "depth": $0.depth] as [String: Any] },
            ]
        case .add: ["kind": "add"]
        case let .session(sessionId, name, markState, nested):
            [
                "kind": "session", "sessionId": sessionId, "name": name, "markState": markState.rawValue,
                "nested": nested.map {
                    ["sessionId": $0.sessionId, "name": $0.name, "markState": $0.markState.rawValue, "depth": $0.depth] as [String: Any]
                },
            ]
        }
    }

    private func json(_ option: TreeQuestionOption) -> [String: Any] {
        ["label": option.label, "description": json(option.description), "attachmentId": json(option.attachmentId)]
    }

    private func json(_ surface: CardSurface?) -> Any {
        guard let surface else { return NSNull() }
        var out: [String: Any] = ["root": surface.root.any, "data": surface.data?.any ?? NSNull()]
        if let version = surface.version { out["version"] = version }
        return out
    }

    private func questionJSON(_ row: ChatQuestionRow) -> [String: Any] {
        var object: [String: Any] = [
            "type": "question", "id": row.id, "sessionId": row.sessionId, "question": row.question,
            "options": row.options.map(json), "custom": row.custom, "multi": row.multi,
            "surface": json(row.surface), "answer": json(row.answer),
            "answers": row.answers.map { $0 as Any } ?? NSNull(), "surfaceData": row.surfaceData?.any ?? NSNull(),
            "answered": row.answered,
        ]
        if row.dismissed == true { object["dismissed"] = true }
        return object
    }

    private func json(_ row: SessionChatRow) -> [String: Any] {
        switch row {
        case let .message(id, author, authorId, body, queued, authorSessionId, xref):
            ["type": "message", "id": id, "author": author, "authorId": json(authorId), "body": body, "queued": queued, "authorSessionId": json(authorSessionId), "xref": json(xref)]
        case let .session(id, card):
            ["type": "session", "id": id, "card": json(card)]
        case let .report(id, sessionId, text, summary, xref):
            ["type": "report", "id": id, "sessionId": sessionId, "text": text, "summary": summary, "xref": json(xref)]
        case let .suggestions(id, sessionId, header, startAll, items):
            [
                "type": "suggestions", "id": id, "sessionId": sessionId, "header": header, "startAll": startAll,
                "items": items.map { item -> [String: Any] in
                    [
                        "id": item.id, "title": item.title, "text": item.text, "state": item.state.rawValue,
                        "card": item.card.map(json) ?? NSNull(), "issueId": json(item.issueId),
                        "identifier": json(item.identifier),
                    ]
                },
            ]
        case let .question(row):
            questionJSON(row)
        case let .plan(row):
            [
                "type": "plan", "id": row.id, "sessionId": row.sessionId, "plan": row.plan,
                "questions": row.questions.map { question -> [String: Any] in
                    [
                        "id": question.id, "prompt": question.prompt, "multi": question.multi,
                        "custom": question.custom, "options": question.options.map(json),
                    ]
                },
                "surface": json(row.surface), "decision": json(row.decision), "fresh": row.fresh,
                "answers": row.answers.map { $0 as Any } ?? NSNull(), "feedback": json(row.feedback),
                "surfaceData": row.surfaceData?.any ?? NSNull(),
                // #EXP-2296: pages + title always set.
                "pages": row.pages.map { page -> [String: Any] in
                    [
                        "title": json(page.title), "text": json(page.text),
                        "pictures": page.pictures.map { ["label": $0.label, "attachmentId": json($0.attachmentId)] as [String: Any] },
                        "surface": json(page.surface), "questionId": json(page.questionId),
                    ]
                },
                "title": json(row.title),
            ]
        case let .subagent(id, title, status):
            ["type": "subagent", "id": id, "title": title, "status": status]
        case let .picture(id, attachmentId, width, height, caption):
            ["type": "picture", "id": id, "attachmentId": attachmentId, "width": json(width), "height": json(height), "caption": json(caption)]
        case let .event(id, event, text, sessionId):
            ["type": "event", "id": id, "event": event, "text": text, "sessionId": json(sessionId)]
        case let .divider(id, kind, at):
            ["type": "divider", "id": id, "kind": kind.rawValue, "at": at]
        case let .locked(id, reason, author):
            ["type": "locked", "id": id, "reason": reason.rawValue, "author": author]
        case let .surface(id, sessionId, title, surface):
            ["type": "surface", "id": id, "sessionId": sessionId, "title": json(title), "surface": json(surface)]
        }
    }

    private func json(_ xref: SessionXref?) -> Any {
        guard let xref else { return NSNull() }
        return ["kind": xref.kind.rawValue, "sessionId": xref.sessionId, "name": xref.name, "agentId": json(xref.agentId)] as [String: Any]
    }

    private func json(_ view: SessionChatView) -> [String: Any] {
        [
            "rootId": view.rootId,
            "title": view.title,
            "private": view.isPrivate,
            "focusId": json(view.focusId),
            "tabs": view.tabs.map(json),
            "rows": view.rows.map(json),
            "composer": ["sessionId": view.composer.sessionId, "placeholder": view.composer.placeholder],
            "live": view.live,
            "liveSessionId": json(view.liveSessionId),
            "busy": view.busy,
            "needsYou": view.needsYou,
            "mainSessionId": json(view.mainSessionId),
            "origin": json(view.origin),
        ]
    }

    private func json(_ group: ChatsListGroup) -> [String: Any] {
        [
            "key": group.key.rawValue,
            "title": group.title,
            "rows": group.rows.map { row -> [String: Any] in
                var object: [String: Any] = [
                    "sessionId": row.sessionId,
                    "teamId": row.teamId,
                    "depth": row.depth,
                    "parentId": json(row.parentId),
                    "rootId": row.rootId,
                    "title": row.title,
                    "busy": row.busy,
                    "needsYou": row.needsYou,
                    "unread": row.unread,
                    "activityAt": row.activityAt,
                    "deviceId": json(row.deviceId),
                ]
                // #FEED-263: set only when one holds.
                if let wall = row.wall {
                    object["wall"] = ["sessionId": wall.sessionId, "kind": wall.kind, "deviceId": json(wall.deviceId)]
                }
                return object
            },
        ]
    }

    private func json(_ agent: AgentRow) -> [String: Any] {
        var row: [String: Any] = [
            "agentId": agent.agentId,
            "teamId": agent.teamId,
            "name": agent.name,
            "icon": agent.icon,
            "color": agent.color,
            "busy": agent.busy,
            "needsYou": agent.needsYou,
            "assistant": agent.assistant,
        ]
        // #EXP-1990: only when the agent has a group chat.
        if let groupChatId = agent.groupChatId { row["groupChatId"] = groupChatId }
        return row
    }

    private func assertJSON(_ actual: Any, _ expected: Any?, _ name: String, file: StaticString = #filePath, line: UInt = #line) {
        let lhs = actual as AnyObject
        let rhs = (expected ?? NSNull()) as AnyObject
        XCTAssertTrue(lhs.isEqual(rhs), "\(name)\n actual: \(actual)\n expected: \(String(describing: expected))", file: file, line: line)
    }

    // MARK: - session-card.json

    func testSessionCardCopyMatchesTheFixture() throws {
        let fixture = try fixture("session-card.json")
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertNil(copy["session"])
        let states = try XCTUnwrap(copy["states"] as? [String: String])
        let icons = try XCTUnwrap(fixture["icons"] as? [String: String])
        let tones = try XCTUnwrap(fixture["tones"] as? [String: String])
        XCTAssertEqual(Set(states.keys), Set(SessionState.allCases.map(\.rawValue)))
        for state in SessionState.allCases {
            XCTAssertEqual(states[state.rawValue], state.word, state.rawValue)
            XCTAssertEqual(icons[state.rawValue], state.icon, state.rawValue)
            XCTAssertEqual(tones[state.rawValue], state.tone, state.rawValue)
        }
        XCTAssertEqual((fixture["testIds"] as? [String: String])?["card"], SessionTree.CardCopy.testId)
        XCTAssertEqual(copy["blockedKinds"] as? [String: String], SessionTree.CardCopy.blockedKinds)
        // S-3: the Dock banner's words, icons and labels per id.
        XCTAssertEqual(fixture["banner"] as? [String: String], SessionTree.CardCopy.banner)
        XCTAssertEqual(fixture["bannerIcons"] as? [String: String], SessionTree.CardCopy.bannerIcons)
        XCTAssertEqual(fixture["bannerLabels"] as? [String: String], SessionTree.CardCopy.bannerLabels)
        // #EXP-1703: the offline card's button and unknown-device name.
        XCTAssertEqual(fixture["bannerActions"] as? [String: String], SessionTree.CardCopy.bannerActions)
        XCTAssertEqual(fixture["bannerDevice"] as? String, SessionTree.CardCopy.bannerDevice)
        // #NEW-49: the waiting word, its `+N` tail and the label cap.
        XCTAssertEqual(copy["waiting"] as? String, SessionTree.CardCopy.waiting)
        XCTAssertEqual(copy["waitingMore"] as? String, SessionTree.CardCopy.waitingMore)
        XCTAssertEqual(fixture["waitingMax"] as? Int, SessionTree.CardCopy.waitingMax)
    }

    func testSessionCardReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json")) {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let card = SessionTree.sessionCard(
                try session(input["session"]),
                title: try XCTUnwrap(input["title"] as? String),
                now: try date(input["now"]),
                // #NEW-49: the card's 4th input (absent = nothing to wait on).
                waiting: string(input["waiting"])
            )
            assertJSON(json(card), testCase["expected"], name)
        }
    }

    // MARK: - #EXP-1943: session-card.json `call`

    func testCallCopyMatchesTheFixture() throws {
        let call = try XCTUnwrap(try fixture("session-card.json")["call"] as? [String: Any])
        let copy = SessionTree.CallCopy.self
        let expected: [String: String] = [
            "icon": copy.icon, "tone": copy.tone, "running": copy.running, "ended": copy.ended,
            "seconds": copy.seconds, "minutes": copy.minutes, "hours": copy.hours,
            "viewTitle": copy.viewTitle, "viewRunning": copy.viewRunning, "subtitle": copy.subtitle,
            "when": copy.when, "whenRunning": copy.whenRunning, "today": copy.today, "summary": copy.summary,
        ]
        for (key, value) in expected { XCTAssertEqual(call[key] as? String, value, key) }
        var prompts: [String: String] = [:]
        for (key, template) in copy.prompts { prompts[key] = template }
        XCTAssertEqual(call["prompts"] as? [String: String], prompts)
        XCTAssertEqual(Set(call.keys), Set(expected.keys).union(["prompts"]))
    }

    func testCallCardReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json"), "callCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let card = SessionTree.callCard(
                try session(input["session"]), summary: string(input["summary"]), now: try date(input["now"])
            )
            assertJSON(json(card), testCase["expected"], name)
        }
    }

    func testCallViewReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json"), "callViewCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let view = SessionTree.callView(
                session: try session(input["session"]),
                messages: try messages(input["messages"]),
                agentName: try XCTUnwrap(string(input["agentName"])),
                now: try date(input["now"]),
                utcOffsetMinutes: try XCTUnwrap(input["utcOffsetMinutes"] as? Int)
            )
            let object: [String: Any] = [
                "sessionId": view.sessionId,
                "title": view.title,
                "subtitle": view.subtitle,
                "running": view.running,
                "summary": json(view.summary),
                "summaryLabel": view.summaryLabel,
                "rows": view.rows.map(json),
            ]
            assertJSON(object, testCase["expected"], name)
        }
    }

    func testFeedCallSessionReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json"), "feedCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let found = SessionTree.feedCallSession(
                try XCTUnwrap(string(testCase["text"])),
                callIds: Set(try XCTUnwrap(testCase["calls"] as? [String]))
            )
            assertJSON(json(found), testCase["expected"], name)
        }
    }

    /// The call prompts = the etalk callSession lines (drift), matched by
    /// the text around their ONE placeholder.
    func testCallPromptsMatchTheEtalkLines() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/etalk/fixtures/voice-call.json")
        let etalk = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let lines = try XCTUnwrap(etalk["callSession"] as? [String: Any])
        var prompts: [String: String] = [:]
        for (key, template) in SessionTree.CallCopy.prompts { prompts[key] = template }
        XCTAssertEqual(prompts["request"], lines["request"] as? String)
        XCTAssertEqual(prompts["resume"], lines["resumeText"] as? String)
        XCTAssertEqual(prompts["ended"], lines["endedText"] as? String)
        let ended = try XCTUnwrap(lines["endedText"] as? String)
        XCTAssertEqual(SessionTree.callPrompt(ended.replacingOccurrences(of: "{minutes}", with: "04:12")), "ended")
        XCTAssertEqual(SessionTree.callPrompt(ended), "ended")
        XCTAssertNil(SessionTree.callPrompt("The call ended after."))
        XCTAssertNil(SessionTree.callPrompt("Hey, where are we?"))
    }

    func testVoiceCallParsesTolerantly() {
        XCTAssertNil(TreeVoiceCall.parse(nil))
        XCTAssertNil(TreeVoiceCall.parse("null"))
        XCTAssertNil(TreeVoiceCall.parse("[]"))
        XCTAssertNil(TreeVoiceCall.parse("{}"))
        XCTAssertEqual(
            TreeVoiceCall.parse(#"{"startedAt":"a","segmentStartedAt":"b","endedAt":null,"durationMs":252000}"#),
            TreeVoiceCall(startedAt: "a", segmentStartedAt: "b", endedAt: nil, durationMs: 252000)
        )
    }

    /// #NEW-49: `waitingCases` — `sessionWaiting(watching, children)`, the
    /// label list or none.
    func testSessionWaitingReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json"), "waitingCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let watching = try ((input["watching"] as? [[String: Any]]) ?? []).map { raw in
                SessionWatching(
                    id: try XCTUnwrap(string(raw["id"]), name),
                    kind: try XCTUnwrap(string(raw["kind"]), name),
                    subjectId: string(raw["subjectId"]),
                    label: try XCTUnwrap(string(raw["label"]), name),
                    at: string(raw["at"])
                )
            }
            let children = try ((input["children"] as? [[String: Any]]) ?? []).map { raw in
                (id: try XCTUnwrap(string(raw["id"]), name), name: try XCTUnwrap(string(raw["name"]), name))
            }
            XCTAssertEqual(
                SessionTree.sessionWaiting(watching: watching, children: children), string(testCase["expected"]), name
            )
        }
    }

    /// #NEW-49: the synced `sessions.watching` jsonb parses tolerantly:
    /// null / garbage / a non-array = nothing, an entry without id or label
    /// drops, an unknown kind stays.
    func testSessionWatchingParsesTolerantly() {
        XCTAssertEqual(SessionWatching.parseList(nil), [])
        XCTAssertEqual(SessionWatching.parseList("null"), [])
        XCTAssertEqual(SessionWatching.parseList("not json"), [])
        XCTAssertEqual(SessionWatching.parseList(#"{"id":"w1"}"#), [])
        XCTAssertEqual(
            SessionWatching.parseList(#"""
                [{"id":"w1","kind":"pr_checks","subjectId":"p1","label":"CI #1130"},
                 {"id":"w2","kind":"future_kind","subjectId":null,"label":"Later"},
                 {"id":"w3","kind":"at","label":"14:30 UTC","at":"2026-11-16T14:30:00.000Z"},
                 {"id":"w4","kind":"issue_status","subjectId":"i1","label":"EXP-1","status":"done","createdAt":"2026-12-04T14:00:00.000Z"},
                 {"kind":"session","label":"no id"}, 7]
                """#),
            [
                SessionWatching(id: "w1", kind: "pr_checks", subjectId: "p1", label: "CI #1130"),
                SessionWatching(id: "w2", kind: "future_kind", subjectId: nil, label: "Later"),
                SessionWatching(id: "w3", kind: "at", label: "14:30 UTC", at: "2026-11-16T14:30:00.000Z"),
                // #EXP-2443: `status` and `createdAt` (waits.json) decode too.
                SessionWatching(
                    id: "w4", kind: "issue_status", subjectId: "i1", label: "EXP-1",
                    status: "done", createdAt: "2026-12-04T14:00:00.000Z"
                ),
            ]
        )
    }

    /// NEW-1: a session that needs you names its flag's kind
    /// (`copy.blockedKinds`); an unknown or absent kind keeps
    /// `states.needs_you` (TS `sessionKindWord`). S-3: an interruption is
    /// invisible (idle).
    func testABlockedCardNamesItsKind() throws {
        let fixture = try fixture("session-card.json")
        let base = try XCTUnwrap(try cases(fixture).first {
            (($0["expected"] as? [String: Any])?["kindWord"] as? String) == "Usage limit"
        })
        let input = try XCTUnwrap(base["input"] as? [String: Any])
        var row = try XCTUnwrap(input["session"] as? [String: Any])
        let title = try XCTUnwrap(input["title"] as? String)
        let now = try date(input["now"])
        func word(_ blocked: [String: Any]) throws -> String {
            row["blocked"] = blocked
            return SessionTree.sessionCard(try session(row), title: title, now: now).kindWord
        }
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        let kinds = try XCTUnwrap(copy["blockedKinds"] as? [String: String])
        for (kind, text) in kinds {
            XCTAssertEqual(try word(["kind": kind]), text, kind)
        }
        XCTAssertEqual(try word(["kind": "unclaimed"]), "Not picked up")
        XCTAssertEqual(try word(["kind": "stuck"]), "Stuck")
        XCTAssertEqual(try word(["kind": "start_failed"]), "Couldn't start")
        XCTAssertEqual(try word(["kind": "future_kind"]), SessionState.needsYou.word)
        // #EXP-1703: a device back (resumeSince) no longer names the kind.
        XCTAssertEqual(try word(["kind": "device_offline"]), "Device offline")
        XCTAssertEqual(
            try word(["kind": "device_offline", "resumeSince": "2026-10-13T10:07:00.000Z"]), SessionState.needsYou.word
        )
        XCTAssertEqual(try word(["window": "weekly"]), SessionState.needsYou.word)
        row["needsInput"] = false
        XCTAssertEqual(try word(["kind": "device_offline"]), SessionState.idle.word)
        // The jsonb parse carries the kind (EXP-1374: and `resume`).
        XCTAssertEqual(TreeSessionBlocked.parse(#"{"kind":"stuck"}"#)?.kind, "stuck")
        XCTAssertEqual(TreeSessionBlocked.parse(#"{"kind":"restarted","resume":true}"#)?.resume, true)
        XCTAssertNil(TreeSessionBlocked.parse(#"{"kind":"restarted"}"#)?.resume)
        XCTAssertEqual(
            TreeSessionBlocked.parse(#"{"kind":"device_offline","resumeSince":"2026-10-13T10:07:00.000Z"}"#)?.resumeSince,
            "2026-10-13T10:07:00.000Z"
        )
    }

    /// EXP-1374: the Dock card of a background or queued session
    /// (`bannerCases`: the state inputs alone; the rest of the row is filler
    /// the rule never reads), compared as the whole object.
    func testSessionBannerReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-card.json"), "bannerCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            var row = try XCTUnwrap(testCase["session"] as? [String: Any])
            for (key, value) in [
                "id": "s1", "teamId": "t1", "rootId": "s1", "userId": "u1",
                "createdAt": "2026-10-13T10:00:00.000Z", "updatedAt": "2026-10-13T10:00:00.000Z",
            ] where row[key] == nil {
                row[key] = value
            }
            if row["shared"] == nil { row["shared"] = true }
            let banner = SessionTree.sessionBanner(try session(row), deviceName: string(testCase["deviceName"]))
            assertJSON(json(banner), testCase["expected"], name)
        }
    }

    func testFormatsTheElapsedLadder() {
        XCTAssertEqual(SessionTree.formatElapsed(ms: 0), "0s")
        XCTAssertEqual(SessionTree.formatElapsed(ms: -5_000), "0s")
        XCTAssertEqual(SessionTree.formatElapsed(ms: 37_999), "37s")
        XCTAssertEqual(SessionTree.formatElapsed(ms: 124_000), "2m 04s")
        XCTAssertEqual(SessionTree.formatElapsed(ms: 3_780_000), "1h 03m")
    }

    // MARK: - session-chat.json

    func testChatCopyMatchesTheFixture() throws {
        let fixture = try fixture("session-chat.json")
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["untitled"] as? String, SessionTree.ChatCopy.untitled)
        XCTAssertEqual(copy["placeholder"] as? String, SessionTree.ChatCopy.placeholder)
        XCTAssertEqual(copy["conversation"] as? String, SessionTree.ChatCopy.conversation)
        XCTAssertEqual(copy["guide"] as? String, SessionTree.ChatCopy.guide)
        XCTAssertNil(fixture["titles"])
        XCTAssertEqual(copy["events"] as? [String: String], SessionTree.ChatCopy.events)
        XCTAssertNil(fixture["titleMax"])
        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds["tabs"], SessionTree.ChatCopy.tabsTestId)
        XCTAssertEqual(testIds["conversation"], SessionTree.ChatCopy.conversationTestId)
        XCTAssertEqual(testIds["composer"], SessionTree.ChatCopy.composerTestId)
        XCTAssertEqual(copy["stack"] as? String, SessionTree.ChatCopy.stack)
        XCTAssertEqual(testIds["guideStack"], SessionTree.ChatCopy.guideStackTestId)
        XCTAssertEqual(testIds["guideMerge"], SessionTree.ChatCopy.guideMergeTestId)
        XCTAssertEqual(testIds["guideMenu"], SessionTree.ChatCopy.guideMenuTestId)
        XCTAssertEqual(copy["report"] as? String, SessionTree.ChatCopy.report)
        XCTAssertEqual(copy["xref"] as? [String: String], SessionTree.ChatCopy.xref)
        XCTAssertEqual(testIds["xref"], SessionTree.ChatCopy.xrefTestId)
        typealias S = SessionTree.SuggestionsCopy
        XCTAssertEqual(copy["suggestions"] as? [String: String], [
            "one": S.one, "many": S.many, "started": S.started, "startAll": S.startAll,
            "start": S.start, "here": S.here, "options": S.options, "startOn": S.startOn,
            "startWith": S.startWith, "file": S.file, "dismiss": S.dismiss,
            "sentHere": S.sentHere, "filed": S.filed,
        ])
    }

    /// EXP-1306: `guidePullRequestCases` — the expected PR id, or none.
    func testGuidePullRequestReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-chat.json"), "guidePullRequestCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let rows = try XCTUnwrap(testCase["pullRequests"] as? [[String: Any]]).map { row in
                PullRequestEntity(
                    id: try XCTUnwrap(string(row["id"])), teamId: "team", repositoryId: "repo",
                    number: try XCTUnwrap(row["number"] as? Int), url: "", head: "", base: "",
                    state: try XCTUnwrap(string(row["state"])),
                    createdAt: try XCTUnwrap(string(row["createdAt"])), updatedAt: ""
                )
            }
            XCTAssertEqual(SessionTree.guidePullRequest(rows)?.id, string(testCase["expected"]), name)
        }
    }

    /// EXP-1211: `repliesCases` — the quick replies above the composer.
    func testComposerRepliesReplaysEveryCase() throws {
        let fixture = try fixture("session-chat.json")
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["replies"] as? [String: String], [
            "label": SessionTree.RepliesCopy.label, "dismiss": SessionTree.RepliesCopy.dismiss,
        ])
        XCTAssertEqual((fixture["testIds"] as? [String: String])?["replies"], SessionTree.RepliesCopy.testId)
        let all = try cases(fixture, "repliesCases")
        XCTAssertFalse(all.isEmpty)
        for testCase in all {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let actual = SessionTree.composerReplies(
                sessionId: try XCTUnwrap(string(input["sessionId"])),
                messages: try messages(input["messages"])
            )
            let expected = try (testCase["expected"] as? [String: Any]).map { value in
                ComposerReplies(
                    messageId: try XCTUnwrap(string(value["messageId"])),
                    items: try XCTUnwrap(value["items"] as? [[String: Any]]).map {
                        ComposerReply(id: try XCTUnwrap(string($0["id"])), text: try XCTUnwrap(string($0["text"])))
                    },
                    sessionId: string(input["sessionId"])
                )
            }
            XCTAssertEqual(actual, expected, name)
        }
    }

    /// EXP-1211: a replies card is never a Conversation row.
    func testRepliesCardIsNeverAChatRow() throws {
        let root = TreeSession(
            id: "r1", teamId: "team", parentId: nil, rootId: "r1", userId: "u1",
            status: "idle", busy: false, needsInput: false, blocked: nil, shared: true,
            title: "Chat", guide: nil, startedAt: nil, endedAt: nil,
            createdAt: "2026-10-17T10:00:00.000Z", updatedAt: "2026-10-17T10:00:00.000Z"
        )
        let card = TreeMessageCard(kind: "replies", items: [TreeSuggestionItem(id: "a", title: "", text: "Open the PR")])
        let message = TreeMessage(
            id: "m1", sessionId: "r1", authorKind: "agent", authorId: nil, body: "",
            card: card, answeredAt: nil, consumedAt: nil, createdAt: "2026-10-17T10:00:01.000Z", authorSessionId: nil
        )
        let view = SessionTree.buildSessionChat(
            root: root, sessions: [root], sessionIssues: [], issues: [], messages: [message], pullRequests: [], now: Date()
        )
        XCTAssertEqual(view.rows, [])
    }

    func testBuildSessionChatReplaysEveryCase() throws {
        for testCase in try cases(try fixture("session-chat.json")) {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let view = SessionTree.buildSessionChat(
                root: try session(input["root"]),
                sessions: try XCTUnwrap(input["sessions"] as? [Any]).map(session),
                sessionIssues: try sessionIssues(input["sessionIssues"]),
                issues: try issues(input["issues"]),
                messages: try messages(input["messages"]),
                pullRequests: try pullRequests(input["pullRequests"]),
                now: try date(input["now"]),
                focus: string((testCase["options"] as? [String: Any])?["focus"])
            )
            assertJSON(json(view), testCase["expected"], name)
        }
    }

    // MARK: - chat-list.json

    func testChatsListCopyMatchesTheFixture() throws {
        let fixture = try fixture("chat-list.json")
        let copy = try XCTUnwrap(fixture["copy"] as? [String: Any])
        XCTAssertEqual(copy["title"] as? String, SessionTree.ListCopy.title)
        XCTAssertEqual(copy["agents"] as? String, SessionTree.ListCopy.agents)
        XCTAssertEqual(copy["empty"] as? String, SessionTree.ListCopy.empty)
        XCTAssertEqual(copy["rail"] as? String, SessionTree.ListCopy.rail)
        let words = try XCTUnwrap(copy["words"] as? [String: String])
        XCTAssertEqual(Set(words.keys), Set(ChatRowWord.allCases.filter { $0.text != nil }.map(\.rawValue)))
        for word in ChatRowWord.allCases {
            XCTAssertEqual(words[word.rawValue], word.text, word.rawValue)
        }
        // #FEED-263: every wall of the fixture's `copy.walls` has words here.
        XCTAssertEqual(copy["walls"] as? [String: String], SessionTree.walls)
        XCTAssertEqual(copy["wallDevice"] as? String, SessionTree.wallDevice)
        let groups = try XCTUnwrap(copy["groups"] as? [String: String])
        XCTAssertEqual(Set(groups.keys), Set(ChatsListGroup.Key.allCases.map(\.rawValue)))
        for key in ChatsListGroup.Key.allCases {
            XCTAssertEqual(groups[key.rawValue], key.title, key.rawValue)
        }
        let defaults = try XCTUnwrap(fixture["agentDefaults"] as? [String: String])
        XCTAssertEqual(defaults["icon"], SessionTree.ListCopy.agentDefaultIcon)
        XCTAssertEqual(defaults["color"], SessionTree.ListCopy.agentDefaultColor)
        let testIds = try XCTUnwrap(fixture["testIds"] as? [String: String])
        XCTAssertEqual(testIds["list"], SessionTree.ListCopy.listTestId)
        XCTAssertEqual(testIds["row"], SessionTree.ListCopy.rowTestId)
        XCTAssertEqual(testIds["agentRow"], SessionTree.ListCopy.agentRowTestId)
    }

    func testPartitionChatsReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json")) {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let groups = SessionTree.partitionChats(
                sessions: try XCTUnwrap(input["sessions"] as? [Any]).map(session),
                sessionIssues: try sessionIssues(input["sessionIssues"]),
                issues: try issues(input["issues"]),
                messages: try messages(input["messages"]),
                teamId: string(input["teamId"]),
                reads: try reads(input["reads"]),
                now: string(input["now"])
            )
            assertJSON(groups.map(json), testCase["expected"], name)
        }
    }

    /// NEW-1: `recent` + (S-3) `recentChildMinutes` match the fixture.
    func testListRulesMatchTheFixture() throws {
        let fixture = try fixture("chat-list.json")
        let recent = try XCTUnwrap(fixture["recent"] as? [String: Any])
        XCTAssertEqual(recent["hours"] as? Double, SessionTree.ListRules.recentHours)
        XCTAssertEqual(recent["max"] as? Int, SessionTree.ListRules.recentMax)
        XCTAssertNil(fixture["treeState"])
        XCTAssertEqual(fixture["recentChildMinutes"] as? Double, SessionTree.ListRules.recentChildMinutes)
        // #EXP-1461: root-only rows, the `earlier` fold row and its copy are gone.
        XCTAssertNil((fixture["copy"] as? [String: Any])?["earlier"])
    }

    /// NEW-1: `recentCases` — expected = the Recent group's ROOT ids in order.
    func testRecentWindowReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "recentCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let groups = SessionTree.partitionChats(
                sessions: try XCTUnwrap(input["sessions"] as? [Any]).map(session),
                sessionIssues: try sessionIssues(input["sessionIssues"]),
                issues: try issues(input["issues"]),
                messages: try messages(input["messages"]),
                teamId: string(input["teamId"]),
                reads: try reads(input["reads"]),
                now: string(input["now"])
            )
            let recent = groups.first { $0.key == .recent }?.rows.filter { $0.depth == 0 }.map(\.sessionId) ?? []
            XCTAssertEqual(recent, try XCTUnwrap(testCase["expected"] as? [String]), name)
        }
    }

    /// NEW-1: `treeStateCases`.
    func testTreeStateReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "treeStateCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let state = SessionTree.treeState(
                try XCTUnwrap(input["tree"] as? [Any]).map(session),
                pullRequests: try pullRequests(input["pullRequests"]),
                now: string(input["now"])
            )
            XCTAssertEqual(state.rawValue, try XCTUnwrap(testCase["expected"] as? String), name)
        }
    }

    /// EXP-1323: `unreadCases` — the Chats nav dot.
    func testChatsUnreadReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "unreadCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let groups = try XCTUnwrap(testCase["groups"] as? [[String: Any]]).map { group in
                ChatsListGroup(
                    key: try XCTUnwrap(ChatsListGroup.Key(rawValue: try XCTUnwrap(string(group["key"])))),
                    title: try XCTUnwrap(string(group["title"])),
                    rows: try XCTUnwrap(group["rows"] as? [[String: Any]]).map(listRow)
                )
            }
            XCTAssertEqual(SessionTree.chatsUnread(groups), try XCTUnwrap(testCase["expected"] as? Bool), name)
        }
    }

    func testListAgentsReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "agentCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let definitions = try XCTUnwrap(input["agents"] as? [[String: Any]]).map { row in
                AgentLike(
                    id: try XCTUnwrap(string(row["id"])),
                    teamId: try XCTUnwrap(string(row["teamId"])),
                    name: try XCTUnwrap(string(row["name"])),
                    icon: string(row["icon"]),
                    color: string(row["color"]),
                    sortOrder: try XCTUnwrap(row["sortOrder"] as? Double),
                    role: string(row["role"]),
                    ownerId: string(row["ownerId"]),
                    groupChatId: string(row["groupChatId"])
                )
            }
            let agents = SessionTree.listAgents(
                agents: definitions,
                sessions: try XCTUnwrap(input["sessions"] as? [Any]).map(session),
                teamId: string(input["teamId"]),
                me: string(input["me"])
            )
            assertJSON(agents.map(json), testCase["expected"], name)
        }
    }

    // S-3: an agent conversation paints bubbles on THE chat screen.
    func testChatModeReplaysEveryCase() throws {
        let modes = try cases(try fixture("session-chat.json"), "chatModeCases")
        XCTAssertFalse(modes.isEmpty)
        for testCase in modes {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let root = try XCTUnwrap(testCase["root"] as? [String: Any])
            XCTAssertEqual(
                SessionTree.chatMode(agentId: string(root["agentId"])).rawValue,
                testCase["expected"] as? String,
                name
            )
        }
    }

    func testChatRowMarkStateReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "markCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Bool])
            let state = SessionTree.chatRowMarkState(
                needsYou: try XCTUnwrap(input["needsYou"]),
                busy: try XCTUnwrap(input["busy"])
            )
            XCTAssertEqual(state.rawValue, testCase["expected"] as? String, name)
        }
    }

    private func stackPrs(_ value: Any?) throws -> [StackPr] {
        try XCTUnwrap(value as? [[String: Any]]).map {
            StackPr(
                id: try XCTUnwrap(string($0["id"])),
                state: try XCTUnwrap(string($0["state"])),
                basePullRequestId: string($0["basePullRequestId"])
            )
        }
    }

    /// EXP-1318: `wordCases` — the trailing word key, or none.
    func testChatRowWordReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "wordCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let states = try XCTUnwrap(input["pullRequests"] as? [[String: Any]]).compactMap { $0["state"] as? String }
            let word = SessionTree.chatRowWord(
                prStates: states,
                busy: try XCTUnwrap(input["busy"] as? Bool),
                needsYou: try XCTUnwrap(input["needsYou"] as? Bool),
                inStack: try XCTUnwrap(input["inStack"] as? Bool),
                // #FEED-263: the row's wall (absent = false).
                wall: (input["wall"] as? Bool) ?? false,
                // #NEW-49: the root's `sessionWaiting` (absent = none).
                waiting: string(input["waiting"])
            )
            XCTAssertEqual(word?.rawValue, string(testCase["expected"]), name)
        }
    }

    /// #NEW-49: `wordTextCases` — a row word's text (`waiting` names its
    /// labels), or none.
    func testChatRowWordTextReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "wordTextCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let raw = string(testCase["word"])
            let word = raw.flatMap { ChatRowWord(rawValue: $0) }
            XCTAssertEqual(word?.rawValue, raw, name)
            let wall = testCase["wall"] as? [String: Any]
            XCTAssertEqual(
                SessionTree.chatRowWordText(
                    word, waiting: string(testCase["waiting"]),
                    wallKind: string(wall?["kind"]), wallDevice: string(wall?["device"])
                ),
                string(testCase["expected"]),
                name
            )
        }
    }

    /// #FEED-263: `wallCases` — the wall a tree's row names.
    func testTreeWallReplaysEveryCase() throws {
        let all = try cases(try fixture("chat-list.json"), "wallCases")
        XCTAssertFalse(all.isEmpty)
        for testCase in all {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let tree = try XCTUnwrap(testCase["tree"] as? [Any]).map(session)
            XCTAssertEqual(SessionTree.treeWall(tree), try wall(testCase["expected"]), name)
        }
    }

    private func wall(_ value: Any?) throws -> TreeWall? {
        guard let raw = value as? [String: Any] else { return nil }
        return TreeWall(
            sessionId: try XCTUnwrap(string(raw["sessionId"])),
            kind: try XCTUnwrap(string(raw["kind"])),
            deviceId: string(raw["deviceId"])
        )
    }

    /// Release train 2026-10-23 (NEW-41): `leadCases`, the row lead's PR glyph.
    func testChatRowLeadPrReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "leadCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let states = try XCTUnwrap(testCase["prStates"] as? [String])
            let lead = SessionTree.chatRowLeadPr(prStates: states)
            XCTAssertEqual(lead?.rawValue, string(testCase["expected"]), name)
        }
    }

    /// EXP-1318: `stackCases`.
    func testChatInStackReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "stackCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            XCTAssertEqual(
                SessionTree.chatInStack(
                    try stackPrs(input["pullRequests"]),
                    teamPrs: try stackPrs(input["teamPrs"])
                ),
                try XCTUnwrap(testCase["expected"] as? Bool),
                name
            )
        }
    }

    /// EXP-1318: `railCases` — the Active band's session ids in order.
    func testRailChatsReplaysEveryCase() throws {
        for testCase in try cases(try fixture("chat-list.json"), "railCases") {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let input = try XCTUnwrap(testCase["input"] as? [String: Any])
            let groups = try XCTUnwrap(input["groups"] as? [[String: Any]]).map { group in
                ChatsListGroup(
                    key: try XCTUnwrap(ChatsListGroup.Key(rawValue: try XCTUnwrap(string(group["key"])))),
                    title: try XCTUnwrap(string(group["title"])),
                    rows: try XCTUnwrap(group["rows"] as? [[String: Any]]).map(listRow)
                )
            }
            let words = try XCTUnwrap(input["words"] as? [String: Any])
            let rows = SessionTree.railChats(groups) { row in
                string(words[row.sessionId]).flatMap(ChatRowWord.init(rawValue:))
            }
            XCTAssertEqual(rows.map(\.sessionId), try XCTUnwrap(testCase["expected"] as? [String]), name)
        }
    }

    // MARK: - Board switcher dots

    func testCountsOwnWorkingSessionsPerTeam() throws {
        func row(_ id: String, team: String, user: String = "me", status: String, needsInput: Bool = false) -> TreeSession {
            TreeSession(
                id: id, teamId: team, parentId: nil, rootId: id, userId: user,
                status: status, busy: false, needsInput: needsInput, blocked: nil, shared: true,
                title: nil, guide: nil, startedAt: nil, endedAt: nil,
                createdAt: "2026-10-13T10:00:00.000Z", updatedAt: "2026-10-13T10:00:00.000Z"
            )
        }
        let sessions = [
            row("a", team: "t1", status: "running"),
            row("b", team: "t1", status: "queued"),
            row("c", team: "t1", status: "idle"),
            row("d", team: "t2", status: "idle", needsInput: true),
            row("e", team: "t2", status: "ended", needsInput: true),
            row("f", team: "t3", user: "them", status: "running"),
        ]
        XCTAssertEqual(SessionTree.liveByTeam(sessions, userId: "me"), [
            "t1": .init(count: 2, needsInput: false),
            "t2": .init(count: 0, needsInput: true),
        ])
        XCTAssertEqual(SessionTree.liveByTeam(sessions, userId: nil), [:])
    }

    // MARK: - Synced jsonb text

    func testReadsTheSyncedJsonbText() {
        XCTAssertNil(TreeSessionBlocked.parse(nil))
        XCTAssertNil(TreeSessionBlocked.parse("null"))
        XCTAssertEqual(
            TreeSessionBlocked.parse(#"{"window":"weekly","resetsAt":null}"#),
            TreeSessionBlocked(window: "weekly")
        )
        XCTAssertNil(TreeGuideEntry.parseList("null"))
        XCTAssertEqual(
            TreeGuideEntry.parseList(#"[{"topic":"Summary","text":"Done","label":null},3]"#),
            [TreeGuideEntry(text: "Done")]
        )
        XCTAssertNil(TreeMessageCard.parse(nil))
        XCTAssertEqual(
            TreeMessageCard.parse(#"{"kind":"question","question":"Ship?","options":["Yes","No"]}"#),
            TreeMessageCard(kind: "question", question: "Ship?", options: ["Yes", "No"])
        )
        // EXP-1322: descriptions ride the `optionDescriptions` sidecar by
        // ORIGINAL index; non-string options drop.
        XCTAssertEqual(
            TreeMessageCard.parse(#"{"kind":"question","options":["Yes",{"label":"No"},"Maybe",3,"Later"],"optionDescriptions":["","x","Soon",null]}"#)?.options,
            [TreeQuestionOption(label: "Yes"), TreeQuestionOption(label: "Maybe", description: "Soon"), TreeQuestionOption(label: "Later")]
        )
    }

    // MARK: - EXP-1309: the Chats row's quiet word (web `chatRowWord`)

    private func pr(_ id: String, _ state: String, base: String? = nil, root: String = "r") -> PullRequestEntity {
        PullRequestEntity(
            id: id, teamId: "t", rootSessionId: root, repositoryId: "repo", number: 1,
            url: "https://github.com/acme/app/pull/1", head: "exp/\(id)", base: "master",
            basePullRequestId: base, state: state,
            createdAt: "2026-10-13T09:00:00.000Z", updatedAt: "2026-10-13T09:00:00.000Z"
        )
    }

    func testChatRowWordFollowsTheWebRule() {
        let open = DomainContract.prStateOpen
        let merged = DomainContract.prStateMerged
        // Nothing to say.
        XCTAssertNil(SessionTree.chatRowWord(busy: false, needsYou: false, prs: [], teamPrs: []))
        // Waiting on a person with no PR.
        XCTAssertEqual(SessionTree.chatRowWord(busy: false, needsYou: true, prs: [], teamPrs: []), .question)
        // An open PR, nothing working: ready to merge; working: no word.
        let lone = pr("a", open)
        XCTAssertEqual(SessionTree.chatRowWord(busy: false, needsYou: false, prs: [lone], teamPrs: [lone]), .readyToMerge)
        XCTAssertNil(SessionTree.chatRowWord(busy: true, needsYou: false, prs: [lone], teamPrs: [lone]))
        // A stack edge (either side, across chats) wins, busy or not.
        let upper = pr("b", open, base: "a", root: "other")
        XCTAssertEqual(SessionTree.chatRowWord(busy: false, needsYou: false, prs: [lone], teamPrs: [lone, upper]), .stack)
        XCTAssertEqual(SessionTree.chatRowWord(busy: true, needsYou: false, prs: [upper], teamPrs: [lone, upper]), .stack)
        // A merged base breaks the stack.
        let mergedBase = pr("a", merged)
        XCTAssertEqual(SessionTree.chatRowWord(busy: false, needsYou: false, prs: [upper], teamPrs: [mergedBase, upper]), .readyToMerge)
        // Merged beats the question; a closed PR says nothing.
        XCTAssertEqual(SessionTree.chatRowWord(busy: false, needsYou: true, prs: [mergedBase], teamPrs: [mergedBase]), .merged)
        XCTAssertNil(SessionTree.chatRowWord(busy: false, needsYou: false, prs: [pr("c", "closed")], teamPrs: []))
        XCTAssertEqual(
            ChatRowWord.allCases.map(\.text),
            ["stack", "ready to merge", nil, "question", nil, "needs input", "waiting on {labels}"]
        )
    }

    // MARK: - sealed-content.json `placeholder.rowCases` (EXP-1459)

    func testLockedMessagesAreTheLockedRow() throws {
        let sealed = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/sealed-content.json"))) as? [String: Any])
        let placeholder = try XCTUnwrap(sealed["placeholder"] as? [String: Any])
        let base = try XCTUnwrap(try cases(try fixture("session-chat.json")).first?["input"] as? [String: Any])
        let root = try session(base["root"])
        for testCase in try XCTUnwrap(placeholder["rowCases"] as? [[String: Any]]) {
            let name = try XCTUnwrap(testCase["name"] as? String)
            let m = try XCTUnwrap(testCase["message"] as? [String: Any])
            let reason = try XCTUnwrap(LockedReason(rawValue: try XCTUnwrap(m["locked"] as? String)))
            let message = TreeMessage(
                id: try XCTUnwrap(string(m["id"])), sessionId: root.id,
                authorKind: try XCTUnwrap(string(m["authorKind"])), authorId: nil, body: "",
                card: (m["card"] as? [String: Any]).map(TreeMessageCard.init(object:)),
                answeredAt: nil, consumedAt: "2026-10-13T10:00:00.000Z", createdAt: "2026-10-13T10:05:00.000Z",
                sealStatus: reason == .noKey ? .noKey : .refused
            )
            let view = SessionTree.buildSessionChat(
                root: root,
                sessions: try XCTUnwrap(base["sessions"] as? [Any]).map(session),
                sessionIssues: try sessionIssues(base["sessionIssues"]),
                issues: try issues(base["issues"]),
                messages: [message],
                pullRequests: try pullRequests(base["pullRequests"]),
                now: try date(base["now"])
            )
            let rows = view.rows.filter { $0.id == message.id }.map(json)
            assertJSON(rows, [testCase["expected"] as Any], name)
        }
    }


    /// #EXP-2374 + #EXP-2296 (TS `pagedFields`): stored pages carry their
    /// surface; the pages are ALWAYS read (a sealed card from before pages
    /// splits in `PlanCard.pages`, its unshown picture joining its first
    /// page), and the row's `plan` is their markdown.
    func testPlanRowPagesCarrySurfacesAndUnshownPictures() {
        let surface: [String: Any] = ["version": "1.0", "root": ["id": "r", "component": "Text", "props": ["text": "Hi"]]]
        let stored: [String: Any] = [
            "kind": "plan",
            "pages": [["title": "One", "text": "x", "pictures": [], "surface": surface, "question": NSNull()]],
        ]
        let pages = ChatPlanPage.list(stored, pictures: [])
        XCTAssertEqual(pages.count, 1)
        XCTAssertEqual(pages.first?.surface, CardSurface.parse(surface))

        // The sealed fallback: a pre-#EXP-2294 sealed card's `plan` splits.
        let sealed: [String: Any] = ["kind": "plan", "plan": "## Architecture\n\nThe loop."]
        XCTAssertEqual(ChatPlanPage.list(sealed, pictures: []), [ChatPlanPage(title: "Architecture", text: "The loop.")])

        var pictured = sealed
        pictured["pictures"] = [["label": "architecture", "attachmentId": "att-1"]]
        let resolved = PlanCardPicture.list(pictured["pictures"])
        XCTAssertEqual(ChatPlanPage.list(pictured, pictures: resolved), [
            ChatPlanPage(
                title: "Architecture", text: "The loop.",
                pictures: [ChatPlanPage.Picture(label: "architecture", attachmentId: "att-1")]
            ),
        ])

        var shown = pictured
        shown["plan"] = "## Architecture\n\n![a](/api/attachments/att-1)"
        XCTAssertEqual(ChatPlanPage.list(shown, pictures: resolved), [
            ChatPlanPage(title: "Architecture", text: "![a](/api/attachments/att-1)"),
        ])

        let message = TreeMessage(
            id: "m", sessionId: "s", authorKind: "agent", authorId: nil, body: "",
            card: TreeMessageCard(object: pictured), answeredAt: nil, consumedAt: nil,
            createdAt: "2026-12-01T00:00:00Z"
        )
        guard case let .plan(row)? = SessionChatRow.askCard(message) else { return XCTFail("not a plan") }
        XCTAssertEqual(row.pages.count, 1)
        XCTAssertNil(row.title)
        XCTAssertEqual(row.plan, "## Architecture\n\nThe loop.\n\n![architecture](/api/attachments/att-1)")
    }

    /// #EXP-2331 (plan-card.json `designSystem`, TS `designSystemField`):
    /// question and plan rows carry the card's pin only when pinned.
    func testAskRowsCarryTheDesignSystemPin() throws {
        func row(_ card: [String: Any]) -> SessionChatRow? {
            SessionChatRow.askCard(TreeMessage(
                id: "m", sessionId: "s", authorKind: "agent", authorId: nil, body: "",
                card: TreeMessageCard(object: card), answeredAt: nil, consumedAt: nil,
                createdAt: "2026-12-01T00:00:00Z"
            ))
        }
        let pin: [String: Any] = ["id": "ds-1", "name": "Acme", "version": 3]
        let expected = CardDesignSystem(id: "ds-1", name: "Acme", version: 3)
        guard case let .plan(plan)? = row(["kind": "plan", "pages": [], "designSystem": pin]) else { return XCTFail("not a plan") }
        XCTAssertEqual(plan.designSystem, expected)
        guard case let .question(question)? = row(["kind": "question", "question": "Which?", "options": ["A"], "designSystem": pin])
        else { return XCTFail("not a question") }
        XCTAssertEqual(question.designSystem, expected)
        guard case let .plan(bare)? = row(["kind": "plan", "pages": [], "designSystem": ["id": "", "version": 2]])
        else { return XCTFail("not a plan") }
        XCTAssertNil(bare.designSystem)
    }
}
