import ExpCore
import SwiftUI

// EXP-1029 contract, EXP-1021 implementation — THE picker primitive on iOS.
//
// One primitive per platform, typed pickers on top, the same names
// everywhere: web `packages/ui/src/picker` (`Picker`), IDE `ui::picker`,
// Android `ui/components/picker`. SwiftUI owns the bare `Picker` name, so
// the iOS primitive is `GlassPicker`; the typed pickers keep their names.
//
// Presentation belongs to the primitive, never to the caller: on the phone
// every picker is a bottom sheet (`GlassSheetChrome`, the ONE shell) of PLAIN
// rows — no card, no section, no bordered shell between the sheet and the
// list; a SINGLE pick wears a muted trailing check, a MULTI pick the row's own
// HIGHLIGHT, never a leading circle (`PickerSelectionStyle`); a swipe down
// closes (the platform sheet gesture, EXP-687). `search` adds the filter field
// at the top. The trigger is whatever chip or button the caller hands in; the
// primitive owns the sheet.
//
// That selection language is the whole of EXP-1021: the app had three picker
// sheets that disagreed — two wrapped their rows in a card, one drew circles,
// the relations linker's issue picker drew plain rows and read best. This is
// that one, generalised, so a picker cannot drift again.
//
// `ExpUI/Tests/PickerContractTests.swift` carries the presentation rules and
// the typed-picker gate (web, IDE and Android carry the same case names).

/// One row of a picker.
public struct PickerItem<Value: Hashable>: Identifiable, Sendable where Value: Sendable {
    public var id: Value { value }
    /// The stable identity of the row; also what search matches on.
    public let value: Value
    /// What the row reads as; also the default search keyword.
    public let label: String
    /// A leading glyph — an `AppIcons` name, never a raw SF Symbol.
    public let icon: String?
    /// A colour for the glyph (a board's hex, a label's dot, a status tone).
    public let color: Color?
    /// A muted second line or trailing note (an email, a branch age).
    public let description: String?
    /// Rendered, never pickable.
    public let disabled: Bool
    /// Extra search terms (an identifier, an email).
    public let keywords: [String]
    /// Multi mode only: what THIS row reads as when membership in `value` is
    /// not the whole story — a bulk edit over rows that disagree marks a label
    /// that sits on ALL of them `.all`, on only SOME of them `.some`. Set, it
    /// WINS over membership; absent, the state is derived from it.
    public let checked: PickerChecked?
    /// EXP-1554 (search-list.json): an issue row's identifier, when `label`
    /// is `IDENT Title`: the row draws it mono + muted with the title after
    /// a gap. The label stays the contract's one line.
    public let identifier: String?
    /// #EXP-1795: a brand mark slug (`AppIcons.brandSlugs`) the row leads
    /// with in its own fills; wins over `icon`.
    public let brand: String?
    /// #EXP-1832 (sidebar-folders.json): the row's nesting level, 0 | 1; a
    /// folder's item indents by one mark.
    public let depth: Int
    /// #EXP-1832: a FOLDER row: never picked, a tap folds it
    /// (`onToggleGroup`); it draws its item count and the fold chevron.
    public let group: PickerGroup?
    /// #EXP-1832: the folder row this row sits in: hidden while it is
    /// closed, shown flat while a search runs.
    public let parent: Value?
    /// #EXP-2161: the muted heading this row's run of rows sits under (a
    /// team's devices in Runs on). Rows without one come first, unheaded
    /// (web `PickerItem.section`).
    public let section: String?
    /// #EXP-2231: THE tag after the label on the row's line (web
    /// `PickerItem.hint`: a shared device's sandbox badge).
    public let tag: PickerTag?

    public init(
        value: Value,
        label: String,
        icon: String? = nil,
        color: Color? = nil,
        description: String? = nil,
        disabled: Bool = false,
        keywords: [String] = [],
        checked: PickerChecked? = nil,
        identifier: String? = nil,
        brand: String? = nil,
        depth: Int = 0,
        group: PickerGroup? = nil,
        parent: Value? = nil,
        section: String? = nil,
        tag: PickerTag? = nil
    ) {
        self.section = section
        self.tag = tag
        self.depth = depth
        self.group = group
        self.parent = parent
        self.value = value
        self.label = label
        self.icon = icon
        self.color = color
        self.description = description
        self.disabled = disabled
        self.keywords = keywords
        self.checked = checked
        self.identifier = identifier
        self.brand = brand
    }

    /// The label split for an issue row: the identifier and the title after
    /// it; nil when the label does not lead with `identifier`.
    public var identifierSplit: (identifier: String, title: String)? {
        guard let identifier, !identifier.isEmpty, label.hasPrefix(identifier + " ") else { return nil }
        return (identifier, String(label.dropFirst(identifier.count + 1)))
    }

    /// How this row reads: its explicit `checked` when the caller set one,
    /// else plain membership in the selection.
    public func checkedState(in selection: Set<Value>) -> PickerChecked {
        checked ?? (selection.contains(value) ? PickerChecked.all : PickerChecked.none)
    }

    /// The keywords the row matches on: the explicit ones, else its label.
    public var searchKeywords: [String] { keywords.isEmpty ? [label] : keywords }

    /// What the row draws in its leading slot. A colour WITH a glyph tints the
    /// glyph; a colour WITHOUT one draws the row's DOT — that is what makes a
    /// label row a coloured dot and a board row a tinted glyph without any
    /// call site choosing a shape.
    public var mark: PickerRowMark {
        if let brand { return .brand(brand) }
        if let icon { return .glyph(icon, color) }
        if let color { return .dot(color) }
        return .plain
    }
}

