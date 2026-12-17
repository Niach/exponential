import AppIntents
import ExpCore
import Foundation
import GRDB

// #EXP-1640 (app-intents.json): Siri, Shortcuts, the Action button, Spotlight
// and Apple Intelligence. #EXP-2782: over EVERY signed-in account (the boards
// and agents of each server; a pick works in its own account), run in the app
// process through the app's own paths: `CreateIssueIntent` files a title
// through THE issues.create the New issue page uses (status = the board
// default) and answers without opening the app; `AskAgentIntent` sends the
// text into the member's conversation with an agent through THE composer's
// send path (`SessionsApi.send`: sealed on the phone when the tree has a
// key) and opens that conversation. Signed out = `copy.signedOut`.
// #EXP-1830: `OpenAgentChatIntent` opens an agent's conversation; every
// opening lands by app-shortcuts.json's back stack rule.

/// The app's dependencies for intents (set once at launch): an intent runs
/// in the app process, launched in the background when needed.
@MainActor
enum AppIntentsHost {
    static var deps: AppDependencies?

    /// One signed-in account.
    struct Context: Sendable {
        let accountId: String
        let userId: String?
        let deps: AppDependencies
    }

    /// The agents the "Ask <agent>" phrase knows.
    static func refreshShortcutParameters() {
        ExponentialShortcuts.updateAppShortcutParameters()
    }

    /// #EXP-2782: every signed-in account, the home account first (empty =
    /// signed out).
    static func contexts() -> [Context] {
        guard let deps else { return [] }
        return deps.auth.signedInHomeFirst.map { Context(accountId: $0.id, userId: $0.userId, deps: deps) }
    }
}

private func dialog(_ text: String) -> IntentDialog {
    IntentDialog("\(text)")
}

/// A refusal the system speaks/shows as the intent's answer (the create's
/// answer opens the issue, so its other answers cannot be dialogs).
struct IntentMessage: Error, CustomLocalizedStringResourceConvertible {
    let text: String

    init(_ text: String) { self.text = text }

    var localizedStringResource: LocalizedStringResource { "\(text)" }
}

// MARK: - Boards

struct IntentBoard: AppIntents.AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Board"
    static let defaultQuery = IntentBoardQuery()

    let id: String
    let name: String
    let teamName: String
    /// The account the board lives in.
    let accountId: String

    /// scope-picker.json `copy.pair`: "Team › Board".
    var displayRepresentation: DisplayRepresentation {
        let pair = ScopePicker.Copy.pair
            .replacingOccurrences(of: "{team}", with: teamName)
            .replacingOccurrences(of: "{board}", with: name)
        return DisplayRepresentation(title: "\(pair)")
    }

    /// Every signed-in account's boards (each in sidebar order, the home
    /// account's first), and THE ScopePicker default of the `issue` surface:
    /// the home account's, else the next account's (#EXP-2279: nil = ask,
    /// never the first board).
    static func load(_ contexts: [AppIntentsHost.Context]) async -> (boards: [IntentBoard], defaultBoardId: String?) {
        var boards: [IntentBoard] = []
        var defaultBoardId: String?
        for context in contexts {
            let loaded = await load(context)
            boards += loaded.boards
            if defaultBoardId == nil { defaultBoardId = loaded.defaultBoardId }
        }
        return (boards, defaultBoardId)
    }

    private static func load(_ context: AppIntentsHost.Context) async -> (boards: [IntentBoard], defaultBoardId: String?) {
        guard let pool = try? context.deps.db.pool(forAccountId: context.accountId) else { return ([], nil) }
        let userId = context.userId
        let loaded = try? await pool.read { db -> (teams: [TeamEntity], boards: [BoardEntity], activity: [String: String]) in
            (try TeamEntity.fetchAll(db), try BoardEntity.fetchAll(db), try ScopeWorld.activity(db, userId: userId))
        }
        guard let loaded else { return ([], nil) }
        let world = ScopeWorld.world(teams: loaded.teams, boards: loaded.boards, activity: loaded.activity)
        let teamNames = Dictionary(world.teams.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
        let boards = world.boards.compactMap { board in
            teamNames[board.teamId].map {
                IntentBoard(id: board.id, name: board.name, teamName: $0, accountId: context.accountId)
            }
        }
        let recents = ScopeRecents.read(accountId: context.accountId, surface: .issue)
        let resolved = ScopePicker.resolveDefault(world: world, mode: .teamBoard, recents: recents)
        return (boards, resolved.boardId)
    }

    static func all(_ contexts: [AppIntentsHost.Context]) async -> [IntentBoard] {
        await load(contexts).boards
    }
}

struct IntentBoardQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [IntentBoard] {
        await IntentBoard.all(await AppIntentsHost.contexts()).filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [IntentBoard] {
        await IntentBoard.all(await AppIntentsHost.contexts())
    }
}

