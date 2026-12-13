import ExpCore
import ExpUI
import Foundation
import GRDB

/// EXP-1295: the Chat screen's synced inputs — ONE observation over the
/// root's digest (`ChatRows.signature`, #EXP-1380), the rows re-read and
/// the view rebuilt off the main actor only when it moved, plus the 1 s
/// clock the session cards' elapsed reads. The root
/// arrives through the `sessions` shape; until it does the screen shows its
/// skeleton, and a root that never arrives (or vanishes) is `missing`.
@MainActor @Observable
final class ChatScreenModel {
    private(set) var rows: ChatRows?
    private(set) var missing = false
    private(set) var now = Date()
    /// EXP-1358: the chat view, built ONCE per emission and per clock
    /// tick. It was a computed property, and the screen read it four or five
    /// times per body pass (every message's card re-parsed each time).
    private(set) var view: SessionChatView?
    /// Issue ids already on screen when the screen first drew them — an
    /// issue linked AFTER that fades into the strip with a ring once.
    private(set) var seenIssueIds: Set<String>?
    /// #EXP-2744: the tree's children are still loading (`SessionChildren`):
    /// the Sessions tab shows its placeholder rows under the ones here.
    private(set) var treeLoading = false

    let rootId: String
    private let accountId: String
    private let db: DatabaseManager
    @ObservationIgnored private var observationTask: Task<Void, Never>?
    @ObservationIgnored private var clockTask: Task<Void, Never>?
    @ObservationIgnored private var missingTask: Task<Void, Never>?
    /// #PERF-9: the first snapshot, read BESIDE the first digest.
    @ObservationIgnored private var firstTask: Task<Void, Never>?
    /// The digest observation has delivered: its snapshots rule from here.
    @ObservationIgnored private var digestSeen = false
    /// #EXP-1380: the chat's message limit widened (Load earlier): reload.
    @ObservationIgnored private var limitObserver: NSObjectProtocol?
    @ObservationIgnored private var treeTask: Task<Void, Never>?
    @ObservationIgnored private var treeLoaded = false

    init(rootId: String, accountId: String, db: DatabaseManager) {
        self.rootId = rootId
        self.accountId = accountId
        self.db = db
    }

