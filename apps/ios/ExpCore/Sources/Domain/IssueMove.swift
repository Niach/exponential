import Foundation

/// #EXP-2265 (issue-move.json, #EXP-2255): `issues.movePreview`'s answer,
/// the cross-team move dialog's source. The server computes the plan
/// (`issueMovePlan`) in full even when it refuses, so the dialog shows what
/// would change beside why it cannot.
public struct IssueMovePreview: Decodable, Sendable, Equatable {
    public struct Named: Decodable, Sendable, Equatable {
        public let id: String
        public let name: String
    }

    public struct Status: Decodable, Sendable, Equatable {
        /// `kept` (same team), `builtin` (by key) or `anchor` (a custom
        /// status fell back to its anchor).
        public let mapped: String
        public let from: Named?
        /// nil = the target has no row for the anchor (clients render it).
        public let to: Named?
        public let anchor: String
    }

    public struct KeptLabel: Decodable, Sendable, Equatable {
        public let fromId: String
        public let toId: String
        public let name: String
    }

    public struct CreatedLabel: Decodable, Sendable, Equatable {
        public let name: String
        public let color: String
    }

    public struct Labels: Decodable, Sendable, Equatable {
        public let kept: [KeptLabel]
        public let created: [CreatedLabel]
    }

    public struct Assignee: Decodable, Sendable, Equatable {
        public let userId: String?
        /// `kept`, `cleared` or `none`.
        public let change: String
    }

    public struct Agent: Decodable, Sendable, Equatable {
        public let agentId: String?
        public let change: String
    }

    public struct Subscriber: Decodable, Sendable, Equatable {
        public let userId: String
        public let name: String
    }

    public struct Relation: Decodable, Sendable, Equatable {
        public let id: String
        public let identifier: String?
    }

    public struct DuplicateOf: Decodable, Sendable, Equatable {
        public let issueId: String
        public let identifier: String?
    }

    public struct Duplicate: Decodable, Sendable, Equatable {
        public let id: String
    }

    public let allowed: Bool
    /// `sameBoard`, `liveSession`, `openPr` (issue-move.json `refusals`).
    public let refusal: String?
    /// The refusal's words, shown inline.
    public let message: String?
    public let crossTeam: Bool
    public let fromIdentifier: String
    public let identifier: String
    public let status: Status
    public let labels: Labels
    public let assignee: Assignee
    public let agent: Agent
    public let droppedSubscribers: [Subscriber]
    public let droppedRelations: [Relation]
    public let clearsDuplicateOf: DuplicateOf?
    public let clearedDuplicates: [Duplicate]
}

/// The move dialog's "What changes" rows, ×4 in the same order: the
/// identifier, the status, the labels, the assignee and agent, the dropped
/// subscribers and the dropped relations. A row with nothing to say is left
/// out (no labels, no assignee, nobody dropped).
public enum IssueMove {
    public struct Row: Equatable, Sendable, Identifiable {
        public let id: String
        public let label: String
        public let value: String
        /// Something is lost (cleared, dropped): the value reads muted-warning.
        public let loses: Bool
    }

    public static let arrow = "→"
    public static let unassigned = "Unassigned"

    /// The dialog's title and submit.
    public static func title(identifier: String) -> String { "Move \(identifier)" }
    public static func submit(team: String) -> String { "Move to \(team)" }
    public static let to = "To"
    public static let whatChanges = "What changes"

    public static func rows(
        _ preview: IssueMovePreview,
        userName: (String) -> String? = { _ in nil },
        agentName: (String) -> String? = { _ in nil }
    ) -> [Row] {
        var rows: [Row] = [
            Row(id: "identifier", label: "Identifier",
                value: "\(preview.fromIdentifier) \(arrow) \(preview.identifier)", loses: false),
        ]
        let anchor = IssueStatus.from(preview.status.anchor).label
        let from = preview.status.from?.name ?? anchor
        let to = preview.status.to?.name ?? anchor
        rows.append(Row(id: "status", label: "Status",
                        value: from == to ? from : "\(from) \(arrow) \(to)", loses: false))

        let labels = preview.labels.kept.map(\.name) + preview.labels.created.map { "\($0.name) (new)" }
        if !labels.isEmpty {
            rows.append(Row(id: "labels", label: "Labels", value: labels.joined(separator: ", "), loses: false))
        }
        if let row = keep(id: "assignee", label: "Assignee", who: preview.assignee.userId.flatMap(userName),
                          change: preview.assignee.change) {
            rows.append(row)
        }
        if let row = keep(id: "agent", label: "Agent", who: preview.agent.agentId.flatMap(agentName),
                          change: preview.agent.change) {
            rows.append(row)
        }
        if !preview.droppedSubscribers.isEmpty {
            rows.append(Row(id: "subscribers", label: "Subscribers",
                            value: "\(preview.droppedSubscribers.count) dropped", loses: true))
        }
        let relations = preview.droppedRelations.count
            + (preview.clearsDuplicateOf == nil ? 0 : 1)
            + preview.clearedDuplicates.count
        if relations > 0 {
            rows.append(Row(id: "relations", label: "Relations", value: "\(relations) dropped", loses: true))
        }
        return rows
    }

    private static func keep(id: String, label: String, who: String?, change: String) -> Row? {
        switch change {
        case "kept": Row(id: id, label: label, value: who ?? "Kept", loses: false)
        case "cleared": Row(id: id, label: label, value: who.map { "\($0) \(arrow) \(unassigned)" } ?? "Cleared", loses: true)
        default: nil
        }
    }
}
