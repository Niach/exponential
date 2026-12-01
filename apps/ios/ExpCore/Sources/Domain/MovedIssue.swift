import Foundation

/// #EXP-2270 (issue-move.json OLD LINKS + PEOPLE): what an issue's
/// `board_moved` events still answer after the move. TS reference
/// `packages/domain-contract/src/issue-move.ts`.
public enum MovedIssue {
    private static let boardMoved = "board_moved"

    /// The issue an old link still names. `teamId` = the id of the link's
    /// team, nil when it is not synced. `events` = those of synced issues.
    public static func issueId(
        teamSlug: String, teamId: String?, identifier: String, events: [IssueEventEntity]
    ) -> String? {
        events
            .filter { event in
                guard event.type == boardMoved else { return false }
                let payload = decoded(event)
                guard text(payload, "fromIdentifier")?.lowercased() == identifier.lowercased() else { return false }
                if let teamId { return (text(payload, "fromTeamId") ?? event.teamId) == teamId }
                return text(payload, "fromTeamSlug")?.lowercased() == teamSlug.lowercased()
            }
            .max { $0.createdAt < $1.createdAt }?
            .issueId
    }

    /// The names an issue's moves snapshot for people who don't sync here.
    public static func people(_ events: [IssueEventEntity]) -> [String: String] {
        var names: [String: String] = [:]
        for event in events.filter({ $0.type == boardMoved }).sorted(by: { $0.createdAt < $1.createdAt }) {
            guard let people = decoded(event)["people"] as? [String: Any] else { continue }
            for userId in people.keys {
                if let name = text(people, userId) { names[userId] = name }
            }
        }
        return names
    }

    /// Stand-in rows of `people(_:)`, for the timeline's rows only (never a
    /// picker or a mention).
    public static func peopleRows(_ events: [IssueEventEntity]) -> [String: UserEntity] {
        people(events).reduce(into: [:]) { rows, entry in
            rows[entry.key] = UserEntity(
                id: entry.key, name: entry.value, email: "", image: nil, createdAt: "", updatedAt: ""
            )
        }
    }

    private static func decoded(_ event: IssueEventEntity) -> [String: Any] {
        guard let data = event.payload?.data(using: .utf8) else { return [:] }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    }

    private static func text(_ payload: [String: Any], _ key: String) -> String? {
        guard let value = payload[key] as? String,
              !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        return value
    }
}
