import ExpCore
import SwiftUI

// N-12: THE Dock ×iOS (fixtures/dock.json ×4: web `@exp/ui` dock.tsx, desktop
// `dock.rs`, Android `Dock.kt`): the band UNDER the transcript's bottom
// edge: the DockCards (a waiting plan or question, THE Queue, the
// queued messages, what the session waits on, the suggested tasks, a status banner) piled like the toasts (`Dock.layout`,
// anchored at the bottom: the front card last, the older ones peeking out
// above it, `visible` at most; a tap fans them `gap` apart, the next tap on a
// card opens it), then THE composer, which never leaves. An opened card is
// THE bottom sheet (`DockSheetChrome` inside `GlassSheetChrome`: a pinned
// header, ONE scrolling body, a pinned footer, fitted up to
// `sheetMaxHeightFraction`). #EXP-1782: the host stacks the band UNDER its
// scroller (never a `safeAreaInset`): the transcript's scroll area ends at
// the band's top edge and clips there, nothing renders behind the band, no
// edge fade, no shadow; the band's height re-pins a pinned transcript and
// places the jump button 12pt above it.

extension Dock.Tint {
    /// Web `TINT_CLASS`: plan = primary, question = yellow, muted, warning.
    public var color: Color {
        switch self {
        case .plan: DesignTokens.Palette.primary
        case .question: DesignTokens.Semantic.yellow
        case .muted: .white.opacity(TextOpacity.secondary)
        case .warning: DockMetrics.warning
        }
    }
}

public enum DockMetrics {
    /// The cards' and the composer's gap in the band (web `gap-1.5`).
    public static let bandGap: CGFloat = 6
    /// A warning banner's tint: `semantic.yellow` (#EXP-1695).
    public static let warning = DesignTokens.Semantic.yellow
    /// The band's side gutter (the transcript's).
    public static let gutter: CGFloat = 16
    /// A card's padding (web `p-3`).
    public static let cardPadding: CGFloat = 12

    /// A row's concept icon as its registry glyph.
    public static func glyph(_ concept: String) -> String {
        switch concept {
        case Dock.Icons.plan: AppIcons.codingPlan
        case Dock.Icons.question: AppIcons.uiHelp
        case Dock.Icons.tasks: AppIcons.traceTodo
        case Dock.Icons.queued: AppIcons.uiQueued
        case Dock.Icons.suggestions: AppIcons.uiChecklist
        case "ui-usage": AppIcons.uiUsage
        case "coding-compact": AppIcons.codingCompact
        case "ui-device-offline": AppIcons.uiDeviceOffline
        case "ui-refresh": AppIcons.uiRefresh
        case "ui-loading": AppIcons.uiLoading
        // EXP-1374: the session banner (session-card.json `icons`).
        case "run-pause": AppIcons.runPause
        case "trace-background": AppIcons.traceBackground
        // #EXP-1405: a queued session waiting for its device; #NEW-49: the
        // watches card (`Dock.Icons.watches`).
        case "ui-clock": AppIcons.uiClock
        // #FEED-354: a watchdog flag (unclaimed, stuck, start_failed).
        case "ui-warning": AppIcons.uiWarning
        default: concept
        }
    }
}

