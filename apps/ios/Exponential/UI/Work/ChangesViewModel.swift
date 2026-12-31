import ExpCore
import GRDB
import SwiftUI

/// One pull request's changed files (EXP-34/952; EXP-1295: a `pull_requests`
/// row, never the issue's PR columns, which are gone). Observes the synced
/// row, so the files re-load when the PR's head or state moves, and loads them
/// through `pullRequests.files`.
@MainActor @Observable
final class ChangesViewModel {
    enum LoadState {
        case loading
        case failed(String)
        /// EXP-895: the SHARED diff model — every Changes surface on every
        /// client renders `Diff.File` and nothing else.
        case loaded([Diff.File])
    }

    let pullRequestId: String
    private(set) var pullRequest: PullRequestEntity?
    private(set) var load: LoadState = .loading
    /// #EXP-2975: the reader's viewed marks over the loaded files.
    private(set) var marks = DiffViewed.Marks()

    /// The loaded files, or nil while the fetch is out / failed.
    var loadedFiles: [Diff.File]? {
        if case let .loaded(files) = load { return files }
        return nil
    }

    /// The commit the loaded files are of (nil = unknown).
    private(set) var loadedHead: String?

    /// Why the last load failed.
    var failure: String? {
        if case let .failed(message) = load { return message }
        return nil
    }

    private let accountId: String
    private let db: DatabaseManager
    private let pullRequestsApi: PullRequestsApi

    private var observationTask: Task<Void, Never>?
    private var changedTask: Task<Void, Never>?
    /// The head + state the files were last loaded for; a change re-fetches.
    private var loadedKey: String?
    /// The latest read; an older answer is dropped.
    private var readSeq = 0
    /// One write at a time, so a mark and its undo land in the order pressed.
    private var lastWrite: Task<Void, Never>?

    init(
        accountId: String,
        pullRequestId: String,
        db: DatabaseManager,
        pullRequestsApi: PullRequestsApi
    ) {
        self.accountId = accountId
        self.pullRequestId = pullRequestId
        self.db = db
        self.pullRequestsApi = pullRequestsApi
    }

    func startObserving() {
        stopObserving() // restartable: the host re-arms on every appear
        // Covered meanwhile: an approval was refused, or another view of this
        // PR showed another commit.
        if outOfDate { reload() }
        changedTask = Task { [weak self, pullRequestId] in
            for await note in NotificationCenter.default.notifications(named: ApprovalHead.changed)
                .map({ $0.object as? String }) where note == pullRequestId {
                guard let self else { return }
                if self.outOfDate { self.reload() }
            }
        }
        guard let pool = try? db.pool(forAccountId: accountId) else { return }
        let id = pullRequestId
        let observation = ValueObservation.tracking { db in
            try PullRequestEntity.fetchOne(db, key: id)
        }
        observationTask = Task { [weak self] in
            do {
                for try await row in observation.values(in: pool) {
                    guard let self, let row else { continue }
                    self.pullRequest = row
                    let key = "\(row.base)|\(row.head)|\(row.state)|\(row.checksState)"
                    if key != self.loadedKey {
                        self.loadedKey = key
                        Task { await self.refresh() }
                    }
                }
            } catch {}
        }
    }

    func stopObserving() {
        observationTask?.cancel()
        observationTask = nil
        changedTask?.cancel()
        changedTask = nil
    }

    /// The loaded files are not what the app showed last of this PR, or an
    /// approval of them was refused.
    private var outOfDate: Bool {
        guard loadedFiles != nil else { return false }
        let state = ApprovalHead.state(pullRequestId)
        guard !state.refused else { return true }
        return loadedHead != nil && state.changes != nil && state.changes != loadedHead
    }

    /// The files are on screen: an approval may name their commit.
    func noteShown() {
        guard loadedFiles != nil else { return }
        ApprovalHead.shown(loadedHead, pullRequestId: pullRequestId)
    }

    func reload() {
        // A refused commit's files don't stay on show until the answer.
        if failure != nil || ApprovalHead.state(pullRequestId).refused { load = .loading }
        Task { await refresh() }
    }

    /// Reads the files; the ones on show stay until the answer.
    func refresh() async {
        if failure != nil { load = .loading }
        readSeq += 1
        let read = readSeq
        let known = marks.settledMarks
        do {
            let answer = try await pullRequestsApi.files(accountId: accountId, pullRequestId: pullRequestId)
            guard read == readSeq else { return }
            ApprovalHead.loaded(answer.headSha, files: answer.files.count, pullRequestId: pullRequestId)
            loadedHead = answer.headSha
            marks.load(
                answer.files.map { DiffViewed.File(key: $0.viewKey, viewed: $0.viewed ?? false) },
                complete: answer.complete ?? false,
                known: known
            )
            load = .loaded(answer.files.map {
                Diff.fromPullFile(
                    filename: $0.path,
                    previousFilename: nil,
                    status: Diff.Status.modified.rawValue,
                    additions: $0.additions,
                    deletions: $0.deletions,
                    patch: $0.patch
                )
            })
        } catch {
            guard read == readSeq, loadedFiles == nil else { return }
            load = .failed(error.userFacingMessage)
        }
    }

    /// A refused mark: why, and the same mark once more.
    typealias MarkFailure = @MainActor (_ error: Error, _ retry: @escaping @MainActor @Sendable () -> Void) -> Void

    /// #EXP-2975: mark the file at `index` as viewed, or take the mark back.
    /// A refusal puts it back and lands in `onError` with its retry, which
    /// names the patch: the list may have moved on by then.
    func setViewed(_ index: Int, _ viewed: Bool, onError: @escaping MarkFailure) {
        guard marks.files.indices.contains(index), let key = marks.files[index].key else { return }
        setViewed(key: key, viewed, onError: onError)
    }

    private func setViewed(key: String, _ viewed: Bool, onError: @escaping MarkFailure) {
        let id = marks.set(key, viewed: viewed)
        let before = lastWrite
        lastWrite = Task { [accountId, pullRequestId, pullRequestsApi] in
            await before?.value
            do {
                try await pullRequestsApi.setFileViewed(
                    accountId: accountId, pullRequestId: pullRequestId, viewKey: key, viewed: viewed
                )
                marks.settle(key, id: id, saved: true)
            } catch {
                marks.settle(key, id: id, saved: false)
                onError(error) { [weak self] in self?.setViewed(key: key, viewed, onError: onError) }
            }
        }
    }
}
