import SwiftUI

// The iOS twin of Android's ui/components/SheetOptionRows.kt `PickerRow`
// (EXP-603/EXP-607): label left, selected value + chevron right; a tap opens
// the shared picker's sheet (`GlassPicker`). Both platforms retired their
// anchored dropdown here for the same reason — a dropdown over a sheet lands wherever
// the system can fit it, while a sheet always presents the same way and reads
// like every other picker in the app.
//
// Absent twins, deliberately: `SectionLabel`, `OptionGroup`, `GroupDivider`
// and `SwitchRow` are Compose reconstructions of what `Form`/`Section`/
// `GlassToggleRow` already give us here — Android had to hand-roll the inset-grouped
// look these sheets copied FROM iOS.

/// The fill a `Form` row wears once `.scrollContentBackground(.hidden)` has
/// taken the system grouped-list gray away (EXP-603) — the same `fillRow` the
/// glass rows elsewhere sit on, applied per `Section` via `.listRowBackground`.
public let glassFormRowFill = GlassTokens.fillRow

/// One `Form` row that picks a value from a list. `label` renders both the
/// trailing summary and each sheet row, so a call site names its vocabulary
/// once. Disabled dims the whole row and drops the tap.
///
/// EXP-827: `icon` gives an option its own registry glyph in every row of the
/// SHEET (the device picker's machine glyphs). The row's value stays the
/// picked option's bare label, like web's `row` trigger and Android's
/// `PickerValueRow` (Settings → Voice's Voice device reads its name only).
/// Returning nil for an option simply draws no glyph.
public struct GlassPickerRow<SelectionValue: Hashable>: View {
    let title: String
    @Binding var selection: SelectionValue
    let options: [SelectionValue]
    let label: (SelectionValue) -> String
    var icon: ((SelectionValue) -> String?)? = nil
    var enabled: Bool = true

    public init(
        _ title: String,
        selection: Binding<SelectionValue>,
        options: [SelectionValue],
        label: @escaping (SelectionValue) -> String,
        icon: ((SelectionValue) -> String?)? = nil,
        enabled: Bool = true
    ) {
        self.title = title
        self._selection = selection
        self.options = options
        self.label = label
        self.icon = icon
        self.enabled = enabled
    }

    public var body: some View {
        // EXP-1021: the SHARED picker owns the sheet; the row is its trigger.
        // Rows are keyed by their INDEX, so any `Hashable` vocabulary rides
        // the picker without having to be `Sendable`.
        GlassPicker(
            items: options.enumerated().map { index, option in
                PickerItem(value: index, label: label(option), icon: icon?(option))
            },
            mode: .single,
            value: options.firstIndex(of: selection).map { [$0] } ?? [],
            onChange: { picked in
                guard let index = picked.first, options.indices.contains(index) else { return }
                selection = options[index]
            },
            title: title,
            disabled: !enabled
        ) {
            GlassPickerRowLabel(
                title,
                value: label(selection),
                enabled: enabled
            )
        }
    }
}

/// The ROW ITSELF, without the tap or the sheet — what a form row that hands
/// its presentation to the shared picker (`GlassPicker`, EXP-1021) renders as
/// the picker's trigger. `GlassPickerRow` above is this label over an untyped
/// `GlassPicker`, for the picks the typed pickers do not model.
public struct GlassPickerRowLabel: View {
    let title: String
    /// A muted word after the title (`optional`).
    var titleHint: String?
    let value: String
    var icon: String?
    var enabled: Bool = true
    /// False for a READ-ONLY value row (no picker behind it, S-3's Push to talk).
    var chevron: Bool = true
    /// #EXP-2524: a muted second line under the title (`GlassToggleRow`'s
    /// description rung), the genUI fallback row's subtitle.
    var subtitle: String?

    public init(
        _ title: String, titleHint: String? = nil, value: String, icon: String? = nil, enabled: Bool = true,
        chevron: Bool = true, subtitle: String? = nil
    ) {
        self.title = title
        self.titleHint = titleHint
        self.value = value
        self.icon = icon
        self.enabled = enabled
        self.chevron = chevron
        self.subtitle = subtitle
    }

    public var body: some View {
        // #EXP-2549: a settings search shows only the matching rows.
        row.settingsRow(title, description: subtitle)
    }

