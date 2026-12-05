import SwiftUI

/// EXP-1274: the two empty-state sizes (`packages/domain-contract/fixtures/
/// empty-state.json` `sizes`, the catalog `EmptyState` macro's `size`).
/// `page` = what a whole screen says when it has nothing: the icon disc, a
/// title, an optional sentence and an optional actions row. `list` = what a
/// list inside a section, a sidebar or a picker says: a bare muted glyph over
/// ONE muted line, never a description or a button.
public enum EmptyStateSize: String, Sendable, CaseIterable {
    case page, list

    /// The disc diameter (`page` only; `list` draws the bare glyph).
    public var disc: CGFloat? { self == .page ? 48 : nil }
    /// The glyph's point size.
    public var glyph: CGFloat { self == .page ? 24 : 20 }
    public var paddingY: CGFloat { self == .page ? 48 : 24 }
    /// The column's maximum width (`page` only).
    public var maxWidth: CGFloat? { self == .page ? 448 : nil }
    /// The vertical gap between the parts.
    public var gap: CGFloat { self == .page ? 12 : 6 }
}

/// The fonts an empty state sets its text in. The default is fixed-size,
/// the tokens' sans at the theme's type scale (#EXP-2421; web
/// `EMPTY_STATE_CLASSES`): the page title `type.size.lg` semibold (Inter 18
/// / 600), the description and the list line `type.size.sm` (Inter 14 /
/// 400). An embedding app passes its Dynamic Type styles.
public struct EmptyStateFonts {
    public var title: Font
    public var description: Font
    public var listTitle: Font

    public init(
        title: Font = EmptyStateFonts(.system).title,
        description: Font = EmptyStateFonts(.system).description,
        listTitle: Font = EmptyStateFonts(.system).listTitle
    ) {
        self.title = title
        self.description = description
        self.listTitle = listTitle
    }

    /// The fonts on `tokens` (their sans and type scale).
    public init(_ tokens: PrimitiveTokens) {
        self.title = tokens.sans(tokens.type.lg, weight: tokens.type.semibold)
        self.description = tokens.sans(tokens.type.sm, weight: tokens.type.regular)
        self.listTitle = tokens.sans(tokens.type.sm, weight: tokens.type.regular)
    }

    public static let standard = EmptyStateFonts(.system)
}

/// The empty state every client draws (the catalog `EmptyState` macro's
/// parts; SLOP-18 GAP-N): `page` = an icon disc, a title, a description and
/// an actions row (one labelled button, or any view the host builds);
/// `list` = a bare glyph over one muted line (EXP-1274).
public struct EmptyStateView<Icon: View, Actions: View>: View {
    let title: String
    let description: String?
    let size: EmptyStateSize
    /// nil = `EmptyStateFonts(tokens)`, the environment's tokens.
    let fonts: EmptyStateFonts?
    let icon: Icon
    let actions: Actions
    /// Whether the actions row draws (a single-button slot with no label or
    /// no action has nothing to draw, so it takes no gap either).
    let hasActions: Bool

    /// Any actions row (the host's own buttons); ignored on `list`.
    public init(
        title: String,
        description: String? = nil,
        size: EmptyStateSize = .page,
        fonts: EmptyStateFonts? = nil,
        @ViewBuilder icon: () -> Icon,
        @ViewBuilder actions: () -> Actions
    ) {
        self.title = title
        self.description = description
        self.size = size
        self.fonts = fonts
        self.icon = icon()
        self.actions = actions()
        self.hasActions = Actions.self != EmptyView.self
    }

    init(title: String, description: String?, size: EmptyStateSize, fonts: EmptyStateFonts?, icon: Icon, actions: Actions, hasActions: Bool) {
        self.title = title
        self.description = description
        self.size = size
        self.fonts = fonts
        self.icon = icon
        self.actions = actions
        self.hasActions = hasActions
    }

    @Environment(\.primitiveTokens) private var tokens

    private var resolvedFonts: EmptyStateFonts { fonts ?? EmptyStateFonts(tokens) }

    public var body: some View {
        switch size {
        case .page: page
        case .list: list
        }
    }

    private var page: some View {
        VStack(spacing: size.gap) {
            if Icon.self != EmptyView.self {
                icon
                    .frame(width: size.disc, height: size.disc)
                    .background(tokens.muted, in: Circle())
                    .foregroundStyle(tokens.mutedForeground)
            }
            Text(title)
                .font(resolvedFonts.title)
                .foregroundStyle(tokens.foreground)
                .multilineTextAlignment(.center)
            if let description {
                Text(description)
                    .font(resolvedFonts.description)
                    .foregroundStyle(tokens.mutedForeground)
                    .multilineTextAlignment(.center)
            }
            if hasActions {
                actions.padding(.top, 4)
            }
        }
        .padding(.horizontal, 24)
        .padding(.vertical, size.paddingY)
        .frame(maxWidth: size.maxWidth)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
    }

    private var list: some View {
        VStack(spacing: size.gap) {
            if Icon.self != EmptyView.self {
                icon.foregroundStyle(tokens.mutedForeground.opacity(0.6))
                    .accessibilityHidden(true)
            }
            Text(title)
                .font(resolvedFonts.listTitle)
                .foregroundStyle(tokens.mutedForeground)
                .multilineTextAlignment(.center)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, size.paddingY)
        .frame(maxWidth: .infinity)
    }
}

/// The labelled button the catalog's `EmptyState` action paints: the
/// Button recipe's label (sans `type.size.sm` medium, Inter 14 / 500) on
/// Button `sm`'s geometry (`$control.buttonSm` = pill + 8, `$spacing.md` sides).
public struct EmptyStateButton: View {
    let label: String
    let action: () -> Void

