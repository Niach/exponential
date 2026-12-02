import Foundation

/// #EXP-2249 / #EXP-2254: THE ScopePicker's pure model, a 1:1 port of the TS
/// reference `packages/domain-contract/src/scope-picker.ts` (Android
/// `domain/ScopePicker.kt`, desktop `domain::scope_picker`), locked by
/// `fixtures/scope-picker.json` (`ScopePickerTests`; its `$comment` is the
/// spec). Team mode picks a team (multi = the Assistant's checkboxes),
/// teamBoard a team › board; the default is never silently the first team.
/// Foundation only: the share extension compiles it (phase 3).
public enum ScopePicker {
    /// Fixture `copy`.
    public enum Copy {
        public static let suggested = "Suggested"
        public static let teams = "Teams"
        public static let all = "All teams"
        public static let more = "{name} +{n}"
        public static let pair = "{team} › {board}"
        public static let chooseTeam = "Choose team"
        public static let chooseBoard = "Choose board"
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let pill = "scope-pill"
        public static func option(_ id: String) -> String { "scope-option-\(id)" }
        public static func section(_ id: String) -> String { "scope-section-\(id)" }
    }

    /// Fixture `reasonHints`: the pill's hint per reason (nil = none).
    public static let reasonHints: [String: String?] = [
        "context": nil,
        "cue:issue": "Mentioned issue",
        "cue:repo": "This chat's repo",
        "cue:url": "Shared link's repo",
        "recent": "Last used",
        "activity": "Most active",
        "only": nil,
        "all": nil,
    ]

    public static let recentMax = 3
    /// Fixture `storage.key`: per account and surface (`chat` | `issue` | `share`).
    public static let storageKey = "scope-recent:v1:{account}:{surface}"
    /// Fixture `storage.legacy.ios`: account-less, seeds the active account once.
    public static let legacyKey = "picker_last_used_board_v1"

    public static func recentKey(account: String, surface: String) -> String {
        storageKey.replacingOccurrences(of: "{account}", with: account).replacingOccurrences(of: "{surface}", with: surface)
    }

    public enum Mode: String, Sendable { case team, teamBoard }

    public struct Team: Equatable, Sendable {
        public let id: String
        public let name: String
        public let lastActivityAt: String?
        public init(id: String, name: String, lastActivityAt: String? = nil) {
            self.id = id
            self.name = name
            self.lastActivityAt = lastActivityAt
        }
    }

    public struct Board: Equatable, Sendable {
        public let id: String
        public let teamId: String
        public let name: String
        public let prefix: String
        public let sortOrder: Double
        public let icon: String?
        public let repositoryId: String?
        public init(id: String, teamId: String, name: String, prefix: String, sortOrder: Double, icon: String? = nil, repositoryId: String? = nil) {
            self.id = id
            self.teamId = teamId
            self.name = name
            self.prefix = prefix
            self.sortOrder = sortOrder
            self.icon = icon
            self.repositoryId = repositoryId
        }
    }

    public struct Repository: Equatable, Sendable {
        public let id: String
        public let teamId: String
        public let fullName: String
        public init(id: String, teamId: String, fullName: String) {
            self.id = id
            self.teamId = teamId
            self.fullName = fullName
        }
    }

    public struct Issue: Equatable, Sendable {
        public let identifier: String
        public let boardId: String
        public init(identifier: String, boardId: String) {
            self.identifier = identifier
            self.boardId = boardId
        }
    }

    public struct Entry: Equatable, Sendable {
        public let teamId: String
        public let boardId: String?
        public init(teamId: String, boardId: String? = nil) {
            self.teamId = teamId
            self.boardId = boardId
        }
    }

    /// The viewer's world: teams in sidebar order.
    public struct World: Sendable {
        public let teams: [Team]
        public let boards: [Board]
        public let repositories: [Repository]
        public let issues: [Issue]
        public init(teams: [Team], boards: [Board], repositories: [Repository] = [], issues: [Issue] = []) {
            self.teams = teams
            self.boards = boards
            self.repositories = repositories
            self.issues = issues
        }
    }

