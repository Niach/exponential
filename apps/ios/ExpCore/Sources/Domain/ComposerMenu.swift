import Foundation

/// EXP-1249: the launch composer's ONE "+" menu as a pure layout, replayed ×4
/// off `packages/domain-contract/fixtures/composer-menu.json` (web
/// `components/launch-dialog/composer-menu.ts`, desktop `chat_screen.rs`,
/// Android `AgentComposer.kt`): which rows show for the picked agent / device
/// / subject, in what order, with which concept glyph and copy. Phones open it
/// as a bottom sheet, submenus as pushed pages (`ComposerPlusMenu`). The
/// page around the card is `composer-home.json`'s. S-3: EVERY composer
/// (launch, a session's, an agent chat's: `Surface`) has only the "+"; a row
/// exists on its `surfaces` and shows while ALL its `when` conditions hold.
/// The old `message-agent` row is gone (the agent row picks the recipient).
public enum ComposerMenu {
    /// S-3: which composer the "+" belongs to (fixture row `surfaces`, case
    /// `surface`): the launch composer, a session's, an agent chat's.
    public enum Surface: String, Equatable, Sendable, CaseIterable {
        case launch
        case session
        case agent
    }

    public enum RowId: String, Equatable, Sendable, CaseIterable {
        /// "Photo or file" (phones open `AddFileChoice`).
        case addFile = "add-file"
        /// "Issue": launch = the implement subject picker; session / agent
        /// = the same issue search list, a pick inserts `#IDENT` at the caret.
        case implementIssue = "implement-issue"
        /// #EXP-1434: the team's prompts as THE search list (the `/` menu's
        /// rows); a pick = the `/` pick.
        case prompts
        /// #EXP-1715: the Assistant's Teams pick (`teamsPick`), the multi
        /// picker over the viewer's teams.
        case teams
        /// S-3 runner submenus over THE existing pickers.
        case device
        case account
        case model
        case repository
        case effort
        case mcpServers = "mcp-servers"
        /// #EXP-1661: the team's skills as a multi picker (skills.json `menuRow`).
        case skills
        case computerUse = "computer-use"
        /// #EXP-2772: the new session's design system (design-systems.json
        /// `composerPick`); phones = `Design` · the pick ›, THE Select sheet.
        case designSystem = "design-system"
    }

    public enum Kind: String, Equatable, Sendable {
        case submenu
        case item
        case toggle
    }

    /// One fixture `conditions` key.
    public enum Condition: String, Equatable, Sendable, CaseIterable {
        case temporary, device, account, model, repositories, mcp, mcpPick, skills, computerUse, prompts
        case computerUsePick
        case assistant, teams
        case designSystems
    }

    /// When a conditional row shows (fixture `conditions`).
    public struct Conditions: Equatable, Sendable {
        /// Launch: the agent row (`ComposerAgentRow`) picks Temporary
        /// session (no agent).
        public var temporary: Bool
        /// The device can change here (#EXP-2782: an app editor's pick, a
        /// running session's move).
        public var device: Bool
        /// The login can change here (launch while temporary; #EXP-1535 a
        /// session or an agent chat while its device is online and the
        /// viewer steers it: the pick = the session account switch).
        public var account: Bool
        /// The model can change here (launch while temporary; a session or
        /// an agent chat whose agent switches models).
        public var model: Bool
        /// The team has more than one repository.
        public var repositories: Bool
        /// The team has at least one MCP server.
        public var mcp: Bool
        /// #EXP-1793: the MCP servers pick can change here (launch while
        /// temporary; an agent chat, always).
        public var mcpPick: Bool
        /// #EXP-1661: the team has at least one skill.
        public var skills: Bool
        /// The picked device advertises `computerUseRunCap` (#FEED-316: for
        /// a message to an agent, THE agent's own device).
        public var computerUse: Bool
        /// #FEED-316: the computer use pick can change here (launch while
        /// temporary or while the agent row picks an agent; an agent chat,
        /// always; never a session's composer).
        public var computerUsePick: Bool
        /// #EXP-1434: the team has at least one prompt (the `/` menu lists it).
        public var prompts: Bool
        /// #EXP-1715: the message goes to the viewer's Assistant (launch:
        /// the agent row picks it; agent: its chat).
        public var assistant: Bool
        /// #EXP-1715: the viewer belongs to more than one team.
        public var teams: Bool
        /// #EXP-2772: the team has a PUBLISHED design system and the picked
        /// agent runs coding work (never a phone's `local`).
        public var designSystems: Bool

