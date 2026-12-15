import ExpCore
import SwiftUI

// #EXP-2293: THE decision card ×iOS (fixtures/decision-card.json ×4: web
// `@exp/ui` decision-card.tsx, desktop `decision_card.rs`, Android
// `DecisionCard.kt`): the chrome of a waiting plan or question pinned OPEN
// in THE Dock band directly above the composer. Quiet, Linear-like: THE card
// surface under a hairline, the ONLY colour the status dot. The host
// (`DecisionCardView` in the app) fills the body (the page, Review) and the
// footer's buttons; every number comes from `DecisionCard.Layout`.

/// THE status dot (`layout.statusDot`, `$color.warning`).
public struct DecisionStatusDot: View {
    public init() {}

    public var body: some View {
        Circle()
            .fill(DesignTokens.Semantic.yellow)
            .frame(width: CGFloat(DecisionCard.Layout.statusDot), height: CGFloat(DecisionCard.Layout.statusDot))
            .accessibilityHidden(true)
    }
}

/// #EXP-2779 (decision-card.json IN THE NEEDS YOU LIST): the card as one
/// entry of THE Needs you list: its age after the caption (never
/// truncated), its team's mark in place of the dot on the cross-team list,
/// a question's corner button to the chat that asked.
public struct DecisionListEntry {
    public let age: String
    public let team: ChatRowTeam?
    public let onOpenChat: (() -> Void)?

    public init(age: String, team: ChatRowTeam? = nil, onOpenChat: (() -> Void)? = nil) {
        self.age = age
        self.team = team
        self.onOpenChat = onOpenChat
    }
}

/// The card's header: the dot + the muted `Needs you · Plan` caption,
/// trailing the counter, the open-full glyph (a plan) and the fold glyph;
/// then THE headline (#EXP-2326, `DecisionCard.headline`): the whole title
/// wrapped (a question's prompt as markdown through `markdown`), in its own
/// scroll region capped at `maxTitleHeight` so the body's options stay put.
public struct DecisionCardHeader: View {
    let caption: String
    let headline: DecisionCard.Headline
    let counter: String?
    /// The host's markdown renderer (the card body's), for `headline.markdown`.
    let markdown: ((String) -> AnyView)?
    let onOpenFull: (() -> Void)?
    let onFold: (() -> Void)?
    let list: DecisionListEntry?

    @State private var titleHeight: CGFloat = 0
    /// #EXP-2379: the headline's floor when squeezed: one line of it.
    @ScaledMetric(relativeTo: .body) private var firstLine: CGFloat = 22