/// #EXP-2231: THE tag a row carries after its label (#EXP-2426: THE catalog
/// outline Badge, `CatalogOutlineBadge`).
public struct PickerTag: Hashable, Sendable {
    public let text: String
    public let icon: String?
    public let warning: Bool

    public init(text: String, icon: String? = nil, warning: Bool = false) {
        self.text = text
        self.icon = icon
        self.warning = warning
    }

    /// A shared device's sandbox badge (nil = none).
    public static func sandbox(_ badge: (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)?) -> PickerTag? {
        badge.map { PickerTag(text: $0.badge.text, icon: $0.badge.icon, warning: $0.tone == .warning) }
    }
}

/// #EXP-1832: a folder row's state (sidebar-folders.json `rows`): its item
/// count and whether it is open.
public struct PickerGroup: Hashable, Sendable {
    public let count: Int
    public let open: Bool

    public init(count: Int, open: Bool) {
        self.count = count
        self.open = open
    }
}

/// #EXP-1832: which rows a folded list shows. No query: every top-level row
/// and the items of an OPEN folder. A query: the matching items, flat (no
/// folder rows), so a folded board is still found. Pure, for the tests.
public enum PickerFolders {
    public static func visible<Value>(_ items: [PickerItem<Value>], query: String) -> [PickerItem<Value>] {
        guard items.contains(where: { $0.group != nil || $0.parent != nil }) else { return items }
        if !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return items.filter { $0.group == nil }.map { item in
                PickerItem(
                    value: item.value, label: item.label, icon: item.icon, color: item.color,
                    description: item.description, disabled: item.disabled, keywords: item.keywords,
                    checked: item.checked, identifier: item.identifier, brand: item.brand,
                    section: item.section, tag: item.tag
                )
            }
        }
        let open = Set(items.filter { $0.group?.open == true }.map(\.value))
        return items.filter { item in item.parent.map { open.contains($0) } ?? true }
    }
}

/// #EXP-2161: a list's rows under their headings (web `ComboboxList`): the
/// rows without a `section` first, unheaded, then one run per heading in
/// first-seen order. Pure, for the tests.
public enum PickerSections {
    public struct Run<Value: Hashable & Sendable>: Identifiable {
        public let title: String?
        public let items: [PickerItem<Value>]
        public var id: String { title.map { "section:\($0)" } ?? "plain" }
    }

    public static func runs<Value>(_ items: [PickerItem<Value>]) -> [Run<Value>] {
        let plain = items.filter { $0.section == nil }
        var titles: [String] = []
        var bySection: [String: [PickerItem<Value>]] = [:]
        for item in items {
            guard let section = item.section else { continue }
            if bySection[section] == nil { titles.append(section) }
            bySection[section, default: []].append(item)
        }
        let headed = titles.map { Run(title: $0, items: bySection[$0] ?? []) }
        return (plain.isEmpty ? [] : [Run(title: nil, items: plain)]) + headed
    }
}

/// #EXP-2161: a picker section's heading: genUI's `Select/sectionHeading`
/// (web's `[cmdk-group-heading]`): 12/16 medium in the muted ink, 6 above
/// and below, the rows' own inset; `sectionGap` more above it under a row.
struct PickerSectionHeading: View {
    let title: String
    /// A row sits above it.
    let afterRow: Bool

    /// genUI layout `selectSectionGap`.
    static let sectionGap: CGFloat = 8

    var body: some View {
        Text(title)
            .font(.exp(size: DesignTokens.Typography.Size.xs, weight: .medium))
            .foregroundStyle(DesignTokens.Palette.mutedForeground)
            .lineLimit(1)
            .frame(height: DesignTokens.Typography.LineHeight.xs)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, GlassPickerTokens.rowHPadding)
            .padding(.vertical, 6)
            .padding(.top, afterRow ? Self.sectionGap : 0)
            .accessibilityAddTraits(.isHeader)
    }
}

/// #EXP-1832: a folder row's trailing pair — its item count and the fold
/// chevron (down = open) — in the row's muted ink, shared by the picker and
/// the Apps list so a folder reads the same everywhere.
public struct FolderRowTrailing: View {
    let count: Int
    let open: Bool

    public init(count: Int, open: Bool) {
        self.count = count
        self.open = open
    }

    public var body: some View {
        HStack(spacing: 8) {
            Text("\(count)")
                .font(.expSubheadline)
                .monospacedDigit()
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            AppIcon(open ? AppIcons.uiChevronDown : AppIcons.uiChevronRight, size: AppIcon.Size.small)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
        }
    }
}

/// The leading slot of a picker row — derived from the item, never picked by
/// a caller (`PickerItem.mark`).
public enum PickerRowMark: Equatable {
    case glyph(String, Color?)
    /// A brand mark slug, drawn untinted.
    case brand(String)
    case dot(Color)
    case plain
}

public enum PickerMode: Equatable, Sendable {
    /// Closes on a pick; `onChange` gets the one value.
    case single
    /// Toggles without closing; `onChange` gets the whole new set.
    case multi
}

/// N-6 — where a picker's rows open. `.sheet` is the phone's bottom sheet;
/// `.inline` puts the SAME rows in the host's flow under the trigger (no
/// sheet), for a host that already is a surface and cannot afford a second
/// one — a form sheet's row: the trigger discloses the rows, the host grows,
/// a single pick folds them away. The web's `presentation="inline"`, the
/// IDE's `inline()`.
public enum PickerPresentation: String, CaseIterable, Equatable, Sendable {
    case sheet
    case inline
}

