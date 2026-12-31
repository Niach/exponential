import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI

// #EXP-2696 (new-composer.json): the New composer's genUI pieces. Every value
// of the bottom row is THE genUI Select with the `subtle` trigger (read-only
// = the same Select `readOnly`: muted text, no chevron, never opens) but the
// Account pick (#EXP-2782: THE account picker), and the top row is THE genUI
// Tabs. Both mount through `GenUISelectSurface`.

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
        .tabTextSize()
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
        /// #EXP-2782: another signed-in server's team lists under its
        /// server's name (nil = the composer's own `Teams`).
        var section: String?
    }

    let teams: [Team]
    let filter: NewComposer.TeamFilter
    var open: Binding<Bool>?
    var hideTrigger = false
    var maxWidth: CGFloat = 150
    /// #EXP-2782: takes the picked row itself (a team of another server
    /// moves the composer); nil = `teamFilterPick` here.
    var onPick: ((String) -> Void)?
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
                        label: team.name, value: team.id, image: team.image, section: team.section ?? NewComposer.Copy.teams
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
            if let onPick { return onPick(pick) }
            let updated = NewComposer.teamFilterPick(filter, pick: pick, teamIds: teams.map(\.id))
            if updated != filter { onChange(updated) }
        }
        .accessibilityIdentifier(NewComposer.TestIds.teamFilter)
    }
}

/// #EXP-2782: the New composer's Account pick (a device tab, the only row
/// under a box: a running chat's is the "+" Account row) is THE account picker (EXP-872/EXP-1021:
/// brand mark + email over the EXP-992 5h / week / model bars), trigger and
/// all — never a Select of bare emails. Its own capsule trigger, capped at
/// the row's room (the email ellipsizes past it).
struct ComposerAccountPicker: View {
    let options: [AccountOption]
    let current: AccountOption?
    /// Listed but never pickable (#EXP-1535: a refused login).
    var disabledKeys: Set<String> = []
    var maxWidth: CGFloat = 160
    var open: Binding<Bool>?
    let onPick: (AccountOption) -> Void

    var body: some View {
        AccountPicker(
            options: options,
            value: current?.key,
            onChange: { key in
                guard key != current?.key, let picked = options.first(where: { $0.key == key }) else { return }
                onPick(picked)
            },
            mark: { AgentBrandMark.image($0) },
            open: open,
            disabledKeys: disabledKeys,
            title: NewComposerFieldCopy.account
        ) {
            ComposerCappedWidth(maxWidth: maxWidth) {
                // No login picked yet (a session's own one unlisted): the
                // same label over the field's name.
                AccountPickerTriggerLabel(
                    option: current ?? AccountOption(id: "", agent: "", email: NewComposerFieldCopy.account, isLastUsed: false),
                    mark: current.flatMap { AgentBrandMark.image($0.agent) },
                    chevron: options.count > 1
                )
            }
        }
    }
}

/// Hugs its content up to `maxWidth`, then proposes `maxWidth` so a
/// single-line label truncates rather than overflowing a scrolling row.
private struct ComposerCappedWidth: Layout {
    let maxWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let ideal = child.sizeThatFits(.unspecified)
        let width = min(ideal.width, maxWidth, proposal.width ?? .infinity)
        return CGSize(width: width, height: child.sizeThatFits(ProposedViewSize(width: width, height: proposal.height)).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}

/// #EXP-2974 (new-composer.json `rowCases`): the GROUPED top row: Issue · the
/// agent picker · the device picker, always in that order. A press on Issue
/// selects it; a press on a picker only opens its menu (THE genUI Select's
/// popup, on a phone its sheet), a pick there selects the target.
struct ComposerPlaces: View {
    /// `composerRow(…).places` of a grouped row.
    let places: [NewComposer.Place]
    let tabs: [NewComposer.Tab]
    let icons: [String: String]
    var iconColors: [String: String] = [:]
    /// The styleguide opens a picker's menu on mount.
    var openOnMount: NewComposer.TabKind?
    let onPick: (String) -> Void

    @State private var open: NewComposer.TabKind?

    var body: some View {
        ComposerPlacesLayout {
            ForEach(places, id: \.kind) { place in
                if place.menu == nil {
                    button(place) { if let value = place.value { onPick(value) } }
                } else {
                    picker(place)
                }
            }
        }
        .onAppear { if let openOnMount { open = openOnMount } }
    }

    private func button(_ place: NewComposer.Place, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            ComposerPlaceLabel(
                label: place.label, icon: ComposerPlaceLabel.icon(place.value, kind: place.kind, icons: icons),
                iconColor: place.value.flatMap { iconColors[$0] }, selected: place.selected, chevron: place.menu != nil
            )
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(place.selected ? .isSelected : [])
    }

