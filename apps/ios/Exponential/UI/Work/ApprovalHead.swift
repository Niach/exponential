import ExpCore
import Foundation
import GRDB

/// #EXP-3000 (merge-train.json `approvalChanges`): what this app showed of
/// each PR's changes; an approval names that commit. `ChangesViewModel` notes
/// what it loaded and what is on screen; an approval refused because another
/// commit is newest by now takes it back until the changes were on screen
/// again.
@MainActor
enum ApprovalHead {
    /// The state of a PR moved (object = its id): a view of it that shows
    /// another commit loads again.
    static let changed = Notification.Name("ApprovalHead.changed")
    private static var states: [String: MergeTrain.ApprovalChanges] = [:]

    static func state(_ pullRequestId: String) -> MergeTrain.ApprovalChanges {
        states[pullRequestId] ?? MergeTrain.ApprovalChanges()
    }

    /// Whether the state moved: a view that posts what moved nothing would
    /// load again for its own note.
    @discardableResult
    private static func step(_ pullRequestId: String, _ event: MergeTrain.ApprovalEvent) -> Bool {
        let before = state(pullRequestId)
        let after = MergeTrain.approvalChanges(before, event)
        states[pullRequestId] = after
        return after != before
    }

    static func loaded(_ headSha: String?, files: Int, pullRequestId: String) {
        step(pullRequestId, .loaded(headSha: headSha, files: files))
    }

    static func shown(_ headSha: String?, pullRequestId: String) {
        guard step(pullRequestId, .shown(headSha: headSha)) else { return }
        NotificationCenter.default.post(name: changed, object: pullRequestId)
    }

    /// An approval of `landing` was refused with `message`.
    static func refused(_ message: String, landing: [PullRequestStack.Landed]) {
        for id in MergeTrain.approvalRefused(message, landing: landing) where step(id, .refused) {
            NotificationCenter.default.post(name: changed, object: id)
        }
    }

    /// What an approval of `landing` (bottom first) names, or the PR whose
    /// changes the person opens first.
    static func call(
        _ landing: [PullRequestStack.Landed], stack: Bool, accountId: String, db: DatabaseManager
    ) async -> MergeTrain.ApprovalCall {
        let ids = landing.map(\.id)
        let rows = try? await db.pool(forAccountId: accountId).read { db in
            try PullRequestCheckEntity.filter(ids.contains(Column("pull_request_id"))).fetchAll(db)
        }
        let checks = Dictionary(grouping: rows ?? [], by: \.pullRequestId)
        return MergeTrain.approvalCall(
            ids.map { id in
                MergeTrain.ApprovalInput(id: id, seen: state(id), checks: (checks[id] ?? []).map(\.headSha))
            },
            stack: stack
        )
    }
}