    public init(
        caption: String, headline: DecisionCard.Headline, counter: String?,
        markdown: ((String) -> AnyView)? = nil,
        onOpenFull: (() -> Void)? = nil, onFold: (() -> Void)? = nil,
        list: DecisionListEntry? = nil
    ) {
        self.list = list
        self.caption = caption
        self.headline = headline
        self.counter = counter
        self.markdown = markdown
        self.onOpenFull = onOpenFull
        self.onFold = onFold
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.headerGap)) {
            HStack(spacing: CGFloat(DecisionCard.Layout.headerGap)) {
                if let team = list?.team {
                    TeamAvatar(iconUrl: team.iconUrl, size: CGFloat(NeedsYou.Layout.teamMark))
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .accessibilityLabel(team.name)
                } else {
                    DecisionStatusDot()
                }
                // The list's age follows the caption flush and never
                // truncates (the caption does).
                HStack(spacing: 0) {
                    Text(caption)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .accessibilityAddTraits(.isHeader)
                    if let list {
                        Text("\(DecisionCard.Copy.separator)\(list.age)")
                            .fixedSize()
                    }
                }
                .font(.expCaption)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
                Spacer(minLength: 0)
                if let counter {
                    Text(counter)
                        .font(.expCaption.monospacedDigit())
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .fixedSize()
                        .accessibilityIdentifier(DecisionCard.TestIds.counter)
                }
                if let onOpenChat = list?.onOpenChat {
                    GhostIconButton(
                        AppIcons.conceptOrName(DecisionCard.Icons.openChat) ?? AppIcons.actionChat,
                        accessibilityLabel: DecisionCard.Copy.openChat,
                        size: 24, glyphSize: 14, tint: DesignTokens.Palette.mutedForeground, action: onOpenChat
                    )
                    .accessibilityIdentifier(DecisionCard.TestIds.openChat)
                }
                if let onOpenFull {
                    GhostIconButton(
                        AppIcons.uiFullscreen, accessibilityLabel: DecisionCard.Copy.openFull,
                        size: 24, glyphSize: 14, tint: DesignTokens.Palette.mutedForeground, action: onOpenFull
                    )
                    .accessibilityIdentifier(DecisionCard.TestIds.openFull)
                }
                if let onFold {
                    GhostIconButton(
                        AppIcons.uiChevronDown, accessibilityLabel: DecisionCard.Copy.fold,
                        size: 24, glyphSize: 14, tint: DesignTokens.Palette.mutedForeground, action: onFold
                    )
                    .accessibilityIdentifier(DecisionCard.TestIds.fold)
                }
            }
            .frame(minHeight: 24)
            if let maxHeight = headline.maxHeight {
                ScrollView {
                    title
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { titleHeight = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .scrollIndicators(.hidden)
                // #EXP-2379: flexible, so a squeezed band (the keyboard up)
                // shrinks it first: the options keep their room, the
                // question text scrolls in what is left (its first line
                // always shows: the card never loses its title).
                .frame(
                    minHeight: min(max(titleHeight, 1), firstLine),
                    idealHeight: min(max(titleHeight, 1), CGFloat(maxHeight)),
                    maxHeight: min(max(titleHeight, 1), CGFloat(maxHeight))
                )
                .layoutPriority(-2)
            } else {
                title
            }
        }
    }

    @ViewBuilder
    private var title: some View {
        if headline.markdown, let markdown {
            markdown(headline.text)
        } else {
            Text(headline.text)
                .font(.expSubheadline.weight(.semibold))
                .foregroundStyle(DesignTokens.Palette.foreground)
                .lineLimit(headline.lines)
                .truncationMode(.tail)
        }
    }
}

/// THE page dots: `pageDot` circles `pageDotGap` apart in the border tone,
/// the current one a `pageDotCurrent` capsule in the foreground; a press
/// jumps to that step.
public struct DecisionPageDots: View {
    let count: Int
    let current: Int
    let onSelect: (Int) -> Void

    public init(count: Int, current: Int, onSelect: @escaping (Int) -> Void) {
        self.count = count
        self.current = current
        self.onSelect = onSelect
    }

    @Environment(\.motion) private var motion

    public var body: some View {
        let dot = CGFloat(DecisionCard.Layout.pageDot)
        HStack(spacing: CGFloat(DecisionCard.Layout.pageDotGap)) {
            ForEach(0..<count, id: \.self) { index in
                Button { onSelect(index) } label: {
                    Capsule()
                        .fill(index == current ? DesignTokens.Palette.foreground : DesignTokens.Palette.border)
                        .frame(width: index == current ? CGFloat(DecisionCard.Layout.pageDotCurrent) : dot, height: dot)
                        .padding(.vertical, 8)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(index + 1) / \(count)")
                .accessibilityAddTraits(index == current ? [.isSelected] : [])
            }
        }
        .animation(motion.standard, value: current)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DecisionCard.TestIds.dots)
    }
}

/// THE radio: a `radio` px ring (`$border.thick`), muted; picked = the ring
/// in the foreground around a SOLID `radioDot` px dot.
public struct DecisionRadio: View {
    let picked: Bool

    public init(picked: Bool) { self.picked = picked }

