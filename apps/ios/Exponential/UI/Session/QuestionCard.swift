import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the question card (moved out of AgentSessionView.swift).

/// An interactive question (EXP-78): AskUserQuestion step or plan approval.
///
/// Every card carries a wire id (EXP-613), so a tap sends ONE semantic
/// `answer` frame (the desktop maps keys to its own picker and confirms with
/// `answer_ack`) and the card locks the moment it goes out — a second tap used
/// to land on the NEXT question. There is no other answer path: EXP-672 retired
/// the pre-EXP-249 raw-keystroke fallback. `planMode` cards (EXP-97) get a
/// dedicated "Plan ready" presentation with the first wire option as the
/// primary approve action; prompt and plan bodies render as markdown, which is
/// what claude writes.
struct QuestionCard: View {
    let question: AgentQuestion
    /// "2 of 3" for a step of a multi-question ask — the muted caption beside
    /// the heading (web `AskCard` `meta`); nil for a lone card.
    var stepLabel: String? = nil
    /// The ask's already-answered steps, summarized above this one.
    var priorSteps: [AgentQuestion] = []
    /// Per prior step: its answer — the desktop-resolved one, else what this
    /// client picked (EXP-588); nil = answered elsewhere, unknown here.
    var priorAnswers: [String?] = []
    /// What this client picked for THIS card — shown once it resolves when
    /// the desktop's resolution carried no answer text (EXP-588).
    var localAnswer: String? = nil
    /// Still answerable per the feed — the session is blocked on this card.
    let active: Bool
    /// Live (and not ended) — whether this client may answer at all.
    let canAnswer: Bool
    /// An answer is already out (or confirmed) for this card — every control
    /// stays dead until the desktop resolves it or the lock expires.
    let locked: Bool
    /// Locked but not yet confirmed by the desktop (`answer_ack`).
    let pending: Bool
    /// The last answer expired unconfirmed — answerable again, with a retry
    /// hint so the rollback isn't a silent mystery (EXP-334, web parity).
    let failed: Bool
    /// EXP-820: the ask this card belongs to is still OPEN
    /// (`AgentFeed.askComplete` false) — gates the lock captions and the
    /// answered rows' edit affordance. A lone card is its own ask.
    var askOpen: Bool = true
    /// EXP-820: this is an EARLIER step being re-answered ("go back") — the
    /// resolution branch is skipped and the options are live although the
    /// step already resolved or locked.
    var editing: Bool = false
    /// EXP-820: the recorded answer to pre-select while editing.
    var editingAnswer: String? = nil
    /// EXP-820: while editing, the ask's CURRENT step folded into a muted
    /// row — tapping it returns to it.
    var foldedCurrent: AgentQuestion? = nil
    /// EXP-820: an answered step row was tapped (its wire id); nil = the rows
    /// are not tappable (the ask is over, or this client cannot answer).
    var onEditStep: ((String) -> Void)? = nil
    /// EXP-820: leave editing without answering.
    var onExitEditing: (() -> Void)? = nil
    /// Protocol v2: one semantic frame carrying every chosen key; the second
    /// argument is the typed reply for a `freeText` option (EXP-513).
    let onAnswer: ([String], String?) -> Void
    /// EXP-820: a plan's inline feedback — answer on `keys` (the reject row),
    /// THEN send the text as the next ordinary message.
    var onAnswerThenSend: (([String], String) -> Void)? = nil
    /// Image fetching for the prompt's markdown render (EXP-440).
    var markdownContext: AgentMarkdownContext? = nil
    /// THE ask dock (fixtures/ask-dock.json): the asking session's name, a
    /// muted truncating caption beside the label (a chat's card).
    var caption: String? = nil
    /// N-12: inside THE Dock's sheet (its header is the card's chrome): no
    /// glyph column, no card, the body never folds (the sheet scrolls).
    var chromeless: Bool = false
    /// EXP-1280 (plan-card.json): a rich card's form under the body — the
    /// inline surface and the question blocks (`PlanCardForm.swift`); shown
    /// open and answered alike (answered = inert, the picks highlighted).
    var form: AnyView? = nil
    /// EXP-1280: why the plan cannot be approved yet (`copy.answerIssues`);
    /// the approve rows wait and the line shows under them. Rejecting never
    /// needs answers.
    var approveIssue: String? = nil
    /// EXP-1280: the form answers the card itself (a question's picture
    /// tiles): the option rows stay hidden.
    var hidesOptions: Bool = false
    /// EXP-1280: the answered plan's feedback, under its decision (ONE
    /// `copy.feedbackLine`).
    var resolutionNote: String? = nil
    /// EXP-1280: the form shows the answer itself (a chat question card's
    /// closed picks): no resolution line.
    var hidesResolution: Bool = false
    /// EXP-1280: the card's inline pictures (the rich card: radius 12 + the
    /// 1pt hairline, no max height) vs the transcript's.
    var richBody: Bool = false
    /// EXP-1280: the gap between the body and the form (a plan's blocks /
    /// a surface = `blockGap`, a question card's options = `optionsGap`).
    var formGap: CGFloat = PlanCard.Card.blockGap
    /// EXP-1280 (×4): the pending plan's feedback field, ALWAYS below the
    /// decision rows (`AskDock.Copy.feedbackPlaceholder`); it rides any
    /// decision as `feedback`, so the reject row no longer expands.
    var feedback: Binding<String>? = nil
    /// #EXP-1464 (chat-row-action.json): trailing the label line (a
    /// conversation row's expanded card: `Open chat`).
    var headerTrailing: AnyView? = nil
    /// #NEW-146 (elicitation-card.json): a glyph leading the heading's
    /// words in the tint (the asking MCP server's plug).
    var headerIcon: String? = nil

