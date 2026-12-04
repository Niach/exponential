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

    /// #EXP-2382: the card yields its height to the answering composer: the
    /// headline's region asks for none (it still takes what is left).
    var squeezable = false

    @State private var titleHeight: CGFloat = 0
    /// #EXP-2379: the headline's floor when squeezed: one line of it.
    @ScaledMetric(relativeTo: .body) private var firstLine: CGFloat = 22

    public init(
        caption: String, headline: DecisionCard.Headline, counter: String?,
        markdown: ((String) -> AnyView)? = nil,
        onOpenFull: (() -> Void)? = nil, onFold: (() -> Void)? = nil,
        squeezable: Bool = false
    ) {
        self.caption = caption
        self.headline = headline
        self.counter = counter
        self.markdown = markdown
        self.onOpenFull = onOpenFull
        self.onFold = onFold
        self.squeezable = squeezable
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.headerGap)) {
            HStack(spacing: CGFloat(DecisionCard.Layout.headerGap)) {
                DecisionStatusDot()
                Text(caption)
                    .font(.expCaption)
                    .foregroundStyle(DesignTokens.Palette.mutedForeground)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                if let counter {
                    Text(counter)
                        .font(.expCaption.monospacedDigit())
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .fixedSize()
                        .accessibilityIdentifier(DecisionCard.TestIds.counter)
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
                    idealHeight: squeezable ? 0 : min(max(titleHeight, 1), CGFloat(maxHeight)),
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

    /// #EXP-2382: answering in the composer: the body asks for at most
    /// `layout.answerMinBody` (`DecisionAnswerSqueeze` swaps to the picked
    /// line below it).
    let squeezable: Bool
    /// false = the body is drawn as is, never scrolled or squeezed (the
    /// answering card's picked line).
    let scrolls: Bool

    @State private var contentHeight: CGFloat = 0
    /// #EXP-2324: files hover the card: THE composer card's drop state.
    @Environment(\.composerDropTargeted) private var dropTargeted

    public init(
        header: DecisionCardHeader,
        maxBodyHeight: CGFloat,
        stepKey: Int,
        squeezable: Bool = false,
        scrolls: Bool = true,
        onSwipe: @escaping (Int) -> Void,
        @ViewBuilder content: () -> Content,
        @ViewBuilder footer: () -> Footer
    ) {
        self.header = header
        self.maxBodyHeight = maxBodyHeight
        self.stepKey = stepKey
        self.squeezable = squeezable
        self.scrolls = scrolls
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
            if scrolls {
                scrollingBody
            } else {
                content
            }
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
        ScrollView {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(DecisionCard.TestIds.step)
        }
        .id(stepKey)
        .scrollBounceBehavior(.basedOnSize)
        .scrollIndicators(.hidden)
        // #EXP-2379: the body takes what the band leaves it (up to its
        // content, capped), never a fixed height: the composer and the
        // card's header and footer get theirs first; the rest scrolls.
        .frame(
            minHeight: 0,
            idealHeight: bodyIdeal,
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

    private var bodyIdeal: CGFloat {
        let full = min(max(contentHeight, 1), maxBodyHeight)
        return squeezable ? min(full, CGFloat(DecisionCard.Layout.answerMinBody)) : full
    }
}

/// #EXP-2382 (decision-card.json ANSWER MODE): the card while THE composer
/// answers one of its fields: the whole card while its body keeps
/// `layout.answerMinBody`, else its header + the picked line only (`compact`).
/// The full card must be built `squeezable`.
public struct DecisionAnswerSqueeze<Full: View, Compact: View>: View {
    let full: Full
    let compact: Compact

    public init(@ViewBuilder full: () -> Full, @ViewBuilder compact: () -> Compact) {
        self.full = full()
        self.compact = compact()
    }

    public var body: some View {
        ViewThatFits(in: .vertical) {
            full
            compact
        }
    }
}

/// #EXP-2382: an answer text field in the card: ONE tap row (the option
/// row's look: the `ui-edit` glyph, the typed text on one truncated line or
/// the placeholder muted); a tap puts THE composer in answer mode for it.
public struct DecisionAnswerRow: View {
    let text: String
    let placeholder: String
    /// The composer is answering this field right now.
    let answering: Bool
    let onTap: () -> Void

    public init(text: String, placeholder: String, answering: Bool = false, onTap: @escaping () -> Void) {
        self.text = text
        self.placeholder = placeholder
        self.answering = answering
        self.onTap = onTap
    }

    public var body: some View {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        Button(action: onTap) {
            HStack(alignment: .center, spacing: 10) {
                AppIcon(AppIcons.uiEdit, size: 14)
                    .foregroundStyle(DesignTokens.Palette.mutedForeground)
                    .frame(width: CGFloat(DecisionCard.Layout.radio), height: CGFloat(DecisionCard.Layout.radio))
                Text(typed.isEmpty ? placeholder : typed.replacingOccurrences(of: "\n", with: " "))
                    .font(.expSubheadline)
                    .foregroundStyle(typed.isEmpty ? DesignTokens.Palette.mutedForeground : DesignTokens.Palette.foreground)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, CGFloat(DecisionCard.Layout.optionRowPaddingVertical))
            .padding(.horizontal, CGFloat(DecisionCard.Layout.optionRowPaddingHorizontal))
            .background(
                answering ? DesignTokens.Palette.muted : Color.clear,
                in: RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.optionRowRadius))
            )
            .overlay {
                RoundedRectangle(cornerRadius: CGFloat(DecisionCard.Layout.optionRowRadius))
                    .strokeBorder(answering ? DesignTokens.Palette.ring : DesignTokens.Palette.input, lineWidth: GlassTokens.hairline)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(answering ? [.isSelected] : [])
        .accessibilityLabel(typed.isEmpty ? placeholder : typed)
        .accessibilityIdentifier(DecisionCard.TestIds.answerField)
    }
}

/// #EXP-2382: the squeezed card's body: the picked options' line
/// (`copy.picked` / `copy.notAnswered`), muted, one line; a tap leaves
/// answer mode.
public struct DecisionPickedLine: View {
    let text: String
    let onTap: () -> Void

    public init(_ text: String, onTap: @escaping () -> Void) {
        self.text = text
        self.onTap = onTap
    }

    public var body: some View {
        Button(action: onTap) {
            Text(text)
                .font(.expCaption)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// #EXP-2382: THE answering chip above the composer's field
/// (`copy.answering`): the `ui-edit` glyph, `Answering: {label}`
/// on one truncated line, the ghost X (`copy.leaveAnswer`) leaving.
public struct DecisionAnsweringChip: View {
    let label: String
    let onLeave: () -> Void

    public init(label: String, onLeave: @escaping () -> Void) {
        self.label = label
        self.onLeave = onLeave
    }

    public var body: some View {
        HStack(spacing: 6) {
            AppIcon(AppIcons.uiEdit, size: 12)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
            Text(DecisionCard.Copy.answering.replacingOccurrences(of: "{label}", with: label.replacingOccurrences(of: "\n", with: " ")))
                .font(.expCaption)
                .foregroundStyle(DesignTokens.Palette.mutedForeground)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            GhostIconButton(
                AppIcons.uiClose, accessibilityLabel: DecisionCard.Copy.leaveAnswer,
                size: 24, glyphSize: 12, tint: DesignTokens.Palette.mutedForeground, action: onLeave
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DecisionCard.TestIds.answering)
    }
}