        public init(
            temporary: Bool = false,
            device: Bool = false,
            account: Bool = false,
            model: Bool = false,
            repositories: Bool = false,
            mcp: Bool = false,
            mcpPick: Bool = false,
            skills: Bool = false,
            computerUse: Bool = false,
            computerUsePick: Bool = false,
            prompts: Bool = false,
            assistant: Bool = false,
            teams: Bool = false,
            designSystems: Bool = false
        ) {
            self.temporary = temporary
            self.device = device
            self.account = account
            self.model = model
            self.repositories = repositories
            self.mcp = mcp
            self.mcpPick = mcpPick
            self.skills = skills
            self.computerUse = computerUse
            self.computerUsePick = computerUsePick
            self.prompts = prompts
            self.assistant = assistant
            self.teams = teams
            self.designSystems = designSystems
        }

        public func holds(_ condition: Condition) -> Bool {
            switch condition {
            case .temporary: temporary
            case .device: device
            case .account: account
            case .model: model
            case .repositories: repositories
            case .mcp: mcp
            case .mcpPick: mcpPick
            case .skills: skills
            case .computerUse: computerUse
            case .computerUsePick: computerUsePick
            case .prompts: prompts
            case .assistant: assistant
            case .teams: teams
            case .designSystems: designSystems
            }
        }
    }

    public struct Row: Equatable, Sendable, Identifiable {
        public let id: RowId
        public let kind: Kind
        public let label: String
        /// The codex wording of the row, when it has one ("Reasoning").
        public let codexLabel: String?
        /// A concept id (`packages/icons/icons.json`).
        public let icon: String
        /// Where the row exists.
        public let surfaces: [Surface]
        /// When it shows: every condition must hold ([] = always).
        public let when: [Condition]

        public func label(codex: Bool) -> String { codex ? (codexLabel ?? label) : label }
    }

    public enum Entry: Equatable, Sendable {
        case row(Row)
        case separator
    }

    private static let everywhere: [Surface] = [.launch, .session, .agent]

    /// Fixture `rows` in order; nil = a separator.
    private static let rows: [Row?] = [
        Row(id: .addFile, kind: .item, label: "Photo or file", codexLabel: nil, icon: "ui-attach", surfaces: everywhere, when: []),
        Row(id: .implementIssue, kind: .submenu, label: "Issue", codexLabel: nil, icon: "editor-issue-ref", surfaces: everywhere, when: []),
        Row(id: .prompts, kind: .submenu, label: "Prompts", codexLabel: nil, icon: "coding-command", surfaces: everywhere, when: [.prompts]),
        nil,
        // Owner 2026-12-15 (#EXP-2782): a RUNNING chat's device move and
        // account switch are + rows again (no row under its box).
        Row(id: .device, kind: .submenu, label: "Device", codexLabel: nil, icon: "nav-devices", surfaces: [.session, .agent], when: [.device]),
        Row(id: .account, kind: .submenu, label: "Account", codexLabel: nil, icon: "settings-account", surfaces: [.session, .agent], when: [.account]),
        Row(id: .model, kind: .submenu, label: "Model", codexLabel: nil, icon: "coding-assistant", surfaces: everywhere, when: [.model]),
        Row(id: .repository, kind: .submenu, label: "Repository", codexLabel: nil, icon: "settings-repositories", surfaces: [.launch], when: [.temporary, .repositories]),
        Row(id: .designSystem, kind: .submenu, label: "Design", codexLabel: nil, icon: "settings-design-systems", surfaces: [.launch], when: [.temporary, .designSystems]),
        nil,
        Row(id: .effort, kind: .submenu, label: "Effort", codexLabel: "Reasoning", icon: "ui-estimate", surfaces: [.launch], when: [.temporary]),
        nil,
        Row(id: .mcpServers, kind: .submenu, label: "MCP servers", codexLabel: nil, icon: "ui-mcp", surfaces: [.launch, .agent], when: [.mcpPick, .mcp]),
        Row(id: .skills, kind: .submenu, label: "Skills", codexLabel: nil, icon: "ui-docs", surfaces: [.launch], when: [.temporary, .skills]),
        Row(id: .computerUse, kind: .toggle, label: "Computer use", codexLabel: nil, icon: "nav-computer", surfaces: [.launch, .agent], when: [.computerUsePick, .computerUse]),
    ]

