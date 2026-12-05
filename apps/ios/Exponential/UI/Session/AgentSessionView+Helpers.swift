import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's pure helpers.

extension AgentSessionView {
    /// EXP-787: the ladder's token name resolved to points. ExpCore cannot see
    /// ExpUI, so `AgentFeed.transcriptGap` names the gap and the view measures
    /// it off the shared `DesignTokens.Transcript` group.
    static func gapPoints(_ gap: AgentTranscriptGap) -> CGFloat {
        switch gap {
        case .none: 0
        case .turn: DesignTokens.Transcript.gapTurn
        case .block: DesignTokens.Transcript.gapBlock
        case .tool: DesignTokens.Transcript.gapTool
        case .default: DesignTokens.Transcript.gapDefault
        }
    }

    /// #EXP-1873 + #FEED-317: a tick's `HH:mm` (its schedule firing's `at`).
    static func checkInTime(_ at: Int?) -> String? {
        guard let at else { return nil }
        return GlassTimeRow.formatted(Date(timeIntervalSince1970: Double(at) / 1000))
    }

    /// #EXP-2067 (chat-express.json DRAW): a row's later segments stay in
    /// its sender group: no name, avatar or tail again after a block.
    static func continuing(_ layout: TranscriptGrouping.RowLayout) -> TranscriptGrouping.RowLayout {
        TranscriptGrouping.RowLayout(
            id: layout.id, side: layout.side, sender: layout.sender, avatar: false, name: false, tail: false, gap: 0
        )
    }

    /// #EXP-2075: a feed input that is an `[action]` press without a body,
    /// bare or worded as a member's input (the marker, never a bubble).
    static func bodilessPress(_ text: String) -> Bool {
        var line = text
        if case let .member(_, _, body) = TranscriptGrouping.feedInput(text) { line = body }
        guard let action = ChatExpress.parseActionInput(line) else { return false }
        return action.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// #EXP-1736: a subagent's own tab through the same grouping: the
    /// subagent is the chat's own sender (its prose = its bubbles, its
    /// calls = its trace), the turns addressed to it the viewer's own.
    /// #FEED-256 (transcript-grouping.json `blank`): a narration whose text
    /// is whitespace or invisible characters only.
    static func isBlankNarration(_ row: AgentFeedRow) -> Bool {
        guard case let .single(.narration(_, text, _, _, _)) = row else { return false }
        return TranscriptGrouping.isBlankText(text)
    }

    static func laneGrouping(
        _ rows: [AgentFeedRow], run: AgentSubagentRun, ownAvatar: SenderAvatarModel? = nil
    ) -> FeedGrouping {
        let viewer = "viewer"
        let items: [TranscriptGrouping.Item] = rows.map { row in
            let id = "row:\(row.id)"
            switch row {
            case .toolRun, .edits, .expRun, .subagentRun:
                return TranscriptGrouping.Item(id: id, kind: .trace)
            case .ask:
                return TranscriptGrouping.Item(id: id, kind: .full)
            case let .single(item):
                switch item {
                case .narration:
                    return TranscriptGrouping.Item(id: id, kind: .message, authorKind: DomainContract.messageAuthorKindAgent)
                case .userMessage:
                    return TranscriptGrouping.Item(
                        id: id, kind: .message, authorKind: DomainContract.messageAuthorKindUser, authorId: viewer
                    )
                // #EXP-1864: a notice is THE marker (full, never grouped).
                case let .tool(_, name, _, _, _, _, _, _, _, _, _, _, _) where TranscriptGrouping.traceNotice(name) != nil:
                    return TranscriptGrouping.Item(id: id, kind: .full)
                case .tool, .thought, .subagent:
                    return TranscriptGrouping.Item(id: id, kind: .trace)
                default:
                    return TranscriptGrouping.Item(id: id, kind: .full)
                }
            }
        }
        let title = (run.title ?? "").trimmingCharacters(in: .whitespaces)
        let name = title.isEmpty ? SubagentTraceLine.label(run.agentType) : title
        let input = TranscriptGrouping.Input(
            viewerId: viewer,
            chat: TranscriptGrouping.Chat(
                sessionId: "subagent:\(run.subagentId)", title: name, agentId: nil, originSessionId: nil
            ),
            members: [], agents: [], sessions: [], items: items
        )
        var out = FeedGrouping()
        var previous: TranscriptGrouping.Item?
        for (item, layout) in zip(items, TranscriptGrouping.transcriptLayout(input)) {
            defer { previous = item }
            guard let rowId = Int(item.id.dropFirst(4)) else { continue }
            out.layouts[rowId] = layout
            // #FEED-239: the turns to it wear the viewer's own avatar.
            if layout.avatar { out.avatars[rowId] = layout.side == .own ? ownAvatar : .session }
            if item.kind == .message, previous?.kind == .message, layout.side != .full {
                out.bubbleGaps[rowId] = layout.gap
            }
        }
        return out
    }

    /// A sender's avatar before the tree snapshot loaded.
    static func fallbackAvatar(_ sender: TranscriptGrouping.Sender) -> SenderAvatarModel {
        switch sender.kind {
        case .member: .member(user: nil, id: sender.id)
        case .agent: .agent(UserAvatarAgent(icon: nil, color: nil))
        case .session: .session
        }
    }

    /// #EXP-1625: a tool item's wire call id (what `testResults` keys on).
    static func callId(_ item: AgentFeedItem) -> String? {
        guard case let .tool(_, _, _, _, callId, _, _, _, _, _, _, _, _) = item else { return nil }
        return callId
    }

    /// The feed item ids a transcript row draws (web `rowItemIds`): where a
    /// tool-posted card anchors.
    static func rowItemIds(_ row: AgentFeedRow) -> [Int] {
        switch row {
        case let .single(item): [item.id]
        case let .toolRun(items), let .edits(items), let .expRun(items): items.map(\.id)
        case .subagentRun, .ask: []
        }
    }
}
