import ExpCore
import ExpUI
import SwiftUI

// #EXP-2293 THE decision card ×iOS (fixtures/decision-card.json): a waiting
// plan or question pinned OPEN in THE Dock band directly above the
// composer, paged (`DecisionCard.steps` over `DecisionCard.pages`): one page
// per step, then (a plan) Review; Back · THE page dots · Next, swipe between
// steps; the decision goes through THE card-answer path (`sessions.answer`).
// THE plan page (`PlanPageBody`) steps through the same parts at full size.

/// The per-card view state of THIS client, never synced: the step and the
/// answers in progress (picks, custom text, notes), shared by the band's
/// card and the plan page.
@MainActor
@Observable
final class DecisionDrafts {
    static let shared = DecisionDrafts()

    var steps: [String: Int] = [:]
    @ObservationIgnored private var drafts: [String: PlanCardDraft] = [:]

    func draft(_ id: String) -> PlanCardDraft {
        if let draft = drafts[id] { return draft }
        let draft = PlanCardDraft()
        drafts[id] = draft
        return draft
    }

    /// #EXP-2974 (`DecisionCard.arrivals` `editing`): the card is being
    /// filled in: its draft holds something, or one of its fields has the focus.
    func isEditing(_ id: String) -> Bool {
        if drafts[id]?.isEmpty == false { return true }
        guard let staged = attachments[id] else { return false }
        return !staged.isEmpty || staged.focused
    }

    func step(_ id: String, steps count: Int) -> Int { DecisionCard.clamp(steps[id] ?? 0, steps: count) }

    /// #EXP-2324: the card's ONE answer strip (and its fields' editors).
    @ObservationIgnored private var attachments: [String: DecisionAttachments] = [:]

    func attachments(_ id: String, sessionId: String?) -> DecisionAttachments {
        let staged = attachments[id] ?? DecisionAttachments()
        attachments[id] = staged
        if let sessionId { staged.sessionId = sessionId }
        return staged
    }

    /// The card's strip when it holds something (the decision uploads it).
    func stagedAttachments(_ id: String) -> DecisionAttachments? {
        attachments[id].flatMap { $0.isEmpty ? nil : $0 }
    }
}

/// A waiting card's model for the decision card: its kind, pages, steps.
struct DecisionModel {
    let id: String
    let kind: DecisionCard.Kind
    let title: String
    let pages: [DecisionCard.Page]
    let steps: [DecisionCard.Step]
    /// The questions the answers belong to (a question card: one, id "").
    let questions: [ChatPlanQuestion]
    let plan: ChatPlanRow?
    let question: ChatQuestionRow?

    init?(_ row: SessionChatRow) {
        switch row {
        case let .plan(card):
            let pages = DecisionCard.pages(card)
            id = card.id
            kind = .plan
            title = DecisionCard.title(card, pages: pages)
            self.pages = pages
            questions = card.questions
            plan = card
            question = nil
        case let .question(card):
            // #EXP-2326: the title IS the whole prompt (the open headline
            // wraps it as markdown); the body holds only the options.
            let prompt = PlanCard.renderableMarkdown(card.question).trimmingCharacters(in: .whitespacesAndNewlines)
            let asked = ChatPlanQuestion(
                id: "", prompt: prompt, multi: card.multi, custom: card.custom, options: card.options
            )
            id = card.id
            kind = .question
            title = prompt.isEmpty ? DecisionCard.Copy.question : prompt
            pages = DecisionCard.questionPage(text: "", question: asked)
            questions = [asked]
            plan = nil
            question = card
        default:
            return nil
        }
        steps = DecisionCard.steps(kind: kind, pages: pages)
    }

    var countsLine: String { DecisionCard.countsLine(pages) }

    var collected: DecisionCard.CollectedAsk { .init(kind: kind, title: title) }

    /// #EXP-2331: the card's pinned design system (its surfaces paint with it).
    var designSystem: CardDesignSystem? { plan?.designSystem ?? question?.designSystem }

    /// #EXP-2969: an answer to a card with encrypted files takes none of its own.
    var takesFiles: Bool { sealedFiles == .none }
    var sealedFiles: SealedCardFiles { plan?.sealedFiles ?? question?.sealedFiles ?? .none }

