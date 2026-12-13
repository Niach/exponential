import ExpCore
import ExpUI
import Foundation
import GRDB

/// EXP-1291: the session tree as the phone's LISTS read it — ONE observation
/// of the synced `sessions` (their digests, never `messages`) /
/// `session_issues` / `pull_requests` rows, owned by
/// the navigator for its whole lifetime and handed down through the
/// environment, so the Chats tab, its badge and Home's Running band
/// never disagree. Every rule is ExpCore's
/// `SessionTree` (fixture-locked ×4); this model only maps rows and keeps
/// the derived lists.
@MainActor @Observable
final class SessionListsModel {
    /// Every team's chat groups (`partitionChats(teamId: nil)`).
    private(set) var groups: [ChatsListGroup] = []
    /// Every team's agents (`listAgents(teamId: nil)`, NEW-2: the synced
    /// `agents` definitions).
    private(set) var agents: [AgentRow] = []
    /// NEW-2: my chat with each agent (`AgentSettings.agentChatOf`, #EXP-1990:
    /// a team agent's group chat, else the root with its `agent_id` I
    /// started), by agent id; absent = none yet.
    private(set) var agentConversations: [String: String] = [:]
    /// #EXP-1990 (agent-settings.json `groupChat`): the synced agents' group
    /// chat roots (they count for every member in Needs you).
    private(set) var groupChatIds: [String] = []
    /// #EXP-1733: each team's live apps (the synced `apps` rows, trash
    /// hidden), by team id: the Chats list's Apps section.
    private(set) var appsByTeam: [String: [Chats.ChatApp]] = [:]
    /// Home's Running band: my live chats — needs-you first, then running,
    /// each newest activity first.
    private(set) var running: [ChatsListRow] = []
    /// A chat's first linked issue identifier (the row's mono id).
    private(set) var identifiers: [String: String] = [:]
    /// A session's agent CLI (the row's run mark), by session id (EXP-1323:
    /// nested child rows too).
    private(set) var clis: [String: String] = [:]
    /// #EDE-98: each root's chat marks (`Chats.chatMarks`: shared, no key),
    /// by root id: the glyphs after a Chats row's title.
    private(set) var marks: [String: [Chats.ChatMark]] = [:]
    /// EXP-1309: a chat row's quiet word off its pull requests, by root id
    /// (`SessionTree.chatRowWord`): the iPad rail's Recent rows.
    private(set) var words: [String: ChatRowWord] = [:]
    /// #EXP-2553: the Chats list and the badges, the shared core's
    /// (`ChatsIndex`), computed off the main thread.
    private(set) var chats = ChatsAnswer()
    /// EXP-1316: a chat row's device glyph (the ROOT's `device_id` against
    /// the synced devices rows), by root id; absent = no glyph.
    private(set) var devices: [String: ChatRowDevice] = [:]
    /// The first emission landed (before it, lists draw skeleton rows).
    private(set) var loaded = false
    /// EXP-1373 (chats.json): the list inputs — every conversation's digest
    /// back as messages (`Chats.digestMessages`) — `Chats.chatList`'s
    /// `messages`, never a whole transcript.
    private(set) var chatMessages: [TreeMessage] = []
    private(set) var reads: [TreeSessionRead] = []
    /// Every session (the agent bubbles' conversations).
    private(set) var sessions: [TreeSession] = []
    /// Each root's status (the chat menu: live vs ended) and starter.
    private(set) var rootStatus: [String: String] = [:]
    private(set) var rootStarter: [String: String] = [:]
    /// #FEED-191: `NeedsYou.rows`' input off the same rows, by team (its ages
    /// follow the clock, so the fold runs in the view).
    private(set) var needsYouInputs: [String: NeedsYouInput] = [:]
    /// #EXP-2761: the waiting cards this install could not open (no tree
    /// key): the Needs you widget withholds only their rows.
    private(set) var lockedWaitIds: Set<String> = []
    /// #EXP-1714: the synced teams' ids and the viewer: their own rows of an
    /// unsynced (personal) team count in Needs you, in no team.
    private(set) var syncedTeamIds: Set<String> = []
    private(set) var viewerId: String?
    /// #EDE-99: every synced root (its team, starter, title, agent), by id:
    /// what the global search's Chats rows name.
    private(set) var chatRoots: [String: ChatRootEntry] = [:]
    /// #EXP-1990 (chats.json `chatPreview`): every synced member's name by
    /// id: a teammate's line in a chat list reads under their name.
    private(set) var memberNames: [String: String] = [:]