/// THE band: the pile (when any card waits), then THE composer. `rows` =
/// `Dock.rows(sources)`, top to bottom. `renderSheet` = an expandable card's
/// sheet content (a `DockSheetChrome`), `renderAction` = a banner's button.
/// #EXP-2293 (decision-card.json): `renderDecision` draws THE decision card
/// of a waiting plan or question row; the band's FRONT ask (the last ask, or
/// the one pressed / `focus`ed) is drawn OPEN directly above the composer,
/// the other cards pile above it; its fold glyph folds it back into the pile
/// (THE folded DockCard), pressing a folded ask unfolds it as the front.
/// Fold state is view state per card id; a newly arriving ask arrives open.
/// #EXP-2974 (ARRIVALS WHILE READING): while the feed is off its tail
/// (`following` false) an arriving ask joins THE collected row instead
/// (`collectedRow` draws it, the pile's front card); Review opens the newest.
public struct DockView<Composer: View>: View {
    let rows: [Dock.Row]
    @Binding var openId: String?
    let renderSheet: (Dock.Row, @escaping () -> Void) -> AnyView?
    let renderAction: (Dock.Row) -> AnyView?
    let renderDecision: ((Dock.Row, @escaping () -> Void) -> AnyView?)?
    let focus: WaitingFocusRequest?
    let following: Bool
    let askTimes: [String: Double]
    let isEditing: (String) -> Bool
    let collectedRow: ([String]) -> Dock.Row?
    let composer: Composer

    @State private var expanded: Bool
    @State private var folded: Set<String> = []
    @State private var band = Band()
    @State private var openedAt = Date().timeIntervalSince1970 * 1000
    @Environment(\.motion) private var motion

    public init(
        rows: [Dock.Row],
        openId: Binding<String?>,
        initialExpanded: Bool = false,
        renderSheet: @escaping (Dock.Row, @escaping () -> Void) -> AnyView?,
        renderAction: @escaping (Dock.Row) -> AnyView? = { _ in nil },
        renderDecision: ((Dock.Row, @escaping () -> Void) -> AnyView?)? = nil,
        focus: WaitingFocusRequest? = nil,
        following: Bool = true,
        askTimes: [String: Double] = [:],
        isEditing: @escaping (String) -> Bool = { _ in false },
        collectedRow: @escaping ([String]) -> Dock.Row? = { _ in nil },
        @ViewBuilder composer: () -> Composer
    ) {
        self.rows = rows
        _openId = openId
        _expanded = State(initialValue: initialExpanded)
        self.renderSheet = renderSheet
        self.renderAction = renderAction
        self.renderDecision = renderDecision
        self.focus = focus
        self.following = following
        self.askTimes = askTimes
        self.isEditing = isEditing
        self.collectedRow = collectedRow
        self.composer = composer()
    }

    /// #EXP-2974: what the last pass over the asks settled on
    /// (`DecisionCard.arrivals`), and the pick that waits for its card.
    private struct Band: Equatable {
        var arrivals = DecisionCard.Arrivals()
        var previous: [String] = []
        var request: WaitingFocusRequest?
        /// `request` brought its card to the front.
        var taken = false

        /// This pass brought its pick's card to the front.
        func took(after last: Band) -> Bool { taken && (!last.taken || last.request != request) }
    }

    private static func isAsk(_ row: Dock.Row) -> Bool { row.kind == .plan || row.kind == .question }

    /// The band as these inputs leave it: pure, so an ask arriving while the
    /// reader is off the tail is collected before it ever paints open.
    /// `band` keeps the result (`onChange`).
    private func settled(open pressed: String? = nil, review: Bool = false) -> Band {
        let ids = rows.filter(Self.isAsk).map(\.id)
        var next = band
        if let focus, focus != band.request {
            next.request = focus
            next.taken = false
        }
        // waiting-cards.json: a pick naming a waiting card (Needs you, a
        // push, the inbox) waits until that card is here.
        let wanted = next.taken ? nil : next.request.flatMap { ids.contains($0.id) ? $0.id : nil }
        if wanted != nil { next.taken = true }
        let collected = band.arrivals.collected
        let shown = band.arrivals.front ?? ids.last { !collected.contains($0) }
        next.arrivals = DecisionCard.arrivals(
            asks: ids.map { .init(id: $0, createdAt: askTimes[$0] ?? openedAt) },
            openedAt: openedAt,
            previous: band.previous,
            current: band.arrivals,
            following: following,
            editing: following && !collected.isEmpty && shown.map(isEditing) == true,
            open: pressed ?? wanted,
            review: review
        )
        next.previous = ids
        return next
    }

