import Foundation
import XCTest
@testable import ExpCore

// #EXP-2553 (P6b of #EXP-2408): the Chats list, its tab badge and the row
// badges as the phone pays them, the Swift port (`PortBaseline`: what
// `SessionListsModel` ran before, `SessionTree.partitionChats` + the
// per-row word / wait / wall + `Chats.chatList` + `NavBadges.chatsBadge` +
// each root's `rowBadge`) beside `ChatsIndex` (the core's `session_index`)
// on the same rows. 1× = 200 sessions / 1,000 digest messages, 5× = 1,000 /
// 5,000. Scenarios: `cold` = a first list (a new index, every row crosses),
// `message` = one root's digest gets a new agent message, `status` = one
// session flips busy, `tick` = only the minute moves, `badges` = a message
// lands in the open chat and its read mark follows (the badges alone).
// `port/marginal` = only what the core replaces in the app (the list, the
// waits and walls, the badges; `partitionChats` and the words stay for the
// rail, Home and the sidebar). Warm (10 discarded rounds), n = 60, port and
// core interleaved per round; prints `PERF <name> median p95` in µs.
// Opt-in: EXP_DOMAIN_PERF=1 (on the simulator TEST_RUNNER_EXP_DOMAIN_PERF=1),
// a Release build.
final class ChatsIndexPerfTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["EXP_DOMAIN_PERF"] == "1", "EXP_DOMAIN_PERF=1 runs the perf table")
    }

    static let nowMs: Int64 = 1_796_644_800_000 // 2026-12-07T12:00:00Z

    static func iso(_ ms: Int64) -> String {
        let date = Date(timeIntervalSince1970: Double(ms) / 1000)
        return formatter.string(from: date)
    }

    nonisolated(unsafe) static let formatter: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    /// A synthetic account: `scale` × (150 roots + 50 children), 5 digest
    /// messages each, links, reads, pull requests, walls, waits.
    struct Account {
        var sessions: [TreeSession] = []
        var digests: [String: String] = [:]
        var links: [TreeSessionIssue] = []
        var issues: [TreeIssue] = []
        var reads: [TreeSessionRead] = []
        var prs: [PullRequestEntity] = []
        let members = ["u1": "Alex", "u2": "Sam"]
        let devices = ["dev-1": "MacBook", "dev-2": "mint"]
        let viewer = "u1"

        var roots: [TreeSession] { sessions.filter { $0.parentId == nil } }

        static func digest(_ id: String, at: Int64, asks: Bool, k: Int = 0) -> String {
            let first = #"{"id":"\#(id)-m0","authorKind":"user","authorId":"u1","body":"Please fix the thing in \#(id)","createdAt":"\#(iso(at - 3_600_000))"}"#
            let previewAt = iso(at + Int64(k) * 60_000)
            let preview = #"{"id":"\#(id)-m\#(k + 4)","authorKind":"agent","body":"Done with **\#(id)** (\#(k)) ✓","createdAt":"\#(previewAt)"}"#
            var times = (1...3).map { "\"\(iso(at - Int64($0) * 600_000))\"" }
            times.append("\"\(previewAt)\"")
            let waiting = asks
                ? #","waiting":{"id":"\#(id)-q","authorKind":"agent","body":"","card":{"kind":"question","question":"Ship it?"},"createdAt":"\#(iso(at))"}"#
                : ""
            return #"{"first":\#(first),"preview":\#(preview)\#(waiting),"agentTimes":[\#(times.joined(separator: ","))]}"#
        }

        init(scale: Int) {
            let rootCount = 150 * scale, childCount = 50 * scale
            for i in 0..<rootCount {
                let id = "r\(i)"
                let at = nowMs - Int64(i) * 37 * 60_000
                let asks = i % 13 == 0
                sessions.append(TreeSession(
                    id: id, teamId: i % 2 == 0 ? "t1" : "t2", parentId: nil, rootId: id, userId: i % 3 == 0 ? "u2" : "u1",
                    status: i % 17 == 0 ? "ended" : i % 10 == 0 ? "running" : "idle", busy: i % 10 == 0, needsInput: asks,
                    blocked: nil, shared: true, title: i % 4 == 1 ? nil : "Chat \(i)", guide: nil, startedAt: nil, endedAt: nil,
                    createdAt: iso(at - 7_200_000), updatedAt: iso(at), deviceId: i % 2 == 0 ? "dev-1" : "dev-2",
                    agentId: i % 25 == 3 ? "agent-1" : nil, appId: i % 40 == 7 ? "app-1" : nil,
                    watching: i % 11 == 5 ? [SessionWatching(id: "w\(i)", kind: "issue", subjectId: "i\(i)", label: "EXP-\(i)")] : []
                ))
                digests[id] = Self.digest(id, at: at, asks: asks)
                if i % 4 == 1 {
                    links.append(TreeSessionIssue(sessionId: id, issueId: "i\(i)", sortOrder: Double(i)))
                    issues.append(TreeIssue(id: "i\(i)", identifier: "EXP-\(i)", title: "Issue \(i)"))
                }
                if i % 3 != 2 {
                    reads.append(TreeSessionRead(
                        sessionId: id, readAt: iso(at - (i % 2 == 0 ? 0 : 1_200_000)),
                        archivedAt: i % 9 == 4 ? iso(at) : nil
                    ))
                }
                if i % 6 == 0 {
                    let merged = i % 12 == 0
                    prs.append(PullRequestEntity(
                        id: "pr\(i)", teamId: i % 2 == 0 ? "t1" : "t2", rootSessionId: id, repositoryId: "repo", number: i, url: "",
                        head: "exp/\(i)", base: "master", basePullRequestId: i % 24 == 6 ? "pr\(i - 6)" : nil,
                        state: merged ? "merged" : "open", createdAt: iso(at), updatedAt: iso(at)
                    ))
                }
            }
            for c in 0..<childCount {
                let parent = "r\((c * 3) % rootCount)"
                let id = "c\(c)"
                let at = nowMs - Int64(c) * 53 * 60_000
                sessions.append(TreeSession(
                    id: id, teamId: (c * 3) % rootCount % 2 == 0 ? "t1" : "t2", parentId: parent, rootId: parent, userId: "u1",
                    status: c % 4 == 0 ? "ended" : c % 3 == 0 ? "running" : "idle", busy: c % 3 == 0, needsInput: false,
                    blocked: c % 19 == 2 ? TreeSessionBlocked(kind: "device_offline", resumeSince: iso(at)) : nil,
                    shared: true, title: "Child \(c)", guide: nil, startedAt: nil, endedAt: nil,
                    createdAt: iso(at - 600_000), updatedAt: iso(at), deviceId: "dev-2"
                ))
                digests[id] = Self.digest(id, at: at, asks: false)
            }
        }

        var messages: [TreeMessage] {
            sessions.flatMap { Chats.digestMessages(sessionId: $0.id, digest: digests[$0.id], rootId: $0.rootId) }
        }

        var rows: ChatsIndex.Rows {
            ChatsIndex.Rows(
                sessions: sessions, links: links, issues: issues, reads: reads, pullRequests: prs,
                digests: sessions.map { ChatsIndex.Digest(sessionId: $0.id, text: digests[$0.id]) },
                members: members, devices: devices, viewer: viewer
            )
        }
    }

    /// The Swift port as `SessionListsModel` composed it before #EXP-2553.
    enum PortBaseline {
        struct Derived {
            var groups: [ChatsListGroup]
            var words: [String: ChatRowWord]
            var waiting: [String: String]
            var walls: [String: (kind: String, device: String?)]
            var prStates: [String: [String]]
        }

        static func derive(_ a: Account, messages: [TreeMessage], now: String) -> Derived {
            let groups = SessionTree.partitionChats(
                sessions: a.sessions, sessionIssues: a.links, issues: a.issues, messages: messages, teamId: nil, reads: a.reads, now: now
            )
            let prsByTeam = Dictionary(grouping: a.prs, by: \.teamId)
            let prsByRoot = Dictionary(grouping: a.prs.filter { $0.rootSessionId != nil }) { $0.rootSessionId ?? "" }
            var words: [String: ChatRowWord] = [:]
            var waiting: [String: String] = [:]
            var walls: [String: (kind: String, device: String?)] = [:]
            var prStates: [String: [String]] = [:]
            let sessionsById = Dictionary(a.sessions.map { ($0.id, $0) }, uniquingKeysWith: { x, _ in x })
            let liveChildren = Dictionary(
                grouping: a.sessions.filter { $0.parentId != nil && $0.status != DomainContract.sessionStatusEnded },
                by: { $0.parentId ?? "" }
            )
            for row in groups.flatMap(\.rows) {
                let prs = prsByRoot[row.sessionId] ?? []
                var rootWaiting: String?
                if row.depth == 0, let root = sessionsById[row.sessionId], SessionTree.sessionState(root) == .idle {
                    rootWaiting = SessionTree.sessionWaiting(root, sessions: liveChildren[root.id] ?? []) { child in
                        SessionTree.sessionTitle(child, sessionIssues: a.links, issues: a.issues, messages: messages)
                    }
                }
                if let rootWaiting { waiting[row.sessionId] = rootWaiting }
                words[row.sessionId] = SessionTree.chatRowWord(
                    busy: row.busy, needsYou: row.needsYou, prs: prs, teamPrs: prsByTeam[row.teamId] ?? [],
                    wall: row.wall != nil, waiting: rootWaiting
                )
                if let wall = row.wall { walls[row.sessionId] = (wall.kind, wall.deviceId.flatMap { a.devices[$0] }) }
                prStates[row.sessionId] = prs.map(\.state)
            }
            return Derived(groups: groups, words: words, waiting: waiting, walls: walls, prStates: prStates)
        }

        static func list(_ a: Account, _ d: Derived, messages: [TreeMessage], now: String) -> Chats.ChatList {
            chatList(
                groups: d.groups, messages: messages, reads: a.reads, prStates: d.prStates, words: d.words, view: .list, now: now,
                utcOffsetMinutes: 60, visible: Set(a.sessions.map(\.id)), me: a.viewer, members: a.members
            )
        }

        static func badges(_ a: Account, _ d: Derived, messages: [TreeMessage]) -> ChatsIndex.Badges {
            let bySession = Dictionary(grouping: messages, by: \.sessionId)
            var rows: [String: NavBadges.Value] = [:]
            let needsYou = Set(d.groups.flatMap(\.rows).filter(\.needsYou).map(\.sessionId))
            for root in a.roots {
                let badge = NavBadges.rowBadge(
                    unreadCount: Chats.unreadCount(rootId: root.id, messages: bySession[root.id] ?? [], reads: a.reads),
                    needsYou: needsYou.contains(root.id)
                )
                if badge.count > 0 { rows[root.id] = badge }
            }
            return ChatsIndex.Badges(chats: chatsBadge(d.groups, reads: a.reads), rows: rows)
        }

        // The deleted ports, verbatim (Chats.chatList, NavBadges.chatsBadge
        // at origin/master before #EXP-2553).
        static func chatList(
            groups: [ChatsListGroup], messages: [TreeMessage], reads: [TreeSessionRead], prStates: [String: [String]],
            words: [String: ChatRowWord], view: Chats.ChatListView, now: String, utcOffsetMinutes: Int, visible: Set<String>?,
            me: String?, members: [String: String]?
        ) -> Chats.ChatList {
            let archivedIds = Set(reads.filter { ($0.archivedAt ?? "").isEmpty == false }.map(\.sessionId))
            let isArchived = { (row: Chats.ChatRow) -> Bool in !row.needsYou && archivedIds.contains(row.sessionId) }
            let wantArchived = view == .archived
            let messagesBySession = Dictionary(grouping: messages, by: \.sessionId)
            var readBySession: [String: [TreeSessionRead]] = [:]
            for read in reads where readBySession[read.sessionId] == nil { readBySession[read.sessionId] = [read] }
            let rows: [Chats.ChatRow] = groups.flatMap { group in
                group.rows.filter { $0.depth == 0 }.map { row -> Chats.ChatRow in
                    let mark = SessionTree.chatRowMarkState(needsYou: row.needsYou, busy: row.busy)
                    let rowPrStates = prStates[row.sessionId] ?? []
                    let lead: Chats.ChatLead
                    switch mark {
                    case .needsYou: lead = .needsYou
                    case .working: lead = .working
                    case .waiting:
                        switch SessionTree.chatRowLeadPr(prStates: rowPrStates) {
                        case .open: lead = .open
                        case .merged: lead = .merged
                        case nil: lead = .waiting
                        }
                    }
                    return Chats.ChatRow(
                        sessionId: row.sessionId, teamId: row.teamId, title: row.title, deviceId: row.deviceId,
                        group: group.key.rawValue, lead: lead,
                        preview: Chats.chatPreview(
                            rootId: row.sessionId, messages: messagesBySession[row.sessionId] ?? [], needsYou: row.needsYou,
                            busy: row.busy, visible: visible, me: me, members: members
                        ),
                        activityAt: row.activityAt,
                        time: Chats.chatTimeLabel(at: row.activityAt, now: now, utcOffsetMinutes: utcOffsetMinutes),
                        unreadCount: Chats.unreadCount(
                            rootId: row.sessionId, messages: messagesBySession[row.sessionId] ?? [], reads: readBySession[row.sessionId] ?? []
                        ),
                        needsYou: row.needsYou, busy: row.busy, word: words[row.sessionId],
                        dim: mark == .waiting && !rowPrStates.isEmpty && rowPrStates.allSatisfy { $0 == DomainContract.prStateMerged }
                    )
                }
            }
            .sorted { a, b in
                let ta = SessionTree.ms(a.activityAt) ?? 0, tb = SessionTree.ms(b.activityAt) ?? 0
                if ta != tb { return ta > tb }
                return a.sessionId < b.sessionId
            }
            return Chats.ChatList(rows: rows.filter { isArchived($0) == wantArchived }, archived: rows.filter(isArchived).count)
        }

        static func chatsBadge(_ groups: [ChatsListGroup], reads: [TreeSessionRead]) -> NavBadges.Value {
            let archived = Set(reads.filter { $0.archivedAt != nil }.map(\.sessionId))
            var counted = Set<String>()
            var attention = false
            for group in groups {
                for row in group.rows where row.depth == 0 {
                    guard row.needsYou || (row.unread && !archived.contains(row.sessionId)) else { continue }
                    counted.insert(row.sessionId)
                    if row.needsYou { attention = true }
                }
            }
            return counted.isEmpty ? .none : NavBadges.Value(count: counted.count, tone: attention ? .attention : .muted)
        }
    }

    // MARK: - timing

    private struct Samples {
        var values: [Double] = []
        mutating func add(_ start: UInt64) { values.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1000) }
        func print(_ name: String) {
            let s = values.sorted(), n = s.count
            let p95 = s[min(n - 1, Int((Double(n) * 0.95).rounded(.up)) - 1)]
            Swift.print(String(format: "PERF %@ median %.1f p95 %.1f", name, s[n / 2], p95))
        }
    }

    /// `prepare(k)` builds round k's input (untimed); `port` and `core` run
    /// on it in alternating order, each timed.
    private func pair<Input>(
        _ name: String, warm: Int = 10, n: Int = 60, prepare: (Int) -> Input,
        port: [(String, (Input) -> Void)], core: (Input) -> Void
    ) {
        var portSamples = Array(repeating: Samples(), count: port.count)
        var coreSamples = Samples()
        for k in 0..<(warm + n) {
            let input = prepare(k)
            func runPort() {
                for (i, (_, body)) in port.enumerated() {
                    let start = DispatchTime.now().uptimeNanoseconds
                    body(input)
                    if k >= warm { portSamples[i].add(start) }
                }
            }
            func runCore() {
                let start = DispatchTime.now().uptimeNanoseconds
                core(input)
                if k >= warm { coreSamples.add(start) }
            }
            if k % 2 == 0 { runPort(); runCore() } else { runCore(); runPort() }
        }
        for (i, (label, _)) in port.enumerated() { portSamples[i].print("\(name)/port/\(label)") }
        coreSamples.print("\(name)/core")
    }

    private func now(_ k: Int) -> (ms: Int64, iso: String) {
        let ms = Self.nowMs + Int64(k) * 60_000
        return (ms, Self.iso(ms))
    }

    private func core(_ index: ChatsIndex, _ a: Account, nowMs: Int64, sync: Bool = true, list: Bool = true) {
        if sync { try! index.sync(a.rows) }
        if list { _ = try! index.chats(view: .list, nowMs: nowMs, utcOffsetMinutes: 60) }
        _ = try! index.badges(nowMs: nowMs)
    }

    func testPerfTable() {
        for scale in [1, 5] {
            let base = Account(scale: scale)
            let baseMessages = base.messages
            let tag = "\(scale)x"
            let (nowMs, nowIso) = now(0)

            // The answers agree before anything is timed.
            parity(base, messages: baseMessages, tag: tag)

            pair("\(tag)/cold", prepare: { _ in ChatsIndex() }, port: [
                ("full", { _ in
                    let d = PortBaseline.derive(base, messages: baseMessages, now: nowIso)
                    _ = PortBaseline.list(base, d, messages: baseMessages, now: nowIso)
                    _ = PortBaseline.badges(base, d, messages: baseMessages)
                }),
            ], core: { index in self.core(index, base, nowMs: nowMs) })

            // One root's digest gets a new agent message; the tree's activity moves.
            let messageIndex = ChatsIndex()
            core(messageIndex, base, nowMs: nowMs)
            let held = PortBaseline.derive(base, messages: baseMessages, now: nowIso)
            pair("\(tag)/message", prepare: { k -> (Account, [TreeMessage]) in
                var a = base
                let i = (k * 7) % a.sessions.count
                let s = a.sessions[i]
                guard s.parentId == nil else { return (a, baseMessages) }
                let at = Self.nowMs + Int64(k + 1) * 1000
                a.digests[s.id] = Account.digest(s.id, at: at, asks: s.needsInput, k: k + 1)
                a.sessions[i] = Self.with(s, updatedAt: Self.iso(at))
                return (a, a.messages)
            }, port: [
                ("full", { input in
                    let (a, m) = input
                    let d = PortBaseline.derive(a, messages: m, now: nowIso)
                    _ = PortBaseline.list(a, d, messages: m, now: nowIso)
                    _ = PortBaseline.badges(a, d, messages: m)
                }),
                ("marginal", { input in
                    let (a, m) = input
                    _ = PortBaseline.list(a, held, messages: m, now: nowIso)
                    _ = PortBaseline.badges(a, held, messages: m)
                }),
            ], core: { input in self.core(messageIndex, input.0, nowMs: nowMs) })

            // One session flips busy.
            let statusIndex = ChatsIndex()
            core(statusIndex, base, nowMs: nowMs)
            pair("\(tag)/status", prepare: { k -> Account in
                var a = base
                let i = (k * 11) % a.sessions.count
                let s = a.sessions[i]
                a.sessions[i] = Self.with(s, busy: !s.busy, status: s.busy ? "idle" : "running")
                return a
            }, port: [
                ("full", { a in
                    let d = PortBaseline.derive(a, messages: baseMessages, now: nowIso)
                    _ = PortBaseline.list(a, d, messages: baseMessages, now: nowIso)
                    _ = PortBaseline.badges(a, d, messages: baseMessages)
                }),
                ("marginal", { a in
                    _ = PortBaseline.list(a, held, messages: baseMessages, now: nowIso)
                    _ = PortBaseline.badges(a, held, messages: baseMessages)
                }),
            ], core: { a in self.core(statusIndex, a, nowMs: nowMs) })

            // Only the minute moves: the list again and the badges (no sync).
            let tickIndex = ChatsIndex()
            core(tickIndex, base, nowMs: nowMs)
            pair("\(tag)/tick", prepare: { k in self.now(k + 1) }, port: [
                ("marginal", { t in
                    _ = PortBaseline.list(base, held, messages: baseMessages, now: t.iso)
                    _ = PortBaseline.chatsBadge(held.groups, reads: base.reads)
                }),
            ], core: { t in self.core(tickIndex, base, nowMs: t.ms, sync: false) })

            // The open chat (the newest root) gets a message and its read follows.
            let badgeIndex = ChatsIndex()
            core(badgeIndex, base, nowMs: nowMs)
            pair("\(tag)/badges", prepare: { k -> (Account, [TreeMessage]) in
                var a = base
                let at = Self.nowMs + Int64(k + 1) * 1000
                a.digests["r0"] = Account.digest("r0", at: at, asks: a.sessions[0].needsInput, k: k + 1)
                a.sessions[0] = Self.with(a.sessions[0], updatedAt: Self.iso(at))
                a.reads.removeAll { $0.sessionId == "r0" }
                a.reads.append(TreeSessionRead(sessionId: "r0", readAt: Self.iso(at + Int64(k + 1) * 60_000)))
                return (a, a.messages)
            }, port: [
                ("full", { input in
                    let (a, m) = input
                    let groups = SessionTree.partitionChats(
                        sessions: a.sessions, sessionIssues: a.links, issues: a.issues, messages: m, teamId: nil, reads: a.reads, now: nowIso
                    )
                    _ = PortBaseline.badges(a, PortBaseline.Derived(groups: groups, words: [:], waiting: [:], walls: [:], prStates: [:]), messages: m)
                }),
                ("marginal", { input in _ = PortBaseline.badges(input.0, held, messages: input.1) }),
            ], core: { input in
                try! badgeIndex.sync(input.0.rows)
                _ = try! badgeIndex.badges(nowMs: nowMs)
            })
        }
    }

    /// The core's list and badges against the port's on `a` (printed, not
    /// asserted: `ChatsIndexTests` holds the fixtures).
    private func parity(_ a: Account, messages: [TreeMessage], tag: String) {
        let (nowMs, nowIso) = now(0)
        let d = PortBaseline.derive(a, messages: messages, now: nowIso)
        let port = PortBaseline.list(a, d, messages: messages, now: nowIso)
        let index = ChatsIndex()
        try! index.sync(a.rows)
        let core = try! index.chats(view: .list, nowMs: nowMs, utcOffsetMinutes: 60)
        var diffs = 0, waits = 0
        if port.rows.map(\.sessionId) != core.rows.map(\.sessionId) {
            print("PARITY \(tag) order differs: port \(port.rows.count) rows, core \(core.rows.count)")
            diffs += 1
        }
        let coreById = Dictionary(core.rows.map { ($0.sessionId, $0) }, uniquingKeysWith: { x, _ in x })
        for p in port.rows {
            guard let c = coreById[p.sessionId] else { continue }
            var expected = p
            expected.waiting = d.waiting[p.sessionId]
            expected.wallKind = d.walls[p.sessionId]?.kind
            expected.wallDevice = d.walls[p.sessionId]?.device
            if expected != c {
                // The wait: the port asked the ROOT's own state (idle), the
                // core (Android's model) the row's (neither busy nor asking).
                var a = expected, b = c
                a.waiting = nil; b.waiting = nil
                if a.word == .waiting { a = Self.row(a, word: nil) }
                if b.word == .waiting { b = Self.row(b, word: nil) }
                if a == b {
                    waits += 1
                } else {
                    diffs += 1
                    if diffs <= 5 { print("PARITY \(tag) \(p.sessionId):\n  port \(expected)\n  core \(c)") }
                }
            }
        }
        if port.archived != core.archived { print("PARITY \(tag) archived port \(port.archived) core \(core.archived)"); diffs += 1 }
        let portBadges = PortBaseline.badges(a, d, messages: messages)
        let coreBadges = try! index.badges(nowMs: nowMs)
        if portBadges.chats != coreBadges.chats { print("PARITY \(tag) chats badge port \(portBadges.chats) core \(coreBadges.chats)"); diffs += 1 }
        for (id, badge) in portBadges.rows where coreBadges.rows[id] != badge {
            diffs += 1
            if diffs <= 10 { print("PARITY \(tag) row badge \(id) port \(badge) core \(String(describing: coreBadges.rows[id]))") }
        }
        for (id, badge) in coreBadges.rows where portBadges.rows[id] == nil {
            diffs += 1
            if diffs <= 10 { print("PARITY \(tag) row badge \(id) port none core \(badge)") }
        }
        print("PARITY \(tag) \(core.rows.count) rows, \(coreBadges.rows.count) row badges, \(diffs) differences, \(waits) waits (root idle vs row idle)")
    }

    static func row(_ r: Chats.ChatRow, word: ChatRowWord?) -> Chats.ChatRow {
        var out = Chats.ChatRow(
            sessionId: r.sessionId, teamId: r.teamId, title: r.title, deviceId: r.deviceId, group: r.group, lead: r.lead,
            preview: r.preview, activityAt: r.activityAt, time: r.time, unreadCount: r.unreadCount, needsYou: r.needsYou,
            busy: r.busy, word: word, dim: r.dim
        )
        out.waiting = r.waiting
        out.wallKind = r.wallKind
        out.wallDevice = r.wallDevice
        return out
    }

    static func with(_ s: TreeSession, updatedAt: String? = nil, busy: Bool? = nil, status: String? = nil) -> TreeSession {
        TreeSession(
            id: s.id, teamId: s.teamId, parentId: s.parentId, rootId: s.rootId, userId: s.userId, status: status ?? s.status,
            busy: busy ?? s.busy, needsInput: s.needsInput, blocked: s.blocked, shared: s.shared, title: s.title, guide: s.guide,
            startedAt: s.startedAt, endedAt: s.endedAt, createdAt: s.createdAt, updatedAt: updatedAt ?? s.updatedAt,
            deviceId: s.deviceId, agentId: s.agentId, appId: s.appId, background: s.background,
            startedByAgentId: s.startedByAgentId, watching: s.watching, voiceCall: s.voiceCall
        )
    }
}
