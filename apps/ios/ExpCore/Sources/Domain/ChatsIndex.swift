import Foundation

/// #EXP-2553 (P6b of #EXP-2408): the Chats list, its tab badge and every
/// conversation's row badge, held by the shared core (domain-ffi
/// `session_index`, Android's `ChatsIndex` from #EXP-2547). The core keeps
/// the synced rows the list reads; `sync` sends only the rows that changed
/// since its last call, and `chats` / `badges` are ONE call each that answer
/// with only the rows that differ from the list held here.
///
/// Same answers as the Swift ports it replaced: `Chats.chatList` over
/// `SessionTree.partitionChats` (every team) with each row's word
/// (`chatRowWord`), wait (`sessionWaiting`) and wall, `NavBadges.chatsBadge`
/// and the row badges (`NavBadges.rowBadge` of `Chats.unreadCount`);
/// domain-ffi `tests_session.rs` holds the core to those rules and
/// chat-list.json / chats.json replay through it (`ChatsIndexTests`).
///
/// Every call reaches Rust: make them OFF the main thread. The handle is made
/// by the first `sync` / `chats` / `badges` (never by `init`, which the
/// main actor may run) and dropped on a background queue. Thread-safe.
public final class ChatsIndex: @unchecked Sendable {
    /// A session's `sessions.digest` cell, verbatim.
    public struct Digest: Equatable, Sendable {
        public let sessionId: String
        public let text: String?

        public init(sessionId: String, text: String?) {
            self.sessionId = sessionId
            self.text = text
        }
    }

    /// EXP-1459: a digest cell as the core reads it. Sealed entries are
    /// opened HERE (the key ring is this install's): the opened body and
    /// card, and `locked` (`noKey` | `unreadable`) when one does not open
    /// (Android's DAO stores them so, `SealedContent.digest`). A cell with
    /// nothing sealed in it crosses verbatim.
    public static func digestText(_ raw: String?, rootId: String?, opener: SealedOpener = .shared) -> String? {
        guard let raw, raw.contains(SealedEnvelope.bodyPrefix) || SealedEnvelope.mayBeSealedCard(raw) else { return raw }
        guard var digest = SessionTree.jsonObject(raw) else { return raw }
        func open(_ entry: Any?) -> Any? {
            guard var m = entry as? [String: Any] else { return entry }
            let row = SealedRow(
                rootId: rootId, authorKind: m["authorKind"] as? String ?? "", authorId: m["authorId"] as? String,
                authorSessionId: m["authorSessionId"] as? String, attachmentIds: nil
            )
            let opened = SealedMessage.open(
                body: m["body"] as? String ?? "", card: m["card"] as? [String: Any], row: row, opener: opener
            )
            m["body"] = opened.body
            m["card"] = opened.card ?? NSNull()
            if let reason = SealedPlaceholder.reason(opened.status) { m["locked"] = reason.rawValue }
            return m
        }
        for key in ["first", "preview", "waiting"] where digest[key] != nil { digest[key] = open(digest[key]) }
        if let waits = digest["waits"] as? [Any] { digest["waits"] = waits.map(open) }
        guard let data = try? JSONSerialization.data(withJSONObject: digest, options: [.sortedKeys]) else { return raw }
        return String(data: data, encoding: .utf8) ?? raw
    }

    /// Every synced row the list reads.
    public struct Rows: Sendable {
        public var sessions: [TreeSession]
        public var links: [TreeSessionIssue]
        /// The issues the links name (a title reads nothing else).
        public var issues: [TreeIssue]
        public var reads: [TreeSessionRead]
        public var pullRequests: [PullRequestEntity]
        public var digests: [Digest]
        /// The members' non-blank names by user id.
        public var members: [String: String]
        /// The devices' non-blank labels by device id.
        public var devices: [String: String]
        public var viewer: String?

        public init(
            sessions: [TreeSession], links: [TreeSessionIssue], issues: [TreeIssue], reads: [TreeSessionRead],
            pullRequests: [PullRequestEntity], digests: [Digest], members: [String: String], devices: [String: String],
            viewer: String?
        ) {
            self.sessions = sessions
            self.links = links
            self.issues = issues
            self.reads = reads
            self.pullRequests = pullRequests
            self.digests = digests
            self.members = members
            self.devices = devices
            self.viewer = viewer
        }
    }

    public struct Badges: Equatable, Sendable {
        /// The Chats destination's badge (`chatsCases`).
        public var chats: NavBadges.Value
        /// `rowBadge` of every root that shows one (chats, agents' and apps'
        /// conversations), by root id; absent = none.
        public var rows: [String: NavBadges.Value]

        public init(chats: NavBadges.Value = .none, rows: [String: NavBadges.Value] = [:]) {
            self.chats = chats
            self.rows = rows
        }
    }