    @State private var expanded = false
    /// Tap order is the submit order of the semantic answer frame.
    @State private var picked: [String] = []
    /// EXP-820: the option whose inline field is open — a free-text row
    /// ("Type something.") or the plan's reject row. Tapping the row again
    /// folds it.
    @State private var inlineKey: String? = nil
    @State private var inlineText = ""
    @FocusState private var inlineFocused: Bool

    /// The gap between the card's parts (web `mt-2`).
    private static let contentSpacing: CGFloat = 8
    private static let clampChars = 600
    private static let clampLines = 6
    private static let clampHeight: CGFloat = 160
    /// EXP-788: how many rows get a numbered chip — the desktop's keystrokes
    /// are single digits.
    private static let numberedRows = 9

    /// Plans are always fully rendered — never folded (EXP-197); a sheet's
    /// body scrolls instead.
    private var clampable: Bool {
        !chromeless && !question.planMode
            && (question.text.count > Self.clampChars
                || question.text.filter { $0 == "\n" }.count >= Self.clampLines)
    }

    /// EXP-820: an edited step answers again past its resolution.
    private var answerable: Bool { editing || (active && canAnswer) }

    private var showsResolution: Bool { question.resolved && !editing }

    /// EXP-820: answered rows are tappable only while the ask is open and this
    /// client may answer — the host hands a handler in exactly then.
    private var canEditPriorSteps: Bool { askOpen && canAnswer && onEditStep != nil }

    /// EXP-820: the plan's reject row — the one option that expands into the
    /// inline feedback field (`AgentFeed.planRejectKey` rule, ×4).
    private var rejectKey: String? { feedback == nil ? AgentFeed.planRejectKey(for: question) : nil }

    /// EXP-820: a row that expands into an inline field instead of answering
    /// on the tap — a free-text row, or the plan's reject row.
    private func expandsInline(_ option: AgentQuestionOption) -> Bool {
        option.freeText || option.key == rejectKey
    }

    /// The tinted heading line (web `AskCard` `label`): "Plan ready" for a
    /// plan, the step's header inside a stepper (else "Question" / "Review
    /// answers"), a lone question's header when it has one.
    private var headerText: String? {
        if question.planMode { return AskDock.Copy.planReady }
        if stepLabel != nil || question.isSubmitStep {
            if let header = question.header, !header.isEmpty { return header }
            return question.isSubmitStep ? "Review answers" : "Question"
        }
        if let header = question.header, !header.isEmpty { return header }
        return nil
    }

