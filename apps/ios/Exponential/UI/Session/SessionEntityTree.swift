import ExpCore
import Foundation
import GRDB

// EXP-1295: the synced session-tree rows as the ×4 tree rule reads them
// (`Tree*`). ONE mapping each, so every surface (the session view, the ref
// previews, the chat and list screens, the issue's Chats row) derives
// off the same input; the jsonb text columns parse here, once.

extension TreeSession {
    /// A synced `sessions` row, its jsonb columns (`blocked`, `guide`,
    /// `watching`, `voice_call`) parsed tolerantly.
    init(sessionRow row: SessionEntity) {
        self.init(
            id: row.id,
            teamId: row.teamId,
            parentId: row.parentId,
            rootId: row.rootId,
            userId: row.userId,
            status: row.status,
            busy: row.busy,
            needsInput: row.needsInput,
            blocked: TreeSessionBlocked.parse(row.blocked),
            shared: row.shared,
            title: row.openedTitle,
            guide: TreeGuideEntry.parseList(row.guide),
            startedAt: row.startedAt,
            endedAt: row.endedAt,
            createdAt: row.createdAt,
            updatedAt: row.updatedAt,
            deviceId: row.deviceId.isEmpty ? nil : row.deviceId,
            agentId: row.agentId,
            appId: row.appId,
            background: row.background,
            startedByAgentId: row.startedByAgentId,
            // #NEW-49: what it waits on, parsed tolerantly.
            watching: SessionWatching.parseList(row.watching),
            // #EXP-1943: a call session's call, parsed tolerantly.
            voiceCall: TreeVoiceCall.parse(row.voiceCall)
        )
    }
}

extension TreeSessionIssue {
    init(sessionIssueRow row: SessionIssueEntity) {
        self.init(
            sessionId: row.sessionId,
            issueId: row.issueId,
            sortOrder: row.sortOrder
        )
    }
}

extension TreeIssue {
    init(issueRow row: IssueEntity) {
        self.init(id: row.id, identifier: row.identifier ?? "", title: row.title)
    }
}

extension TreeMessage {
    /// A synced `messages` row keyed to its conversation's session (NEW-8),
    /// its `card` jsonb parsed tolerantly; EXP-1459: a sealed body/card opens
    /// with the tree's key (locked = `sealStatus` says why).
    init(messageRow row: SessionMessage) {
        let opened = SealedMessage.open(body: row.body, card: row.card, row: row.message.sealedRow)
        let mirrored = SealedMessage.escalated(row.card, rootId: row.message.rootId)
        SealedFileHints.shared.note(opened.files + (mirrored?.files ?? []), messageId: row.id)
        self.init(
            id: row.id,
            sessionId: row.sessionId,
            authorKind: row.authorKind,
            authorId: row.authorId,
            body: opened.body,
            card: TreeMessageCard(opened: opened),
            answeredAt: row.answeredAt,
            consumedAt: row.consumedAt,
            createdAt: row.createdAt,
            authorSessionId: row.authorSessionId,
            sealStatus: opened.status,
            escalated: TreeMessageCard(opened: mirrored),
            // #EXP-2969: encrypted content names its own files; one only the
            // row names is not shown.
            attachmentIds: opened.hasFiles ? [] : row.attachmentIds,
            // #EXP-1958: the card's own status (the opener caches it).
            cardSealStatus: opened.cardStatus
        )
    }
}

extension TreeSessionRead {
    init(sessionReadRow row: SessionReadEntity) {
        self.init(sessionId: row.sessionId, readAt: row.readAt, archivedAt: row.archivedAt)
    }
}

extension TreePullRequest {
    init(pullRequestRow row: PullRequestEntity) {
        self.init(id: row.id, number: row.number)
    }
}

extension SessionEntity {
    /// The ×4 state (`SessionTree.sessionState`): what a session's card,
    /// dot and mark all read.
    var sessionState: SessionState {
        SessionTree.sessionState(TreeSession(sessionRow: self))
    }

}

extension SessionTree {
    /// THE display title of any session (root, child or agent) off the
    /// synced rows (EXP-1341 `SessionTitle`: name/title → its issues (a
    /// root's links, a child's ASSIGNED ones) → `Run <action>` → its first
    /// prompt → `Untitled`; never `Session N`).
    static func sessionTitle(db: Database, session: SessionEntity) throws -> String {
        let links = try SessionQueries.sessionIssues(db: db, rootId: session.rootId)
        let issues = try SessionQueries.issues(db: db, rootId: session.rootId)
        let messages = try SessionQueries.messages(db: db, sessionId: session.id)
        return SessionTitle.title(
            TreeSession(sessionRow: session),
            sessionIssues: links.map { TreeSessionIssue(sessionIssueRow: $0) },
            issues: issues.map { TreeIssue(issueRow: $0) },
            messages: messages.map { TreeMessage(messageRow: $0) }
        )
    }
}