    /// EXP-1635: fixture `addFile.phoneChoices`, the phones' Photo or file
    /// sub-choice in order.
    public enum AddFileChoice: String, CaseIterable, Sendable {
        case camera, photos, file

        public var label: String {
            switch self {
            case .camera: "Camera"
            case .photos: "Photos"
            case .file: "File"
            }
        }

        /// Concept (`packages/icons/icons.json`).
        public var icon: String {
            switch self {
            case .camera: "ui-camera"
            case .photos: "ui-photos"
            case .file: "ui-file"
            }
        }
    }

    public static let plusTestId = "agent-composer-plus-button"
    public static let menuTestId = "agent-composer-menu"
    public static let implementSubmitTestId = "agent-composer-implement"
    /// SLOP-28: the submenu pages' search input (the shared search list).
    public static let submenuSearchTestId = "agent-composer-submenu-search"
    public static let plusLabel = "Add"
    /// SLOP-28 (EXP-1259 D5): Implement issue is the shared search list
    /// (`SearchList`): one row height, at most this many visible
    /// on a pointer (phones push them as pages of 44pt rows).
    public static let submenuRowHeight: Double = 32
    public static let submenuMaxRows = 8
    /// The per-run computer-use flag's start-payload key and the device
    /// capability that reads it (contract `codingSession`).
    public static let computerUsePayloadKey = "computerUse"
    public static let computerUseRunCap = DomainContract.codingSessionComputerUseCap

    /// #FEED-316 (`computerUse.sendCases`): the `computerUse` key a send
    /// carries. A Temporary session's start only ever opts out (nil = it
    /// follows the switch); a message to an agent carries its pick only
    /// where it differs from the conversation's `seed`; no row = no key.
    public enum SendTarget: String, Sendable { case temporary, agent }

    public static func computerUseSendKey(
        _ target: SendTarget, offered: Bool, on: Bool, seed: Bool? = nil
    ) -> Bool? {
        guard offered else { return nil }
        switch target {
        case .agent: return on == (seed ?? false) ? nil : on
        case .temporary: return on ? nil : false
        }
    }

    public static func rowTestId(_ id: RowId) -> String { "agent-composer-menu-\(id.rawValue)" }

    /// Every row in fixture order, ignoring surfaces and conditions (what
    /// the glyph and copy tests read).
    public static var allRows: [Row] { rows.compactMap { $0 } }

    /// #EXP-2668 / #EXP-2696: Teams left the "+" (the New composer's team
    /// filter); its copy and glyph stay for the screens that still name it.
    private static let retiredRows: [Row] = [
        Row(id: .teams, kind: .submenu, label: "Teams", codexLabel: nil, icon: "ui-team", surfaces: [], when: [.assistant, .teams]),
    ]

    public static func row(_ id: RowId) -> Row { (allRows + retiredRows).first { $0.id == id }! }