    /// The rows outside the collected row, the front ask last.
    private func ordered(_ arrivals: DecisionCard.Arrivals) -> [Dock.Row] {
        var out = rows.filter { !arrivals.collected.contains($0.id) }
        if let front = arrivals.front, let index = out.firstIndex(where: { $0.id == front }) {
            out.append(out.remove(at: index))
        }
        return out
    }

    private func fold(_ id: String) {
        withAnimation(motion.slow) { _ = folded.insert(id) }
    }

    private func unfold(_ id: String) {
        withAnimation(motion.slow) {
            folded.remove(id)
            band = settled(open: id)
            expanded = false
        }
    }

    private func review() {
        withAnimation(motion.slow) {
            band = settled(review: true)
            expanded = false
        }
    }

    public var body: some View {
        let settled = settled()
        // A pick just taken unfolds its card.
        let picked = settled.took(after: band) ? settled.arrivals.front : nil
        let ordered = ordered(settled.arrivals)
        let front = ordered.last
        let decision: AnyView? = front.flatMap { row in
            guard Self.isAsk(row), !folded.contains(row.id) || row.id == picked, let renderDecision else { return nil }
            return renderDecision(row, { fold(row.id) })
        }
        let collected = collectedRow(settled.arrivals.collected)
        let pileRows = (decision != nil ? Array(ordered.dropLast()) : ordered) + [collected].compactMap { $0 }
        let view = Dock.view(rows: pileRows, expanded: expanded, openId: openId)
        VStack(spacing: DockMetrics.bandGap) {
            if view.mode != .none {
                DockPile(
                    rows: view.rows,
                    expanded: Binding(get: { view.mode == .fanned }, set: { next in
                        withAnimation(motion.slow) { expanded = next }
                    }),
                    single: view.mode == .single,
                    // #EXP-2974: the collected row is one press anywhere.
                    onPress: { row in
                        guard row.id == DecisionCard.collectedRowId else { return false }
                        review()
                        return true
                    },
                    onOpen: { row in
                        // A folded ask unfolds as the front card; a card
                        // opens its sheet; a banner re-piles the fan.
                        if Self.isAsk(row), renderDecision != nil {
                            unfold(row.id)
                            return
                        }
                        if row.expandable { openId = row.id }
                        withAnimation(motion.slow) { expanded = false }
                    },
                    renderAction: { row in
                        row.id == DecisionCard.collectedRowId ? AnyView(CollectedReviewButton(onReview: review)) : renderAction(row)
                    }
                )
                // The composer column: the transcript's gutter and cap.
                .padding(.horizontal, DockMetrics.gutter)
                .frame(maxWidth: DesignTokens.Transcript.maxWidth)
                .frame(maxWidth: .infinity)
                .transition(.opacity)
            }
            if let decision, let front {
                decision
                    .id(front.id)
                    .padding(.horizontal, DockMetrics.gutter)
                    .frame(maxWidth: DesignTokens.Transcript.maxWidth)
                    .frame(maxWidth: .infinity)
                    .transition(.opacity)
                    // #EXP-2379: the open card takes what is left after
                    // the composer and the pile (its body scrolls).
                    .layoutPriority(-1)
            }
            // #EXP-2379: the composer gets its height first.
            composer
                .layoutPriority(1)
        }
        .animation(motion.standard, value: rows.map(\.id) + settled.arrivals.collected)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Dock.TestIds.dock)
        .onChange(of: settled, initial: true) { _, next in
            guard next != band else { return }
            if next.took(after: band), let id = next.request?.id {
                folded.remove(id)
                expanded = false
            }
            band = next
            folded = folded.intersection(next.previous)
        }
        // Release train 2026-10-23 (N-12 F2): the open card vanished (the
        // run ended, the ask was answered): forget its id, or a later row
        // with the same fixed id (`tasks`, `queued`, `banner:*`) reopens the
        // sheet unasked.
        .onChange(of: view.openId) { _, id in
            if id == nil, openId != nil { openId = nil }
        }
        .sheet(isPresented: Binding(
            get: { view.openId != nil },
            set: { if !$0 { openId = nil } }
        )) {
            if let id = view.openId, let row = rows.first(where: { $0.id == id }),
               let sheet = renderSheet(row, { openId = nil }) {
                sheet
            }
        }
    }
}