    public struct Context: Sendable {
        public let boardId: String?
        public let teamId: String?
        public let teamIds: [String]?
        public init(boardId: String? = nil, teamId: String? = nil, teamIds: [String]? = nil) {
            self.boardId = boardId
            self.teamId = teamId
            self.teamIds = teamIds
        }
    }

    public struct Cues: Sendable {
        public let issueRefs: [String]
        public let repositoryId: String?
        public let url: String?
        public init(issueRefs: [String] = [], repositoryId: String? = nil, url: String? = nil) {
            self.issueRefs = issueRefs
            self.repositoryId = repositoryId
            self.url = url
        }
    }

    /// `reason`: context | cue:issue | cue:repo | cue:url | recent | activity | only | all; nil = no default.
    public struct Default: Equatable, Sendable {
        public var teamId: String?
        public var boardId: String?
        public var teamIds: [String]?
        public var reason: String?
        public init(teamId: String? = nil, boardId: String? = nil, teamIds: [String]? = nil, reason: String? = nil) {
            self.teamId = teamId
            self.boardId = boardId
            self.teamIds = teamIds
            self.reason = reason
        }
    }

    public struct Value: Equatable, Sendable {
        public let teamId: String?
        public let boardId: String?
        public let teamIds: [String]?
        public init(teamId: String? = nil, boardId: String? = nil, teamIds: [String]? = nil) {
            self.teamId = teamId
            self.boardId = boardId
            self.teamIds = teamIds
        }
    }

    public struct Option: Equatable, Sendable {
        public let id: String
        public let team: String
        public let board: String?
        public let label: String
        public let prefix: String?
        public let icon: String?
        public let hint: String?
    }

    public struct Section: Equatable, Sendable {
        public let id: String
        public let title: String
        public let options: [Option]
    }

    private struct Index {
        let teams: [Team]
        let teamById: [String: Team]
        let boardsByTeam: [String: [Board]]
        let boardById: [String: Board]

        init(_ world: World) {
            teams = world.teams
            var byId: [String: Team] = [:]
            for team in world.teams where byId[team.id] == nil { byId[team.id] = team }
            teamById = byId
            var grouped: [String: [Board]] = [:]
            var boards: [String: Board] = [:]
            for board in world.boards where byId[board.teamId] != nil {
                grouped[board.teamId, default: []].append(board)
                boards[board.id] = board
            }
            // A stable sort: equal sortOrders keep their given order.
            boardsByTeam = grouped.mapValues { list in
                list.enumerated().sorted { a, b in
                    a.element.sortOrder != b.element.sortOrder ? a.element.sortOrder < b.element.sortOrder : a.offset < b.offset
                }.map(\.element)
            }
            boardById = boards
        }

        func boards(of teamId: String) -> [Board] { boardsByTeam[teamId] ?? [] }
        var orderedBoards: [Board] { teams.flatMap { boards(of: $0.id) } }
    }

    static func githubRepo(_ url: String) -> String? {
        var rest = url.trimmingCharacters(in: .whitespacesAndNewlines)
        for scheme in ["https://", "http://"] where rest.lowercased().hasPrefix(scheme) {
            rest = String(rest.dropFirst(scheme.count))
            break
        }
        let path = rest.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? ""
        let parts = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        var host = (parts.first ?? "").lowercased()
        if host.hasPrefix("www.") { host = String(host.dropFirst(4)) }
        guard host == "github.com", parts.count >= 3, !parts[1].isEmpty, !parts[2].isEmpty else { return nil }
        var repo = parts[2]
        if repo.lowercased().hasSuffix(".git") { repo = String(repo.dropLast(4)) }
        return "\(parts[1])/\(repo)".lowercased()
    }