/// N-6 — THE HOST DECIDES: a `GlassSheetChrome` sets `.inline` on its
/// content, so every picker inside a sheet opens in the sheet's flow (the
/// web's `DialogContent` rule, the IDE's dialog windows). A picker's own
/// `presentation` argument overrides it.
public struct PickerPresentationKey: EnvironmentKey {
    public static let defaultValue: PickerPresentation = .sheet
}

extension EnvironmentValues {
    public var pickerPresentation: PickerPresentation {
        get { self[PickerPresentationKey.self] }
        set { self[PickerPresentationKey.self] = newValue }
    }
}

/// How a picked row reads. Exactly one idiom per MODE, derived from the mode
/// and never chosen by a caller (`GlassPickerTokens.selectionStyle(for:)`) —
/// a call site that got to pick is how the three sheets EXP-1021 replaced
/// drifted apart in the first place. The split is EXP-957's rule
/// (`packages/ui/src/combobox-core.tsx`), matched on all four clients.
public enum PickerSelectionStyle: String, CaseIterable, Sendable {
    /// SINGLE: the picked row wears a trailing check, muted like every other
    /// secondary glyph in a row, and nothing else moves. There is one pick, so
    /// washing its row would only say what the check already says — louder.
    case check
    /// MULTI: the row's own bright fill and its paired stroke. EXP-1021
    /// replaced the leading circle pair with it; a toggle reads as a state the
    /// ROW is in, not as a control beside it.
    case highlight
}

/// How much of a multi-selection a row carries. THREE weights of the ONE
/// highlight — a partial pick is the same wash without the stroke, never a
/// check-and-minus column beside the rows (which is what the bulk label sheet
/// this replaced drew). Web spells it `boolean | "indeterminate"`, Android
/// `PickerChecked`; the paint is identical.
public enum PickerChecked: String, CaseIterable, Sendable {
    /// Not picked.
    case none
    /// Picked on SOME of the rows a bulk edit covers.
    case some
    /// Picked (on all of them).
    case all
}

/// The picker sheet's own metrics and fills. Every value is a read of the
/// shared glass tokens: a literal here would be the drift this issue exists
/// to end.
public enum GlassPickerTokens {
    /// The one and only way a picked row reads, per mode — the whole mapping,
    /// in one place, so a sheet body has no idiom of its own to choose.
    public static func selectionStyle(for mode: PickerMode) -> PickerSelectionStyle {
        switch mode {
        case .single: .check
        case .multi: .highlight
        }
    }

    /// N-6: the most an INLINE presentation's rows take before they scroll
    /// (web `max-h-72`, the IDE's rows cap): the host grows up to this.
    public static let inlineMaxHeight: CGFloat = 288

    /// 44pt — the same tap target every glass sheet row has.
    public static let rowMinHeight: CGFloat = 44
    public static let rowRadius: CGFloat = GlassTokens.rowRadius
    public static let rowSpacing: CGFloat = 2
    public static let rowHPadding: CGFloat = 14
    /// The leading slot's width, so labels line up whether a row marks itself
    /// with a glyph, a dot or nothing at all.
    public static let markWidth: CGFloat = 24
    public static let dotSize: CGFloat = 10
    /// The single pick's trailing check: a secondary glyph, at the secondary
    /// glyph size (web draws the same mark at `size-3.5 text-muted-foreground`).
    public static let checkSize: CGFloat = AppIcon.Size.small

    /// A RESTING row is plain: no fill, no hairline, nothing between it and
    /// the sheet. This is the "no cards inside the sheet" rule, as a value.
    public static let restingFill: Color = .clear
    public static let restingStroke: Color = .clear
    /// A PICKED row in MULTI is the one bright fill + its paired stroke; in
    /// single the row stays plain and the trailing check says it.
    public static let pickedFill: Color = GlassTokens.fillActive
    public static let pickedStroke: Color = GlassTokens.strokeActive

    /// A PARTIAL pick: the same wash WITHOUT the inset stroke, so all three
    /// states read as weights of one mark rather than two different idioms.
    public static let partialFill: Color = GlassTokens.fillActive
    public static let partialStroke: Color = .clear

    /// What a row actually paints: its MODE's idiom first, then how much of
    /// the selection it carries. Pure, so the rule the sheet body paints by is
    /// nameable — including the half that is an absence, a single pick leaving
    /// its row as plain as every other.
    public static func fill(_ checked: PickerChecked, style: PickerSelectionStyle) -> Color {
        guard style == .highlight else { return restingFill }
        switch checked {
        case .all: return pickedFill
        case .some: return partialFill
        case .none: return restingFill
        }
    }

    public static func stroke(_ checked: PickerChecked, style: PickerSelectionStyle) -> Color {
        guard style == .highlight else { return restingStroke }
        switch checked {
        case .all: return pickedStroke
        case .some: return partialStroke
        case .none: return restingStroke
        }
    }

    /// The other half: single's trailing check. `.some` is a bulk edit's third
    /// state and a bulk edit is always multi, so there is nothing for a
    /// partial single pick to draw — and no row ever wears both marks.
    public static func drawsCheck(_ checked: PickerChecked, style: PickerSelectionStyle) -> Bool {
        style == .check && checked == .all
    }