    @ObservationIgnored private var task: Task<Void, Never>?
    /// Bumped by every `apply`/`stop`: what `chatList`'s memo is valid for.
    @ObservationIgnored private var revision = 0
    /// The (view, minute, offset) a list is being computed for off the main thread.
    @ObservationIgnored private var chatListPending: Set<String> = []
    @ObservationIgnored private var needsYouMemo: (key: String, rows: [NeedsYou.Row])?
    @ObservationIgnored private var boundAccountId: String?

    nonisolated init() {}

    /// #FEED-232 (nav-badges.json `chatsCases`): the Chats destination's
    /// count badge (the phone tab, the iPad sidebar row), over every team.
    var chatsBadge: NavBadges.Value { chats.badges.chats }

    /// nav-badges.json `rowCases`: a conversation's badge (a chat, an
    /// agent's or an app's), by its root id.
    func rowBadge(_ rootId: String) -> NavBadges.Value { chats.badges.rows[rootId] ?? .none }

    /// nav-badges.json `assistant`: the dock's disc and the iPad sidebar row.
    var assistantBadge: NavBadges.Value { assistant.map(agentBadge) ?? .none }

    /// The viewer's ONE Assistant: the global one (its personal team never
    /// syncs), else the first of theirs.
    var assistant: AgentRow? {
        let mine = agents.filter(\.assistant)
        return mine.first { !syncedTeamIds.contains($0.teamId) } ?? mine.first
    }

    /// Every team's agents, the viewer's one Assistant first.
    var listedAgents: [AgentRow] {
        (assistant.map { [$0] } ?? []) + agents.filter { !$0.assistant }
    }

    /// #EXP-1990 (agent-settings.json `groupChat.chatCases`): each agent's
    /// chat for the viewer, by agent id.
    nonisolated static func agentConversations(agents: [AgentLike], sessions: [TreeSession], userId: String?) -> [String: String] {
        let roots = sessions.filter { $0.parentId == nil }
        var out: [String: String] = [:]
        for agent in agents {
            if let chat = AgentSettings.agentChatOf(
                agentId: agent.id, groupChatId: agent.groupChatId, sessions: roots, me: userId
            ) {
                out[agent.id] = chat.id
            }
        }
        return out
    }

    private nonisolated static func agentConversations(_ rows: Rows, userId: String?) -> [String: String] {
        agentConversations(agents: rows.agents, sessions: rows.sessions, userId: userId)
    }

    /// #FEED-232 (`rowCases`): an agent row's badge: my conversation's unread
    /// agent messages, at least 1 while it waits on me.
    func agentBadge(_ agent: AgentRow) -> NavBadges.Value {
        agentConversations[agent.agentId].map(rowBadge) ?? .none
    }

    /// The Chats tab's list over every team (#EXP-2553: the core's, off the
    /// main thread). The sync emission brings the list at its minute; a
    /// view, minute or offset it does not hold is computed in the
    /// background and lands as a new `chats` (the held list draws until).
    func chatList(view: Chats.ChatListView, now: Date, utcOffsetMinutes: Int) -> Chats.ChatList {
        // Read either way, so the caller observes it.
        let chats = chats
        let minute = Int64((now.timeIntervalSince1970 / 60).rounded(.down))
        let key = ChatsAnswer.key(view, minute: minute, utcOffsetMinutes: utcOffsetMinutes)
        let held = chats.lists[view]
        if held?.key == key || chats.index == nil { return held?.list ?? Chats.ChatList(rows: []) }
        let pending = "\(revision)|\(key)"
        if chatListPending.insert(pending).inserted {
            let index = chats.index, revision = revision
            Task.detached(priority: .userInitiated) { [weak self] in
                let list = index.flatMap { index in
                    try? index.chats(view: view, nowMs: minute * 60_000, utcOffsetMinutes: utcOffsetMinutes)
                }
                await self?.landChatList(list, view: view, key: key, revision: revision, pending: pending)
            }
        }
        return held?.list ?? Chats.ChatList(rows: [])
    }