    public static func resolveDefault(
        world: World,
        mode: Mode,
        multi: Bool = false,
        context: Context = Context(),
        cues: Cues = Cues(),
        recents: [Entry] = []
    ) -> Default {
        let ix = Index(world)
        if multi {
            let stored = Set(context.teamIds ?? [])
            let picked = ix.teams.filter { stored.contains($0.id) }.map(\.id)
            if picked.isEmpty || picked.count == ix.teams.count { return Default(reason: "all") }
            return Default(teamIds: picked, reason: "context")
        }
        let boardMode = mode == .teamBoard
        func usable(_ teamId: String) -> Bool {
            ix.teamById[teamId] != nil && (!boardMode || !ix.boards(of: teamId).isEmpty)
        }
        func boardIn(_ teamId: String) -> String? {
            guard boardMode else { return nil }
            let recent = recents.first { entry in
                guard entry.teamId == teamId, let id = entry.boardId else { return false }
                return ix.boardById[id]?.teamId == teamId
            }
            return recent?.boardId ?? ix.boards(of: teamId).first?.id
        }
        func atBoard(_ board: Board, _ reason: String) -> Default {
            Default(teamId: board.teamId, boardId: boardMode ? board.id : nil, reason: reason)
        }
        func atTeam(_ teamId: String, _ reason: String) -> Default {
            Default(teamId: teamId, boardId: boardIn(teamId), reason: reason)
        }
        func viaRepo(_ repositoryId: String, _ reason: String) -> Default? {
            if let board = ix.orderedBoards.first(where: { $0.repositoryId == repositoryId }) { return atBoard(board, reason) }
            guard let repo = world.repositories.first(where: { $0.id == repositoryId }), usable(repo.teamId) else { return nil }
            return atTeam(repo.teamId, reason)
        }

        // 1 context
        if let id = context.boardId, let board = ix.boardById[id] { return atBoard(board, "context") }
        if let teamId = context.teamId, usable(teamId) { return atTeam(teamId, "context") }

        // 2 cue:issue
        for reference in cues.issueRefs {
            let wanted = reference.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            if let synced = world.issues.first(where: { $0.identifier.uppercased() == wanted }),
               let board = ix.boardById[synced.boardId] {
                return atBoard(board, "cue:issue")
            }
            guard let dash = wanted.lastIndex(of: "-"), dash > wanted.startIndex else { continue }
            let prefix = String(wanted[..<dash])
            let matches = ix.orderedBoards.filter { $0.prefix.uppercased() == prefix }
            if matches.count == 1 { return atBoard(matches[0], "cue:issue") }
        }

        // 3 cue:repo
        if let id = cues.repositoryId, let hit = viaRepo(id, "cue:repo") { return hit }

        // 4 cue:url
        if let url = cues.url, let linked = githubRepo(url),
           let repo = world.repositories.first(where: { $0.fullName.lowercased() == linked }),
           let hit = viaRepo(repo.id, "cue:url") {
            return hit
        }

        // 5 recent
        for entry in recents where usable(entry.teamId) {
            if let id = entry.boardId, let board = ix.boardById[id], board.teamId == entry.teamId {
                return atBoard(board, "recent")
            }
            return atTeam(entry.teamId, "recent")
        }

        // 6 activity
        var active: Team?
        for team in ix.teams {
            guard let at = team.lastActivityAt, usable(team.id) else { continue }
            if active == nil || at > (active?.lastActivityAt ?? "") { active = team }
        }
        if let active { return atTeam(active.id, "activity") }

        // 7 only
        let candidates = ix.teams.filter { usable($0.id) }
        if candidates.count == 1 { return atTeam(candidates[0].id, "only") }
        return Default()
    }

    private static func teamOption(_ team: Team) -> Option {
        Option(id: team.id, team: team.id, board: nil, label: team.name, prefix: nil, icon: nil, hint: nil)
    }

    private static func boardOption(_ board: Board, hint: String?) -> Option {
        Option(id: board.id, team: board.teamId, board: board.id, label: board.name, prefix: board.prefix, icon: board.icon, hint: hint)
    }