    /// The list's own inset inside the sheet (matching every other glass
    /// sheet's row list) and the search field's.
    public static let listHPadding: CGFloat = 6
    public static let listBottomPadding: CGFloat = 16
    public static let searchHPadding: CGFloat = 16
    public static let searchVPadding: CGFloat = 8
}

/// The `search` filter: a row matches when ANY of its keywords CONTAINS the
/// query, case-insensitively — the same fold web and Android do (Kotlin's
/// `contains(ignoreCase = true)`), so the same typing narrows the same rows on
/// every client. Deliberately NOT diacritic-insensitive: that would match rows
/// here that the other three would hide. Pure, so the contract test can name
/// it without a view.
public enum PickerSearch {
    public static func matches<Value>(_ item: PickerItem<Value>, query: String) -> Bool {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return true }
        return item.searchKeywords.contains { $0.localizedCaseInsensitiveContains(trimmed) }
    }

    public static func filter<Value>(
        _ items: [PickerItem<Value>], query: String
    ) -> [PickerItem<Value>] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return items }
        return items.filter { matches($0, query: trimmed) }
    }
}

/// What a tap on a row does — the difference between the two modes, in one
/// place so the sheet body has no mode branches of its own.
public enum PickerSelection {
    /// The whole new selection after a tap on `value`. Single REPLACES (and
    /// never clears — the sheet has no third state); multi TOGGLES.
    public static func picking<Value: Hashable>(
        _ value: Value, in selection: Set<Value>, mode: PickerMode
    ) -> Set<Value> {
        switch mode {
        case .single:
            return [value]
        case .multi:
            var next = selection
            if next.contains(value) {
                next.remove(value)
            } else {
                next.insert(value)
            }
            return next
        }
    }

    /// Single closes on a pick; multi stays open across toggles.
    public static func closesOnPick(_ mode: PickerMode) -> Bool { mode == .single }
}

/// When the empty line ("No matching issues", "No labels") is drawn on a
/// miss. Without a footer, always. With one, only when the footer does NOT
/// stand in for it: the labels sheet's create row is itself the answer to
/// the miss and replaces the line; the composer's batch guards only caption
/// the list, so the miss is still said above them. Pure, so the contract
/// test can name it without a view.
public enum PickerEmptyLine {
    public static func shows(hasFooter: Bool, footerReplacesEmpty: Bool) -> Bool {
        !(hasFooter && footerReplacesEmpty)
    }
}

/// THE picker: the caller's trigger, and the bottom sheet it opens.
public struct GlassPicker<Value: Hashable & Sendable, Trigger: View>: View {
    public let items: [PickerItem<Value>]
    public let mode: PickerMode
    /// The current selection (at most one value in `.single`).
    public let value: Set<Value>
    /// The whole new selection (one value in `.single`).
    public let onChange: (Set<Value>) -> Void
    /// A filter field at the top of the sheet.
    public let search: Bool
    /// What an empty list (or an empty search) reads as.
    public let emptyText: String?
    /// The sheet's title.
    public let title: String?
    public let disabled: Bool
    /// The filter field's placeholder; nil derives one from `title`.
    public let searchPlaceholder: String?
    /// Controlled search text — for an external ranking engine
    /// (`IssueSearch.rank` + the debounced server hits, EXP-892). With it the
    /// primitive stops filtering and renders `items` verbatim, in the caller's
    /// order.
    public let query: Binding<String>?
    /// A muted "Loading…" row instead of the rows, while the caller is still
    /// reading its pool. Distinct from `emptyText`: "nothing yet" and "nothing
    /// at all" are different answers.
    public let loading: Bool
    /// Controlled presentation, for a host that opens the picker from its own
    /// menu item or its own property row (web's `PickerSurfaceProps`). With
    /// `hideTrigger` the trigger is never rendered at all.
    public let open: Binding<Bool>?
    public let hideTrigger: Bool
    /// Fires once the sheet finished dismissing — what a hand-off (the
    /// duplicate-status interception) is promoted on: a sheet cannot present
    /// while its sibling is still animating away.
    public let onDismiss: (() -> Void)?
    /// REPLACES the search field and the rows with an inline body — the icon
    /// picker's swatch grid, the one caller. `AnyView` rather than a second
    /// generic parameter: one more generic on `GlassPicker` would re-spell
    /// every typed picker's `Body` for the sake of that single grid.
    public let panel: (() -> AnyView)?
    /// Rendered UNDER the rows — the labels sheet's "Create new label …" row.
    public let footer: (() -> AnyView)?
    /// Whether a footer stands IN for the empty line on a miss. The labels
    /// sheet's create row IS the answer to "no such label", so the line would
    /// only repeat it (the default). A footer that merely CAPTIONS the list —
    /// the composer's batch guards — passes `false`, and a query with no hit
    /// still says so above it. `PickerEmptyLine.shows` is the rule.
    public let footerReplacesEmpty: Bool
    /// #EXP-2321: pinned UNDER the search field and above the rows, shown
    /// while searching too (the multi ScopePicker's shortcut chips).
    public let header: (() -> AnyView)?
    /// #EXP-2321: THE sheet's pinned primary action that only closes it (the
    /// multi ScopePicker's Done); nil = none. Never drawn inline.
    public let doneLabel: String?
    public let doneIdentifier: String?
    /// Replaces a row's leading MARK. The selection language stays the
    /// primitive's, so a custom mark can never invent a second "this is
    /// picked" idiom.
    public let renderMark: ((PickerItem<Value>) -> AnyView?)?
    /// Replaces a row's BODY — everything right of the mark. The account
    /// rows' EXP-992 limit bars are the one caller, exactly as on web
    /// (`renderItem` there); the highlight, the mark and the tap stay the
    /// primitive's.
    public let renderItem: ((PickerItem<Value>) -> AnyView?)?
    /// EXP-1030 — an accessibility identifier for the SHEET, for a surface
    /// whose flow is pinned by one (the composer's `#` and ▶ tools). The
    /// trigger keeps `picker`; only the presented list takes this.
    public let sheetIdentifier: String?
    /// N-6: the sheet, or the rows inline under the trigger; `nil` = the
    /// host decides (`\.pickerPresentation`).
    public let presentation: PickerPresentation?
    /// #EXP-1832: a tap on a folder row (`PickerItem.group`); the caller
    /// flips and keeps its open state.
    public let onToggleGroup: ((Value) -> Void)?
    @Environment(\.pickerPresentation) private var hostPresentation
    /// N-14: the enclosing row host's slot, nil outside one.
    @Environment(\.inlinePickerSlot) private var rowSlot
    /// N-14: this picker's identity in a row slot.
    @State private var slotOwner = UUID()
    private let trigger: () -> Trigger