    private var row: some View {
        HStack(spacing: 8) {
            // picker-presentation.json (3): the label never shrinks; only the
            // value gives way, one line, cut at its end.
            if let subtitle, !subtitle.isEmpty {
                VStack(alignment: .leading, spacing: 2) {
                    titleText
                    Text(subtitle)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else {
                titleText
            }
            if let titleHint {
                Text(titleHint)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .fixedSize()
            }
            Spacer(minLength: 8)
            if let icon {
                AppIcon(icon, size: 14)
                    .foregroundStyle(
                        .white.opacity(enabled ? TextOpacity.secondary : TextOpacity.quaternary)
                    )
            }
            Text(value)
                .foregroundStyle(.white.opacity(enabled ? TextOpacity.secondary : TextOpacity.quaternary))
                .lineLimit(1)
                .truncationMode(.tail)
                // #EXP-2524: beside a two-line title the subtitle wraps
                // instead, the value stays whole.
                .layoutPriority(subtitle == nil ? 0 : 2)
            if chevron {
                AppIcon(AppIcons.uiChevronRight, size: 14)
                    .foregroundStyle(.white.opacity(enabled ? TextOpacity.tertiary : TextOpacity.quaternary))
            }
        }
        .contentShape(Rectangle())
    }

    private var titleText: some View {
        Text(title)
            .foregroundStyle(.white.opacity(enabled ? TextOpacity.primary : TextOpacity.quaternary))
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .layoutPriority(1)
    }
}

/// `GlassPickerRow`'s twin for a time of day (EXP-721): the same row geometry,
/// a wheel in a `GlassSheetChrome` instead of an option list. It replaces the
/// stock compact `DatePicker`, whose grey pill was the last system control
/// left among the glass rows — and whose 12/24-hour rendering follows the
/// PHONE's locale, so the same trigger read "9:00 AM" here and "09:00" on
/// Android, desktop and web.
public struct GlassTimeRow: View {
    let title: String
    @Binding var selection: Date
    var enabled: Bool = true

    @State private var showsPicker = false

    public init(_ title: String, selection: Binding<Date>, enabled: Bool = true) {
        self.title = title
        self._selection = selection
        self.enabled = enabled
    }

    /// 24-hour `HH:mm` in the phone's own calendar — the cross-client wire
    /// LOOK, pinned by `GlassTimeRowTests`. A fixed `en_US_POSIX` locale keeps
    /// the format literal: a locale-driven one would re-introduce AM/PM.
    public static func formatted(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar.current
        formatter.timeZone = Calendar.current.timeZone
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: date)
    }

    public var body: some View {
        HStack(spacing: 8) {
            Text(title)
                .foregroundStyle(.white.opacity(enabled ? TextOpacity.primary : TextOpacity.quaternary))
            Spacer(minLength: 8)
            Text(Self.formatted(selection))
                .foregroundStyle(.white.opacity(enabled ? TextOpacity.secondary : TextOpacity.quaternary))
                .lineLimit(1)
            AppIcon(AppIcons.uiChevronRight, size: 14)
                .foregroundStyle(.white.opacity(enabled ? TextOpacity.tertiary : TextOpacity.quaternary))
        }
        .contentShape(Rectangle())
        .onTapGesture {
            guard enabled else { return }
            showsPicker = true
        }
        .sheet(isPresented: $showsPicker) {
            GlassTimeSheet(title: title, initial: selection) { selection = $0 }
        }
    }
}

/// The wheel behind `GlassTimeRow`, in the ONE sheet shell. The edit is
/// LOCAL until "Done" — a wheel commits on every detent otherwise, and a swipe
/// away would leave the half-scrolled value behind.
private struct GlassTimeSheet: View {
    let title: String
    let initial: Date
    let onCommit: (Date) -> Void

    @State private var local: Date
    @Environment(\.dismiss) private var dismiss

    init(title: String, initial: Date, onCommit: @escaping (Date) -> Void) {
        self.title = title
        self.initial = initial
        self.onCommit = onCommit
        _local = State(initialValue: initial)
    }

    var body: some View {
        GlassSheetChrome(
            title: title,
            content: {
                DatePicker("", selection: $local, displayedComponents: .hourAndMinute)
                    .datePickerStyle(.wheel)
                    .labelsHidden()
                    .colorScheme(.dark)
                    .tint(DesignTokens.Palette.primary)
                    .padding(.horizontal, 6)
                    .padding(.bottom, 8)
            },
            primaryAction: {
                GlassSubmitButton("Done") {
                    onCommit(local)
                    dismiss()
                }
            }
        )
    }
}