    /// EXP-1191: the card's one tint — a plan's primary, a question's yellow.
    private var tint: Color {
        question.planMode ? DesignTokens.Palette.primary : DesignTokens.Semantic.yellow
    }

    /// Multi-select answers batch into one submit; everything else answers on
    /// the option tap.
    private var needsExplicitSubmit: Bool { question.multiSelect && !hidesOptions }

    private var submitTitle: String { AgentFeed.submitLabel }

    var body: some View {
        if chromeless {
            cardContent
                .onAppear(perform: preselectEditingAnswer)
        } else {
            card
        }
    }

    private var card: some View {
        // EXP-1191 (web `AskCard` parity): ONE top-aligned row — the 14pt
        // glyph beside a column holding the heading, the body and the
        // options, so the options indent under the text, never the glyph.
        HStack(alignment: .top, spacing: 8) {
            // EXP-820: no blue on the card — a plan's glyph and header are the
            // primary, a question's the semantic yellow.
            AppIcon(question.planMode ? AppIcons.codingPlan : AppIcons.uiHelp, size: 14)
                .foregroundStyle(tint)
                // Onto the first text line: the 12pt heading, else the
                // larger prompt body.
                .padding(.top, hasHeader ? 1 : 4)
            VStack(alignment: .leading, spacing: 0) {
                if hasHeader {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        if let headerText {
                            HStack(spacing: 4) {
                                if let headerIcon {
                                    AppIcon(headerIcon, size: 12)
                                        .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 2 }
                                }
                                Text(headerText)
                                    .font(.expCaption.weight(.medium))
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                            }
                            .foregroundStyle(tint)
                        }
                        if let stepLabel {
                            Text(stepLabel)
                                .font(.expCaption2)
                                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                                .fixedSize()
                        }
                        if let caption, !caption.isEmpty {
                            Text(caption)
                                .font(.expCaption)
                                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        if let headerTrailing {
                            Spacer(minLength: 8)
                            headerTrailing
                        }
                    }
                    .padding(.bottom, 4)
                }
                cardContent
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // Web `AskCard`: no heading = the × sits beside the prompt, on the
            // glyph's line, never on a line of its own.
            if !hasHeading, let headerTrailing {
                headerTrailing
            }
        }
        .padding(12)
        // A bordered card, not a group container: the ask is one free-content
        // block that has to stand off the transcript behind it.
        .glassCard()
        .onAppear(perform: preselectEditingAnswer)
    }

    private var hasHeading: Bool {
        headerText != nil || stepLabel != nil || caption?.isEmpty == false
    }

    /// The label line: its words, with the trailing control beside them.
    private var hasHeader: Bool { hasHeading }

