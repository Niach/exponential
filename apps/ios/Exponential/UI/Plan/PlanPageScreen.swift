import ExpCore
import ExpUI
import SwiftUI

/// #EXP-1493 → #EXP-2293 THE PLAN PAGE's body, phone form (fixtures/plan-page.json
/// + decision-card.json; web packages/ui plan-page.tsx, Android
/// ui/plan/PlanPage.kt): PAGED, the decision card's steps at full size. The
/// header = the plan's title over the muted counts line (the status dot and
/// `Needs you` leading it while it waits); THE Stepper collapsed (`Step n of
/// m · label`); the step (a page: its title, markdown, question; Review: the
/// answers, the notes); the decision card's footer pinned at the foot (Back ·
/// dots · Next / Request changes · Approve); swipe between steps. The step
/// and the answers in progress are the card's draft (`DecisionDrafts`),
/// shared with the band's card. A decided or superseded plan: every step
/// readable, the options inert, Review shows the decision, no decision buttons.
struct PlanPageBody: View {
    let card: ChatPlanRow
    /// The card's `pictures` (kept for the call sites).
    var pictureSizes: [ExpCore.PlanCardPicture] = []
    /// A member of the team decides; anyone else reads.
    var canAnswer = true
    /// The answer in flight (its controls wait).
    var busy = false
    let onSubmit: (ChatCardAnswer) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.motion) private var motion

    @State private var lightbox: PictureViewerSet?
    /// The pane's height (the footer's question takes at most a share of it).
    @State private var paneHeight: CGFloat = 0
    @State private var questionHeight: CGFloat = 0

    private var drafts: DecisionDrafts { .shared }

    var body: some View {
        if let model = DecisionModel(.plan(card)) {
            content(model)
        }
    }

    @ViewBuilder
    private func content(_ model: DecisionModel) -> some View {
        let count = model.steps.count
        let step = drafts.step(card.id, steps: count)
        let draft = drafts.draft(card.id)
        let decided = card.decision != nil
        let attachments = drafts.attachments(card.id, sessionId: card.sessionId)
        let answering = canAnswer && !decided
        let padding = CGFloat(PlanPage.Layout.columnPaddingPhone)
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: CGFloat(PlanPage.Layout.blockGap)) {
                        header(model, waiting: !decided)
                        stepperLine(model, step: step)
                        if model.steps.indices.contains(step) {
                            DecisionStepBody(
                                model: model, step: model.steps[step], draft: draft,
                                editable: canAnswer && !decided && !busy, markdownContext: markdownContext,
                                large: true, closedAnswers: decided ? (card.answers ?? [:]) : nil,
                                part: .content,
                                onJump: { go($0, count: count) }
                            )
                            // A picture opens THE plan lightbox.
                            .environment(\.markdownImageTapHandler) { src in openLightbox(src: src) }
                        }
                    }
                    .frame(maxWidth: CGFloat(PlanPage.Layout.columnMaxWidth), alignment: .leading)
                    .frame(maxWidth: .infinity)
                    .padding(padding)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(PlanPage.TestIds.document)
                }
                // #EXP-2550: the page types in place (never back to the chat); a
                // focused answer field scrolls into view over the keyboard.
                .environment(\.decisionRevealField, DecisionRevealField { id in
                    proxy.scrollTo(id, anchor: .bottom)
                })
            }
            .id(step)
            .scrollIndicators(.hidden)
            .simultaneousGesture(
                DragGesture(minimumDistance: 24).onEnded { drag in
                    let dx = drag.translation.width
                    guard abs(dx) > 56, abs(dx) > abs(drag.translation.height) * 1.5 else { return }
                    go(step + (dx < 0 ? 1 : -1), count: count)
                }
            )
            // #EXP-2667: THE pinned footer = the page column's width, centred
            // (never under the FAB): the step's question (at most
            // `panel.maxHeightFraction` of the pane tall, scrolling inside),
            // then #EXP-2324's strip, then Back · dots · Next / Approve. The
            // hairline spans the pane.
            VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.gap)) {
                if model.steps.indices.contains(step), model.steps[step].kind == .page,
                   model.pages[model.steps[step].index].question != nil {
                    footerQuestion(model, step: step, draft: draft, decided: decided, count: count)
                        .id(step)
                }
                if answering {
                    DecisionAttachmentStrip(attachments: attachments)
                }
                DecisionFooterControls(
                    model: model, step: step, draft: draft, interactive: answering, busy: busy,
                    onStep: { go($0, count: count) }, onSubmit: onSubmit
                )
            }
            .frame(maxWidth: CGFloat(PlanPage.Layout.columnMaxWidth))
            .padding(.horizontal, padding)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity)
            .overlay(alignment: .top) { GlassSheetDivider() }
        }
        .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { paneHeight = $0 }
        .pictureViewer($lightbox)
        .modifier(PlanPageDropState())
        .decisionFileDrop(attachments, field: model.fieldKey(step), enabled: answering && !busy)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(PlanPage.TestIds.page)
    }

    /// #EXP-2667: the page's question in the pinned footer: its own height
    /// up to `panel.maxHeightFraction` of the pane, then it scrolls inside.
    private func footerQuestion(_ model: DecisionModel, step: Int, draft: PlanCardDraft, decided: Bool, count: Int) -> some View {
        let cap = paneHeight * CGFloat(PlanPage.Panel.maxHeightFraction)
        return ScrollViewReader { proxy in
            ScrollView {
                DecisionStepBody(
                    model: model, step: model.steps[step], draft: draft,
                    editable: canAnswer && !decided && !busy, markdownContext: markdownContext,
                    large: true, closedAnswers: decided ? (card.answers ?? [:]) : nil,
                    part: .question,
                    onJump: { go($0, count: count) }
                )
                .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { questionHeight = $0 }
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: paneHeight > 0 ? min(questionHeight, cap) : questionHeight)
            .environment(\.decisionRevealField, DecisionRevealField { id in
                proxy.scrollTo(id, anchor: .bottom)
            })
        }
        .accessibilityIdentifier("plan-footer-question")
    }

    /// The plan's title over the muted counts line (`Needs you` + the dot
    /// leading it while it waits).
    private func header(_ model: DecisionModel, waiting: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(model.title)
                .font(.exp(size: CGFloat(PlanPage.Layout.titleSize), weight: .semibold))
                .foregroundStyle(DesignTokens.Palette.foreground)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("plan-title")
            let counts = model.countsLine
            let parts = (waiting ? [PlanPage.Copy.needsYou] : []) + (counts.isEmpty ? [] : [counts])
            if !parts.isEmpty {
                HStack(spacing: 6) {
                    if waiting { DecisionStatusDot() }
                    Text(parts.joined(separator: DecisionCard.Copy.separator))
                        .font(.expCaption)
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                        .lineLimit(1)
                }
            }
        }
    }

    /// THE Stepper collapsed (genUI `collapse: auto` on a phone).
    private func stepperLine(_ model: DecisionModel, step: Int) -> some View {
        let label = model.steps.indices.contains(step) ? model.steps[step].label : ""
        return Text("Step \(step + 1) of \(model.steps.count) · \(label)")
            .font(.expCaption)
            .foregroundStyle(DesignTokens.Palette.mutedForeground)
            .lineLimit(1)
            .truncationMode(.tail)
            .accessibilityIdentifier(DecisionCard.TestIds.step)
    }

    private func go(_ next: Int, count: Int) {
        withAnimation(motion.standard) {
            drafts.steps[card.id] = DecisionCard.clamp(next, steps: count)
        }
    }

    // MARK: - THE lightbox

    private static func attachmentId(_ src: String) -> String {
        String(src.split(separator: "?").first?.split(separator: "/").last ?? "")
    }

    private func openLightbox(src: String) {
        // Every page's pictures (an unshown one included: #EXP-2296 pages only).
        let pages = DecisionCard.pages(card).compactMap(\.text)
        let all = PlanPage.pictures(pages.joined(separator: "\n\n"))
        let items = all.map { entry in
            let id = Self.attachmentId(entry.src)
            return PictureViewerItem(id: id.isEmpty ? entry.src : id, src: entry.src, label: entry.alt)
        }
        guard !items.isEmpty else { return }
        let id = Self.attachmentId(src)
        let start = all.firstIndex { $0.src == src } ?? all.firstIndex { Self.attachmentId($0.src) == id } ?? 0
        lightbox = PictureViewerSet(items: items, start: start)
    }

    // MARK: - Data

    private var markdownContext: AgentMarkdownContext {
        AgentMarkdownContext(
            baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
            accountId: accountId,
            httpClient: deps.httpClient
        )
    }
}