    /// THE viewer over every picture of the card (its pages in order, a
    /// question's prompt), starting at `src`; #EXP-2740: `annotate` = the
    /// card waits on this viewer, so its pictures take the Annotate target
    /// (the drawing's marker lands in `step`'s field).
    @MainActor
    func pictureSet(src: String, annotate: Bool, step: Int) -> PictureViewerSet {
        func attachmentId(_ src: String) -> String {
            String(src.split(separator: "?").first?.split(separator: "/").last ?? "")
        }
        let texts = pages.compactMap(\.text) + (kind == .question ? [title] : [])
        let all = PlanPage.pictures(texts.joined(separator: "\n\n"))
        var items = all.map { entry in
            let id = attachmentId(entry.src)
            return PictureViewerItem(id: id.isEmpty ? entry.src : id, src: entry.src, label: entry.alt)
        }
        let srcId = attachmentId(src)
        var start = all.firstIndex { $0.src == src } ?? all.firstIndex { attachmentId($0.src) == srcId }
        if start == nil {
            items = [PictureViewerItem(id: srcId.isEmpty ? src : srcId, src: src, label: "")]
            start = 0
        }
        var labels: [String: String] = [:]
        for picture in plan?.pages.flatMap(\.pictures) ?? [] {
            if let attachment = picture.attachmentId { labels[attachment] = picture.label }
        }
        return PictureViewerSet(
            items: items,
            start: start ?? 0,
            annotate: annotate && takesFiles ? PictureAnnotateTarget(cardId: self.id, sessionId: sessionId, field: fieldKey(step), labels: labels) : nil
        )
    }

    var sessionId: String? { plan?.sessionId ?? question?.sessionId }

    /// #EXP-2324: the answer field of a step (a drop's marker lands there):
    /// a page's free-text row, Review's notes; nil = none.
    func fieldKey(_ step: Int) -> String? {
        guard steps.indices.contains(step) else { return nil }
        switch steps[step].kind {
        case .review:
            return DecisionAttachments.notesKey
        case .page:
            guard let question = pages[steps[step].index].question, question.custom else { return nil }
            return DecisionAttachments.customKey(question.id)
        }
    }

    /// A field's draft text (the free-text answer, Review's notes).
    @MainActor
    func fieldText(_ key: String, draft: PlanCardDraft) -> String {
        if key == DecisionAttachments.notesKey { return draft.feedback }
        return questions.first { DecisionAttachments.customKey($0.id) == key }.flatMap { draft.custom[$0.id] } ?? ""
    }

    /// Typing into a field writes the card's draft.
    @MainActor
    func writeField(_ key: String, text: String, draft: PlanCardDraft) {
        if key == DecisionAttachments.notesKey {
            draft.feedback = text
        } else if let question = questions.first(where: { DecisionAttachments.customKey($0.id) == key }) {
            draft.type(question.id, text: text, multi: question.multi)
        }
    }

    /// THE question card's answer (`copy.answer`): picks + typed text, nil
    /// while nothing answers it (the Send answer button).
    @MainActor
    func questionAnswer(_ draft: PlanCardDraft) -> ChatCardAnswer? {
        guard let card = question,
              PlanCard.answerIssue(
                  options: card.options.map(\.label), multi: card.multi, custom: card.custom,
                  input: PlanCard.AnswerInput(labels: draft.answer(""))
              ) == nil
        else { return nil }
        let picked = draft.answer("").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !picked.isEmpty else { return nil }
        return ChatCardAnswer(
            messageId: card.id,
            answer: PlanCard.joinAnswers(picked),
            answers: .question(picked),
            surfaceData: card.surface == nil ? nil : draft.surface.snapshot()
        )
    }

    /// The band's row for this ask painted as THE folded decision card
    /// (decision-card.json FOLD): `Needs you · Plan` (+ the session), the
    /// folded headline (one line), the counts line as meta.
    func dockRow(_ row: Dock.Row, sessionName: String?) -> Dock.Row {
        let meta = countsLine
        return Dock.Row(
            id: row.id, kind: row.kind, tint: row.tint, icon: row.icon,
            label: DecisionCard.Copy.caption(kind, sessionName: sessionName),
            caption: nil, meta: meta.isEmpty ? nil : meta,
            title: DecisionCard.headline(kind: kind, title: title, folded: true).text,
            expandable: true, action: nil
        )
    }
}