    /// The sheet's presentation while no caller controls it. The primitive
    /// owns it — a caller that owned it would own the presentation rules too.
    @State private var isPresented = false

    public init(
        items: [PickerItem<Value>],
        mode: PickerMode,
        value: Set<Value>,
        onChange: @escaping (Set<Value>) -> Void,
        search: Bool = false,
        emptyText: String? = nil,
        title: String? = nil,
        disabled: Bool = false,
        searchPlaceholder: String? = nil,
        query: Binding<String>? = nil,
        loading: Bool = false,
        open: Binding<Bool>? = nil,
        hideTrigger: Bool = false,
        onDismiss: (() -> Void)? = nil,
        panel: (() -> AnyView)? = nil,
        footer: (() -> AnyView)? = nil,
        footerReplacesEmpty: Bool = true,
        header: (() -> AnyView)? = nil,
        doneLabel: String? = nil,
        doneIdentifier: String? = nil,
        renderMark: ((PickerItem<Value>) -> AnyView?)? = nil,
        renderItem: ((PickerItem<Value>) -> AnyView?)? = nil,
        sheetIdentifier: String? = nil,
        presentation: PickerPresentation? = nil,
        onToggleGroup: ((Value) -> Void)? = nil,
        @ViewBuilder trigger: @escaping () -> Trigger
    ) {
        self.onToggleGroup = onToggleGroup
        self.items = items
        self.mode = mode
        self.value = value
        self.onChange = onChange
        self.search = search
        self.emptyText = emptyText
        self.title = title
        self.disabled = disabled
        self.searchPlaceholder = searchPlaceholder
        self.query = query
        self.loading = loading
        self.open = open
        self.hideTrigger = hideTrigger
        self.onDismiss = onDismiss
        self.panel = panel
        self.footer = footer
        self.footerReplacesEmpty = footerReplacesEmpty
        self.header = header
        self.doneLabel = doneLabel
        self.doneIdentifier = doneIdentifier
        self.renderMark = renderMark
        self.renderItem = renderItem
        self.sheetIdentifier = sheetIdentifier
        self.presentation = presentation
        self.trigger = trigger
    }

    /// The caller's binding when there is one, else the primitive's own state.
    private var presented: Binding<Bool> {
        open ?? Binding(get: { isPresented }, set: { isPresented = $0 })
    }

    /// N-14: the fixture's placement — the host (a sheet = `inDialog`, a
    /// row host's slot = `inRow`) decides, the caller's `presentation` wins.
    private var placement: PickerBodyPlacement {
        pickerPlacement(
            inDialog: hostPresentation == .inline,
            inRow: rowSlot != nil,
            requested: presentation
        ).body
    }

    public var body: some View {
        switch placement {
        case .surface: sheetBody
        case .underTrigger: inlineBody
        case .rowSlot: rowSlotBody
        }
    }

    /// The trigger as the sheet presentation draws it (N-14: the collapsed
    /// trigger never changes), toggling the disclosure.
    @ViewBuilder
    private var inlineTrigger: some View {
        if !hideTrigger {
            Button {
                presented.wrappedValue.toggle()
            } label: {
                trigger()
            }
            .buttonStyle(.plain)
            .disabled(disabled)
        }
    }

    /// The rows in the host's flow (no sheet); a single pick folds.
    private var inlineRows: some View {
        GlassPickerSheetBody(
            items: items,
            mode: mode,
            value: value,
            onChange: onChange,
            search: search,
            emptyText: emptyText,
            title: title,
            searchPlaceholder: searchPlaceholder,
            query: query,
            loading: loading,
            panel: panel,
            footer: footer,
            footerReplacesEmpty: footerReplacesEmpty,
            renderMark: renderMark,
            renderItem: renderItem,
            onToggleGroup: onToggleGroup,
            inline: true,
            fold: {
                presented.wrappedValue = false
                onDismiss?()
            },
            header: header
        )
    }

    /// What the published rows depend on: a change republishes them so the
    /// slot never shows a stale pick (a multi toggle stays open).
    private var slotContentKey: Int {
        var hasher = Hasher()
        hasher.combine(value)
        hasher.combine(loading)
        for item in items {
            hasher.combine(item.value)
            hasher.combine(item.label)
            hasher.combine(item.description)
            hasher.combine(item.group)
            hasher.combine(item.tag)
        }
        return hasher.finalize()
    }