    private func landChatList(_ list: Chats.ChatList?, view: Chats.ChatListView, key: String, revision: Int, pending: String) {
        chatListPending.remove(pending)
        // A newer sync emission brought its own lists.
        guard let list, revision == self.revision else { return }
        chats.lists[view] = ChatsAnswer.Keyed(key: key, list: list)
    }

    /// A root's row in the chat groups.
    func chatRow(_ rootId: String) -> ChatsListRow? {
        for group in groups {
            if let row = group.rows.first(where: { $0.sessionId == rootId }) { return row }
        }
        return nil
    }

    /// #EDE-99 (search-list.json `globalChatRows`): every synced root I can
    /// see, titled as the chat list titles them.
    var searchRoots: [String: SearchList.GlobalChatRoot] {
        chatRoots.mapValues { SearchList.GlobalChatRoot(title: $0.title, agent: $0.agent) }
    }

    /// nav-badges.json NEEDS YOU: THE rows over every member team and the
    /// Assistant's home (#EXP-1714: the viewer's own of an unsynced team) in
    /// ONE read (an ask mirrored into the Assistant's chat is its origin's
    /// row), newest first; the PR rows fold per team (its merge mode, its
    /// owners).
    func needsYou(me: String?, now: Date) -> [NeedsYou.Row] {
        // Read either way, so the caller observes them.
        let inputs = needsYouInputs, synced = syncedTeamIds, starters = rootStarter, groups = groupChatIds
        let key = "\(revision)|\(me ?? "")|\(Int(now.timeIntervalSince1970 / 60))"
        if let needsYouMemo, needsYouMemo.key == key { return needsYouMemo.rows }
        func rows(_ input: NeedsYouInput) -> [NeedsYou.Row] {
            NeedsYou.rows(
                now: now.timeIntervalSince1970 * 1000,
                me: me,
                sessions: input.sessions,
                messages: input.messages,
                pullRequests: input.pullRequests,
                mergeMode: input.mergeMode,
                owner: me.map { input.owners.contains($0) } ?? false,
                groupChatIds: groups
            )
        }
        var decisions = NeedsYouInput()
        var out: [NeedsYou.Row] = []
        for teamId in inputs.keys.sorted() {
            guard var input = inputs[teamId] else { continue }
            if !synced.isEmpty, !synced.contains(teamId) {
                input.sessions.removeAll { starters[$0.rootId] != me }
            }
            decisions.sessions += input.sessions
            decisions.messages += input.messages
            guard !input.pullRequests.isEmpty else { continue }
            input.messages = []
            out += rows(input)
        }
        out = (rows(decisions) + out).sorted { $0.createdAt > $1.createdAt }
        // #EXP-2293 (needs-you.json): a plan row's meta = decision-card
        // `decisionCountsLine` over the digest's page and question counts.
        let plans = Dictionary(
            inputs.values.flatMap(\.messages).compactMap { message -> (String, String)? in
                guard let card = message.card, card.kind == "plan" else { return nil }
                return (message.id, DecisionCard.countsLine(
                    pageCount: card.pageCount, questionCount: card.questionCount ?? card.questions.count
                ))
            },
            uniquingKeysWith: { a, _ in a }
        )
        out = out.map { row in
            guard row.kind == .plan, row.meta.isEmpty, let meta = plans[row.messageId], !meta.isEmpty else { return row }
            return NeedsYou.Row(
                messageId: row.messageId, sessionId: row.sessionId, rootId: row.rootId, kind: row.kind,
                opens: row.opens, title: row.title, chat: row.chat, meta: meta, age: row.age,
                createdAt: row.createdAt, actions: row.actions, number: row.number
            )
        }
        needsYouMemo = (key, out)
        return out
    }

    /// nav-badges.json `needsYouCases`: the total (the entry, the app icon)
    /// and each synced team's share. `installs` = the installs waiting for
    /// this install's approval.
    func needsYouCounts(me: String?, now: Date, installs: Int = 0) -> NavBadges.NeedsYouCounts {
        let rows = needsYou(me: me, now: now)
        let teamOf = Dictionary(sessions.map { ($0.id, $0.teamId) }, uniquingKeysWith: { a, _ in a })
        return NavBadges.needsYouCounts(
            rows: rows.map { teamOf[$0.sessionId] }, teams: Array(syncedTeamIds), installs: installs
        )
    }