    public static func options(
        world: World,
        mode: Mode,
        multi: Bool = false,
        recents: [Entry] = [],
        resolved: Default? = nil,
        query: String = ""
    ) -> [Section] {
        let ix = Index(world)
        let boardMode = mode == .teamBoard
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var sections: [Section] = []

        if q.isEmpty && !multi {
            var entries: [Entry] = []
            if let lead = resolved, let teamId = lead.teamId, let reason = lead.reason,
               reason == "context" || reason.hasPrefix("cue:") {
                entries.append(Entry(teamId: teamId, boardId: lead.boardId))
            }
            entries.append(contentsOf: recents)
            var seen = Set<String>()
            var options: [Option] = []
            for entry in entries {
                if options.count >= recentMax { break }
                guard let team = ix.teamById[entry.teamId] else { continue }
                let option: Option
                if boardMode {
                    guard let id = entry.boardId, let board = ix.boardById[id], board.teamId == team.id else { continue }
                    option = boardOption(board, hint: team.name)
                } else {
                    option = teamOption(team)
                }
                if seen.insert(option.id).inserted { options.append(option) }
            }
            if !options.isEmpty { sections.append(Section(id: "suggested", title: Copy.suggested, options: options)) }
        }

        func hit(_ text: String) -> Bool { q.isEmpty || text.lowercased().contains(q) }
        if boardMode {
            for team in ix.teams {
                let teamHit = hit(team.name)
                let options = ix.boards(of: team.id)
                    .filter { teamHit || hit($0.name) || hit($0.prefix) }
                    .map { boardOption($0, hint: nil) }
                if !options.isEmpty { sections.append(Section(id: team.id, title: team.name, options: options)) }
            }
        } else {
            let options = ix.teams.filter { hit($0.name) }.map(teamOption)
            if !options.isEmpty { sections.append(Section(id: "teams", title: Copy.teams, options: options)) }
        }
        return sections
    }

    public static func pillLabel(world: World, mode: Mode, value: Value, multi: Bool = false) -> String {
        let ix = Index(world)
        if multi {
            let picked = Set(value.teamIds ?? [])
            let teams = ix.teams.filter { picked.contains($0.id) }
            if teams.isEmpty || teams.count == ix.teams.count { return Copy.all }
            if teams.count == 1 { return teams[0].name }
            return Copy.more.replacingOccurrences(of: "{name}", with: teams[0].name)
                .replacingOccurrences(of: "{n}", with: "\(teams.count - 1)")
        }
        if mode == .teamBoard {
            guard let id = value.boardId, let board = ix.boardById[id], let team = ix.teamById[board.teamId] else {
                return Copy.chooseBoard
            }
            return Copy.pair.replacingOccurrences(of: "{team}", with: team.name).replacingOccurrences(of: "{board}", with: board.name)
        }
        guard let id = value.teamId, let team = ix.teamById[id] else { return Copy.chooseTeam }
        return team.name
    }

    /// A successful create's destination leads the surface's recents.
    public static func recordUse(_ recents: [Entry], _ entry: Entry) -> [Entry] {
        Array(([entry] + recents.filter { $0 != entry }).prefix(recentMax))
    }
}

// ── The multi arm (#EXP-2321, `multiPick`) ───────────────────────────────────

extension ScopePicker {
    /// Fixture `multiPick.copy`.
    public enum MultiCopy {
        public static let all = "All teams"
        public static let only = "Only this team"
        public static let done = "Done"
    }

    /// Fixture `multiPick.testIds`.
    public enum MultiTestIds {
        public static let all = "scope-shortcut-all"
        public static let only = "scope-shortcut-only"
        public static let done = "scope-done"
    }

    /// The checked teams, sidebar order; nil (or none left) = every team.
    private static func checkedTeams(_ teams: [Team], _ teamIds: [String]?) -> [Team] {
        let kept = teams.filter { teamIds?.contains($0.id) == true }
        return teamIds == nil || kept.isEmpty ? teams : kept
    }

    /// A row press (`toggleCases`): the new checked set (nil = every team);
    /// the last checked team and a `locked` one (a plain chat's own) never
    /// uncheck.
    public static func multiToggle(teams: [Team], teamIds: [String]?, toggle: String, locked: String? = nil) -> [String]? {
        var checked = Set(checkedTeams(teams, teamIds).map(\.id))
        if checked.contains(toggle) {
            if checked.count > 1, toggle != locked { checked.remove(toggle) }
        } else if teams.contains(where: { $0.id == toggle }) {
            checked.insert(toggle)
        }
        let next = teams.filter { checked.contains($0.id) }.map(\.id)
        return next.count == teams.count ? nil : next
    }