    /// N-14: inside a ROW host only the trigger draws here — exactly as
    /// collapsed — and the rows go to the row's slot, under the whole row.
    private var rowSlotBody: some View {
        inlineTrigger
            .accessibilityIdentifier("picker")
            .onAppear { syncRowSlot() }
            .onChange(of: presented.wrappedValue) { _, _ in syncRowSlot() }
            .onChange(of: slotContentKey) { _, _ in syncRowSlot() }
            .onDisappear { rowSlot?.clear(owner: slotOwner) }
    }

    private func syncRowSlot() {
        guard let rowSlot else { return }
        if presented.wrappedValue {
            let presented = presented
            rowSlot.publish(owner: slotOwner, content: AnyView(inlineRows)) {
                presented.wrappedValue = false
            }
        } else {
            rowSlot.clear(owner: slotOwner)
        }
    }

    /// N-6: the trigger, and under it (while disclosed) the sheet's body in
    /// the host's flow — no sheet. A tap on the trigger discloses or folds;
    /// a single pick folds (`fold`); a multi pick stays.
    private var inlineBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            inlineTrigger
            if presented.wrappedValue {
                inlineRows
                    .frame(maxHeight: GlassPickerTokens.inlineMaxHeight)
            }
        }
        .accessibilityIdentifier("picker")
    }

    private var sheetBody: some View {
        Group {
            if hideTrigger {
                // A host-driven picker still needs a node to hang the sheet
                // on; it just must not draw one.
                Color.clear.frame(width: 0, height: 0)
            } else {
                // The trigger is a LABEL, never its own button: the primitive
                // owns the tap so every picker opens the same way (and a
                // disabled picker simply does not).
                Button {
                    presented.wrappedValue = true
                } label: {
                    trigger()
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            }
        }
        .accessibilityIdentifier("picker")
        .sheet(isPresented: presented, onDismiss: onDismiss) {
            GlassPickerSheetBody(
                items: items,
                mode: mode,
                value: value,
                onChange: onChange,
                search: search,
                emptyText: emptyText,
                title: title,
                searchPlaceholder: searchPlaceholder,
                query: query,
                loading: loading,
                panel: panel,
                footer: footer,
                footerReplacesEmpty: footerReplacesEmpty,
                renderMark: renderMark,
                renderItem: renderItem,
                onToggleGroup: onToggleGroup,
                header: header,
                doneLabel: doneLabel,
                doneIdentifier: doneIdentifier
            )
            // Sheets present outside the host's environment, and the app is
            // dark-forced everywhere else (EXP-687).
            .preferredColorScheme(.dark)
            .modifier(PickerSheetIdentifier(identifier: sheetIdentifier))
        }
    }
}

/// The picker's sheet BODY alone — the same chrome, rows and selection
/// language as `GlassPicker`'s sheet — for a host that already presents a
/// sheet of its own (an issue property child sheet). A pick in `.single`
/// dismisses that host sheet. Never a second picker surface: it IS the one.
public struct GlassPickerContent<Value: Hashable & Sendable>: View {
    let items: [PickerItem<Value>]
    let mode: PickerMode
    let value: Set<Value>
    let onChange: (Set<Value>) -> Void
    let search: Bool
    let emptyText: String?
    let title: String?
    let searchPlaceholder: String?
    let renderMark: ((PickerItem<Value>) -> AnyView?)?
    let renderItem: ((PickerItem<Value>) -> AnyView?)?

    /// `renderMark` / `renderItem` = the typed pickers' own row art (an
    /// account's brand mark and limit bars, a repository's row body), so a
    /// host pushing a picker's rows as a PAGE draws them exactly as its sheet.
    public init(
        items: [PickerItem<Value>],
        mode: PickerMode,
        value: Set<Value>,
        onChange: @escaping (Set<Value>) -> Void,
        search: Bool = false,
        emptyText: String? = nil,
        title: String? = nil,
        searchPlaceholder: String? = nil,
        renderMark: ((PickerItem<Value>) -> AnyView?)? = nil,
        renderItem: ((PickerItem<Value>) -> AnyView?)? = nil
    ) {
        self.items = items
        self.mode = mode
        self.value = value
        self.onChange = onChange
        self.search = search
        self.emptyText = emptyText
        self.title = title
        self.searchPlaceholder = searchPlaceholder
        self.renderMark = renderMark
        self.renderItem = renderItem
    }

    public var body: some View {
        GlassPickerSheetBody(
            items: items,
            mode: mode,
            value: value,
            onChange: onChange,
            search: search,
            emptyText: emptyText,
            title: title,
            searchPlaceholder: searchPlaceholder,
            query: nil,
            loading: false,
            panel: nil,
            footer: nil,
            footerReplacesEmpty: true,
            renderMark: renderMark,
            renderItem: renderItem
        )
    }
}

/// Names the presented sheet for the UI flows pinned to one, and nothing at
/// all without an identifier — a modifier rather than an inline `if`, which
/// would fork the sheet's view identity and re-present it.
private struct PickerSheetIdentifier: ViewModifier {
    let identifier: String?

    func body(content: Content) -> some View {
        if let identifier {
            content
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(identifier)
        } else {
            content
        }
    }
}