    /// Everything under the heading: answered steps, the body, then the
    /// options 8pt below it (web `mt-2`).
    @ViewBuilder
    private var cardContent: some View {
            VStack(alignment: .leading, spacing: Self.contentSpacing) {
                priorStepSummary
                prompt
                if showsResolution {
                    if !hidesResolution {
                        resolution
                    }
                } else {
                    if !hidesOptions {
                        optionList
                    }
                    // EXP-1280 (×4): the decision rows, THEN the issue line,
                    // THEN the feedback field.
                    if let approveIssue, answerable {
                        Text(approveIssue)
                            .font(.expCaption2)
                            .foregroundStyle(DesignTokens.Semantic.yellow)
                            .accessibilityIdentifier(PlanCard.TestIds.issue)
                    }
                    if let feedback, answerable {
                        PlanCardField(
                            placeholder: AskDock.Copy.feedbackPlaceholder,
                            text: feedback,
                            multiline: true,
                            identifier: PlanCard.TestIds.feedback
                        )
                        .disabled(locked)
                    }
                    trailingActions
                }
                if editing {
                    editingFooter
                }
                if active, !canAnswer {
                    Text(question.planMode
                        ? "Waiting for approval. You're viewing read-only."
                        : "Waiting for an answer. You're viewing read-only.")
                        .font(.expCaption2)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// EXP-820: an edited step starts from its recorded answer — the row whose
    /// label matches is picked (every matching row on a multi-select, whose
    /// summary is the labels joined by ", "); a typed free-text answer with no
    /// matching row reopens the free-text field with the text in it.
    private func preselectEditingAnswer() {
        guard editing, picked.isEmpty, inlineKey == nil, let editingAnswer else { return }
        if let exact = question.options.first(where: { $0.label == editingAnswer }) {
            picked = [exact.key]
            return
        }
        if question.multiSelect {
            let parts = editingAnswer.components(separatedBy: ", ")
            let matches = question.options.filter { parts.contains($0.label) }.map(\.key)
            if !matches.isEmpty {
                picked = matches
                return
            }
        }
        if let free = question.options.first(where: { $0.freeText }) {
            inlineKey = free.key
            inlineText = editingAnswer
        }
    }

    /// The step's one-line title: its header when it has one, else its text.
    private func stepTitle(_ step: AgentQuestion) -> String {
        if let header = step.header, !header.isEmpty { return header }
        return step.text
    }

    /// The answered steps of this ask, so the stepper still shows what was
    /// asked and what was chosen — the question folded to one line next to
    /// its answer (web `AnsweredStepRow` parity, EXP-588). EXP-820: while the
    /// ask is open each row is a button that swaps that step back in.
    @ViewBuilder
    private var priorStepSummary: some View {
        if !priorSteps.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(priorSteps.enumerated()), id: \.element.id) { position, step in
                    let answer = position < priorAnswers.count ? priorAnswers[position] : nil
                    if canEditPriorSteps {
                        Button {
                            onEditStep?(step.wireId)
                        } label: {
                            priorStepRow(step, answer: answer, editable: true)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Change the answer to \(stepTitle(step))")
                    } else {
                        priorStepRow(step, answer: answer, editable: false)
                    }
                }
            }
        }
    }

    private func priorStepRow(_ step: AgentQuestion, answer: String?, editable: Bool) -> some View {
        HStack(alignment: .top, spacing: 6) {
            AppIcon(step.dismissed ? AppIcons.uiClose : AppIcons.uiCheck, size: 11)
                .foregroundStyle(
                    step.dismissed
                        ? Color.white.opacity(TextOpacity.tertiary)
                        : DesignTokens.Semantic.green
                )
                .padding(.top, 2)
            Text(stepTitle(step))
                .font(.expCaption)
                .lineLimit(1)
                .truncationMode(.tail)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(answer ?? (step.dismissed ? "Dismissed" : PlanCard.Copy.answered))
                .font(.expCaption.weight(.medium))
                .lineLimit(2)
                .multilineTextAlignment(.trailing)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .frame(maxWidth: 180, alignment: .trailing)
                .fixedSize(horizontal: false, vertical: true)
            if editable {
                // EXP-820: the "go back" cue — the row re-opens this step.
                AppIcon(AppIcons.uiEdit, size: 11)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    .padding(.top, 2)
            }
        }
    }

    /// EXP-820: under an edited step's options — the current step folded into
    /// a muted row, and the text button back to it. Both leave editing.
    @ViewBuilder
    private var editingFooter: some View {
        if let foldedCurrent {
            Button {
                onExitEditing?()
            } label: {
                HStack(alignment: .top, spacing: 6) {
                    AppIcon(AppIcons.uiChevronRight, size: 11)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .padding(.top, 2)
                    Text(stepTitle(foldedCurrent))
                        .font(.expCaption)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(AgentFeed.backToCurrentStepLabel)
        }
        Button(AgentFeed.backToCurrentStepLabel) {
            onExitEditing?()
        }
        .font(.expCaption2.weight(.medium))
        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
        .buttonStyle(.plain)
        .accessibilityIdentifier("agent-question-back-to-current")
    }

    /// The body + (EXP-1280) the rich card's form.
    @ViewBuilder
    private var prompt: some View {
        if form != nil {
            VStack(alignment: .leading, spacing: 0) {
                foldablePrompt
                formBlock
            }
        } else {
            foldablePrompt
        }
    }

    /// The rich card's form (surface + question blocks), `formGap` under
    /// the body.
    @ViewBuilder
    private var formBlock: some View {
        if let form {
            form.padding(.top, formGap)
        }
    }

    private var markdownBody: some View {
        AgentMarkdownText(
            text: question.text,
            context: markdownContext,
            style: richBody ? .prompt.imageCap(nil).planCard : .prompt
        )
    }

    @ViewBuilder
    private var foldablePrompt: some View {
        let clamped = clampable && !expanded
        // No hard line breaks: a prompt or plan body is authored GFM prose,
        // where a wrapped source line is one paragraph.
        markdownBody
        .frame(maxHeight: clamped ? Self.clampHeight : nil, alignment: .top)
        .clipped()
        if clampable {
            Button(expanded ? "Show less" : "Show more") {
                expanded.toggle()
            }
            .font(.expCaption2.weight(.medium))
            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            .buttonStyle(.plain)
        }
    }

    @ViewBuilder
    private var resolution: some View {
        HStack(alignment: .top, spacing: 6) {
            AppIcon(question.dismissed ? AppIcons.uiClose : AppIcons.uiCheck, size: 11)
                .foregroundStyle(
                    question.dismissed
                        ? Color.white.opacity(TextOpacity.tertiary)
                        : DesignTokens.Semantic.green
                )
                .padding(.top, 2)
            Text(
                question.answerSummary
                    ?? (question.dismissed ? nil : localAnswer)
                    ?? (question.dismissed ? "Dismissed" : PlanCard.Copy.answered)
            )
                .font(.expCaption.weight(.medium))
                .foregroundStyle(.white)
                .textSelection(.enabled)
        }
        if let resolutionNote, !resolutionNote.isEmpty {
            Text(PlanCard.Copy.feedbackLine(resolutionNote))
                .font(.expCaption)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                .textSelection(.enabled)
                .accessibilityIdentifier(PlanCard.TestIds.feedback)
        }
    }

    /// EXP-1280: an approve row of a plan whose questions still wait.
    private func approveBlocked(_ option: AgentQuestionOption) -> Bool {
        guard question.planMode, approveIssue != nil else { return false }
        return AskDock.planOption(key: option.key)?.decision == PlanDecision.approved.rawValue
    }

    /// EXP-788: every option is a real full-width button — a numbered chip
    /// (1..9, the desktop's keystroke) or, on a multi-select, its checkbox,
    /// then the label with the option's description under it. The wire's
    /// first option of a plan (and of an ask's review step, "Submit answers")
    /// is the primary action — the contract puts it first — and wears the
    /// solid primary fill. EXP-820: a free-text row and the plan's reject row
    /// are drawn too and EXPAND into an inline field under themselves.
    @ViewBuilder
    private var optionList: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(question.options.enumerated()), id: \.element.key) { index, option in
                let primary = (question.planMode || question.isSubmitStep) && index == 0
                let selected = picked.contains(option.key)
                let inlineOpen = inlineKey == option.key
                VStack(alignment: .leading, spacing: 6) {
                    if answerable {
                        Button {
                            pick(option)
                        } label: {
                            optionRow(
                                option,
                                number: index + 1,
                                primary: primary,
                                checked: question.multiSelect ? selected : nil,
                                selected: selected,
                                expandable: expandsInline(option),
                                inlineOpen: inlineOpen
                            )
                        }
                        .buttonStyle(.plain)
                        .disabled(locked || approveBlocked(option))
                        .opacity(locked || approveBlocked(option) ? 0.5 : 1)
                        .accessibilityIdentifier("agent-question-option-\(index + 1)")
                    } else {
                        optionRow(
                            option,
                            number: index + 1,
                            primary: primary,
                            checked: question.multiSelect ? false : nil,
                            selected: false,
                            expandable: expandsInline(option),
                            inlineOpen: false
                        )
                    }
                    if answerable, inlineOpen {
                        inlineField(for: option)
                    }
                }
            }
        }
    }