/// #EXP-2974: the collected row's action.
public struct CollectedReviewButton: View {
    let onReview: () -> Void

    public init(onReview: @escaping () -> Void) { self.onReview = onReview }

    public var body: some View {
        GlassPill(DecisionCard.Copy.review, mode: .action(onReview))
            .accessibilityIdentifier(DecisionCard.TestIds.collected)
    }
}

/// #EXP-2293: a request to bring a waiting card to the band's front (its id
/// + when it was asked, so the same card asked twice still lands).
public struct WaitingFocusRequest: Equatable, Sendable {
    public let id: String
    public let at: Date

    public init(id: String, at: Date) {
        self.id = id
        self.at = at
    }
}

/// The pile: every card placed by `Dock.layout` (measured heights), the
/// front one last; collapsed = the older cards peek out above it, their
/// words hidden; a tap on a collapsed pile fans it, a tap on a fanned card
/// (or the single one) opens it.
public struct DockPile: View {
    let rows: [Dock.Row]
    @Binding var expanded: Bool
    var single = false
    /// A press the host takes itself (true), the front card's only.
    let onPress: (Dock.Row) -> Bool
    let onOpen: (Dock.Row) -> Void
    var renderAction: (Dock.Row) -> AnyView? = { _ in nil }

    @State private var heights: [String: CGFloat] = [:]
    /// #EXP-1538: the cards that ran their `motion.enter`.
    @State private var entered: Set<String> = []
    @Environment(\.motion) private var motion

    public init(
        rows: [Dock.Row],
        expanded: Binding<Bool>,
        single: Bool = false,
        onPress: @escaping (Dock.Row) -> Bool = { _ in false },
        onOpen: @escaping (Dock.Row) -> Void,
        renderAction: @escaping (Dock.Row) -> AnyView? = { _ in nil }
    ) {
        self.rows = rows
        _expanded = expanded
        self.single = single
        self.onPress = onPress
        self.onOpen = onOpen
        self.renderAction = renderAction
    }

    public var body: some View {
        let fanned = expanded || single
        let layout = Dock.layout(heights: rows.map { Double(heights[$0.id] ?? 0) }, expanded: fanned)
        let frontId = rows.last?.id
        ZStack(alignment: .top) {
            ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                let item = layout.items[index]
                let front = row.id == frontId
                DockCard(
                    row: row,
                    hidden: !fanned && !front,
                    action: renderAction(row),
                    onOpen: {
                        if front || fanned, onPress(row) { return }
                        // A touch fans the pile first; the next touch opens.
                        if !fanned {
                            expanded = true
                            return
                        }
                        onOpen(row)
                    }
                )
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                    // #EXP-1538 (dock.json `motion`): a card's FIRST height
                    // is its entry (`enter`, a card present when the view
                    // opens included); a later change re-piles (`pile`).
                    let entering = heights[row.id] == nil
                    withAnimation(entering ? motion.standard : motion.slow) {
                        heights[row.id] = height
                    }
                }
                .scaleEffect(x: item.scale, y: 1, anchor: .top)
                .offset(y: CGFloat(item.offset))
                .opacity(item.visible ? 1 : 0)
                // #EXP-1538 (dock.json `motion.enter`): every card, the ones
                // there when the view opens included, fades in rising
                // `stack.gap` into its place, decelerating; reduce motion =
                // the fade only.
                .opacity(entered.contains(row.id) ? 1 : 0)
                .offset(y: entered.contains(row.id) || motion.reduceMotion ? 0 : CGFloat(Dock.stack.gap))
                .onAppear {
                    withAnimation(DesignTokens.Motion.Ease.decelerate.animation(duration: DesignTokens.Motion.Duration.standard)) {
                        _ = entered.insert(row.id)
                    }
                }
                .allowsHitTesting(item.visible)
                .zIndex(Double(index))
                .transition(.opacity)
            }
        }
        .frame(height: CGFloat(layout.height), alignment: .top)
        .frame(maxWidth: .infinity)
        .animation(motion.slow, value: fanned)
        .onChange(of: rows.map(\.id)) { _, ids in
            let live = Set(ids)
            heights = heights.filter { live.contains($0.key) }
            entered = entered.intersection(live)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Dock.TestIds.pile)
    }
}