    public struct MultiShortcut: Equatable, Sendable {
        /// `all` | `only`.
        public let id: String
        public let label: String
        public let enabled: Bool
        public let active: Bool
        /// What a press sets (nil = every team; a disabled one sets nothing).
        public let teamIds: [String]?
    }

    /// The two chips over the rows (`shortcutCases`): All teams, Only this
    /// team (`current` = the surface's team; nil = none).
    public static func multiShortcuts(teams: [Team], teamIds: [String]?, current: String?) -> [MultiShortcut] {
        let checked = checkedTeams(teams, teamIds)
        let every = checked.count == teams.count
        let team = teams.first { $0.id == current }
        return [
            MultiShortcut(id: "all", label: MultiCopy.all, enabled: true, active: every, teamIds: nil),
            MultiShortcut(
                id: "only",
                label: MultiCopy.only,
                enabled: team != nil,
                active: team != nil && !every && checked.count == 1 && checked[0].id == team?.id,
                teamIds: team.map { [$0.id] }
            ),
        ]
    }

    public enum MultiKeyAction: String, Sendable { case toggle, toggleClear, close }

    /// A key in the open multi picker's search field (`keyCases`; a hardware
    /// keyboard).
    public static func multiKey(key: String, query: String) -> MultiKeyAction? {
        let typed = !query.isEmpty
        switch key {
        case " ": return typed ? nil : .toggle
        case "Enter": return typed ? .toggleClear : .close
        case "Escape": return .close
        default: return nil
        }
    }

    /// The checked teams' names, sidebar order (`namesCases`): the pill's
    /// accessibility label, joined by ", ".
    public static func multiNames(teams: [Team], teamIds: [String]?) -> [String] {
        checkedTeams(teams, teamIds).map(\.name)
    }
}

// ── The device arm (#EXP-2305, `devicePick`) ─────────────────────────────────

extension ScopePicker {
    /// Fixture `devicePick.copy`.
    public enum DeviceCopy {
        public static let empty = "No teams"
        public static let none = "None"
    }

    /// Fixture `devicePick.testIds`.
    public enum DeviceTestIds {
        public static let none = "scope-shortcut-none"
    }

    private static func deviceChecked(_ teams: [Team], _ teamIds: [String]) -> [Team] {
        let picked = Set(teamIds)
        return teams.filter { picked.contains($0.id) }
    }

    /// A row press (`toggleCases`): the new checked set over `teams` (their
    /// order), explicit and possibly empty; ids not listed drop.
    public static func deviceToggle(teams: [Team], teamIds: [String], toggle: String) -> [String] {
        var checked = Set(deviceChecked(teams, teamIds).map(\.id))
        if checked.contains(toggle) {
            checked.remove(toggle)
        } else if teams.contains(where: { $0.id == toggle }) {
            checked.insert(toggle)
        }
        return teams.filter { checked.contains($0.id) }.map(\.id)
    }

    public struct DeviceShortcut: Equatable, Sendable {
        /// `all` | `none`.
        public let id: String
        public let label: String
        public let active: Bool
        public let teamIds: [String]
    }

    /// The two chips over the rows (`shortcutCases`): All teams, None.
    public static func deviceShortcuts(teams: [Team], teamIds: [String]) -> [DeviceShortcut] {
        let checked = deviceChecked(teams, teamIds)
        return [
            DeviceShortcut(
                id: "all", label: MultiCopy.all,
                active: !teams.isEmpty && checked.count == teams.count, teamIds: teams.map(\.id)
            ),
            DeviceShortcut(id: "none", label: DeviceCopy.none, active: checked.isEmpty, teamIds: []),
        ]
    }

    /// The pill (`labelCases`): No teams, a name, `{name} +{n}`, All teams.
    public static func deviceLabel(teams: [Team], teamIds: [String]) -> String {
        let checked = deviceChecked(teams, teamIds)
        if checked.isEmpty { return DeviceCopy.empty }
        if checked.count == teams.count && checked.count > 1 { return Copy.all }
        if checked.count == 1 { return checked[0].name }
        return Copy.more.replacingOccurrences(of: "{name}", with: checked[0].name)
            .replacingOccurrences(of: "{n}", with: "\(checked.count - 1)")
    }
}