/// #EXP-2324: files hover the plan page: THE composer card's drop state
/// (the hairline in `ring` over the `accent` fill) around the page.
private struct PlanPageDropState: ViewModifier {
    @Environment(\.composerDropTargeted) private var dropTargeted

    func body(content: Content) -> some View {
        content
            .background { if dropTargeted { DesignTokens.Palette.accent } }
            .overlay {
                if dropTargeted {
                    Rectangle().strokeBorder(DesignTokens.Palette.ring, lineWidth: GlassTokens.hairline)
                }
            }
    }
}

/// One plan picture fitted (contain) on black through the attachment loader.
/// #EXP-2322 + #EXP-2374 (plan-page.json `copy`): a picture whose upload never
/// landed (`upload:<label>`) or whose load FAILED = THE placeholder tile (the
/// `editor-image` glyph over `copy.picturePending: <label>` /
/// `copy.pictureFailed: <alt>`), never an empty frame.
struct PlanPictureImage: View {
    let src: String
    /// The picture's alt (its label), named by the failed tile.
    var alt = ""
    /// A tap opens THE plan lightbox.
    let onOpen: () -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var image: UIImage?
    @State private var failed: String?

    private static let pending = PlanCard.uploadScheme

    private var loader: AttachmentImageLoader {
        AttachmentImageLoader(
            baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
            accountId: accountId,
            httpClient: deps.httpClient,
            pendingImages: [:]
        )
    }