    /// (Re)binds to an account's pool; a no-op while already bound to it.
    func bind(accountId: String, userId: String?, db: DatabaseManager) {
        guard boundAccountId != accountId || task == nil else { return }
        stop()
        boundAccountId = accountId
        guard let reads = try? db.sharedReads(forAccountId: accountId) else { return }
        // #EXP-2553: the Chats list's core index lives with the read (made
        // and called only in `derive`, off the main actor).
        let index = ChatsIndex()
        // EXP-1358: `derive` runs off the main actor (this model is
        // `@MainActor`, so the loop below is), and an emission equal to the
        // last one is dropped (by the shared read) before it can re-render
        // the Chats tab, the tab bar and Home. #ERR-26: the account's ONE
        // shared read (every navigator's model shares it), re-read at most
        // once a second while the sync writes; the raw rows (every session's
        // digest) live only for the derive.
        let read = reads.shared("sessionLists:\(userId ?? "")", tables: Self.tables) { writer in
            Self.derive(try await writer.read { try Self.read($0) }, userId: userId, index: index)
        }
        task = Task { [weak self] in
            for await derived in read.values() {
                self?.apply(derived)
            }
        }
    }

    func stop() {
        revision += 1
        task?.cancel()
        task = nil
        boundAccountId = nil
        groups = []
        agents = []
        agentConversations = [:]
        groupChatIds = []
        appsByTeam = [:]
        running = []
        identifiers = [:]
        clis = [:]
        marks = [:]
        words = [:]
        chats = ChatsAnswer()
        devices = [:]
        chatMessages = []
        reads = []
        sessions = []
        rootStatus = [:]
        rootStarter = [:]
        needsYouInputs = [:]
        lockedWaitIds = []
        syncedTeamIds = []
        viewerId = nil
        chatRoots = [:]
        memberNames = [:]
        loaded = false
    }

    // MARK: - Rows

    private struct Rows: Sendable {
        var sessions: [TreeSession]
        var sessionIssues: [TreeSessionIssue]
        var issues: [TreeIssue]
        var messages: [TreeMessage]
        var reads: [TreeSessionRead]
        var clis: [String: String]
        var marks: [String: [Chats.ChatMark]]
        var pullRequests: [PullRequestEntity]
        var deviceRows: [DeviceEntity]
        var agents: [AgentLike]
        var apps: [AppEntity]
        /// #EXP-1710: each team's merge mode and its owners (Needs you's
        /// stuck rows and the approval-only ready rows).
        var mergeModes: [String: String] = [:]
        var owners: [String: Set<String>] = [:]
        var memberNames: [String: String] = [:]
        /// Every session's digest cell, sealed entries opened (`ChatsIndex.digestText`).
        var digests: [ChatsIndex.Digest] = []
    }

    private struct Derived: Sendable, Equatable {
        var groups: [ChatsListGroup]
        var agents: [AgentRow]
        var agentConversations: [String: String]
        var groupChatIds: [String]
        var appsByTeam: [String: [Chats.ChatApp]]
        var running: [ChatsListRow]
        var identifiers: [String: String]
        var clis: [String: String]
        var marks: [String: [Chats.ChatMark]]
        var words: [String: ChatRowWord]
        var chats: ChatsAnswer
        var devices: [String: ChatRowDevice]
        var chatMessages: [TreeMessage]
        var reads: [TreeSessionRead]
        var sessions: [TreeSession]
        var rootStatus: [String: String]
        var rootStarter: [String: String]
        var needsYouInputs: [String: NeedsYouInput]
        var lockedWaitIds: Set<String>
        var syncedTeamIds: Set<String>
        var viewerId: String?
        var chatRoots: [String: ChatRootEntry]
        var memberNames: [String: String]
    }

