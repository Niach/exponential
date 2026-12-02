import ExpCore
import SwiftUI
import UIKit

/// #EXP-2249 / #EXP-2263 (scope-picker.json): THE ScopePicker on iOS, the
/// one control every place a team or a team › board is picked (the
/// composer's controls row, the New issue page). Not a genUI primitive: an
/// Exponential control on THE picker (`GlassPicker`: the bottom sheet, its
/// search field, sectioned rows) driven by the pure `ScopePicker` model.
/// The trigger = THE small glass pill always showing its value
/// (`ScopePicker.pillLabel`) with the trailing chevron; the sheet = search +
/// Suggested + a section per team (team mode one Teams section). Rows: the
/// team avatar (team mode) or the board's glyph in its colour, the label, the
/// option's hint as the muted second line, the board prefix muted trailing,
/// the check trailing (multi: a check per picked team). The resolver's reason
/// hint (`ScopePicker.reasonHints`) is the sheet's caption. #EXP-2275: each
/// bump of `flash` (a live cue moved the pick) paints the pill `primary` for
/// `ScopePicker.flashMs` (no tooltip on a phone: the reason stays the
/// sheet's caption) and announces the reason to VoiceOver. #EXP-2321
/// (`multiPick`): the multi sheet STAYS OPEN while rows toggle (each toggle
/// applies at once, `ScopePicker.multiToggle`), the All teams / Only this
/// team chips sit under the search, a checked row wears the highlight plus
/// the trailing check, and Done pinned at the bottom closes. The pill's
/// accessibility label = the checked teams' names. #EXP-2305 (`devicePick`,
/// `device: true`): the multi arm over an EXPLICIT set that may be empty (a
/// device's teams): rows toggle through `ScopePicker.deviceToggle`, the chips
/// are All teams / None, the pill reads `ScopePicker.deviceLabel`.
public struct ScopePickerControl: View {
    public let world: ScopePicker.World
    public let mode: ScopePicker.Mode
    /// The Assistant's (and an existing plain chat's) checkboxes.
    public let multi: Bool
    /// #EXP-2305: the device arm (implies `multi`; `teamIds` explicit).
    public let device: Bool
    /// The pill's test id (nil = the scope pill's).
    public let testId: String?
    public let value: ScopePicker.Value
    /// The surface's recents (Suggested).
    public let recents: [ScopePicker.Entry]
    /// The resolved default: a context or cue default leads Suggested.
    public let resolved: ScopePicker.Default?
    /// The reason hint the sheet captions (nil = none).
    public let hint: String?
    /// The teams' images (`teams.icon_url`).
    public let teamIcons: [String: String]
    /// The boards' hex colours.
    public let boardColors: [String: String]
    /// Multi: the team that always stays checked (a plain root's own).
    public let lockedTeamId: String?
    /// Multi: the `Only this team` shortcut's team; nil = disabled.
    public let currentTeamId: String?
    public let disabled: Bool
    /// Counts the cues that moved the pick: each makes the pill flash.
    public let flash: Int
    /// A pill mounted mid-flash (its host rebuilt it) flashes until then.
    public let flashUntil: Date?
    public let open: Binding<Bool>?
    public let hideTrigger: Bool
    /// The sheet finished closing (a host-driven picker promotes its pick).
    public let onDismiss: (() -> Void)?
    /// Single: the picked {teamId, boardId}; multi: `teamIds` in sidebar
    /// order (every team = nil).
    public let onPick: (ScopePicker.Value) -> Void

    @State private var query = ""
    @State private var flashing = false
    @State private var flashSeen: Int?

    public init(
        world: ScopePicker.World,
        mode: ScopePicker.Mode,
        multi: Bool = false,
        device: Bool = false,
        testId: String? = nil,
        value: ScopePicker.Value,
        recents: [ScopePicker.Entry] = [],
        resolved: ScopePicker.Default? = nil,
        hint: String? = nil,
        teamIcons: [String: String] = [:],
        boardColors: [String: String] = [:],
        lockedTeamId: String? = nil,
        currentTeamId: String? = nil,
        disabled: Bool = false,
        flash: Int = 0,
        flashUntil: Date? = nil,
        open: Binding<Bool>? = nil,
        hideTrigger: Bool = false,
        onDismiss: (() -> Void)? = nil,
        onPick: @escaping (ScopePicker.Value) -> Void
    ) {
        self.world = world
        self.mode = mode
        self.multi = multi || device
        self.device = device
        self.testId = testId
        self.value = value
        self.recents = recents
        self.resolved = resolved
        self.hint = hint
        self.teamIcons = teamIcons
        self.boardColors = boardColors
        self.lockedTeamId = lockedTeamId
        self.currentTeamId = currentTeamId
        self.disabled = disabled
        self.flash = flash
        self.flashUntil = flashUntil
        self.open = open
        self.hideTrigger = hideTrigger
        self.onDismiss = onDismiss
        self.onPick = onPick
    }

    /// A row's picker value: its section and option (a Suggested board is
    /// also in its team's section).
    nonisolated static func rowValue(section: String, option: String) -> String { "\(section)|\(option)" }