/// One step's content: a page (its title unless it IS the card's title, its
/// markdown muted, its question as THE quiet option rows) or Review (the
/// answers as rows, the notes Textarea). `large` = the plan page's sizes.
struct DecisionStepBody: View {
    let model: DecisionModel
    let step: DecisionCard.Step
    let draft: PlanCardDraft
    let editable: Bool
    var markdownContext: AgentMarkdownContext?
    var large = false
    /// The stamped answers of a decided card (its options inert).
    var closedAnswers: [String: [String]]?
    /// #EXP-2667: the plan page draws a page's question in its pinned footer:
    /// `.content` = the step without its question, `.question` = only that.
    var part: Part = .all
    let onJump: (Int) -> Void

    enum Part { case all, content, question }

    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The plan page's lightbox (a picture group's tap).
    @Environment(\.markdownImageTapHandler) private var onImageTap

    var body: some View {
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.gap)) {
            switch (step.kind, part) {
            case (.page, .question):
                if let question = model.pages[step.index].question {
                    questionBlock(question)
                }
            case (.page, _):
                page(model.pages[step.index])
            case (.review, .question):
                EmptyView()
            case (.review, _):
                review
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func page(_ page: DecisionCard.Page) -> some View {
        if let title = page.title?.trimmingCharacters(in: .whitespaces), !title.isEmpty,
           title != model.title {
            Text(title)
                .font(large ? .exp(size: 20, weight: .semibold) : .expSubheadline.weight(.semibold))
                .foregroundStyle(DesignTokens.Palette.foreground)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
        }
        if let text = page.text, !text.isEmpty {
            if large {
                // THE plan page: a run of pictures = THE picture group (phones
                // THE Carousel, plan-page.json), prose as markdown.
                ForEach(Array(PlanPage.blocks(text).enumerated()), id: \.offset) { _, block in
                    pageBlock(block)
                }
            } else {
                pageMarkdown(text)
            }
        }
        if step.index == 0, model.sealedFiles == .refused { SealedFilesRefusedLine() }
        // The card's inline surface sits under its FIRST page (band card and
        // plan page alike); its data model rides with the decision.
        if step.index == 0, let surface = model.plan?.surface ?? model.question?.surface {
            PlanCardSurfaceView(
                surface: surface, handle: draft.surface, editable: editable,
                data: closedAnswers != nil ? (model.plan?.surfaceData ?? model.question?.surfaceData) : nil,
                designSystem: model.designSystem
            )
        }
        // #EXP-2374: the page's own view, live but never answered.
        if let surface = page.surface {
            DecisionPageSurface(surface: surface, editable: editable, designSystem: model.designSystem)
                .id("\(model.id)-page-\(step.index)")
        }
        if part == .all, let question = page.question {
            questionBlock(question)
        }
    }

    private func pageMarkdown(_ text: String) -> some View {
        AgentMarkdownText(text: text, context: markdownContext, style: .document.autolinked.planCard)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            // `$color.mutedForeground` over the renderer's own white.
            .opacity(large ? 1 : 0.7)
    }

    @ViewBuilder
    private func pageBlock(_ block: PlanPage.Block) -> some View {
        switch block {
        case let .title(title):
            pageMarkdown("# \(title)")
        case let .section(_, title):
            pageMarkdown("## \(title)")
        case let .markdown(text):
            pageMarkdown(text)
        case let .pictures(pictures):
            PlanPictureCarousel(
                count: pictures.count,
                aspect: 16 / 10,
                onOpen: { index in onImageTap?(pictures[index].src) }
            ) { index in
                PlanPictureImage(src: pictures[index].src, alt: pictures[index].alt) { onImageTap?(pictures[index].src) }
            }
        }
    }

    @ViewBuilder
    private func questionBlock(_ question: ChatPlanQuestion) -> some View {
        let picked = closedAnswers.map { $0[question.id] ?? [] } ?? draft.answer(question.id)
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.optionGap)) {
            if question.prompt != model.title || model.kind == .plan {
                Text(question.prompt)
                    .font(.expCaption.weight(.semibold))
                    .foregroundStyle(DesignTokens.Palette.foreground)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, 4)
            }
            switch PlanCard.optionRows(question.options) {
            case .list:
                ForEach(Array(question.options.enumerated()), id: \.offset) { _, option in
                    DecisionOptionRow(
                        label: option.label,
                        description: option.description,
                        picked: picked.contains(option.label),
                        multi: question.multi,
                        editable: editable
                    ) {
                        draft.toggle(question.id, label: option.label, multi: question.multi, order: question.options.map(\.label))
                    }
                }
            case .tiles:
                GlassChoiceTiles(
                    question.options.enumerated().map { index, option in
                        GlassChoiceTile(
                            label: option.label,
                            description: option.description,
                            hasPicture: option.attachmentId != nil,
                            identifier: "\(PlanCard.TestIds.tile)-\(index + 1)"
                        )
                    },
                    selected: Set(question.options.indices.filter { picked.contains(question.options[$0].label) }),
                    multiple: question.multi,
                    enabled: editable,
                    columns: sizeClass == .compact ? PlanCard.Tiles.phoneColumns : PlanCard.Tiles.columns,
                    onToggle: { index in
                        let options = question.options
                        draft.toggle(question.id, label: options[index].label, multi: question.multi, order: options.map(\.label))
                    }
                ) { index in
                    if let attachmentId = question.options[index].attachmentId {
                        PlanCardPicture(attachmentId: attachmentId)
                    }
                }
            }
            if question.custom, editable {
                DecisionAnswerField(
                    attachments: attachments,
                    takesFiles: model.takesFiles,
                    key: DecisionAttachments.customKey(question.id),
                    text: draft.custom[question.id] ?? "",
                    placeholder: PlanCard.Copy.custom
                ) { draft.type(question.id, text: $0, multi: question.multi) }
                .padding(.top, 4)
            }
        }
    }

    /// #EXP-2550: the card's strip + its fields' editors.
    private var attachments: DecisionAttachments {
        DecisionDrafts.shared.attachments(model.id, sessionId: model.sessionId)
    }

    @ViewBuilder
    private var review: some View {
        Text(DecisionCard.Copy.review)
            .font(large ? .exp(size: 20, weight: .semibold) : .expSubheadline.weight(.semibold))
            .foregroundStyle(DesignTokens.Palette.foreground)
            .accessibilityAddTraits(.isHeader)
        let answers = closedAnswers ?? draft.planAnswers(model.questions)
        let rows = DecisionCard.reviewRows(model.pages, answers: answers)
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(rows, id: \.questionId) { row in
                    DecisionReviewRowView(row: row) { onJump(row.step) }
                }
            }
        }
        if editable {
            VStack(alignment: .leading, spacing: 6) {
                Text(DecisionCard.Copy.notes)
                    .font(.expCaption.weight(.semibold))
                    .foregroundStyle(DesignTokens.Palette.foreground)
                DecisionAnswerField(
                    attachments: attachments,
                    takesFiles: model.takesFiles,
                    key: DecisionAttachments.notesKey,
                    text: draft.feedback,
                    placeholder: DecisionCard.Copy.notesPlaceholder
                ) { draft.feedback = $0 }
                .accessibilityIdentifier(DecisionCard.TestIds.notes)
            }
        } else if let plan = model.plan, let decision = plan.decision {
            // A decided plan: the decision label + the feedback line.
            VStack(alignment: .leading, spacing: 4) {
                Text(AskDock.planDecisionLabel(decision: decision, fresh: plan.fresh))
                    .font(.expCaption.weight(.medium))
                    .foregroundStyle(DesignTokens.Palette.foreground)
                if let feedback = plan.feedback, !feedback.isEmpty {
                    Text(PlanCard.Copy.feedbackLine(feedback))
                        .font(.expCaption)
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                }
                // #EXP-2324: the decision's pictures and files, read-only.
                AnswerAttachmentsView(attachments: plan.answerAttachments, annotations: plan.answerAnnotations, markdownContext: markdownContext)
                    .padding(.top, 4)
            }
        }
    }
}