    private func apply(_ derived: Derived) {
        revision += 1
        groups = derived.groups
        agents = derived.agents
        agentConversations = derived.agentConversations
        groupChatIds = derived.groupChatIds
        appsByTeam = derived.appsByTeam
        running = derived.running
        identifiers = derived.identifiers
        clis = derived.clis
        marks = derived.marks
        words = derived.words
        // Another view's list (the Archived page) keeps drawing until its
        // recompute over the new rows lands (an empty key never matches).
        var next = derived.chats
        if next.index === chats.index {
            for (view, held) in chats.lists where next.lists[view] == nil {
                next.lists[view] = ChatsAnswer.Keyed(key: "", list: held.list)
            }
        }
        chats = next
        devices = derived.devices
        chatMessages = derived.chatMessages
        reads = derived.reads
        sessions = derived.sessions
        rootStatus = derived.rootStatus
        rootStarter = derived.rootStarter
        needsYouInputs = derived.needsYouInputs
        lockedWaitIds = derived.lockedWaitIds
        syncedTeamIds = derived.syncedTeamIds
        viewerId = derived.viewerId
        chatRoots = derived.chatRoots
        memberNames = derived.memberNames
        loaded = true
    }

    /// What `read` reads (a change to any re-reads).
    nonisolated private static let tables = [
        "sessions", "session_issues", "issues", "session_reads", "pull_requests", "devices",
        "agents", "apps", "teams", "team_members", "users",
    ]

    /// The whole session table (the shape already scopes it to what I may
    /// read), the root links, their issues, and every conversation's digest
    /// messages (the `SessionTitle` first-prompt rung, the previews, the
    /// waiting asks and the agent times — never a whole transcript).
    nonisolated private static func read(_ db: Database) throws -> Rows {
        let sessions = try SessionEntity.fetchAll(db)
        let links = try SessionIssueEntity.order(Column("sort_order")).fetchAll(db)
        let issueIds = Array(Set(links.map(\.issueId)))
        let issues = issueIds.isEmpty
            ? []
            : try IssueEntity.filter(issueIds.contains(Column("id"))).fetchAll(db)
        // Session e4a04d22 (chats.json LIST DATA): the lists never read a
        // transcript — each session's server-kept digest (#EXP-1730:
        // `sessions.digest`), turned back into messages
        // (`Chats.digestMessages`, `digestCases`), stands in for them, so
        // this observation never tracks `messages`.
        let digestMessages = sessions.flatMap { session -> [TreeMessage] in
            guard let digest = session.digest else { return [] }
            return Chats.digestMessages(sessionId: session.id, digest: digest, rootId: session.rootId)
        }
        return Rows(
            sessions: sessions.map { TreeSession(sessionRow: $0) },
            sessionIssues: links.map { TreeSessionIssue(sessionIssueRow: $0) },
            issues: issues.map { TreeIssue(issueRow: $0) },
            messages: digestMessages,
            reads: try SessionReadEntity.fetchAll(db).map { TreeSessionRead(sessionReadRow: $0) },
            clis: Dictionary(
                sessions.map { ($0.id, $0.cli ?? "") },
                uniquingKeysWith: { a, _ in a }
            ),
            marks: Dictionary(
                sessions.filter { $0.parentId == nil }.map {
                    ($0.id, Chats.chatMarks(shared: $0.shared, sealEpoch: $0.sealEpoch))
                },
                uniquingKeysWith: { a, _ in a }
            ),
            pullRequests: try PullRequestEntity.fetchAll(db),
            deviceRows: try DeviceEntity.fetchAll(db),
            agents: try AgentDefinitionEntity.fetchAll(db).map(AgentLike.init),
            apps: try AppEntity.filter(Column("deleted_at") == nil).fetchAll(db),
            mergeModes: Dictionary(
                try TeamEntity.fetchAll(db).map { ($0.id, $0.mergeMode) }, uniquingKeysWith: { a, _ in a }
            ),
            owners: Dictionary(
                grouping: try TeamMemberEntity.filter(Column("role") == "owner").fetchAll(db), by: \.teamId
            ).mapValues { Set($0.map(\.userId)) },
            memberNames: Dictionary(
                try UserEntity.fetchAll(db).compactMap { user in
                    user.name.flatMap { $0.isEmpty ? nil : (user.id, $0) }
                },
                uniquingKeysWith: { a, _ in a }
            ),
            digests: sessions.map { ChatsIndex.Digest(sessionId: $0.id, text: ChatsIndex.digestText($0.digest, rootId: $0.rootId)) }
        )
    }