    public var body: some View {
        let size = CGFloat(DecisionCard.Layout.radio)
        ZStack {
            Circle()
                .strokeBorder(
                    picked ? DesignTokens.Palette.foreground : DesignTokens.Palette.mutedForeground,
                    lineWidth: 1.5
                )
            if picked {
                Circle()
                    .fill(DesignTokens.Palette.foreground)
                    .frame(width: CGFloat(DecisionCard.Layout.radioDot), height: CGFloat(DecisionCard.Layout.radioDot))
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// THE quiet option row: the leading control (THE radio, or THE checkbox
/// for a multi), the label over its muted description; the picked row fills
/// the muted tone, never an accent ring.
public struct DecisionOptionRow: View {
    let label: String
    let description: String?
    let picked: Bool
    let multi: Bool
    let editable: Bool
    let onTap: () -> Void

    public init(
        label: String, description: String?, picked: Bool, multi: Bool, editable: Bool,
        onTap: @escaping () -> Void
    ) {
        self.label = label
        self.description = description
        self.picked = picked
        self.multi = multi
        self.editable = editable
        self.onTap = onTap
    }

    public var body: some View {
        let row = HStack(alignment: .center, spacing: 10) {
            if multi {
                ExpCheckbox(checked: picked)
            } else {
                DecisionRadio(picked: picked)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                    .font(.expSubheadline)
                    .foregroundStyle(DesignTokens.Palette.foreground)
                    .multilineTextAlignment(.leading)
                if let description, !description.isEmpty {
                    Text(description)
                        .font(.expCaption)
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .multilineTextAlignment(.leading)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, CGFloat(DecisionCard.Layout.optionRowPaddingVertical))
        .padding(.horizontal, CGFloat(DecisionCard.Layout.optionRowPaddingHorizontal))
        .background(
            picked ? DesignTokens.Palette.muted : Color.clear,
            in: RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.optionRowRadius))
        )
        .contentShape(Rectangle())
        .opacity(editable || picked ? 1 : 0.6)

        Button(action: onTap) { row }
            .buttonStyle(.plain)
            .disabled(!editable)
            .accessibilityAddTraits(picked ? [.isSelected] : [])
            .accessibilityIdentifier(DecisionCard.TestIds.option)
    }
}

/// A Review row (THE Row, compact): `ui-check` when answered (else a muted
/// `ui-minus`), the prompt over the answer or `Not answered`; a press jumps
/// to the question's page.
public struct DecisionReviewRowView: View {
    let row: DecisionCard.ReviewRow
    let onTap: () -> Void

    public init(row: DecisionCard.ReviewRow, onTap: @escaping () -> Void) {
        self.row = row
        self.onTap = onTap
    }

    public var body: some View {
        Button(action: onTap) {
            HStack(alignment: .top, spacing: 10) {
                AppIcon(row.answer != nil ? AppIcons.uiCheck : AppIcons.uiMinus, size: 14)
                    .foregroundStyle(
                        row.answer != nil ? DesignTokens.Palette.foreground : DesignTokens.Palette.mutedForeground
                    )
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.prompt)
                        .font(.expSubheadline)
                        .foregroundStyle(DesignTokens.Palette.foreground)
                        .lineLimit(2)
                    Text(row.answer ?? DecisionCard.Copy.notAnswered)
                        .font(.expCaption)
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .lineLimit(2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, CGFloat(DecisionCard.Layout.optionRowPaddingVertical))
            .padding(.horizontal, CGFloat(DecisionCard.Layout.optionRowPaddingHorizontal))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(DecisionCard.TestIds.reviewRow)
    }
}

/// The footer: leading Back + the secondary, THE page dots centred, the
/// primary trailing.
public struct DecisionCardFooterBar<Leading: View, Trailing: View>: View {
    let steps: Int
    let step: Int
    let onSelect: (Int) -> Void
    /// false = no page dots (phones, a footer with a secondary: its row
    /// needs the room; the header's counter still says where).
    let dots: Bool
    let leading: Leading
    let trailing: Trailing

    public init(
        steps: Int, step: Int, dots: Bool = true, onSelect: @escaping (Int) -> Void,
        @ViewBuilder leading: () -> Leading, @ViewBuilder trailing: () -> Trailing
    ) {
        self.steps = steps
        self.step = step
        self.dots = dots
        self.onSelect = onSelect
        self.leading = leading()
        self.trailing = trailing()
    }

    public var body: some View {
        ZStack {
            HStack(spacing: 4) {
                leading
                Spacer(minLength: 0)
                trailing
            }
            if dots, steps > 1 {
                DecisionPageDots(count: steps, current: step, onSelect: onSelect)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

/// THE ghost sm text button of the footer (Back, Request changes, Dismiss).
public struct DecisionGhostButton: View {
    let label: String
    let action: () -> Void

    @Environment(\.isEnabled) private var isEnabled

    public init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Text(label)
                .font(.expCaption.weight(.medium))
                .foregroundStyle(DesignTokens.Palette.foreground)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, GlassPillTokens.horizontalPaddingSm)
                .frame(height: GlassPillTokens.heightSm)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScaleButtonStyle(dims: true))
        .opacity(isEnabled ? 1 : 0.5)
    }
}

/// THE card: the header, the step's body (scrolling past `maxBodyHeight`,
/// header and footer pinned), the footer; a horizontal swipe moves a step.
public struct DecisionCardFrame<Content: View, Footer: View>: View {
    let header: DecisionCardHeader
    let maxBodyHeight: CGFloat
    let stepKey: Int
    let onSwipe: (Int) -> Void
    let content: Content
    let footer: Footer

    @State private var contentHeight: CGFloat = 0
    /// #EXP-2324: files hover the card: THE composer card's drop state.
    @Environment(\.composerDropTargeted) private var dropTargeted
    /// #EXP-2779: the list the card sits in (THE Needs you page) scrolls too.
    @Environment(\.decisionRevealField) private var outerReveal

    public init(
        header: DecisionCardHeader,
        maxBodyHeight: CGFloat,
        stepKey: Int,
        onSwipe: @escaping (Int) -> Void,
        @ViewBuilder content: () -> Content,
        @ViewBuilder footer: () -> Footer
    ) {
        self.header = header
        self.maxBodyHeight = maxBodyHeight
        self.stepKey = stepKey
        self.onSwipe = onSwipe
        self.content = content()
        self.footer = footer()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.gap)) {
            // #EXP-2379: sized after the body (its caption row never shrinks,
            // the headline's scroll takes what the body leaves).
            header
                .layoutPriority(-2)
            scrollingBody
            footer
        }
        .padding(CGFloat(DecisionCard.Layout.padding))
        // #EXP-2324 (decision-card.json ATTACH): a drag carrying files paints
        // THE composer card's drop state (the hairline in `ring` over the
        // `accent` fill).
        .background {
            if dropTargeted {
                RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.radius))
                    .fill(DesignTokens.Palette.accent)
            }
        }
        .glassCard(cornerRadius: CGFloat(DecisionCard.Layout.radius))
        .overlay {
            if dropTargeted {
                RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.radius))
                    .strokeBorder(DesignTokens.Palette.ring, lineWidth: GlassTokens.hairline)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DecisionCard.TestIds.card)
    }

    private var scrollingBody: some View {
        ScrollViewReader { proxy in
            ScrollView {
                content
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(DecisionCard.TestIds.step)
            }
            // #EXP-2550 KEYBOARD-SAFE: a focused answer field scrolls into
            // view (its caret line fully visible).
            .environment(\.decisionRevealField, DecisionRevealField { [outerReveal] id in
                proxy.scrollTo(id, anchor: .bottom)
                outerReveal?(id)
            })
        }
        .id(stepKey)
        .scrollBounceBehavior(.basedOnSize)
        .scrollIndicators(.hidden)
        // #EXP-2379: the body takes what the band leaves it (up to its
        // content, capped), never a fixed height: the composer and the
        // card's header and footer get theirs first; the rest scrolls.
        .frame(
            minHeight: 0,
            idealHeight: min(max(contentHeight, 1), maxBodyHeight),
            maxHeight: min(max(contentHeight, 1), maxBodyHeight)
        )
        .layoutPriority(-1)
        .simultaneousGesture(
            DragGesture(minimumDistance: 24).onEnded { drag in
                let dx = drag.translation.width
                guard abs(dx) > 56, abs(dx) > abs(drag.translation.height) * 1.5 else { return }
                onSwipe(dx < 0 ? 1 : -1)
            }
        )
    }
}

/// #EXP-2550: scrolls the card's (or the plan page's) body so the view with
/// this id shows; nil outside a scrolling body.
public struct DecisionRevealField {
    let scroll: (AnyHashable) -> Void