/// #EXP-2374 (plan-card.json `pages`): a page's own genUI view in THE card
/// surface frame (its `copy.surface` caption above): it paints live, but its
/// data model is never answered (its own handle, never snapshotted).
private struct DecisionPageSurface: View {
    let surface: CardSurface
    let editable: Bool
    let designSystem: CardDesignSystem?

    @State private var handle = PlanCardSurfaceHandle()

    var body: some View {
        PlanCardSurfaceView(surface: surface, handle: handle, editable: editable, designSystem: designSystem)
    }
}

/// The footer's buttons (`DecisionCard.footer`): Back and the secondary
/// leading, the primary trailing (Next, Approve + its fresh menu, Send
/// answer), the page dots centred by `DecisionCardFooterBar`.
struct DecisionFooterControls: View {
    let model: DecisionModel
    let step: Int
    let draft: PlanCardDraft
    /// The card waits on this reader (its decision buttons draw).
    let interactive: Bool
    let busy: Bool
    /// #EXP-2779: the card in THE Needs you list (a plan's first step dismisses).
    var list = false
    let onStep: (Int) -> Void
    let onSubmit: (ChatCardAnswer) -> Void

    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        let count = model.steps.count
        let footer = DecisionCard.footer(kind: model.kind, step: step, steps: count, list: list)
        // Phones: a footer with a secondary drops the dots (decision-card.json
        // `footerDots`; the list's first-step Dismiss keeps them).
        let band = DecisionCard.footer(kind: model.kind, step: step, steps: count)
        let dots = !(sizeClass == .compact && band.secondary != nil)
        DecisionCardFooterBar(steps: count, step: step, dots: dots, onSelect: onStep) {
            if footer.back {
                DecisionGhostButton(DecisionCard.Copy.back) { onStep(step - 1) }
                    .accessibilityIdentifier(DecisionCard.TestIds.back)
            }
            if interactive {
                switch footer.secondary {
                case .requestChanges:
                    DecisionGhostButton(DecisionCard.Copy.requestChanges) { decide(approved: false, fresh: false) }
                        .disabled(busy)
                        .accessibilityIdentifier(DecisionCard.TestIds.requestChanges)
                case .dismiss:
                    DecisionGhostButton(DecisionCard.Copy.dismiss) {
                        onSubmit(ChatCardAnswer(messageId: model.id, dismissed: true))
                    }
                    .disabled(busy)
                    .accessibilityIdentifier(DecisionCard.TestIds.dismiss)
                case nil:
                    EmptyView()
                }
            }
        } trailing: {
            switch footer.primary {
            case .next:
                GlassPill(DecisionCard.Copy.next, mode: .action { onStep(step + 1) }, primary: true)
                    .accessibilityIdentifier(DecisionCard.TestIds.next)
            case .approve:
                if interactive {
                    let issue = approveIssue
                    DecisionApproveButton(enabled: issue == nil && !busy, hint: issue) { fresh in
                        decide(approved: true, fresh: fresh)
                    }
                }
            case .answer:
                if interactive {
                    GlassPill(
                        DecisionCard.Copy.answer,
                        mode: .action { answerQuestion() },
                        primary: true,
                        enabled: questionAnswerable && !busy
                    )
                    .accessibilityIdentifier(DecisionCard.TestIds.answer)
                }
            }
        }
    }

    /// plan-card.json `approveDisabled`: a required answer is missing.
    private var approveIssue: String? {
        PlanCard.answerIssue(
            questions: model.questions,
            input: PlanCard.AnswerInput(planAnswers: draft.planAnswers(model.questions), decision: "approved")
        ).map(PlanCard.Copy.issue)
    }

    private var questionAnswerable: Bool { model.questionAnswer(draft) != nil }

    /// Request changes never needs answers; approving waits on them. The
    /// notes ride along as the feedback either way.
    private func decide(approved: Bool, fresh: Bool) {
        guard let plan = model.plan else { return }
        if approved, approveIssue != nil { return }
        let answers = draft.planAnswers(model.questions)
        let notes = draft.feedback.trimmingCharacters(in: .whitespacesAndNewlines)
        onSubmit(ChatCardAnswer(
            messageId: model.id,
            decision: approved ? .approved : .rejected,
            fresh: approved && fresh,
            feedback: notes.isEmpty ? nil : notes,
            answers: answers.isEmpty ? nil : .plan(answers),
            surfaceData: plan.surface == nil ? nil : draft.surface.snapshot()
        ))
    }

    private func answerQuestion() {
        guard let answer = model.questionAnswer(draft) else { return }
        onSubmit(answer)
    }
}