    private let lock = NSLock()
    /// 0 = not made yet, -1 = dropped.
    private var handle: Int64 = 0

    public init() {}

    deinit {
        let made = handle
        guard made > 0 else { return }
        DispatchQueue.global(qos: .utility).async { _ = try? sessionIndexDrop(handle: made) }
    }

    /// Under `lock`.
    private func made() throws -> Int64 {
        if handle == 0 { handle = try sessionIndexNew() }
        return handle
    }

    // MARK: - sync

    /// One table: what the core holds, by key.
    private struct Table<Row, Core> {
        let key: (Row) -> String
        let same: (Row, Row) -> Bool
        let core: (Row) -> Core
        var held: [String: Row] = [:]

        /// (rows that changed, keys that left); nil = nothing changed.
        mutating func diff(_ rows: [Row], whole: Bool) -> (rows: [Core], removed: [String])? {
            var next: [String: Row] = Dictionary(minimumCapacity: rows.count)
            var changed: [Core] = []
            var added = 0
            for row in rows {
                let k = key(row)
                next[k] = row
                let old = held[k]
                if old == nil { added += 1 }
                if whole || old.map({ !same($0, row) }) ?? true { changed.append(core(row)) }
            }
            // Every held key is still here unless fewer of them came back.
            let removed = whole || held.count + added == next.count ? [] : held.keys.filter { next[$0] == nil }
            held = next
            return !whole && changed.isEmpty && removed.isEmpty ? nil : (changed, removed)
        }
    }

    private var sessions = Table<TreeSession, DcChatSession>(key: \.id, same: ==, core: ChatsIndex.core)
    private var links = Table<TreeSessionIssue, DcSessionLink>(
        key: { "\($0.sessionId)\u{1f}\($0.issueId)" }, same: ==,
        core: { DcSessionLink(sessionId: $0.sessionId, issueId: $0.issueId, sortOrder: $0.sortOrder) }
    )
    private var issues = Table<TreeIssue, DcLinkIssue>(
        key: \.id, same: { $0.identifier == $1.identifier && $0.title == $1.title },
        core: { DcLinkIssue(id: $0.id, identifier: $0.identifier, title: $0.title) }
    )
    private var reads = Table<TreeSessionRead, DcSessionRead>(
        key: \.sessionId, same: ==,
        core: { DcSessionRead(sessionId: $0.sessionId, readAt: $0.readAt, archivedAt: $0.archivedAt) }
    )
    private var prs = Table<PullRequestEntity, DcChatPr>(
        key: \.id,
        same: {
            $0.state == $1.state && $0.teamId == $1.teamId && $0.rootSessionId == $1.rootSessionId
                && $0.basePullRequestId == $1.basePullRequestId
        },
        core: {
            DcChatPr(id: $0.id, teamId: $0.teamId, rootSessionId: $0.rootSessionId, state: $0.state, basePullRequestId: $0.basePullRequestId)
        }
    )
    private var digests = Table<Digest, DcChatDigest>(
        key: \.sessionId, same: ==, core: { DcChatDigest(sessionId: $0.sessionId, digest: $0.text) }
    )
    private var members = Table<(key: String, value: String), DcNamed>(
        key: { $0.key }, same: { $0.value == $1.value }, core: { DcNamed(id: $0.key, name: $0.value) }
    )
    private var devices = Table<(key: String, value: String), DcNamed>(
        key: { $0.key }, same: { $0.value == $1.value }, core: { DcNamed(id: $0.key, name: $0.value) }
    )
    private var viewer: String?
    private var synced = false

    /// Sends what changed since the last call: the core's data version.
    @discardableResult
    public func sync(_ rows: Rows) throws -> Int64 {
        lock.lock()
        defer { lock.unlock() }
        let whole = !synced
        // A failure leaves the core unknown: the next call sends every table whole.
        synced = false
        let version: Int64
        do {
            version = try sessionIndexApply(handle: made(), patch: patch(rows, whole: whole))
        } catch DcError.Stale {
            version = try sessionIndexApply(handle: made(), patch: patch(rows, whole: true))
        }
        synced = true
        return version
    }