    nonisolated static func optionId(_ rowValue: String) -> String {
        rowValue.split(separator: "|", maxSplits: 1).last.map(String.init) ?? rowValue
    }

    private var sections: [ScopePicker.Section] {
        ScopePicker.options(world: world, mode: mode, multi: multi, recents: recents, resolved: resolved, query: query)
    }

    /// The picked option ids: the board (teamBoard), the team, or every
    /// checked team (multi; nil = every team).
    private var pickedIds: Set<String> {
        if device { return Set(value.teamIds ?? []) }
        if multi { return Set(value.teamIds ?? world.teams.map(\.id)) }
        if mode == .teamBoard { return Set([value.boardId].compactMap { $0 }) }
        return Set([value.teamId].compactMap { $0 })
    }

    private var items: [PickerItem<String>] {
        sections.flatMap { section in
            section.options.map { option in
                PickerItem(
                    value: Self.rowValue(section: section.id, option: option.id),
                    label: option.label,
                    icon: option.board == nil ? nil : (BoardTypeDisplay.iconName(for: option.icon)
                        ?? (world.boards.first { $0.id == option.board }?.repositoryId != nil ? "code" : "square-kanban")),
                    color: option.board.flatMap { boardColors[$0] }.flatMap { Color(hex: $0) },
                    description: option.hint,
                    keywords: [option.label],
                    identifier: option.prefix,
                    section: section.title
                )
            }
        }
    }

    private var selection: Set<String> {
        let picked = pickedIds
        return Set(items.filter { picked.contains(Self.optionId($0.value)) }.map(\.value))
    }

    public var label: String {
        device
            ? ScopePicker.deviceLabel(teams: world.teams, teamIds: value.teamIds ?? [])
            : ScopePicker.pillLabel(world: world, mode: mode, value: value, multi: multi)
    }

    /// The pill's accessibility label: multi = the checked teams' names.
    private var spokenLabel: String {
        if device {
            let picked = Set(value.teamIds ?? [])
            let names = world.teams.filter { picked.contains($0.id) }.map(\.name)
            return names.isEmpty ? label : names.joined(separator: ", ")
        }
        return multi ? ScopePicker.multiNames(teams: world.teams, teamIds: value.teamIds).joined(separator: ", ") : label
    }

    public var body: some View {
        GlassPicker(
            items: items,
            mode: multi ? .multi : .single,
            value: selection,
            onChange: pick,
            search: true,
            emptyText: "No results",
            title: hint,
            disabled: disabled,
            searchPlaceholder: mode == .teamBoard ? "Search boards" : "Search teams",
            query: $query,
            open: open,
            hideTrigger: hideTrigger,
            onDismiss: {
                query = ""
                onDismiss?()
            },
            header: multi ? { AnyView(shortcuts) } : nil,
            doneLabel: multi ? ScopePicker.MultiCopy.done : nil,
            doneIdentifier: ScopePicker.MultiTestIds.done,
            renderMark: { item in
                guard mode == .team else { return nil }
                let id = Self.optionId(item.value)
                return AnyView(TeamAvatar(iconUrl: teamIcons[id], size: 20).foregroundStyle(.white))
            },
            renderItem: { item in
                AnyView(ScopePickerRowBody(item: item, checked: multi && selection.contains(item.value)))
            },
            sheetIdentifier: "scope-picker",
            trigger: { pill }
        )
        // Multi = the row's highlight (+ the body's trailing check).
        .pickerCheckMarks(!multi)
        // The fixture's test id on the trigger (over the picker's own).
        .accessibilityIdentifier(testId ?? ScopePicker.TestIds.pill)
        .task(id: flash) {
            // A pill mounting on a count flashes only for what is left of a
            // flash its host started; else only a change does.
            var duration = Double(ScopePicker.flashMs) / 1000
            if let seen = flashSeen {
                guard flash != seen else { flashing = false; return }
            } else {
                let left = flashUntil?.timeIntervalSinceNow ?? 0
                guard left > 0 else { flashSeen = flash; return }
                duration = left
            }
            flashSeen = flash
            withAnimation(.easeOut(duration: 0.2)) { flashing = true }
            if let hint { UIAccessibility.post(notification: .announcement, argument: "\(label), \(hint)") }
            try? await Task.sleep(for: .seconds(duration))
            withAnimation(.easeOut(duration: 0.4)) { flashing = false }
        }
    }