    /// EXP-820: the inline field a free-text row or the plan's reject row
    /// expands into — the composer's glass field in miniature with the round
    /// Send mark. A free-text answer needs text; the plan's feedback Send is
    /// always live (empty = a plain reject, exactly what the row's tap did).
    private func inlineField(for option: AgentQuestionOption) -> some View {
        let planFeedback = !option.freeText
        let text = inlineText.trimmingCharacters(in: .whitespacesAndNewlines)
        let canSend = planFeedback || !text.isEmpty
        return GlassTextField(
            planFeedback ? AgentFeed.planFeedbackPlaceholder : AgentFeed.freeTextPlaceholder,
            text: $inlineText,
            lines: 1...5,
            verticalPadding: 8,
            accessibilityIdentifier: "agent-question-inline-answer"
        ) {
            EmptyView()
        } trailing: {
            GlassComposerSubmitButton(
                AppIcons.uiSubmit,
                accessibilityLabel: "Send",
                enabled: canSend
            ) {
                sendInline(option)
            }
        }
        .font(.expCaption)
        .focused($inlineFocused)
        .submitLabel(.send)
        .onSubmit { sendInline(option) }
        .onAppear { inlineFocused = true }
    }

    /// EXP-820: no in-card lock captions once the ask is over (`askOpen`) —
    /// a completed stepper used to keep "Answer sent" spinning under its
    /// last step. What is left here is the multi-select Submit and the
    /// lock/retry captions.
    @ViewBuilder
    private var trailingActions: some View {
        if answerable, needsExplicitSubmit {
            // Multi-select submits every picked key at once — the solid
            // primary pill, never a blue one.
            let disabled = locked || picked.isEmpty
            GlassPill(
                submitTitle,
                mode: .action { submit() },
                primary: true,
                enabled: !disabled
            )
        }
        if locked, !question.resolved, askOpen {
            // ONE in-flight caption ×4 (`copy.answering`), sent or confirmed:
            // the card stays locked until the answer is stamped / the
            // desktop retires it with `question_resolved`.
            HStack(spacing: 6) {
                InlineSpinner()
                Text(PlanCard.Copy.answering)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
        } else if failed, !question.resolved, answerable {
            // The optimistic lock expired with no `answer_ack` — say WHY the
            // step re-surfaced instead of silently rolling back (EXP-334).
            Text("No confirmation from the desktop. Pick again to retry.")
                .font(.expCaption2)
                .foregroundStyle(DesignTokens.Semantic.yellow)
        }
    }

    private func pick(_ option: AgentQuestionOption) {
        guard !locked else { return }
        if expandsInline(option) {
            // EXP-820: the row opens (or folds) its inline field; nothing is
            // sent until its Send.
            if inlineKey == option.key {
                inlineKey = nil
                inlineFocused = false
            } else {
                inlineKey = option.key
            }
            return
        }
        if question.multiSelect {
            if let index = picked.firstIndex(of: option.key) {
                picked.remove(at: index)
            } else {
                picked.append(option.key)
            }
            // The keys batch into the submit frame.
            return
        }
        picked = [option.key]
        onAnswer([option.key], nil)
    }

    /// EXP-820: the inline field's Send. A free-text row answers with the
    /// text under its key (`sendAnswer` makes the text the label); the plan's
    /// reject row answers on its key and the text follows as the next message
    /// (`onAnswerThenSend`), or is a plain reject when empty.
    private func sendInline(_ option: AgentQuestionOption) {
        guard !locked else { return }
        let text = inlineText.trimmingCharacters(in: .whitespacesAndNewlines)
        if option.freeText {
            guard !text.isEmpty else { return }
            picked = [option.key]
            onAnswer([option.key], text)
        } else if text.isEmpty {
            picked = [option.key]
            onAnswer([option.key], nil)
        } else if let onAnswerThenSend {
            picked = [option.key]
            onAnswerThenSend([option.key], text)
        } else {
            picked = [option.key]
            onAnswer([option.key], nil)
        }
        inlineKey = nil
        inlineText = ""
        inlineFocused = false
    }

    private func submit() {
        guard !locked, !picked.isEmpty else { return }
        onAnswer(picked, nil)
    }

    /// One option row (EXP-788): the whole width is the hit target (a
    /// plain-style button only hit-tests what it draws, EXP-588), glassRow
    /// rather than the capsule button whose height-derived radius clipped a
    /// two-line description into an ellipse (EXP-274). EXP-820: the primary
    /// row is the solid `Palette.primary` fill with `primaryForeground` text
    /// (the app's primary button, no blue anywhere); a picked or expanded row
    /// is the active glass (`fillActive` + `strokeActive`).
    private func optionRow(
        _ option: AgentQuestionOption,
        number: Int,
        primary: Bool,
        checked: Bool?,
        selected: Bool,
        expandable: Bool,
        inlineOpen: Bool
    ) -> some View {
        let labelColor: Color = primary ? DesignTokens.Palette.primaryForeground : .white
        let quietColor: Color = primary
            ? DesignTokens.Palette.primaryForeground.opacity(TextOpacity.secondary)
            : .white.opacity(TextOpacity.tertiary)
        // Web parity: the Button's row centers its checkbox, text and keycap.
        let row = HStack(alignment: .center, spacing: 8) {
            if let checked {
                // Multi-select rows carry an explicit checkbox (EXP-529) —
                // the glassRow tint alone was too subtle to read the picked
                // set off the card. Android parity (QuestionOptionLabel).
                ExpCheckbox(checked: checked)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(option.label)
                    .font(.expCaption.weight(.medium))
                    .foregroundStyle(labelColor)
                    .multilineTextAlignment(.leading)
                if let description = option.description, !description.isEmpty {
                    Text(description)
                        .font(.expCaption2)
                        .foregroundStyle(quietColor)
                        .multilineTextAlignment(.leading)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // EXP-820: a row that types unfolds; EXP-1316: the free-text row
            // looks like every other option (number badge only, ×4) — only
            // the plan's reject row keeps the chevron.
            if expandable, !option.freeText {
                AppIcon(inlineOpen ? AppIcons.uiChevronUp : AppIcons.uiChevronDown, size: 11)
                    .foregroundStyle(quietColor)
            }
            if checked == nil, number <= Self.numberedRows {
                // EXP-1191 (web parity): the number key sits at the row's
                // TRAILING end as a small keycap chip.
                numberChip(number, primary: primary)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .frame(minHeight: 32)
        .contentShape(Rectangle())
        let shape = RoundedRectangle(cornerRadius: GlassTokens.rowRadius)
        let active = selected || inlineOpen
        return Group {
            if primary {
                row.background(DesignTokens.Palette.primary, in: shape)
            } else {
                // The web's outline option: a row fill under the card
                // hairline; a pick (or an open field) the active glass.
                row
                    .background(active ? GlassTokens.fillActive : GlassTokens.fillRow, in: shape)
                    .overlay(
                        shape.stroke(
                            active ? GlassTokens.strokeActive : GlassTokens.strokeCard,
                            lineWidth: GlassTokens.hairline
                        )
                    )
            }
        }
    }

    /// The 1..9 keycap — the keystroke the desktop would take (web `kbd`
    /// parity, EXP-1191): a 16pt-tall outlined chip, monospaced 10pt, muted;
    /// on the primary row its border is the primary foreground at 30%.
    private func numberChip(_ number: Int, primary: Bool) -> some View {
        Text("\(number)")
            .font(.expMono(size: 10))
            .foregroundStyle(
                primary
                    ? DesignTokens.Palette.primaryForeground.opacity(0.8)
                    : .white.opacity(TextOpacity.tertiary)
            )
            .padding(.horizontal, 4)
            .frame(minWidth: 16, minHeight: 16, maxHeight: 16)
            .overlay(
                RoundedRectangle(cornerRadius: 4)
                    .stroke(
                        primary
                            ? DesignTokens.Palette.primaryForeground.opacity(0.3)
                            : GlassTokens.strokeCard,
                        lineWidth: 1
                    )
            )
            .accessibilityHidden(true)
    }
}