    private func picker(_ place: NewComposer.Place) -> some View {
        let title = place.kind == .agent ? NewComposer.Copy.agent : NewComposer.Copy.device
        let options = (place.menu ?? []).compactMap { value in
            tabs.first { $0.value == value }.map {
                ComposerFieldSelect.Option(
                    label: $0.label, value: value,
                    icon: ComposerPlaceLabel.icon(value, kind: place.kind, icons: icons), iconColor: iconColors[value]
                )
            }
        }
        return button(place) {
            // An empty menu never opens (the only device went offline).
            if !options.isEmpty { open = place.kind }
        }
        .accessibilityLabel(place.label == title ? title : "\(title): \(place.label)")
        .accessibilityIdentifier(place.kind == .agent ? NewComposer.TestIds.agentPlace : NewComposer.TestIds.devicePlace)
        .background(alignment: .topLeading) {
            ComposerFieldSelect(
                surfaceId: "composer-\(place.kind.rawValue)-place",
                title: title,
                options: options,
                // The tick is the recipient's: an unselected place has none,
                // so its default is a pick like any other row.
                value: place.selected ? place.value ?? "" : "",
                placeholder: title,
                open: Binding(get: { open == place.kind }, set: { open = $0 ? place.kind : nil }),
                hideTrigger: true
            ) { picked in
                if !picked.isEmpty { onPick(picked) }
            }
            .frame(width: 0, height: 0)
        }
    }
}

/// A place's look: the quiet Tabs' tab (theme recipe `Tabs.tab`, `variant:
/// quiet`) with a chevron, host-drawn: a genUI tab has no menu of its own.
struct ComposerPlaceLabel: View {
    static let height: CGFloat = 28

    let label: String
    let icon: String?
    var iconColor: String?
    let selected: Bool
    let chevron: Bool

    /// Scales as the surface scales its own text (`tabTextSize`).
    @Environment(\.dynamicTypeSize) private var typeSize

    /// A target that is gone has no glyph of its own: its kind's.
    static func icon(_ value: String?, kind: NewComposer.TabKind, icons: [String: String]) -> String? {
        if let icon = value.flatMap({ icons[$0] }) { return icon }
        switch kind {
        case .issue: return "nav-create-issue"
        case .agent: return SessionTree.ListCopy.agentDefaultIcon
        case .device: return "ui-device"
        }
    }

    var body: some View {
        HStack(spacing: 4) {
            if let icon = icon.flatMap(AppIcons.conceptOrName) {
                AppIcon(icon, size: 16)
                    .foregroundStyle(iconColor.flatMap { Color(hex: $0) } ?? tint)
            }
            Text(label)
                .font(.exp(size: 14 * PlatformTraits.fontScale(min(typeSize, .xxxLarge)), weight: .medium))
                .lineLimit(1)
                .truncationMode(.tail)
            if chevron {
                AppIcon(AppIcons.uiChevronDown, size: 12).opacity(0.8)
            }
        }
        .foregroundStyle(tint)
        .tabTextSize()
        .padding(.horizontal, 10)
        .frame(height: Self.height)
        .background(.white.opacity(selected ? 0.055 : 0), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .contentShape(Rectangle())
    }

    private var tint: Color { selected ? .white : .white.opacity(TextOpacity.secondary) }
}

/// The grouped row's widths (`NewComposer.pickerWidths`): Issue keeps its
/// own, the pickers share the rest.
private struct ComposerPlacesLayout: Layout {
    private let gap: CGFloat = 2

    private func widths(_ subviews: Subviews, room: CGFloat?) -> [CGFloat] {
        let natural = subviews.map { $0.sizeThatFits(.unspecified).width }
        guard let room, room.isFinite, let issue = natural.first else { return natural }
        let rest = room - issue - gap * CGFloat(max(natural.count - 1, 0))
        return [issue] + NewComposer.pickerWidths(natural: natural.dropFirst().map(Double.init), room: Double(rest)).map { CGFloat($0) }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let widths = widths(subviews, room: proposal.width)
        return CGSize(
            width: widths.reduce(0, +) + gap * CGFloat(max(widths.count - 1, 0)),
            height: subviews.map { $0.sizeThatFits(.unspecified).height }.max() ?? 0
        )
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        for (subview, width) in zip(subviews, widths(subviews, room: bounds.width)) {
            subview.place(at: CGPoint(x: x, y: bounds.minY), proposal: ProposedViewSize(width: width, height: bounds.height))
            x += width + gap
        }
    }
}

/// `composerRow`'s `fits`: every tab at its natural width, laid out unseen
/// (`onWidth` = the whole row's).
struct ComposerTabsProbe: View {
    let tabs: [NewComposer.Tab]
    let icons: [String: String]
    let onWidth: (CGFloat) -> Void

    var body: some View {
        HStack(spacing: 2) {
            ForEach(tabs, id: \.value) { tab in
                ComposerPlaceLabel(
                    label: tab.label, icon: ComposerPlaceLabel.icon(tab.value, kind: tab.kind, icons: icons),
                    selected: false, chevron: false
                )
                // The devices' divider: its hairline and the room around it.
                .padding(.leading, tab.separatorBefore ? 26 : 0)
            }
        }
        // The list's own padding.
        .padding(.horizontal, 4)
        .fixedSize()
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }, action: onWidth)
        .hidden()
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
}