// ── Live cues (#EXP-2273, iOS #EXP-2275) ─────────────────────────────────────

extension ScopePicker {
    /// Fixture `flash.durationMs`: how long the pill flashes when a cue moved it.
    public static let flashMs = 2400

    public struct TextCues: Equatable, Sendable {
        public let issueRefs: [String]
        public let url: String?
        public init(issueRefs: [String] = [], url: String? = nil) {
            self.issueRefs = issueRefs
            self.url = url
        }
    }

    private static let refPattern = try! NSRegularExpression(
        pattern: "(?:(?<![A-Za-z0-9_#])#|/issues/)([A-Za-z][A-Za-z0-9]*-[0-9]+)(?![A-Za-z0-9_-])"
    )
    private static let linkPattern = try! NSRegularExpression(
        pattern: "https?://(?:www\\.)?github\\.com/[^\\s<>()\\[\\]\"'`]*", options: [.caseInsensitive]
    )

    /// What a text says about where it goes (`textCueCases`).
    public static func textCues(_ text: String) -> TextCues {
        let ns = text as NSString
        let range = NSRange(location: 0, length: ns.length)
        var refs: [String] = []
        for match in refPattern.matches(in: text, range: range) {
            let ref = ns.substring(with: match.range(at: 1))
            if !refs.contains(where: { $0.uppercased() == ref.uppercased() }) { refs.append(ref) }
        }
        var url: String?
        if let match = linkPattern.firstMatch(in: text, range: range) {
            var link = ns.substring(with: match.range)
            while let last = link.last, ".,;:!?".contains(last) { link.removeLast() }
            url = link
        }
        return TextCues(issueRefs: refs, url: url)
    }

    /// A new chat's `cues.repositoryId` (`repositoryCueCases`): the
    /// repository picked by hand, else the one repository every worktree of
    /// the device picked by hand belongs to.
    public static func repositoryCue(picked: String?, deviceRepositories: [String], repositories: [Repository]) -> String? {
        if let picked, !picked.isEmpty { return picked }
        let names = Set(deviceRepositories.map { $0.lowercased() })
        guard names.count == 1 else { return nil }
        return repositories.first { names.contains($0.fullName.lowercased()) }?.id
    }

    /// What the pill shows after a fresh resolve (`followCases`).
    public static func follow(opened: Default, held: Default, fresh: Default, picked: Bool) -> (scope: Default, flash: Bool) {
        if picked { return (held, false) }
        if fresh.reason?.hasPrefix("cue:") == true {
            return (fresh, fresh.teamId != held.teamId || fresh.boardId != held.boardId)
        }
        return (opened.teamId == nil ? held : opened, false)
    }
}

extension ScopePicker {
    /// What a surface's pill shows while its cues change (web
    /// `useLiveScope`): `follow` over the last shown pick; `flash` counts
    /// the cues that moved it (the pill flashes on each).
    public struct LiveScope: Equatable, Sendable {
        public private(set) var scope: Default?
        public private(set) var flash = 0

        public init(scope: Default? = nil) {
            self.scope = scope
        }

        private static func same(_ a: Default?, _ b: Default?) -> Bool {
            a?.teamId == b?.teamId && a?.boardId == b?.boardId && a?.reason == b?.reason && (a == nil) == (b == nil)
        }

        /// `opened` nil = the surface has no default yet; `fresh` = the
        /// resolve over the cues of right now. True = the pill flashes.
        @discardableResult
        public mutating func update(opened: Default?, fresh: Default?, picked: Bool) -> Bool {
            guard let opened, let fresh else {
                if !Self.same(scope, opened) { scope = opened }
                return false
            }
            let next = ScopePicker.follow(opened: opened, held: scope ?? opened, fresh: fresh, picked: picked)
            guard !Self.same(next.scope, scope) else { return false }
            scope = next.scope
            if next.flash { flash += 1 }
            return next.flash
        }
    }
}