    public init(_ scroll: @escaping (AnyHashable) -> Void) {
        self.scroll = scroll
    }

    public func callAsFunction(_ id: AnyHashable) { scroll(id) }
}

extension EnvironmentValues {
    @Entry public var decisionRevealField: DecisionRevealField?
}

/// #EXP-2550 INLINE ANSWER FIELD (decision-card.json): a waiting card's
/// answer text field, typed IN the card. At rest ONE row in the option row's
/// look (the `icons.edit` glyph muted, the typed text on one truncated line,
/// else the placeholder muted); a tap expands it in place into the host's
/// multi-line `editor` (`layout.fieldMinLines`...`fieldMaxLines`, then it
/// scrolls) on the `$color.muted` fill, its hairline `ring` while focused,
/// `trailing` (the #EXP-2324 attach button) at its bottom-right. The host
/// animates `expanded` over `layout.fieldExpandMs` (`DecisionAnswerFieldBox.animation`).
public struct DecisionAnswerFieldBox<Editor: View, Trailing: View>: View {
    let text: String
    let placeholder: String
    let expanded: Bool
    let focused: Bool
    let onExpand: () -> Void
    let editor: Editor
    let trailing: Trailing

    public init(
        text: String, placeholder: String, expanded: Bool, focused: Bool,
        onExpand: @escaping () -> Void,
        @ViewBuilder editor: () -> Editor,
        @ViewBuilder trailing: () -> Trailing
    ) {
        self.text = text
        self.placeholder = placeholder
        self.expanded = expanded
        self.focused = focused
        self.onExpand = onExpand
        self.editor = editor()
        self.trailing = trailing()
    }