    /// The rows the "+" of `surface` shows under `conditions`, separators
    /// tidied (never leading, trailing or doubled).
    /// `hidden` = rows whose picker binds to nothing (#EXP-2746: Effort for
    /// an agent without efforts, a phone's `local`), dropped before the tidy.
    public static func composerMenuLayout(
        _ conditions: Conditions, surface: Surface, hidden: Set<RowId> = []
    ) -> [Entry] {
        var out: [Entry] = []
        for row in rows {
            guard let row else {
                if let last = out.last, last != .separator { out.append(.separator) }
                continue
            }
            guard row.surfaces.contains(surface), row.when.allSatisfy(conditions.holds),
                  !hidden.contains(row.id) else { continue }
            out.append(.row(row))
        }
        while out.last == .separator { out.removeLast() }
        return out
    }

    // MARK: - Teams pick (#EXP-1715, `teamsPick`)

    /// One team the Teams pick lists (the team switcher's order: by name).
    public struct PickTeam: Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public let iconUrl: String?

        public init(id: String, name: String, iconUrl: String? = nil) {
            self.id = id
            self.name = name
            self.iconUrl = iconUrl
        }
    }

    /// #EXP-2763 (`teamsPick.phoneRow`): on a phone the New composer's team
    /// filter is the FIRST row of its "+" (then a separator), `Team` · the
    /// filter's label ›; a press closes the "+" and opens the filter's Select.
    /// Only while the viewer is in several teams; no other composer has it.
    public static let teamsPhoneRow = Row(
        id: .teams, kind: .submenu, label: "Team", codexLabel: nil, icon: "ui-team", surfaces: [.launch], when: [.teams]
    )
    public static let teamsPhoneRowTestId = "composer-menu-team"

    public enum TeamsPickCopy {
        public static let all = "All teams"
        public static let many = "{n} teams"
    }

    /// The teams the pick lists, in the team switcher's order (by name).
    public static func pickTeams(_ teams: [PickTeam]) -> [PickTeam] {
        teams.sorted { $0.name.lowercased() < $1.name.lowercased() }
    }

    /// `teamsPick.valueCases`: the Teams row's value: every team (nothing
    /// picked, or all of them) = "All teams", one = its name, else
    /// "{n} teams"; a picked team the viewer left no longer counts.
    public static func teamsPickValue(_ picked: [String]?, teams: [PickTeam]) -> String {
        let chosen = picked.map { ids in teams.filter { ids.contains($0.id) } } ?? teams
        if chosen.isEmpty || chosen.count == teams.count { return TeamsPickCopy.all }
        if chosen.count == 1 { return chosen[0].name }
        return TeamsPickCopy.many.replacingOccurrences(of: "{n}", with: String(chosen.count))
    }

    /// The teams a pick holds (nil = every team), in the teams' order.
    public static func pickedTeamIds(_ picked: [String]?, teams: [PickTeam]) -> [String] {
        teams.filter { team in picked.map { $0.contains(team.id) } ?? true }.map(\.id)
    }

    /// Who the pick belongs to: the Assistant, a plain root (`own` = its own
    /// team, locked: #EXP-2321), or Home's plain chat.
    public enum TeamPickOwner: Equatable, Sendable {
        case assistant
        case root(own: String)
        case home
    }

    /// #EXP-2122 (`plainCases`, TS `plainTeamsPick`): a plain root's pick: its
    /// own team always, the others from the composer's `picked` (nil =
    /// untouched: the stored ones). `scope` = the next send's `scopeTeamIds`
    /// (nil = left out; `.allTeams` = null, its own team only).
    public static func plainTeamsPick(
        own: String, stored: [String]?, picked: [String]?, teams: [PickTeam]
    ) -> (shown: [String], scope: TeamsScope?) {
        func ordered(_ ids: [String]) -> [String] {
            teams.filter { $0.id != own && ids.contains($0.id) }.map(\.id)
        }
        let before = ordered(stored ?? [])
        let others = picked.map(ordered) ?? before
        return (
            teams.filter { $0.id == own || others.contains($0.id) }.map(\.id),
            others == before ? nil : others.isEmpty ? .allTeams : .teams(others)
        )
    }

    /// The Implement submenu's footer button once something is picked.
    public static func implementButtonLabel(_ count: Int) -> String {
        count == 1 ? "Implement 1 issue" : "Implement \(count) issues"
    }
}