/// A DockCard collapsed: the AskCard chrome (the kind icon, the tinted
/// label, the muted caption, the trailing meta) over the one title line and
/// the open chevron (an expandable card) or the banner's action. `hidden` =
/// a card behind the front one while piled (its chrome peeks, its words do
/// not).
public struct DockCard: View {
    let row: Dock.Row
    var hidden = false
    var action: AnyView?
    var onOpen: (() -> Void)?

    public init(row: Dock.Row, hidden: Bool = false, action: AnyView? = nil, onOpen: (() -> Void)? = nil) {
        self.row = row
        self.hidden = hidden
        self.action = action
        self.onOpen = onOpen
    }

    public var body: some View {
        // #EXP-2293 (decision-card.json FOLD): a waiting plan or question
        // is THE folded decision card: the muted icon, the status dot, the
        // muted `Needs you · Plan` caption; no tint anywhere.
        let decision = row.kind == .plan || row.kind == .question
        let content = HStack(alignment: .top, spacing: 8) {
            AppIcon(DockMetrics.glyph(row.icon), size: 14)
                .foregroundStyle(decision ? DesignTokens.Palette.mutedForeground : row.tint.color)
                .padding(.top, 1)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if decision {
                        DecisionStatusDot()
                            .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 0.5 }
                    }
                    Text(row.label)
                        .font(decision ? .expCaption : .expCaption.weight(.medium))
                        .foregroundStyle(decision ? DesignTokens.Palette.mutedForeground : row.tint.color)
                        .lineLimit(1)
                        .layoutPriority(1)
                    if let caption = row.caption, !caption.isEmpty {
                        Text(caption)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    if let meta = row.meta, !meta.isEmpty {
                        Spacer(minLength: 0)
                        Text(meta)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                            .fixedSize()
                    }
                }
                HStack(spacing: 8) {
                    Text(row.title)
                        .font(.expSubheadline)
                        .foregroundStyle(.white.opacity(0.9))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if row.expandable {
                        AppIcon(AppIcons.uiChevronRight, size: 14)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    } else if let action {
                        action
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .opacity(hidden ? 0 : 1)
        .padding(DockMetrics.cardPadding)
        // ONE gray ×4: THE card fill under the card hairline.
        .glassCard()
        .contentShape(Rectangle())

        Group {
            if let onOpen, row.expandable || hidden {
                Button(action: onOpen) { content }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("\(row.label): \(row.title)")
                    .accessibilityAddTraits(.isButton)
            } else if let onOpen {
                // A banner: a tap on it fans a pile; its action is its own.
                content
                    .onTapGesture(perform: onOpen)
                    .accessibilityElement(children: .contain)
            } else {
                content
                    .accessibilityElement(children: .contain)
            }
        }
        .accessibilityHidden(hidden)
        .accessibilityIdentifier(Dock.TestIds.card)
    }
}

/// The sheet's face: the pinned header (the card's icon, label, caption, the
/// content's `meta`, the close glyph) over ONE scrolling body and an
/// optional pinned footer, inside THE sheet shell (`GlassSheetChrome`: the
/// grabber, drag to dismiss, fitted up to 85 % of the screen).
public struct DockSheetChrome<Body: View, Footer: View>: View {
    let row: Dock.Row
    var meta: String?
    /// #EXP-1493: a plan sheet's header glyph opening THE plan page.
    var onOpenFull: (() -> Void)?
    let onClose: () -> Void
    let sheetBody: Body
    let footer: Footer

    public init(
        row: Dock.Row,
        meta: String? = nil,
        onOpenFull: (() -> Void)? = nil,
        onClose: @escaping () -> Void,
        @ViewBuilder body: () -> Body,
        @ViewBuilder footer: () -> Footer
    ) {
        self.row = row
        self.meta = meta
        self.onOpenFull = onOpenFull
        self.onClose = onClose
        self.sheetBody = body()
        self.footer = footer()
    }

    public var body: some View {
        GlassSheetChrome(
            title: nil,
            height: .fitted,
            headerTrailing: { EmptyView() },
            pinnedHeader: {
                DockSheetHeader(row: row, meta: meta, onOpenFull: onOpenFull, onClose: onClose)
            },
            content: {
                sheetBody
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 12)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(Dock.TestIds.sheetBody)
            },
            primaryAction: {
                footer
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(Dock.TestIds.sheetFooter)
            },
            actionDivider: true,
            // A footer-less sheet (THE Queue, the queued messages, the relay's
            // ask) draws no footer strip and no divider, as on web (the footer
            // is only rendered when it holds something).
            actionVisible: Footer.self != EmptyView.self,
            // ONE gray ×4: the sheet wears the card's fill, not the phone
            // sheet's darker ground.
            background: GlassTokens.opaqueCardFill
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Dock.TestIds.sheet)
    }
}

extension DockSheetChrome where Footer == EmptyView {
    public init(
        row: Dock.Row,
        meta: String? = nil,
        onClose: @escaping () -> Void,
        @ViewBuilder body: () -> Body
    ) {
        self.init(row: row, meta: meta, onClose: onClose, body: body, footer: { EmptyView() })
    }
}

/// The sheet's pinned header row (also the styleguide's static frame).
public struct DockSheetHeader: View {
    let row: Dock.Row
    var meta: String?
    var onOpenFull: (() -> Void)?
    var onClose: (() -> Void)?