    var body: some View {
        ZStack {
            Color.black
            if let image {
                Image(uiImage: image).resizable().scaledToFit()
            } else if src.hasPrefix(Self.pending) {
                tile("\(PlanPage.Copy.picturePending): \(src.dropFirst(Self.pending.count))")
            } else if failed == src {
                tile("\(PlanPage.Copy.pictureFailed): \(alt.isEmpty ? "unnamed" : alt)")
            } else {
                // The muted fill while it loads (and on the specimen).
                DesignTokens.Palette.muted
            }
        }
        // #EXP-1949: THE image menu once the picture rendered; the tap opens.
        .imageActionsMenu(enabled: image != nil, onTap: onOpen) {
            if let tile = SpecimenPicture.image(src), let png = tile.pngData() { return png }
            return try await loader.data(ImageActions.originalSrc(src))
        }
        .task(id: src) {
            image = nil
            if src.hasPrefix(Self.pending) { return }
            if let tile = SpecimenPicture.image(src) {
                image = tile
                return
            }
            image = try? await loader.load(src)
            if image == nil, !Task.isCancelled { failed = src }
        }
    }

    /// THE placeholder tile: the muted fill, the glyph, the line.
    private func tile(_ line: String) -> some View {
        ZStack {
            DesignTokens.Palette.muted
            VStack(spacing: 8) {
                AppIcon(AppIcons.editorImage, size: 20)
                    .opacity(0.6)
                Text(line)
                    .font(.expCaption)
                    .multilineTextAlignment(.center)
            }
            .foregroundStyle(DesignTokens.Palette.mutedForeground)
            .padding(.horizontal, 12)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Styleguide captures only: an attachment id `specimen-<n>` paints a
/// generated tile, one in `samples.json` its bundled sample
/// (`SpecimenSamples`, EXP-1654); the captures run without a server.
enum SpecimenPicture {
    private static let hues: [Double] = [0.62, 0.38, 0.08, 0.55, 0.75, 0.3]

    static func image(_ src: String) -> UIImage? {
        if let sample = SpecimenSamples.image(src) { return sample }
        guard let range = src.range(of: "specimen-") else { return nil }
        let n = Int(src[range.upperBound...].prefix { $0.isNumber }) ?? 0
        let size = CGSize(width: 480, height: 300)
        let hue = hues[n % hues.count]
        return UIGraphicsImageRenderer(size: size).image { context in
            let colors = [
                UIColor(hue: hue, saturation: 0.35, brightness: 0.32, alpha: 1).cgColor,
                UIColor(hue: hue, saturation: 0.25, brightness: 0.16, alpha: 1).cgColor,
            ] as CFArray
            let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0, 1])!
            context.cgContext.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: size.width, y: size.height), options: [])
            let inner = CGRect(x: 60, y: 45, width: 360, height: 210)
            UIColor.white.withAlphaComponent(0.06).setFill()
            UIBezierPath(roundedRect: inner, cornerRadius: 12).fill()
            UIColor.white.withAlphaComponent(0.14).setStroke()
            UIBezierPath(roundedRect: inner, cornerRadius: 12).stroke()
        }
    }
}