    /// `layout.fieldExpandMs` ease-out; reduce motion = none.
    public static func animation(reduceMotion: Bool) -> Animation? {
        reduceMotion ? nil : .easeOut(duration: DecisionCard.Layout.fieldExpandMs / 1000)
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.optionRowRadius))
        Group {
            if expanded {
                ZStack(alignment: .bottomTrailing) {
                    editor
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.trailing, 28)
                    trailing
                        .padding(.bottom, 2)
                }
                .padding(.vertical, 2)
                .padding(.leading, CGFloat(DecisionCard.Layout.optionRowPaddingHorizontal) - 6)
                .padding(.trailing, 4)
                .background(DesignTokens.Palette.muted, in: shape)
            } else {
                Button(action: onExpand) {
                    row
                }
                .buttonStyle(.plain)
                .accessibilityLabel(rowText.isEmpty ? placeholder : rowText)
            }
        }
        .overlay {
            shape.strokeBorder(
                expanded && focused ? DesignTokens.Palette.ring : DesignTokens.Palette.input,
                lineWidth: GlassTokens.hairline
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DecisionCard.TestIds.answerField)
    }

    private var rowText: String {
        text.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\n", with: " ")
    }

    private var row: some View {
        HStack(alignment: .center, spacing: 10) {
            AppIcon(AppIcons.uiEdit, size: 14)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
                .frame(width: CGFloat(DecisionCard.Layout.radio), height: CGFloat(DecisionCard.Layout.radio))
            Text(rowText.isEmpty ? placeholder : rowText)
                .font(.expSubheadline)
                .foregroundStyle(rowText.isEmpty ? DesignTokens.Palette.mutedForeground : DesignTokens.Palette.foreground)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, CGFloat(DecisionCard.Layout.optionRowPaddingVertical))
        .padding(.horizontal, CGFloat(DecisionCard.Layout.optionRowPaddingHorizontal))
        .contentShape(Rectangle())
    }
}
