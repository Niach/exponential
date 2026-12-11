import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI
import UIKit

/// #EXP-2249 / #EXP-2263 (scope-picker.json): THE ScopePicker on iOS, the
/// one control every place a team or a team › board is picked (the
/// composer's controls row, the New issue page, Move to board). #EXP-2625
/// (`select`): its popup IS the genUI Select ×4, never a hand-built list:
/// ONE genUI surface holds the Select node `ScopePicker.selectProps` builds
/// (team pictures as `image`, else initials; multi = `presets` + the
/// `countLabel`), and the Select's `change {value}` maps through
/// `ScopePicker.selectChange` to `onPick`. The core paints the trigger, the
/// search past 8 options and the phone's bottom sheet (Done on a multi);
/// the sheet is lifted over the window (`ExponentialSurfaceLayers` in a
/// clear cover). #EXP-2275: each bump of `flash` (a live cue moved the pick)
/// paints the trigger `primary` for `ScopePicker.flashMs` and announces the
/// reason to VoiceOver. The resolved default's reason hint (`Last used`) is
/// the picked option's muted description in the popup (`select` REASON),
/// read with that row.
public struct ScopePickerControl: View {
    public let world: ScopePicker.World
    public let mode: ScopePicker.Mode
    /// The Assistant's (and an existing plain chat's) checkboxes.
    public let multi: Bool
    public let value: ScopePicker.Value
    /// The resolved default's reason while its pick is on show (nil = a hand
    /// pick): its hint is the picked option's description.
    public let reason: String?
    /// The teams' images (`teams.icon_url`).
    public let teamIcons: [String: String]
    /// Multi: the team that always stays checked (a plain root's own).
    public let lockedTeamId: String?
    /// Multi: the `Only {team}` preset's team; nil = disabled.
    public let currentTeamId: String?
    public let disabled: Bool
    /// Counts the cues that moved the pick: each makes the trigger flash.
    public let flash: Int
    /// A trigger mounted mid-flash (its host rebuilt it) flashes until then.
    public let flashUntil: Date?
    /// Host-driven: true opens the Select's popup; it closing sets false.
    public let open: Binding<Bool>?
    public let hideTrigger: Bool
    /// #EXP-2628: the phone sheet's title, the host's purpose
    /// (`ScopePicker.SelectCopy.moveTitle` / `createTitle`); nil = none.
    public let title: String?
    /// The popup finished closing (a host-driven picker promotes its pick).
    public let onDismiss: (() -> Void)?
    /// #EXP-2696: the trigger's variant (nil = the pill) and its room.
    public let triggerVariant: String?
    public let layoutWidth: CGFloat
    /// Single: the picked {teamId, boardId}; multi: `teamIds` in sidebar
    /// order (every team = nil).
    public let onPick: (ScopePicker.Value) -> Void

    @State private var flashing = false
    @State private var flashSeen: Int?

    public init(
        world: ScopePicker.World,
        mode: ScopePicker.Mode,
        multi: Bool = false,
        value: ScopePicker.Value,
        reason: String? = nil,
        teamIcons: [String: String] = [:],
        lockedTeamId: String? = nil,
        currentTeamId: String? = nil,
        disabled: Bool = false,
        flash: Int = 0,
        flashUntil: Date? = nil,
        open: Binding<Bool>? = nil,
        hideTrigger: Bool = false,
        title: String? = nil,
        onDismiss: (() -> Void)? = nil,
        triggerVariant: String? = nil,
        layoutWidth: CGFloat = 320,
        onPick: @escaping (ScopePicker.Value) -> Void
    ) {
        self.triggerVariant = triggerVariant
        self.layoutWidth = layoutWidth
        self.world = world
        self.mode = mode
        self.multi = multi
        self.value = value
        self.reason = reason
        self.teamIcons = teamIcons
        self.lockedTeamId = lockedTeamId
        self.currentTeamId = currentTeamId
        self.disabled = disabled
        self.flash = flash
        self.flashUntil = flashUntil
        self.open = open
        self.hideTrigger = hideTrigger
        self.title = title
        self.onDismiss = onDismiss
        self.onPick = onPick
    }

    private var hint: String? { reason.flatMap { ScopePicker.reasonHints[$0] ?? nil } }

    public var label: String { ScopePicker.pillLabel(world: world, mode: mode, value: value, multi: multi) }

    /// The trigger's accessibility label: multi = the checked teams' names.
    private var spokenLabel: String {
        multi ? ScopePicker.multiNames(teams: world.teams, teamIds: value.teamIds).joined(separator: ", ") : label
    }

    /// The surface's tree: the Select alone, start-aligned in a row so its
    /// trigger keeps its own width.
    private var tree: CardJSON {
        var props = ScopePicker.selectProps(
            world: world, mode: mode, multi: multi, value: value, current: currentTeamId, images: teamIcons, reason: reason,
            title: title
        ).objectValue ?? [:]
        if disabled { props["disabled"] = .bool(true) }
        if let triggerVariant { props["triggerVariant"] = .string(triggerVariant) }
        var select: [String: CardJSON] = [
            "id": .string(GenUISelectSurface.selectId),
            "component": .string("Select"),
            "props": .object(props),
            "on": .object(["change": .object(["event": .object(["name": .string(GenUISelectSurface.changeEvent)])])]),
        ]
        if flashing {
            select["style"] = .object([
                "backgroundColor": .string("$color.primary"),
                "color": .string("$color.primaryForeground"),
                "borderRadius": .number(999),
            ])
        }
        return .object([
            "id": .string("scope_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([.object(select)]),
        ])
    }

    public var body: some View {
        GenUISelectSurface(
            surfaceId: "scope-select",
            layoutWidth: layoutWidth,
            tree: tree,
            open: open,
            hideTrigger: hideTrigger,
            onDismiss: onDismiss,
            onChange: change
        )
        .accessibilityElement(children: .contain)
        .accessibilityLabel(spokenLabel)
        // The fixture's test id on the trigger.
        .accessibilityIdentifier(ScopePicker.TestIds.pill)
        .task(id: flash) {
            // A trigger mounting on a count flashes only for what is left of
            // a flash its host started; else only a change does.
            var duration = Double(ScopePicker.flashMs) / 1000
            if let seen = flashSeen {
                guard flash != seen else { flashing = false; return }
            } else {
                let left = flashUntil?.timeIntervalSinceNow ?? 0
                guard left > 0 else { flashSeen = flash; return }
                duration = left
            }
            flashSeen = flash
            flashing = true
            if let hint { UIAccessibility.post(notification: .announcement, argument: "\(label), \(hint)") }
            try? await Task.sleep(for: .seconds(duration))
            flashing = false
        }
    }

    private func change(_ raw: String) {
        let next = ScopePicker.selectChange(world: world, mode: mode, multi: multi, value: raw, locked: lockedTeamId)
        if multi {
            if next.teamIds != value.teamIds { onPick(next) }
        } else if next.teamId != nil, next != value {
            onPick(next)
        }
    }
}