    nonisolated private static func derive(_ rows: Rows, userId: String?, index: ChatsIndex) -> Derived {
        let groups = SessionTree.partitionChats(
            sessions: rows.sessions,
            sessionIssues: rows.sessionIssues,
            issues: rows.issues,
            messages: rows.messages,
            teamId: nil,
            reads: rows.reads,
            // NEW-1: the clock the Recent window reads (#EXP-1461: every
            // row is a root).
            now: ISO8601DateFormatter().string(from: Date())
        )
        // Roots holding a live session of mine (any depth of the tree).
        let mine = Set(rows.sessions.filter {
            $0.userId == userId && $0.status != DomainContract.sessionStatusEnded
        }.map(\.rootId))
        let running = groups
            .filter { $0.key != .recent }
            .flatMap(\.rows)
            .filter { mine.contains($0.sessionId) }
        let identifierById = Dictionary(
            rows.issues.map { ($0.id, $0.identifier) }, uniquingKeysWith: { a, _ in a }
        )
        var identifiers: [String: String] = [:]
        // `sessionIssues` arrive in link order: the first link per root wins.
        for link in rows.sessionIssues where identifiers[link.sessionId] == nil {
            if let identifier = identifierById[link.issueId], !identifier.isEmpty {
                identifiers[link.sessionId] = identifier
            }
        }
        // A stack edge may cross chats, never teams.
        let prsByTeam = Dictionary(grouping: rows.pullRequests, by: \.teamId)
        let prsByRoot = Dictionary(grouping: rows.pullRequests.filter { $0.rootSessionId != nil }) {
            $0.rootSessionId ?? ""
        }
        // The rail's word (its Recent rows keep a stack, ready to merge or a
        // wall; `waiting` never outranks those, so it is not computed here:
        // the Chats list's rows carry their own, `ChatsIndex`).
        var words: [String: ChatRowWord] = [:]
        for row in groups.flatMap(\.rows) {
            words[row.sessionId] = SessionTree.chatRowWord(
                busy: row.busy,
                needsYou: row.needsYou,
                prs: prsByRoot[row.sessionId] ?? [],
                teamPrs: prsByTeam[row.teamId] ?? [],
                wall: row.wall != nil
            )
        }
        // The root's device row (the starter's own first, like the session
        // view's host row); an unknown or invisible device draws nothing.
        let deviceRowsById = Dictionary(grouping: rows.deviceRows, by: \.deviceId)
        let starters = Dictionary(
            rows.sessions.map { ($0.id, $0.userId) }, uniquingKeysWith: { a, _ in a }
        )
        var devices: [String: ChatRowDevice] = [:]
        for row in groups.flatMap(\.rows) {
            guard let deviceId = row.deviceId, let candidates = deviceRowsById[deviceId] else { continue }
            guard let device = candidates.first(where: { $0.userId == starters[row.sessionId] }) ?? candidates.first
            else { continue }
            devices[row.sessionId] = ChatRowDevice(
                icon: DeviceIconDisplay.iconName(for: device),
                name: device.label
            )
        }
        // #EXP-2553: the Chats list and the badges, the core's.
        let now = Date()
        let nowMs = Int64((now.timeIntervalSince1970 * 1000).rounded(.down))
        let utcOffsetMinutes = Chats.currentUtcOffsetMinutes(at: now)
        // A core failure (a bug: a panic caught at the boundary) keeps an
        // empty list rather than the app.
        let chats = (try? { () throws -> ChatsAnswer in
            try index.sync(ChatsIndex.Rows(
                sessions: rows.sessions, links: rows.sessionIssues, issues: rows.issues, reads: rows.reads,
                pullRequests: rows.pullRequests, digests: rows.digests, members: rows.memberNames,
                devices: Dictionary(
                    rows.deviceRows.filter { !$0.label.isEmpty }.map { ($0.deviceId, $0.label) }, uniquingKeysWith: { a, _ in a }
                ),
                viewer: userId
            ))
            let list = try index.chats(view: .list, nowMs: nowMs, utcOffsetMinutes: utcOffsetMinutes)
            return ChatsAnswer(
                index: index,
                lists: [.list: ChatsAnswer.Keyed(
                    key: ChatsAnswer.key(.list, minute: nowMs / 60_000, utcOffsetMinutes: utcOffsetMinutes), list: list
                )],
                badges: try index.badges(nowMs: nowMs)
            )
        }()) ?? ChatsAnswer(index: index)
        return Derived(
            groups: groups,
            agents: SessionTree.listAgents(
                agents: rows.agents, sessions: rows.sessions, teamId: nil, me: userId
            ),
            agentConversations: Self.agentConversations(rows, userId: userId),
            groupChatIds: rows.agents.compactMap { ($0.groupChatId ?? "").isEmpty ? nil : $0.groupChatId }.sorted(),
            appsByTeam: Dictionary(grouping: rows.apps, by: \.teamId).mapValues { apps in
                apps.map {
                    Chats.ChatApp(appId: $0.id, slug: $0.slug, name: $0.name, icon: $0.icon, color: $0.color, agentId: $0.agentId)
                }
            },
            running: running,
            identifiers: identifiers,
            clis: rows.clis,
            marks: rows.marks,
            words: words,
            chats: chats,
            devices: devices,
            chatMessages: rows.messages,
            reads: rows.reads,
            sessions: rows.sessions,
            rootStatus: Dictionary(
                rows.sessions.filter { $0.parentId == nil }.map { ($0.id, $0.status) },
                uniquingKeysWith: { a, _ in a }
            ),
            rootStarter: Dictionary(
                rows.sessions.filter { $0.parentId == nil }.map { ($0.id, $0.userId) },
                uniquingKeysWith: { a, _ in a }
            ),
            needsYouInputs: needsYouInputs(rows),
            lockedWaitIds: Set(rows.messages.filter(\.isLocked).map(\.id)),
            // #EXP-1714: `mergeModes` is keyed by every synced `teams` row.
            syncedTeamIds: Set(rows.mergeModes.keys),
            viewerId: userId,
            chatRoots: chatRoots(rows),
            memberNames: rows.memberNames
        )
    }