// MARK: - Agents

struct IntentAgent: AppIntents.AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Agent"
    static let defaultQuery = IntentAgentQuery()

    let id: String
    let name: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)")
    }

    /// One account's agents in agent-settings.json `orderedAgents` order.
    struct Account: Sendable {
        let context: AppIntentsHost.Context
        let agents: [AgentDefinitionEntity]
    }

    /// agent-settings.json `orderedAgents` of every signed-in account (the
    /// home account's first), every team's: the member's Assistant first.
    static func ordered(_ contexts: [AppIntentsHost.Context]) async -> [Account] {
        var out: [Account] = []
        for context in contexts {
            guard let pool = try? context.deps.db.pool(forAccountId: context.accountId) else { continue }
            let rows = (try? await pool.read { db in try AgentDefinitionEntity.fetchAll(db) }) ?? []
            out.append(Account(context: context, agents: AgentOrdering.orderedAgents(rows, me: context.userId)))
        }
        return out
    }

    /// The agent `pickedId` names, else the spoken match (`matchIntentAgent`:
    /// exact, then prefix; empty = the member's Assistant), the home
    /// account's first; with the account it lives in.
    static func pick(
        _ accounts: [Account], pickedId: String?, spoken: String
    ) -> (agent: AgentDefinitionEntity, context: AppIntentsHost.Context)? {
        for account in accounts {
            let id: String? = if let pickedId {
                account.agents.contains { $0.id == pickedId } ? pickedId : nil
            } else {
                AppIntentsModel.matchAgent(agents: account.agents, me: account.context.userId, spoken: spoken)
            }
            if let id, let agent = account.agents.first(where: { $0.id == id }) { return (agent, account.context) }
        }
        return nil
    }
}

struct IntentAgentQuery: EntityStringQuery {
    func entities(for identifiers: [String]) async throws -> [IntentAgent] {
        await IntentAgent.ordered(await AppIntentsHost.contexts())
            .flatMap(\.agents)
            .filter { identifiers.contains($0.id) }
            .map { IntentAgent(id: $0.id, name: $0.name) }
    }

    /// A spoken name: `matchIntentAgent` (exact, then prefix).
    func entities(matching string: String) async throws -> [IntentAgent] {
        let accounts = await IntentAgent.ordered(await AppIntentsHost.contexts())
        guard let picked = IntentAgent.pick(accounts, pickedId: nil, spoken: string) else { return [] }
        return [IntentAgent(id: picked.agent.id, name: picked.agent.name)]
    }

    func suggestedEntities() async throws -> [IntentAgent] {
        await IntentAgent.ordered(await AppIntentsHost.contexts()).flatMap(\.agents).map { IntentAgent(id: $0.id, name: $0.name) }
    }
}

// MARK: - Intents

struct CreateIssueIntent: AppIntent {
    static let title: LocalizedStringResource = "Create issue"
    static let openAppWhenRun = false

    @Parameter(title: "Title", requestValueDialog: IntentDialog("What's the issue?"))
    var issueTitle: String

    @Parameter(title: "Board")
    var board: IntentBoard?

    func perform() async throws -> some IntentResult & ProvidesDialog & OpensIntent {
        let contexts = await AppIntentsHost.contexts()
        guard !contexts.isEmpty else {
            throw IntentMessage(AppIntentsModel.Copy.signedOut)
        }
        guard let title = AppIntentsModel.issueTitle(issueTitle) else {
            throw $issueTitle.needsValueError(dialog(AppIntentsModel.Copy.askTitle))
        }
        let (boards, defaultBoardId) = await IntentBoard.load(contexts)
        // #EXP-2279: no picked board and no ScopePicker default = ask
        // "Which board?" over the account's boards, never the first one.
        let pick = AppIntentsModel.board(boardIds: boards.map(\.id), defaultBoardId: defaultBoardId, pickedId: board?.id)
        let boardId: String
        if let picked = pick.boardId {
            boardId = picked
        } else if pick.ask {
            let answer = try await $board.requestValue(dialog(AppIntentsModel.Copy.askBoard))
            guard boards.contains(where: { $0.id == answer.id }) else { throw IntentMessage(AppIntentsModel.Copy.noBoard) }
            boardId = answer.id
        } else {
            throw IntentMessage(AppIntentsModel.Copy.noBoard)
        }
        // #EXP-2782: filed in the account the board lives in.
        guard let accountId = boards.first(where: { $0.id == boardId })?.accountId,
              let context = contexts.first(where: { $0.accountId == accountId })
        else { throw IntentMessage(AppIntentsModel.Copy.noBoard) }
        let created = try await context.deps.issuesApi.create(
            accountId: context.accountId, CreateIssueInput(boardId: boardId, title: title)
        )
        // The answer opens THE issue page under this account.
        return .result(
            opensIntent: OpenIssueIntent(issueId: created.id, accountId: context.accountId),
            dialog: dialog(AppIntentsModel.Copy.created(identifier: created.issue?.identifier ?? title))
        )
    }
}

