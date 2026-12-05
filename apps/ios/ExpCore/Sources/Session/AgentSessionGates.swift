import Foundation

/// #EXP-2488: the session screen's pure decisions — the composer's state,
/// which waiting cards the band picks, and when the bottom band shows — lifted
/// out of `AgentSessionModel` / `AgentSessionView` unchanged so they are
/// unit-tested. Inputs are plain values; the model and the view feed them.
public enum AgentSessionGates {

    // MARK: - Composer state

    /// Over as far as this client can tell: an explicitly `ended` row, or a
    /// row that VANISHED (`rowLive == nil`).
    public static func sessionEnded(rowLive: Bool?) -> Bool {
        guard let rowLive else { return true }
        return !rowLive
    }

    /// EXP-621: the ONLY state that retires the composer — the device said
    /// `bye` or the synced row ended/vanished.
    public static func isOver(phaseEnded: Bool, sessionEnded: Bool) -> Bool {
        phaseEnded || sessionEnded
    }

    /// A steer frame can go out right now — a live link on a live session.
    public static func canSteer(live: Bool, connected: Bool, sessionEnded: Bool) -> Bool {
        live && connected && !sessionEnded
    }

    /// EXP-1295: this viewer may post to the session and Stop it — a live row
    /// that is the caller's own or SHARED with the team.
    public static func mayPost(sessionEnded: Bool, shared: Bool, ownerId: String?, viewerId: String?) -> Bool {
        guard !sessionEnded else { return false }
        if shared { return true }
        guard let viewerId else { return false }
        return ownerId == viewerId
    }

    /// Whether a message can go out right now (a dropped socket does not stop
    /// one: messages ride the database).
    public static func canSend(mayPost: Bool, sending: Bool) -> Bool {
        mayPost && !sending
    }

    /// EXP-790: the composer is open while tapped open, and whenever folding
    /// would hide a draft or a pending image or file.
    public static func composerOpen(expanded: Bool, trimmedDraft: String, pendingImages: Int, pendingFiles: Int) -> Bool {
        expanded || !trimmedDraft.isEmpty || pendingImages > 0 || pendingFiles > 0
    }

    /// What rides ABOVE the composer in the bottom band: ONE menu at a time.
    public enum ComposerMenu: Equatable, Sendable {
        case none
        case slash
        case autocomplete
    }

    /// A folded composer has no field to complete into; the `/` menu wins.
    public static func composerMenu(open: Bool, slashVisible: Bool, autocompleteVisible: Bool) -> ComposerMenu {
        guard open else { return .none }
        if slashVisible { return .slash }
        if autocompleteVisible { return .autocomplete }
        return .none
    }

    // MARK: - Card selection

    /// EXP-820: a card is waiting on THIS steerer — live, not ended, and an
    /// unresolved question card in the feed.
    public static func cardPending(live: Bool, sessionEnded: Bool, activeQuestions: Int) -> Bool {
        live && !sessionEnded && activeQuestions > 0
    }

    /// Live but blocked on a trailing question/plan (EXP-97).
    public static func awaitingInput(live: Bool, activeQuestions: Int) -> Bool {
        live && activeQuestions > 0
    }

    /// #EXP-2293: the band's waiting asks — an undecided plan or an unanswered
    /// non-elicitation question, the tree's first, each id once; none on a
    /// subagent tab.
    public static func bandAsks(treeAsks: [SessionChatRow], toolAsks: [SessionChatRow], onAgentTab: Bool) -> [SessionChatRow] {
        guard !onAgentTab else { return [] }
        var seen = Set<String>()
        return (treeAsks + toolAsks).filter { row in
            switch row {
            case let .plan(card) where card.decision == nil: return seen.insert(card.id).inserted
            case let .question(card) where !card.answered && card.elicitation == nil:
                return seen.insert(card.id).inserted
            default: return false
            }
        }
    }

    // MARK: - Dock visibility

    /// The bottom band (alert, replies, composer) is gone once the run is over
    /// or this viewer may not post.
    public static func bandRetired(isOver: Bool, mayPost: Bool) -> Bool {
        isOver || !mayPost
    }

    /// EXP-1211: the quick replies sit above the composer, gone with it and
    /// yielding while the `/` menu is up.
    public static func showsReplies(bandRetired: Bool, menu: ComposerMenu) -> Bool {
        !bandRetired && menu != .slash
    }
}