/// The sheet: the ONE shell, a pinned filter field, and the rows. Nothing
/// between the shell and the rows — that is the rule, and it is visible here
/// as the absence of a container.
/// The composer "+" menu's search-list submenus (composer-menu.json: MCP
/// servers, Skills, Teams) mark a MULTI pick with the trailing check, as
/// web, the IDE and Android draw those rows; every other multi picker keeps
/// the row's own highlight. Set with `.pickerCheckMarks()`.
private struct PickerCheckMarksKey: EnvironmentKey {
    static let defaultValue = false
}

public extension EnvironmentValues {
    var pickerCheckMarks: Bool {
        get { self[PickerCheckMarksKey.self] }
        set { self[PickerCheckMarksKey.self] = newValue }
    }
}

public extension View {
    /// The trailing check for a multi pick (the composer's submenus).
    func pickerCheckMarks(_ on: Bool = true) -> some View {
        environment(\.pickerCheckMarks, on)
    }
}

private struct GlassPickerSheetBody<Value: Hashable & Sendable>: View {
    @Environment(\.pickerCheckMarks) private var checkMarks
    let items: [PickerItem<Value>]
    let mode: PickerMode
    let value: Set<Value>
    let onChange: (Set<Value>) -> Void
    let search: Bool
    let emptyText: String?
    let title: String?
    let searchPlaceholder: String?
    /// The caller's query when an external engine ranks the rows, else nil and
    /// the primitive filters with `localQuery`.
    let query: Binding<String>?
    let loading: Bool
    let panel: (() -> AnyView)?
    let footer: (() -> AnyView)?
    let footerReplacesEmpty: Bool
    let renderMark: ((PickerItem<Value>) -> AnyView?)?
    let renderItem: ((PickerItem<Value>) -> AnyView?)?
    var onToggleGroup: ((Value) -> Void)? = nil
    /// N-6: drawn in a host's flow (no sheet chrome) — `fold` is what a
    /// single pick calls instead of dismissing a sheet.
    var inline: Bool = false
    var fold: (() -> Void)? = nil
    /// #EXP-2321: pinned between the search field and the rows.
    var header: (() -> AnyView)? = nil
    /// #EXP-2321: the pinned primary action that closes the sheet.
    var doneLabel: String? = nil
    var doneIdentifier: String? = nil

    @Environment(\.dismiss) private var dismiss
    @State private var localQuery = ""

    private var queryBinding: Binding<String> {
        query ?? Binding(get: { localQuery }, set: { localQuery = $0 })
    }

    var body: some View {
        if inline {
            inlineBody
        } else {
            sheetChrome
        }
    }

    /// N-6: the filter field and the rows with no chrome around them — the
    /// host is the surface.
    private var inlineBody: some View {
        VStack(spacing: 0) {
            if search, panel == nil {
                GlassSheetSearchField(
                    placeholder: searchPlaceholder
                        ?? "Search \(title?.lowercased() ?? "options")",
                    text: queryBinding
                )
                .padding(.horizontal, GlassPickerTokens.searchHPadding)
                .padding(.vertical, GlassPickerTokens.searchVPadding)
            }
            if let header, panel == nil { header() }
            ScrollView {
                if let panel {
                    panel()
                } else {
                    rows
                }
            }
        }
        .accessibilityIdentifier("picker-inline")
    }

    private var sheetChrome: some View {
        GlassSheetChrome(
            title: title,
            headerTrailing: { EmptyView() },
            pinnedHeader: {
                // The filter must not scroll away with the rows, and a panel
                // brings its own body — there is nothing to filter.
                if search, panel == nil {
                    GlassSheetSearchField(
                        placeholder: searchPlaceholder
                            ?? "Search \(title?.lowercased() ?? "options")",
                        text: queryBinding
                    )
                    .padding(.horizontal, GlassPickerTokens.searchHPadding)
                    .padding(.vertical, GlassPickerTokens.searchVPadding)
                }
                if let header, panel == nil { header() }
            },
            content: {
                if let panel {
                    panel()
                } else {
                    rows
                }
            },
            primaryAction: {
                if let doneLabel {
                    GlassSubmitButton(doneLabel) { dismiss() }
                        .accessibilityIdentifier(doneIdentifier ?? "picker-done")
                }
            },
            actionVisible: doneLabel != nil
        )
    }

    /// A caller-ranked list is rendered VERBATIM: it already is the answer to
    /// the query, in its own order.
    private var visible: [PickerItem<Value>] {
        PickerFolders.visible(
            query == nil ? PickerSearch.filter(items, query: localQuery) : items,
            query: queryBinding.wrappedValue
        )
    }

    /// A single pick's close: the inline fold, else the sheet's dismiss.
    private func close() {
        if let fold { fold() } else { dismiss() }
    }