/// Opens THE issue page under the account that holds it (the created
/// issue's answer). Not offered on its own.
struct OpenIssueIntent: AppIntent {
    static let title: LocalizedStringResource = "Open issue"
    static let openAppWhenRun = true
    static let isDiscoverable = false

    @Parameter(title: "Issue")
    var issueId: String

    @Parameter(title: "Account")
    var accountId: String

    init() {}

    init(issueId: String, accountId: String) {
        self.issueId = issueId
        self.accountId = accountId
    }

    @MainActor
    func perform() async throws -> some IntentResult {
        guard let deps = AppIntentsHost.deps,
              deps.auth.accounts.contains(where: { $0.id == accountId && $0.token != nil }) else { return .result() }
        // #EXP-1830 OPENING: the back stack rule, under the account that holds it.
        deps.deepLinkBus.navigateToIssue(issueId, accountId: accountId)
        return .result()
    }
}

struct AskAgentIntent: AppIntent {
    static let title: LocalizedStringResource = "Ask agent"
    /// The app opens the conversation.
    static let openAppWhenRun = true

    @Parameter(title: "Agent")
    var agent: IntentAgent?

    @Parameter(title: "Message")
    var text: String

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        let contexts = AppIntentsHost.contexts()
        guard !contexts.isEmpty else {
            return .result(dialog: dialog(AppIntentsModel.Copy.signedOut))
        }
        let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !message.isEmpty else { throw $text.needsValueError() }
        // #EXP-2782: the agent's own account sends.
        let accounts = await IntentAgent.ordered(contexts)
        guard let hit = IntentAgent.pick(accounts, pickedId: agent?.id, spoken: "") else {
            return .result(dialog: dialog(AppIntentsModel.Copy.noAgent(name: agent?.name ?? "")))
        }
        let (picked, context) = hit
        let agentId = picked.id
        _ = try await context.deps.sessionsApi.send(
            accountId: context.accountId, .agent(agentId: agentId, text: message)
        )
        // #EXP-1830 OPENING: THE agent's conversation over the Agent tab.
        context.deps.deepLinkBus.navigateToLaunch(.shortcut(.agent(agentId)))
        return .result(dialog: dialog(AppIntentsModel.Copy.sent(agent: picked.name)))
    }
}

/// #EXP-1830 (app-shortcuts.json OPENING): opens THE agent's conversation
/// (the caller's DM; none yet = the empty DM) by the back stack rule, the
/// same landing as the long-press menu's `agent:` entry. No agent picked =
/// the member's Assistant (`orderedAgents`' first).
struct OpenAgentChatIntent: AppIntent {
    static let title: LocalizedStringResource = "Open agent chat"
    static let openAppWhenRun = true

    @Parameter(title: "Agent")
    var agent: IntentAgent?

    @MainActor
    func perform() async throws -> some IntentResult {
        let contexts = AppIntentsHost.contexts()
        guard !contexts.isEmpty else {
            throw IntentMessage(AppIntentsModel.Copy.signedOut)
        }
        let accounts = await IntentAgent.ordered(contexts)
        guard let hit = IntentAgent.pick(accounts, pickedId: agent?.id, spoken: "") else {
            throw IntentMessage(AppIntentsModel.Copy.noAgent(name: agent?.name ?? ""))
        }
        let (picked, context) = hit
        // The launch opens it in the account that holds it.
        context.deps.deepLinkBus.navigateToLaunch(.shortcut(.agent(picked.id)))
        return .result()
    }
}

// MARK: - App Shortcuts

/// The fixture's `phrases`, every one naming the app.
struct ExponentialShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: CreateIssueIntent(),
            phrases: [
                "Create an issue in \(.applicationName)",
                "New \(.applicationName) issue",
            ],
            shortTitle: "Create issue",
            systemImageName: "plus.circle"
        )
        AppShortcut(
            intent: AskAgentIntent(),
            phrases: [
                "Ask \(\.$agent) in \(.applicationName)",
                "Ask \(.applicationName)",
            ],
            shortTitle: "Ask agent",
            systemImageName: "bubble.left"
        )
        AppShortcut(
            intent: OpenAgentChatIntent(),
            phrases: [
                "Open \(\.$agent) in \(.applicationName)",
                "Open \(.applicationName) agent chat",
            ],
            shortTitle: "Open agent chat",
            systemImageName: "bubble.left.and.bubble.right"
        )
    }
}
