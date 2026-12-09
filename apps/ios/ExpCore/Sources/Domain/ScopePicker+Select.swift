import Foundation

// ── The popup as THE genUI Select (#EXP-2625, `select`) ──────────────────────

extension ScopePicker {
    /// Fixture `select.copy`.
    public enum SelectCopy {
        public static let onlyTeam = "Only {team}"
        public static let onlyThis = "Only this team"
        public static let count = "{count} teams"
        public static let board = "Board"
        /// #EXP-2628: the phone sheet's titles (the host's purpose).
        public static let moveTitle = "Move to board"
        public static let createTitle = "Create in"
    }

    /// The genUI Select node's props every surface mounts for the scope pick
    /// (`nodeCases`): team mode = one option per team (`image` = its picture
    /// url, "" = initials), multi adds `presets` + `countLabel`; teamBoard =
    /// one option per board under its team's section. `reason` = the
    /// resolved default's: its hint is the picked option's `description`.
    /// `title` (#EXP-2628) = the phone sheet's title; nil = no `title` key.
    public static func selectProps(
        world: World,
        mode: Mode,
        multi: Bool = false,
        value: Value,
        current: String? = nil,
        images: [String: String] = [:],
        reason: String? = nil,
        title: String? = nil
    ) -> CardJSON {
        let body = selectBody(world: world, mode: mode, multi: multi, value: value, current: current, images: images, reason: reason)
        guard let title, !title.isEmpty, var props = body.objectValue else { return body }
        props["title"] = .string(title)
        return .object(props)
    }

    private static func selectBody(
        world: World, mode: Mode, multi: Bool, value: Value, current: String?, images: [String: String], reason: String?
    ) -> CardJSON {
        let ix = Index(world)
        var props: [String: CardJSON] = ["triggerVariant": .string("button"), "name": .string("scope")]
        if mode == .teamBoard {
            var options: [CardJSON] = []
            for team in ix.teams {
                for board in ix.boards(of: team.id) {
                    var option: [String: CardJSON] = [
                        "label": .string(board.name),
                        "selectedLabel": .string(Copy.pair.replacingOccurrences(of: "{team}", with: team.name).replacingOccurrences(of: "{board}", with: board.name)),
                        "value": .string(board.id),
                        "hint": .string(board.prefix), "section": .string(team.name),
                    ]
                    // #EXP-2628: THE board fallback glyph, tinted in its colour.
                    let fallback = board.repositoryId == nil ? "square-kanban" : "code"
                    option["icon"] = .string(board.icon.flatMap { $0.isEmpty ? nil : $0 } ?? fallback)
                    if let color = board.color, !color.isEmpty { option["iconColor"] = .string(color) }
                    options.append(.object(option))
                }
            }
            props["label"] = .string(SelectCopy.board)
            props["placeholder"] = .string(Copy.chooseBoard)
            props["value"] = .string(value.boardId ?? "")
            props["options"] = .array(described(options, picked: value.boardId, reason: reason))
            return .object(props)
        }
        props["label"] = .string(Copy.teams)
        props["placeholder"] = .string(Copy.chooseTeam)
        let options: [CardJSON] = ix.teams.map { team in
            .object([
                "label": .string(team.name), "value": .string(team.id),
                "image": .string(images[team.id] ?? ""), "section": .string(Copy.teams),
            ])
        }
        props["options"] = .array(options)
        guard multi else {
            props["options"] = .array(described(options, picked: value.teamId, reason: reason))
            props["value"] = .string(value.teamId ?? "")
            return .object(props)
        }
        let checked = checkedTeams(ix.teams, value.teamIds).map(\.id)
        let only: CardJSON = if let team = ix.teams.first(where: { $0.id == current }) {
            .object([
                "label": .string(SelectCopy.onlyTeam.replacingOccurrences(of: "{team}", with: team.name)),
                "values": .array([.string(team.id)]),
            ])
        } else {
            .object(["label": .string(SelectCopy.onlyThis), "values": .array([]), "disabled": .bool(true)])
        }
        props["multiple"] = .bool(true)
        props["value"] = .string(checked.joined(separator: ","))
        props["presets"] = .array([.object(["label": .string(Copy.all)]), only])
        props["countLabel"] = .string(SelectCopy.count)
        return .object(props)
    }

    /// The picked option carries the default's reason hint as its description.
    private static func described(_ options: [CardJSON], picked: String?, reason: String?) -> [CardJSON] {
        guard let reason, let hint = reasonHints[reason] ?? nil, let picked else { return options }
        return options.map { option in
            guard var fields = option.objectValue, fields["value"] == .string(picked) else { return option }
            fields["description"] = .string(hint)
            return .object(fields)
        }
    }

    /// The Select's `change {value}` as the scope value (`changeCases`):
    /// teamBoard = the board and its team; multi = the comma list in
    /// sidebar order with `locked` added back, empty or every team = nil.
    public static func selectChange(world: World, mode: Mode, multi: Bool = false, value: String, locked: String? = nil) -> Value {
        let ix = Index(world)
        if mode == .teamBoard {
            guard let board = ix.boardById[value] else { return Value() }
            return Value(teamId: board.teamId, boardId: board.id)
        }
        guard multi else { return Value(teamId: value.isEmpty ? nil : value) }
        var picked = Set(value.split(separator: ",").map(String.init).filter { !$0.isEmpty })
        if let locked, !locked.isEmpty { picked.insert(locked) }
        let ids = ix.teams.filter { picked.contains($0.id) }.map(\.id)
        return Value(teamIds: ids.isEmpty || ids.count == ix.teams.count ? nil : ids)
    }
}