    func start() {
        // #PERF-9: the root's stored feed tail is read beside the snapshot.
        StoredTailReads.start(accountId: accountId, sessionId: rootId, db: db)
        startObserving()
        loadTree()
        if limitObserver == nil {
            let rootId = rootId
            limitObserver = NotificationCenter.default.addObserver(
                forName: Chats.MessageLimits.changed, object: nil, queue: .main
            ) { [weak self] note in
                guard (note.object as? String) == rootId else { return }
                MainActor.assumeIsolated { self?.restartObserving() }
            }
        }
        guard clockTask == nil else { return }
        // #EXP-1380 PERF: the clock ticks only while a session of the chat
        // is live, and a tick re-reads the live cards' elapsed alone (the
        // session cards and the suggested tasks' started items)
        // (`ChatRows.ticked`): nothing is rebuilt, and a tick that moves
        // no caption publishes nothing. The Working… line keeps its own
        // timeline (`WorkingIndicatorRow`).
        clockTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled, let self else { return }
                if self.rows?.sessions.contains(where: \.isLive) == true { self.tick() }
            }
        }
    }

    func stop() {
        observationTask?.cancel()
        observationTask = nil
        firstTask?.cancel()
        firstTask = nil
        if let limitObserver { NotificationCenter.default.removeObserver(limitObserver) }
        limitObserver = nil
        clockTask?.cancel()
        clockTask = nil
        missingTask?.cancel()
        missingTask = nil
        treeTask?.cancel()
        treeTask = nil
        treeLoading = false
    }

    /// #EXP-2744: the tree's children (ended ones included) load when the
    /// chat opens; the stream keeps them current from there.
    private func loadTree() {
        guard !treeLoaded, treeTask == nil else { return }
        treeLoading = true
        let accountId = accountId
        let rootId = rootId
        treeTask = Task { [weak self] in
            let done = await SessionChildren.shared.openTree(accountId: accountId, sessionId: rootId)
            guard !Task.isCancelled, let self else { return }
            self.treeLoaded = done
            self.treeLoading = false
            self.treeTask = nil
        }
    }

    /// A widened message limit is a new snapshot: the observation's first
    /// emission re-reads the root at the new limit.
    private func restartObserving() {
        observationTask?.cancel()
        observationTask = nil
        startObserving()
    }

    func isFresh(issueId: String) -> Bool {
        guard let seenIssueIds else { return false }
        return !seenIssueIds.contains(issueId)
    }

    /// #EXP-1380: the observation tracks the root's DIGEST
    /// (`ChatRows.signature`), not the snapshot: an unrelated write (any
    /// other chat's message, another team's PR) re-reads a few aggregates
    /// and stops at `removeDuplicates`. A real change loads the snapshot
    /// and builds the view OFF the main actor; the main actor only swaps
    /// them in.
    private func startObserving() {
        guard observationTask == nil, let pool = try? db.pool(forAccountId: accountId) else { return }
        let rootId = rootId
        let observation = ValueObservation
            .tracking { db in try ChatRows.signature(db: db, rootId: rootId) }
            .removeDuplicates()
        // #PERF-9 (large chats' cold open): the digest is a whole-root scan
        // (~250 ms on an 8k-message chat), and the snapshot used to wait for
        // it. The first snapshot is read beside it instead (`prefetch`, which
        // the digest's first snapshot reuses when nothing moved).
        if rows == nil, firstTask == nil {
            digestSeen = false
            firstTask = Task { [weak self] in
                let limit = Chats.MessageLimits.shared.limit(rootId)
                guard let rows = await ChatRowsLoads.shared.prefetch(pool: pool, rootId: rootId, limit: limit) else { return }
                let snapshot = await Task.detached(priority: .userInitiated) {
                    let now = Date()
                    return (rows, rows.view(now: now), now)
                }.value
                guard !Task.isCancelled, let self, !self.digestSeen, self.rows == nil else { return }
                self.apply(snapshot)
            }
        }
        observationTask = Task { [weak self] in
            while !Task.isCancelled {
                do {
                    for try await signature in observation.values(in: pool) {
                        guard signature != nil else {
                            self?.digestSeen = true
                            self?.apply(nil)
                            continue
                        }
                        let snapshot = try await Self.snapshot(pool: pool, rootId: rootId, signature: signature)
                        guard !Task.isCancelled else { return }
                        self?.digestSeen = true
                        self?.apply(snapshot)
                    }
                    return
                } catch is CancellationError {
                    return
                } catch {
                    try? await Task.sleep(for: .seconds(1))
                }
            }
        }
    }

    /// The snapshot and its view, read and built off the main actor.
    nonisolated private static func snapshot(
        pool: DatabasePool, rootId: String, signature: String?
    ) async throws -> (rows: ChatRows, view: SessionChatView, now: Date)? {
        let limit = Chats.MessageLimits.shared.limit(rootId)
        guard let rows = try await ChatRowsLoads.shared.load(
            pool: pool, rootId: rootId, signature: signature, limit: limit
        ) else {
            return nil
        }
        return await Task.detached(priority: .userInitiated) {
            let now = Date()
            return (rows, rows.view(now: now), now)
        }.value
    }

    /// The clock: the live cards' elapsed move (session cards, started
    /// suggestions), nothing else.
    private func tick() {
        guard let rows, let view else { return }
        let now = Date()
        guard let next = rows.ticked(view, now: now) else { return }
        self.now = now
        self.view = next
    }

    private func apply(_ snapshot: (rows: ChatRows, view: SessionChatView, now: Date)?) {
        guard let snapshot else {
            // Not synced yet, or gone: a grace period before the empty state.
            if rows != nil {
                rows = nil
                view = nil
                missing = true
            } else if missingTask == nil {
                missingTask = Task { [weak self] in
                    try? await Task.sleep(for: .seconds(6))
                    guard !Task.isCancelled, let self, self.rows == nil else { return }
                    self.missing = true
                }
            }
            return
        }
        missingTask?.cancel()
        missingTask = nil
        missing = false
        let next = snapshot.rows
        if seenIssueIds == nil { seenIssueIds = Set(next.issues.map(\.id)) }
        rows = next
        now = snapshot.now
        // An equal view (a write that moved nothing on screen) is not
        // re-published.
        if view != snapshot.view { view = snapshot.view }
    }
}

extension SessionChatView {
    /// The same view over other rows (the clock's elapsed patch).
    func replacingRows(_ rows: [SessionChatRow]) -> SessionChatView {
        SessionChatView(
            rootId: rootId, title: title, isPrivate: isPrivate, focusId: focusId, tabs: tabs, rows: rows,
            composer: composer, live: live, liveSessionId: liveSessionId, busy: busy, needsYou: needsYou,
            mainSessionId: mainSessionId
        )
    }
}