    private var rows: some View {
        LazyVStack(spacing: GlassPickerTokens.rowSpacing) {
            if loading {
                // EXP-1275 (D8): skeleton rows in the picker's own geometry.
                SkeletonRows(rows: 4, rowHeight: 44, dividers: false)
            } else if visible.isEmpty {
                // `emptyText` covers BOTH an empty list and an empty search —
                // one string, so a picker never says two different things
                // about having nothing to show. A footer that IS the answer
                // to the same miss ("Create new label …") replaces it: the row
                // you can act on wins. A footer that only captions the list
                // (the composer's guards) leaves the miss said above it.
                if let emptyText,
                   PickerEmptyLine.shows(
                       hasFooter: footer != nil, footerReplacesEmpty: footerReplacesEmpty
                   ) {
                    // EXP-1274: the list empty state, text-only.
                    EmptyState(title: emptyText, size: .list)
                }
            } else {
                let runs = PickerSections.runs(visible)
                ForEach(runs) { run in
                    if let title = run.title {
                        PickerSectionHeading(title: title, afterRow: run.id != runs.first?.id)
                    }
                    ForEach(run.items) { item in
                    GlassPickerSheetRow(
                        item: item,
                        checked: item.checkedState(in: value),
                        // The mark is the MODE's, never the row's or the
                        // caller's: check in single, highlight in multi.
                        style: checkMarks ? .check : GlassPickerTokens.selectionStyle(for: mode),
                        mark: renderMark?(item),
                        content: renderItem?(item)
                    ) {
                        // #EXP-1832: a folder row folds; it is never a pick.
                        if item.group != nil {
                            onToggleGroup?(item.value)
                            return
                        }
                        onChange(PickerSelection.picking(item.value, in: value, mode: mode))
                        if PickerSelection.closesOnPick(mode) { close() }
                    }
                    }
                }
            }
            if let footer { footer() }
        }
        .padding(.horizontal, GlassPickerTokens.listHPadding)
        .padding(.bottom, GlassPickerTokens.listBottomPadding)
    }
}

/// One picker row: its mark, its label, its muted second line — and, when it
/// is picked, whichever of the two marks its mode wears.
/// Public so a host drawing THE picker rows inside its own sheet (#EXP-1433:
/// the chat strip group's issue rows) paints them exactly as the picker.
public struct GlassPickerSheetRow<Value: Hashable & Sendable>: View {
    let item: PickerItem<Value>
    let checked: PickerChecked
    /// The mode's selection idiom, resolved by the sheet.
    let style: PickerSelectionStyle
    /// A caller-drawn leading slot (an avatar); nil = the item's own mark.
    let mark: AnyView?
    /// A caller-drawn row BODY (the account rows' limit bars); nil = the
    /// item's own label + description.
    let content: AnyView?
    let action: () -> Void

    public init(
        item: PickerItem<Value>,
        checked: PickerChecked,
        style: PickerSelectionStyle,
        mark: AnyView? = nil,
        content: AnyView? = nil,
        action: @escaping () -> Void
    ) {
        self.item = item
        self.checked = checked
        self.style = style
        self.mark = mark
        self.content = content
        self.action = action
    }

    private var fill: Color { GlassPickerTokens.fill(checked, style: style) }
    private var stroke: Color { GlassPickerTokens.stroke(checked, style: style) }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                leading
                rowBody
                Spacer(minLength: 0)
                if let group = item.group {
                    FolderRowTrailing(count: group.count, open: group.open)
                } else {
                    trailingCheck
                }
            }
            .padding(.horizontal, GlassPickerTokens.rowHPadding)
            .frame(minHeight: GlassPickerTokens.rowMinHeight)
            .background(fill, in: RoundedRectangle(cornerRadius: GlassPickerTokens.rowRadius))
            .overlay(
                RoundedRectangle(cornerRadius: GlassPickerTokens.rowRadius)
                    .strokeBorder(stroke, lineWidth: GlassTokens.hairline)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // A disabled row RENDERS — it is information, not absence — but never
        // picks.
        .disabled(item.disabled)
    }

    /// The caller's body when there is one — it takes the whole row, so the
    /// bars inside it measure against the sheet rather than hugging their
    /// labels — else the item's own label over its muted second line.
    @ViewBuilder
    private var rowBody: some View {
        if let content {
            content.frame(maxWidth: .infinity, alignment: .leading)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    if let split = item.identifierSplit {
                        Text(split.identifier)
                            .font(.expMono(.caption))
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                            .fixedSize()
                    }
                    Text(item.identifierSplit?.title ?? item.label)
                        .font(.expSubheadline)
                        .foregroundStyle(
                            .white.opacity(item.disabled ? TextOpacity.quaternary : TextOpacity.primary)
                        )
                        .lineLimit(1)
                    if let tag = item.tag {
                        CatalogOutlineBadge(tag.text, icon: tag.icon ?? (tag.warning ? "ui-warning" : DeviceSandbox.shieldIcon))
                    }
                }
                if let description = item.description, !description.isEmpty {
                    Text(description)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .lineLimit(1)
                }
            }
        }
    }

    /// SINGLE's whole mark.
    @ViewBuilder
    private var trailingCheck: some View {
        if GlassPickerTokens.drawsCheck(checked, style: style) {
            AppIcon(AppIcons.uiCheck, size: GlassPickerTokens.checkSize)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
        }
    }

    /// #EXP-1832: a folder's item indents by one mark + the row's gap.
    private var leading: some View {
        leadingMark.padding(.leading, CGFloat(item.depth) * (GlassPickerTokens.markWidth + 10))
    }

    @ViewBuilder
    private var leadingMark: some View {
        if let mark {
            mark.frame(width: GlassPickerTokens.markWidth)
        } else {
            switch item.mark {
            case let .glyph(name, color):
                AppIcon(name, size: AppIcon.Size.medium)
                    .foregroundStyle(color ?? .white.opacity(TextOpacity.secondary))
                    .frame(width: GlassPickerTokens.markWidth)
            case let .brand(slug):
                AppIcon(brand: slug, size: AppIcon.Size.medium)
                    .frame(width: GlassPickerTokens.markWidth)
            case let .dot(color):
                Circle()
                    .fill(color)
                    .frame(width: GlassPickerTokens.dotSize, height: GlassPickerTokens.dotSize)
                    .frame(width: GlassPickerTokens.markWidth)
            case .plain:
                EmptyView()
            }
        }
    }
}