    private func pick(_ next: Set<String>) {
        if !multi {
            // Single: the row tapped is the one not picked before.
            guard let row = next.first(where: { !selection.contains($0) }) ?? next.first else { return }
            let id = Self.optionId(row)
            if mode == .teamBoard, let board = world.boards.first(where: { $0.id == id }) {
                onPick(ScopePicker.Value(teamId: board.teamId, boardId: board.id))
            } else {
                onPick(ScopePicker.Value(teamId: id))
            }
            return
        }
        // Multi (#EXP-2321 `multiPick`): the pressed row toggles at once and
        // the sheet stays open; the last checked team (and a locked one)
        // stays checked; every team checked = nil.
        let before = pickedIds
        let picked = Set(next.map(Self.optionId))
        guard let tapped = before.symmetricDifference(picked).first else { return }
        if device {
            // #EXP-2305 (`devicePick`): explicit, the last team unchecks too.
            let current = value.teamIds ?? []
            let after = ScopePicker.deviceToggle(teams: world.teams, teamIds: current, toggle: tapped)
            if after != current { onPick(ScopePicker.Value(teamIds: after)) }
            return
        }
        let after = ScopePicker.multiToggle(
            teams: world.teams, teamIds: value.teamIds, toggle: tapped, locked: lockedTeamId
        )
        if after != value.teamIds { onPick(ScopePicker.Value(teamIds: after)) }
    }

    /// #EXP-2321: the two shortcut chips under the search (THE select pill).
    @ViewBuilder
    private var shortcuts: some View {
        if device {
            deviceShortcuts
        } else {
            multiShortcuts
        }
    }

    /// #EXP-2305 (`devicePick`): All teams, None.
    private var deviceShortcuts: some View {
        HStack(spacing: 8) {
            ForEach(ScopePicker.deviceShortcuts(teams: world.teams, teamIds: value.teamIds ?? []), id: \.id) { shortcut in
                GlassPill(
                    shortcut.label,
                    mode: .select(isSelected: shortcut.active) {
                        guard !shortcut.active else { return }
                        onPick(ScopePicker.Value(teamIds: shortcut.teamIds))
                    }
                )
                .accessibilityIdentifier(shortcut.id == "all" ? ScopePicker.MultiTestIds.all : ScopePicker.DeviceTestIds.none)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, GlassPickerTokens.searchHPadding)
        .padding(.bottom, GlassPickerTokens.searchVPadding)
    }

    private var multiShortcuts: some View {
        HStack(spacing: 8) {
            ForEach(
                ScopePicker.multiShortcuts(teams: world.teams, teamIds: value.teamIds, current: currentTeamId),
                id: \.id
            ) { shortcut in
                GlassPill(
                    shortcut.label,
                    mode: .select(isSelected: shortcut.active) {
                        guard shortcut.enabled, shortcut.teamIds != value.teamIds else { return }
                        onPick(ScopePicker.Value(teamIds: shortcut.teamIds))
                    },
                    enabled: shortcut.enabled
                )
                .accessibilityIdentifier(shortcut.id == "all" ? ScopePicker.MultiTestIds.all : ScopePicker.MultiTestIds.only)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, GlassPickerTokens.searchHPadding)
        .padding(.bottom, GlassPickerTokens.searchVPadding)
    }

    private var pill: some View {
        GlassPill(
            label,
            mode: .readonly,
            primary: flashing,
            enabled: !disabled,
            leading: { leading },
            trailing: {
                AppIcon(AppIcons.uiChevronDown, size: 10)
                    .foregroundStyle(flashing ? DesignTokens.Palette.primaryForeground : .white.opacity(TextOpacity.tertiary))
            }
        )
        // A readonly pill takes no hits: the trigger's tap lands on this.
        .background { Color.clear.contentShape(Capsule()) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(hint.map { "\(spokenLabel), \($0)" } ?? spokenLabel)
    }

    private var markColor: Color { flashing ? DesignTokens.Palette.primaryForeground : .white }

    @ViewBuilder
    private var leading: some View {
        if mode == .teamBoard, let id = value.boardId, let board = world.boards.first(where: { $0.id == id }) {
            AppIcon(
                BoardTypeDisplay.iconName(for: board.icon) ?? (board.repositoryId != nil ? "code" : "square-kanban"),
                size: 12
            )
            .foregroundStyle(boardColors[id].flatMap { Color(hex: $0) } ?? .white.opacity(TextOpacity.secondary))
        } else if !multi, let id = value.teamId {
            TeamAvatar(iconUrl: teamIcons[id], size: 14).foregroundStyle(markColor)
        } else if multi, let first = (value.teamIds ?? []).first, value.teamIds?.count == 1 {
            TeamAvatar(iconUrl: teamIcons[first], size: 14).foregroundStyle(markColor)
        }
    }
}

/// A ScopePicker row's body: the label over the muted hint, the board
/// prefix muted trailing (THE picker row's type).
private struct ScopePickerRowBody: View {
    let item: PickerItem<String>
    /// #EXP-2321: a checked multi row wears the highlight (the primitive's)
    /// PLUS the trailing check, the single arm's glyph.
    var checked = false

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(item.label)
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.primary))
                    .lineLimit(1)
                if let hint = item.description, !hint.isEmpty {
                    Text(hint)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 8)
            if let prefix = item.identifier {
                Text(prefix)
                    .font(.expMono(.caption))
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .lineLimit(1)
                    .fixedSize()
            }
            if checked {
                AppIcon(AppIcons.uiCheck, size: GlassPickerTokens.checkSize)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .accessibilityLabel("Selected")
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(ScopePicker.TestIds.option(ScopePickerControl.optionId(item.value)))
    }
}