    public init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }

    @Environment(\.primitiveTokens) private var tokens

    public var body: some View {
        Button(label, action: action)
            .buttonStyle(.plain)
            .font(tokens.sans(tokens.type.sm, weight: tokens.type.medium))
            .padding(.horizontal, 12)
            .frame(height: tokens.pillHeight + 8)
            .background(tokens.card, in: Capsule())
            .overlay(Capsule().strokeBorder(tokens.border, lineWidth: tokens.hairline))
            .foregroundStyle(tokens.foreground)
    }
}

extension EmptyStateView where Actions == EmptyStateButtonSlot {
    /// One labelled action (shown only when both `actionLabel` and `action`
    /// are given, and only on `page`).
    public init(
        title: String,
        description: String? = nil,
        size: EmptyStateSize = .page,
        fonts: EmptyStateFonts? = nil,
        actionLabel: String? = nil,
        action: (() -> Void)? = nil,
        @ViewBuilder icon: () -> Icon
    ) {
        self.init(
            title: title,
            description: description,
            size: size,
            fonts: fonts,
            icon: icon(),
            actions: EmptyStateButtonSlot(label: actionLabel, action: action),
            hasActions: actionLabel != nil && action != nil
        )
    }
}

extension EmptyStateView where Icon == EmptyView, Actions == EmptyStateButtonSlot {
    public init(
        title: String,
        description: String? = nil,
        size: EmptyStateSize = .page,
        fonts: EmptyStateFonts? = nil,
        actionLabel: String? = nil,
        action: (() -> Void)? = nil
    ) {
        self.init(title: title, description: description, size: size, fonts: fonts, actionLabel: actionLabel, action: action, icon: { EmptyView() })
    }
}

/// The optional single-button actions row (`EmptyStateButton` when both
/// parts are given, else nothing).
public struct EmptyStateButtonSlot: View {
    let label: String?
    let action: (() -> Void)?

    public var body: some View {
        if let label, let action {
            EmptyStateButton(label, action: action)
        }
    }
}

/// Where a `DisclosureHeader`'s chevron sits (web `chevron`, Compose's
/// leading/trailing slots): `leading` before the content, the way a tree
/// folds; `trailing` at the far edge, for a row whose siblings carry none.
public enum DisclosureChevron: String, CaseIterable, Sendable {
    case leading
    case trailing
}

/// A disclosure header: a chevron that turns and the header's content,
/// toggling `isExpanded` (the catalog `Collapsible` / `Accordion` triggers;
/// new on iOS, SLOP-18 GAP-N). The content slot matches web's
/// `DisclosureHeader` + children: a 12pt chevron pointing right when folded
/// and down when open, at the side `chevron` picks, the whole line the tap
/// target. The title form keeps its own look (a trailing chevron-down that
/// flips, at the row height).
public struct DisclosureHeader<Label: View>: View {
    @Binding var isExpanded: Bool
    let chevron: DisclosureChevron
    let titled: Bool
    let label: Label

    /// The content slot: any header content beside the chevron.
    public init(
        isExpanded: Binding<Bool>,
        chevron: DisclosureChevron = .leading,
        @ViewBuilder label: () -> Label
    ) {
        self._isExpanded = isExpanded
        self.chevron = chevron
        self.titled = false
        self.label = label()
    }

    @Environment(\.primitiveTokens) private var tokens

    /// Chevron-right; open turns it a quarter to point down.
    static var glyphPaths: [String] { ["M 9 18 L 15 12 L 9 6"] }
    static var glyphSize: CGFloat { 12 }
    /// The glyph's turn for a fold state (0 = right, 90 = down).
    static func rotation(isExpanded: Bool) -> Double { isExpanded ? 90 : 0 }

    public var body: some View {
        Button {
            withAnimation(.easeInOut(duration: 0.15)) { isExpanded.toggle() }
        } label: {
            if titled {
                HStack(spacing: 8) {
                    label
                    Spacer(minLength: 0)
                    LucideGlyph(paths: ["M 6 9 L 12 15 L 18 9"], size: 14)
                        .foregroundStyle(tokens.mutedForeground)
                        .rotationEffect(.degrees(isExpanded ? 180 : 0))
                }
                .frame(height: tokens.rowHeight)
                .contentShape(Rectangle())
            } else {
                HStack(spacing: 8) {
                    if chevron == .leading { glyph }
                    label
                    Spacer(minLength: 0)
                    if chevron == .trailing { glyph }
                }
                .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(.isHeader)
        .accessibilityValue(isExpanded ? "expanded" : "collapsed")
    }

    private var glyph: some View {
        LucideGlyph(paths: Self.glyphPaths, size: Self.glyphSize)
            .foregroundStyle(tokens.mutedForeground)
            .rotationEffect(.degrees(Self.rotation(isExpanded: isExpanded)))
    }
}

extension DisclosureHeader where Label == DisclosureTitle {
    /// The title form: a title and an optional count, the chevron trailing.
    public init(_ title: String, count: Int? = nil, isExpanded: Binding<Bool>) {
        self._isExpanded = isExpanded
        self.chevron = .trailing
        self.titled = true
        self.label = DisclosureTitle(title: title, count: count)
    }
}

/// The title form's content: the title and its optional muted count.
public struct DisclosureTitle: View {
    let title: String
    let count: Int?

    @Environment(\.primitiveTokens) private var tokens

    public var body: some View {
        Text(title).font(tokens.sans(tokens.type.sm, weight: tokens.type.medium)).foregroundStyle(tokens.foreground).lineLimit(1)
        if let count {
            Text("\(count)").font(tokens.sans(tokens.type.xs, weight: tokens.type.regular)).foregroundStyle(tokens.mutedForeground)
        }
    }
}