    public init(row: Dock.Row, meta: String? = nil, onOpenFull: (() -> Void)? = nil, onClose: (() -> Void)? = nil) {
        self.row = row
        self.meta = meta
        self.onOpenFull = onOpenFull
        self.onClose = onClose
    }

    public var body: some View {
        HStack(spacing: 8) {
            AppIcon(DockMetrics.glyph(row.icon), size: 14)
                .foregroundStyle(row.tint.color)
            Text(row.label)
                .font(.expCaption.weight(.medium))
                .foregroundStyle(row.tint.color)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            if let caption = row.caption, !caption.isEmpty {
                Text(caption)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
            if let meta, !meta.isEmpty {
                Text(meta)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .fixedSize()
                    .accessibilityIdentifier(PlanCard.TestIds.step)
            }
            if let onOpenFull {
                GhostIconButton(
                    AppIcons.uiFullscreen,
                    accessibilityLabel: PlanPage.Copy.openFull,
                    size: 24,
                    glyphSize: 14,
                    action: onOpenFull
                )
                .accessibilityIdentifier(PlanPage.TestIds.openPlan)
            }
            GhostIconButton(
                AppIcons.uiClose,
                accessibilityLabel: Dock.Copy.close,
                size: 24,
                glyphSize: 14,
                action: { onClose?() }
            )
            .accessibilityIdentifier(Dock.TestIds.close)
        }
        .padding(.horizontal, 16)
        .padding(.top, GlassSheetTokens.headerTopPadding)
        .padding(.bottom, 8)
    }
}

/// The styleguide's sheet at rest (no presentation): the same header, body
/// and footer in a box wearing the sheet's face, `height` tall.
public struct DockSheetSpecimenFrame<Body: View, Footer: View>: View {
    let row: Dock.Row
    var meta: String?
    var height: CGFloat
    /// A plan's sheet: the header's `ui-fullscreen` (plan-page.json
    /// `copy.openFull`), as the live sheet draws it.
    var onOpenFull: (() -> Void)?
    let sheetBody: Body
    let footer: Footer

