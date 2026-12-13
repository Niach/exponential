import ExpCore
import ExpUI
import SwiftUI

// #EXP-2696 (new-composer.json): the New composer's genUI pieces. Every value
// of the bottom row is THE genUI Select with the `subtle` trigger (read-only
// = the same Select `readOnly`: muted text, no chevron, never opens), and the
// top row is THE genUI Tabs. Both mount through `GenUISelectSurface`.

/// The variant the top row's Tabs wear. #EXP-2696: genUI's `quiet` (no
/// track, the sliding indicator), here and nowhere else.
enum NewComposerTabsStyle {
    static let variant = "quiet"
}

/// One bottom-row value: THE genUI Select, subtle trigger. Its trigger hugs
/// its text up to `maxWidth` and ellipsizes past it (the surface lays out at
/// that width, clipped to the trigger).
struct ComposerFieldSelect: View {
    struct Option: Equatable {
        var label: String
        var value: String
        var icon: String?
        var image: String?
        var iconColor: String?
        var section: String?
        var description: String?
        var disabled = false
    }

    let surfaceId: String
    let title: String
    let options: [Option]
    /// The picked value (a multiple's comma list).
    let value: String
    var placeholder: String
    var multiple = false
    var readOnly = false
    /// A read-only value's reason: only its accessibility hint.
    var reason: String?
    var countLabel: String?
    var maxWidth: CGFloat = 150
    var open: Binding<Bool>?
    var hideTrigger = false
    var onChange: (String) -> Void = { _ in }

    static func optionJSON(_ option: Option) -> CardJSON {
        var fields: [String: CardJSON] = ["label": .string(option.label), "value": .string(option.value)]
        if let icon = option.icon { fields["icon"] = .string(icon) }
        if let image = option.image { fields["image"] = .string(image) }
        if let color = option.iconColor { fields["iconColor"] = .string(color) }
        if let section = option.section { fields["section"] = .string(section) }
        if let description = option.description, !description.isEmpty { fields["description"] = .string(description) }
        if option.disabled { fields["disabled"] = .bool(true) }
        return .object(fields)
    }

    private var tree: CardJSON {
        var props: [String: CardJSON] = [
            "triggerVariant": .string("subtle"),
            "name": .string(surfaceId),
            "label": .string(title),
            "title": .string(title),
            "placeholder": .string(placeholder),
            "options": .array(options.map(Self.optionJSON)),
            "value": .string(value),
        ]
        if multiple { props["multiple"] = .bool(true) }
        if let countLabel { props["countLabel"] = .string(countLabel) }
        if readOnly { props["readOnly"] = .bool(true) }
        return .object([
            "id": .string("\(surfaceId)_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([
                .object([
                    "id": .string(GenUISelectSurface.selectId),
                    "component": .string("Select"),
                    "props": .object(props),
                    "on": .object(["change": .object(["event": .object(["name": .string(GenUISelectSurface.changeEvent)])])]),
                ]),
            ]),
        ])
    }

    var body: some View {
        GenUISelectSurface(
            surfaceId: surfaceId,
            layoutWidth: maxWidth,
            tree: tree,
            open: open,
            hideTrigger: hideTrigger,
            onDismiss: nil,
            onChange: onChange
        )
        .accessibilityElement(children: .contain)
        .accessibilityHint(reason ?? "")
    }
}

/// THE genUI Tabs over the top row's visible tabs: the devices' divider is
/// the first device's `separatorBefore`, an agent's glyph wears its colour.
/// `selected` outside the row (an overflow pick) = none lit.
struct ComposerTabsSurface: View {
    let surfaceId: String
    let tabs: [NewComposer.Tab]
    /// A tab's glyph (an app icon or concept name) by value.
    let icons: [String: String]
    /// A tab's icon colour by value (agents).
    var iconColors: [String: String] = [:]
    let selected: String
    var maxWidth: CGFloat = 360
    let onPick: (String) -> Void

    private var tree: CardJSON {
        let items: [CardJSON] = tabs.map { tab in
            var fields: [String: CardJSON] = ["label": .string(tab.label), "value": .string(tab.value)]
            if let icon = icons[tab.value] { fields["icon"] = .string(icon) }
            if let color = iconColors[tab.value] { fields["iconColor"] = .string(color) }
            if tab.separatorBefore { fields["separatorBefore"] = .bool(true) }
            return .object(fields)
        }
        let value = tabs.contains { $0.value == selected } ? selected : ""
        // The node takes the Select's id: `GenUISelectSurface` measures and
        // routes `change {value}` off it.
        return .object([
            "id": .string("\(surfaceId)_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([
                .object([
                    "id": .string(GenUISelectSurface.selectId),
                    "component": .string("Tabs"),
                    "props": .object([
                        "tabs": .array(items),
                        "value": .string(value),
                        "variant": .string(NewComposerTabsStyle.variant),
                    ]),
                    "on": .object(["change": .object(["event": .object(["name": .string(GenUISelectSurface.changeEvent)])])]),
                ]),
            ]),
        ])
    }

    var body: some View {
        GenUISelectSurface(
            surfaceId: surfaceId,
            layoutWidth: maxWidth,
            tree: tree,
            open: nil,
            hideTrigger: false,
            onDismiss: nil
        ) { picked in
            if !picked.isEmpty, picked != selected { onPick(picked) }
        }
    }
}

/// The team filter's Select (`teamFilterPick` / `teamFilterLabel`): All
/// teams first, the only checked row by default; the single teams below
/// under `Teams`, unchecked.
struct ComposerTeamFilterSelect: View {
    struct Team: Equatable {
        let id: String
        let name: String
        var image: String?
    }

    let teams: [Team]
    let filter: NewComposer.TeamFilter
    var open: Binding<Bool>?
    var hideTrigger = false
    var maxWidth: CGFloat = 150
    let onChange: (NewComposer.TeamFilter) -> Void

    private var current: [String] {
        filter.teamIds ?? [NewComposer.allTeamsValue]
    }

    var body: some View {
        ComposerFieldSelect(
            surfaceId: "composer-teams",
            title: NewComposer.Copy.teams,
            options: [ComposerFieldSelect.Option(label: NewComposer.Copy.allTeams, value: NewComposer.allTeamsValue)]
                + teams.map { team in
                    ComposerFieldSelect.Option(
                        label: team.name, value: team.id, image: team.image, section: NewComposer.Copy.teams
                    )
                },
            value: current.joined(separator: ","),
            placeholder: NewComposer.Copy.allTeams,
            multiple: true,
            countLabel: NewComposer.Copy.teamsCount,
            maxWidth: maxWidth,
            open: open,
            hideTrigger: hideTrigger
        ) { raw in
            // The Select reports the toggled set: the one row that changed is the pick.
            let next = Set(raw.split(separator: ",").map(String.init))
            let before = Set(current)
            let toggled = next.symmetricDifference(before)
            let pick = toggled.contains(NewComposer.allTeamsValue) && next.contains(NewComposer.allTeamsValue)
                ? NewComposer.allTeamsValue
                : toggled.first { $0 != NewComposer.allTeamsValue }
            guard let pick else { return }
            let updated = NewComposer.teamFilterPick(filter, pick: pick, teamIds: teams.map(\.id))
            if updated != filter { onChange(updated) }
        }
        .accessibilityIdentifier(NewComposer.TestIds.teamFilter)
    }
}