    private func patch(_ rows: Rows, whole: Bool) -> DcSessionIndexPatch {
        let viewerChanged = whole || rows.viewer != viewer
        viewer = rows.viewer
        return DcSessionIndexPatch(
            viewer: viewerChanged ? DcViewer(id: rows.viewer) : nil,
            sessions: sessions.diff(rows.sessions, whole: whole).map { DcChatSessionsPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            links: links.diff(rows.links, whole: whole).map { DcSessionLinksPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            issues: issues.diff(rows.issues, whole: whole).map { DcLinkIssuesPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            reads: reads.diff(rows.reads, whole: whole).map { DcSessionReadsPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            pullRequests: prs.diff(rows.pullRequests, whole: whole).map { DcChatPrsPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            digests: digests.diff(rows.digests, whole: whole).map { DcChatDigestsPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            members: members.diff(rows.members.map { ($0.key, $0.value) }, whole: whole)
                .map { DcNamedPatch(reset: whole, rows: $0.rows, removed: $0.removed) },
            devices: devices.diff(rows.devices.map { ($0.key, $0.value) }, whole: whole)
                .map { DcNamedPatch(reset: whole, rows: $0.rows, removed: $0.removed) }
        )
    }

    private static func core(_ s: TreeSession) -> DcChatSession {
        DcChatSession(
            id: s.id, teamId: s.teamId, parentId: s.parentId, rootId: s.rootId, userId: s.userId, status: s.status,
            busy: s.busy, needsInput: s.needsInput,
            blocked: s.blocked.map { DcBlocked(kind: $0.kind, resumeSince: $0.resumeSince) },
            title: s.title, deviceId: s.deviceId, agentId: s.agentId, appId: s.appId,
            createdAt: s.createdAt, updatedAt: s.updatedAt,
            watching: s.watching.map { DcWatch(id: $0.id, kind: $0.kind, subjectId: $0.subjectId, label: $0.label) }
        )
    }

    // MARK: - answers

    private var generation: Int64 = 0
    private var held: [Chats.ChatRow] = []

    /// The Chats list at `nowMs` (`Chats.ChatList`): only the rows that
    /// differ from the last list cross.
    public func chats(view: Chats.ChatListView, nowMs: Int64, utcOffsetMinutes: Int) throws -> Chats.ChatList {
        lock.lock()
        defer { lock.unlock() }
        let list = try sessionIndexChats(handle: made(), query: DcChatsQuery(
            view: view == .archived ? .archived : .list, nowMs: nowMs,
            utcOffsetMinutes: Int32(clamping: utcOffsetMinutes), base: generation
        ))
        var fresh = list.fresh.makeIterator()
        var rows: [Chats.ChatRow] = []
        rows.reserveCapacity(list.keep.count)
        for i in list.keep {
            if i >= 0 {
                rows.append(held[Int(i)])
            } else if let row = fresh.next() {
                rows.append(Self.row(row))
            }
        }
        generation = list.generation
        held = rows
        return Chats.ChatList(rows: rows, archived: Int(list.archived))
    }

    /// The Chats tab's badge and every root's row badge at `nowMs`.
    public func badges(nowMs: Int64) throws -> Badges {
        lock.lock()
        defer { lock.unlock() }
        let b = try sessionIndexBadges(handle: made(), nowMs: nowMs)
        var rows: [String: NavBadges.Value] = Dictionary(minimumCapacity: b.rows.count)
        for row in b.rows { rows[row.sessionId] = Self.badge(row) }
        return Badges(chats: Self.badge(b.chats), rows: rows)
    }

    private static func badge(_ b: DcRowBadge) -> NavBadges.Value {
        b.count > 0 ? NavBadges.Value(count: Int(b.count), tone: b.attention ? .attention : .muted) : .none
    }

    private static func row(_ r: DcChatRow) -> Chats.ChatRow {
        let group: ChatsListGroup.Key = switch r.group {
        case .needsYou: .needsYou
        case .running: .running
        case .recent: .recent
        }
        let lead: Chats.ChatLead = switch r.lead {
        case .needsYou: .needsYou
        case .working: .working
        case .open: .open
        case .merged: .merged
        case .waiting: .waiting
        }
        return Chats.ChatRow(
            sessionId: r.sessionId,
            teamId: r.teamId,
            title: r.title,
            deviceId: r.deviceId,
            group: group.rawValue,
            lead: lead,
            preview: Chats.ChatPreview(kind: previewKind(r.previewKind), text: r.previewText),
            activityAt: r.activityAt,
            time: r.time,
            unreadCount: Int(r.unreadCount),
            needsYou: r.needsYou,
            busy: r.busy,
            word: r.word.map { word -> ChatRowWord in
                switch word {
                case .stack: .stack
                case .readyToMerge: .readyToMerge
                case .merged: .merged
                case .question: .question
                case .wall: .wall
                case .waiting: .waiting
                }
            },
            dim: r.dim,
            waiting: r.waiting,
            wallKind: r.wallKind,
            wallDevice: r.wallDevice
        )
    }

    private static func previewKind(_ kind: DcChatPreviewKind) -> Chats.ChatPreviewKind {
        switch kind {
        case .working: .working
        case .question: .question
        case .plan: .plan
        case .you: .you
        case .member: .member
        case .agent: .agent
        case .picture: .picture
        case .surface: .surface
        case .new: .new
        case .compact: .compact
        case .empty: .empty
        case .locked: .locked
        }
    }
}
