import Foundation

/// EXP-825: what a play button hands the home composer. Every launcher entry
/// point is NAVIGATION — the issue's Start, the bulk bar, a prompt, a
/// machine's play glyph — and this is the preselection it carries; the send
/// is ONE `sessions.send` (EXP-1291).
///
/// Hashable so it can ride an `AppRoute` case: two pushes with different
/// seeds are two different destinations.
public struct AgentComposerSeed: Hashable, Sendable {
    /// Pre-checked issue ids (the new chat's `issueIds`).
    public var issueIds: [String]
    /// A preselected team prompt (NEW-2). Wins over `issueIds` when both arrive (the
    /// web rule).
    public var promptId: String?
    /// The machine to preselect (the Devices tab's play glyph).
    public var deviceId: String?
    /// Text dropped into an EMPTY draft.
    public var text: String?
    /// The team the subject belongs to — an issue opened from the Inbox or
    /// Search sits on any team, and the composer's pools are
    /// team-scoped, so the page builds for this team. nil = the page picks
    /// (the New chat page: every team).
    public var teamId: String?
    /// #EXP-2171: a repository row's New chat in this repository: the
    /// composer's repository pick (coding-readiness.json `chatRepo`).
    public var repositoryId: String?
    /// #EXP-2696 (new-composer.json): the New composer's tab an opener
    /// seeds (`issue`, `agent:<id>`, `device:<id>`); nil = the last pick /
    /// the default.
    public var tab: String?
    /// #EXP-2696: New › Issue's default board (`issue` tab).
    public var boardId: String?

    public init(
        issueIds: [String] = [],
        promptId: String? = nil,
        deviceId: String? = nil,
        text: String? = nil,
        teamId: String? = nil,
        repositoryId: String? = nil,
        tab: String? = nil,
        boardId: String? = nil
    ) {
        self.tab = tab
        self.boardId = boardId
        self.repositoryId = repositoryId
        self.issueIds = issueIds
        self.promptId = promptId
        self.deviceId = deviceId
        self.text = text
        self.teamId = teamId
    }

    /// The composer FAB's seed: nothing preselected.
    public static let empty = AgentComposerSeed()

    /// Whether the seed names a subject at all.
    public var hasSubject: Bool {
        promptId != nil || !issueIds.isEmpty
    }

    /// The issue ids the composer should check — EMPTY when a prompt is
    /// seeded too, because `prompt` wins over `issues` (web parity).
    public var effectiveIssueIds: [String] {
        promptId == nil ? issueIds : []
    }
}