/// `Approve` and its chevron as ONE small primary button split by a
/// hairline, the menu holding `Approve with a fresh context`.
private struct DecisionApproveButton: View {
    let enabled: Bool
    let hint: String?
    let onDecide: (Bool) -> Void

    var body: some View {
        HStack(spacing: 0) {
            Button { onDecide(false) } label: {
                Text(DecisionCard.Copy.approve)
                    .font(.expCaption.weight(.medium))
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, GlassPillTokens.horizontalPaddingSm)
                    .frame(height: GlassPillTokens.heightSm)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressScaleButtonStyle(dims: true))
            .accessibilityIdentifier(DecisionCard.TestIds.approve)
            DesignTokens.Palette.primaryForeground.opacity(0.2)
                .frame(width: GlassTokens.hairline, height: GlassPillTokens.heightSm)
            GlassMenu {
                GlassMenuItem(DecisionCard.Copy.approveFresh) { onDecide(true) }
            } label: {
                AppIcon(AppIcons.uiChevronDown, size: 12)
                    .foregroundStyle(DesignTokens.Palette.primaryForeground)
                    .frame(width: 26, height: GlassPillTokens.heightSm)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(DecisionCard.Copy.approveFresh)
        }
        .foregroundStyle(DesignTokens.Palette.primaryForeground)
        .background(DesignTokens.Palette.primary, in: Capsule())
        .clipShape(Capsule())
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
        .accessibilityHint(hint ?? "")
    }
}