    /// #EDE-99: every root as the global search names it: an agent's
    /// conversation by its agent, any other by THE session title.
    nonisolated private static func chatRoots(_ rows: Rows) -> [String: ChatRootEntry] {
        let roots = rows.sessions.filter { $0.parentId == nil }
        let titles = SessionTitle.titles(roots, sessionIssues: rows.sessionIssues, issues: rows.issues, messages: rows.messages)
        let agentNames = Dictionary(rows.agents.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        var out: [String: ChatRootEntry] = [:]
        for root in roots {
            let agentId = (root.agentId ?? "").isEmpty ? nil : root.agentId
            out[root.id] = ChatRootEntry(
                teamId: root.teamId, userId: root.userId,
                title: agentId.flatMap { agentNames[$0] } ?? titles[root.id] ?? root.title ?? SessionTitle.Copy.untitled,
                agent: agentId != nil
            )
        }
        return out
    }

    /// #FEED-191: the fold's input per team, web `useNeedsYou`'s: a session is
    /// named by THE session title, an agent conversation by its agent; only
    /// the digests' waiting kinds.
    nonisolated private static func needsYouInputs(_ rows: Rows) -> [String: NeedsYouInput] {
        let titles = SessionTitle.titles(
            rows.sessions, sessionIssues: rows.sessionIssues, issues: rows.issues, messages: rows.messages
        )
        let agentNames = Dictionary(rows.agents.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        let teamOf = Dictionary(rows.sessions.map { ($0.id, $0.teamId) }, uniquingKeysWith: { a, _ in a })
        var inputs: [String: NeedsYouInput] = [:]
        for session in rows.sessions {
            inputs[session.teamId, default: NeedsYouInput()].sessions.append(NeedsYou.SessionInput(
                id: session.id,
                rootId: session.rootId,
                name: session.agentId.flatMap { agentNames[$0] } ?? titles[session.id] ?? session.title ?? "",
                status: session.status,
                agentId: session.agentId,
                userId: session.userId,
                busy: session.busy
            ))
        }
        for message in rows.messages where ["plan", "question", "ask"].contains(message.card?.kind ?? "") {
            guard let teamId = teamOf[message.sessionId] else { continue }
            inputs[teamId, default: NeedsYouInput()].messages.append(NeedsYou.MessageInput(
                id: message.id,
                sessionId: message.sessionId,
                authorSessionId: message.authorSessionId,
                body: message.body,
                createdAt: message.createdAt,
                answeredAt: message.answeredAt,
                card: message.card
            ))
        }
        // #EXP-1710 (merge-train.json OFFLINE SINCE): the opener = the PR's
        // `sessionId` session, else its root; ExpCore's `offlineSince` reads
        // its device row (THE presence + `last_seen_at`). An opener without a
        // device = nil; an UNKNOWN last-seen (no device row synced, or none
        // recorded) = the PR's `updatedAt`, never online.
        let sessionDevice = Dictionary(
            rows.sessions.compactMap { s in s.deviceId.map { (s.id, (device: $0, user: s.userId)) } },
            uniquingKeysWith: { a, _ in a }
        )
        let devicesById = Dictionary(grouping: rows.deviceRows, by: \.deviceId)
        let clock = Date()
        func offlineSince(_ pr: PullRequestEntity) -> String? {
            let link = (pr.sessionId ?? pr.rootSessionId).flatMap { sessionDevice[$0] }
            let candidates = link.flatMap { devicesById[$0.device] } ?? []
            let device = candidates.first(where: { $0.userId == link?.user }) ?? candidates.first
            return MergeTrain.offlineSince(
                opener: link != nil,
                device: device.map {
                    MergeTrain.OpenerDevice(
                        online: DeviceLiveness.isOnline(lastSeenAt: $0.lastSeenAt, now: clock),
                        lastSeenAt: $0.lastSeenAt
                    )
                },
                updatedAt: pr.updatedAt
            )
        }
        for (teamId, mode) in rows.mergeModes {
            inputs[teamId, default: NeedsYouInput()].mergeMode = mode
        }
        for (teamId, owners) in rows.owners {
            inputs[teamId, default: NeedsYouInput()].owners = owners
        }
        for pr in rows.pullRequests {
            inputs[pr.teamId, default: NeedsYouInput()].pullRequests.append(NeedsYou.PullRequestInput(
                id: pr.id,
                rootSessionId: pr.rootSessionId,
                number: pr.number,
                title: pr.title ?? "",
                state: pr.state,
                checksState: pr.checksState,
                basePullRequestId: pr.basePullRequestId,
                createdAt: pr.createdAt,
                mergeState: pr.mergeState,
                mergeWait: pr.mergeWait,
                mergeHold: pr.mergeHold,
                deviceOfflineSince: offlineSince(pr)
            ))
        }
        return inputs
    }
}

/// #FEED-191: one team's `NeedsYou.rows` input.
struct NeedsYouInput: Equatable, Sendable {
    var sessions: [NeedsYou.SessionInput] = []
    var messages: [NeedsYou.MessageInput] = []
    var pullRequests: [NeedsYou.PullRequestInput] = []
    /// #EXP-1710: the team's merge mode (nil = not synced yet) and owners.
    var mergeMode: String?
    var owners: Set<String> = []
}

/// EXP-1316: a chat row's trailing device glyph (`DeviceIconDisplay`) and
/// its accessibility label (the device's name).
struct ChatRowDevice: Equatable, Sendable {
    let icon: String
    let name: String
}

/// #EXP-2553: the Chats list (per view, with the minute and offset it was
/// computed for) and the badges, off the core's index.
struct ChatsAnswer: Equatable, Sendable {
    struct Keyed: Equatable, Sendable {
        let key: String
        let list: Chats.ChatList
    }

    /// The read's index (nil = not bound).
    var index: ChatsIndex?
    var lists: [Chats.ChatListView: Keyed] = [:]
    var badges = ChatsIndex.Badges()

    static func key(_ view: Chats.ChatListView, minute: Int64, utcOffsetMinutes: Int) -> String {
        "\(view.rawValue)|\(minute)|\(utcOffsetMinutes)"
    }

    static func == (a: ChatsAnswer, b: ChatsAnswer) -> Bool {
        a.index === b.index && a.lists == b.lists && a.badges == b.badges
    }
}

/// #EDE-99: one synced root as the global search's Chats rows read it.
struct ChatRootEntry: Equatable, Sendable {
    let teamId: String
    let userId: String?
    let title: String
    let agent: Bool
}