    public init(
        row: Dock.Row,
        meta: String? = nil,
        height: CGFloat = 360,
        onOpenFull: (() -> Void)? = nil,
        @ViewBuilder body: () -> Body,
        @ViewBuilder footer: () -> Footer
    ) {
        self.row = row
        self.meta = meta
        self.height = height
        self.onOpenFull = onOpenFull
        self.sheetBody = body()
        self.footer = footer()
    }

    public var body: some View {
        VStack(spacing: 0) {
            DockSheetHeader(row: row, meta: meta, onOpenFull: onOpenFull)
            ScrollView {
                sheetBody
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 12)
            }
            if Footer.self != EmptyView.self {
                footer
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .padding(.horizontal, GlassSheetTokens.actionHPadding)
                    .padding(.vertical, GlassSheetTokens.actionVPadding)
                    .overlay(alignment: .top) { GlassSheetDivider() }
            }
        }
        .frame(height: height)
        .background(GlassTokens.opaqueCardFill)
        .clipShape(UnevenRoundedRectangle(
            topLeadingRadius: CGFloat(Dock.sheetRadius), topTrailingRadius: CGFloat(Dock.sheetRadius)
        ))
        .overlay(
            UnevenRoundedRectangle(
                topLeadingRadius: CGFloat(Dock.sheetRadius), topTrailingRadius: CGFloat(Dock.sheetRadius)
            )
            .stroke(DesignTokens.Glass.strokeCard, lineWidth: 1)
        )
    }
}

/// AUTO-OPEN (dock.json): the plan or question that just arrived opens its
/// sheet while the view is in front (`enabled` and the app active). Until
/// the host's data has loaded (`ready`: the relay live, the chat's rows
/// in) and for `autoOpenGraceMs` after that, every card shown only seeds
/// the memory, so what already waited never opens itself; every id seen is
/// remembered so a card never re-opens.
public struct DockAutoOpen: ViewModifier {
    let rows: [Dock.Row]
    let enabled: Bool
    let ready: Bool
    let open: (String) -> Void

    /// dock.json `autoOpenGraceMs` (`Dock.autoOpenGraceMs`).
    private static let grace: TimeInterval = TimeInterval(Dock.autoOpenGraceMs) / 1000

    @State private var seen: Set<String> = []
    @State private var readyAt: Date? = nil
    @Environment(\.scenePhase) private var scenePhase

    public func body(content: Content) -> some View {
        content
            .onAppear { check(rows) }
            .onChange(of: rows.map(\.id)) { _, _ in check(rows) }
            .onChange(of: ready) { _, _ in check(rows) }
    }

    private func check(_ rows: [Dock.Row]) {
        let ids = rows.map(\.id)
        guard ready else {
            readyAt = nil
            seen.formUnion(ids)
            return
        }
        let since = readyAt ?? Date()
        if readyAt == nil { readyAt = since }
        guard Date().timeIntervalSince(since) >= Self.grace else {
            seen.formUnion(ids)
            return
        }
        let next = Dock.autoOpen(previous: seen, rows: rows.map { (id: $0.id, kind: $0.kind) })
        seen.formUnion(ids)
        guard let next, enabled, scenePhase == .active else { return }
        open(next)
    }
}

extension View {
    public func dockAutoOpen(_ rows: [Dock.Row], enabled: Bool = true, ready: Bool = true, open: @escaping (String) -> Void) -> some View {
        modifier(DockAutoOpen(rows: rows, enabled: enabled, ready: ready, open: open))
    }
}