/// THE decision card in the band.
struct DecisionCardView: View {
    let model: DecisionModel
    var sessionName: String?
    let canAnswer: Bool
    let busy: Bool
    var markdownContext: AgentMarkdownContext?
    let maxBodyHeight: CGFloat
    var onFold: (() -> Void)?
    var onOpenFull: (() -> Void)?
    /// #EXP-2779: the card as an entry of THE Needs you list.
    var list: DecisionListEntry?
    let onSubmit: (ChatCardAnswer) -> Void

    @Environment(\.motion) private var motion
    /// #EXP-2740: THE viewer over the card's pictures (Annotate while it waits).
    @State private var lightbox: PictureViewerSet?
    private var drafts: DecisionDrafts { .shared }

    var body: some View {
        let attachments = drafts.attachments(model.id, sessionId: model.sessionId)
        let step = drafts.step(model.id, steps: model.steps.count)
        card
            .decisionFileDrop(attachments, field: model.fieldKey(step), enabled: canAnswer && !busy && model.takesFiles)
            .environment(\.markdownImageTapHandler) { src in
                lightbox = model.pictureSet(src: src, annotate: canAnswer && !busy, step: step)
            }
            .pictureViewer($lightbox)
    }

    private func header(step: Int) -> DecisionCardHeader {
        DecisionCardHeader(
            caption: DecisionCard.Copy.caption(model.kind, sessionName: sessionName, list: list != nil),
            headline: DecisionCard.headline(kind: model.kind, title: model.title, folded: false),
            counter: DecisionCard.counter(step: step, steps: model.steps.count),
            markdown: { text in
                AnyView(
                    AgentMarkdownText(text: text, context: markdownContext, style: .document.autolinked)
                        .fixedSize(horizontal: false, vertical: true)
                )
            },
            onOpenFull: model.kind == .plan ? onOpenFull : nil,
            onFold: onFold,
            list: list.map { entry in
                DecisionListEntry(age: entry.age, team: entry.team, onOpenChat: model.kind == .question ? entry.onOpenChat : nil)
            }
        )
    }

    private var card: some View {
        let count = model.steps.count
        let step = drafts.step(model.id, steps: count)
        let draft = drafts.draft(model.id)
        let attachments = drafts.attachments(model.id, sessionId: model.sessionId)
        return DecisionCardFrame(
            header: header(step: step),
            maxBodyHeight: maxBodyHeight,
            stepKey: step,
            onSwipe: { go(step + $0) }
        ) {
            if model.steps.indices.contains(step) {
                DecisionStepBody(
                    model: model, step: model.steps[step], draft: draft,
                    editable: canAnswer && !busy, markdownContext: markdownContext,
                    onJump: { go($0) }
                )
            }
        } footer: {
            // #EXP-2324: THE strip between the body and the footer.
            VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.gap)) {
                DecisionAttachmentStrip(attachments: attachments)
                DecisionFooterControls(
                    model: model, step: step, draft: draft, interactive: canAnswer, busy: busy,
                    list: list != nil, onStep: { go($0) }, onSubmit: onSubmit
                )
            }
        }
    }

    private func go(_ next: Int) {
        let count = model.steps.count
        withAnimation(motion.standard) {
            drafts.steps[model.id] = DecisionCard.clamp(next, steps: count)
        }
    }
}
