import ExpCore
import ExpUI
import SwiftUI

// #EXP-2382 (decision-card.json ANSWER MODE, AMENDS #EXP-2324's in-card
// answer fields): a waiting card's answer is typed in THE session composer
// (`SessionComposerCard`, no second composer). The card's answer field is one
// tap row; a tap puts the composer under the band into answer mode for it:
// THE answering chip above the field, the composer's own field holding the
// field's draft (the card draft, shared by band and plan page), the "+" =
// composer-menu.json surface `answer` (Photo or file only), the strip = the
// CARD's staged files; nothing else. The chat's own draft and strip are never
// touched: the band draws them again on leaving. Send = the field's step
// action (a question: Send answer; a plan question: keep + Next; Review's
// notes: keep + leave).

/// The composer's draft while it answers one card field: the field's editor
/// and the card's ONE strip (`DecisionAttachments`).
@MainActor
@Observable
final class DecisionAnswerDraft: SessionComposerDraft {
    typealias Attachment = PendingCommentAttachment

    @ObservationIgnored let attachments: DecisionAttachments
    @ObservationIgnored let key: String
    @ObservationIgnored let draftEditor: IssueEditorModel
    var steerImageError: String?
    var steerSending = false
    /// The send glyph's gate (a question card: something answers it).
    @ObservationIgnored var canSubmit: () -> Bool = { true }

    init(attachments: DecisionAttachments, key: String, editor: IssueEditorModel) {
        self.attachments = attachments
        self.key = key
        draftEditor = editor
    }

    var pendingImages: [PendingSteerImage] {
        get { attachments.pendingImages }
        set { attachments.pendingImages = newValue }
    }

    var pendingFiles: [PendingSteerFile] {
        get { attachments.pendingFiles }
        set { attachments.pendingFiles = newValue }
    }

    /// The card's strip X: the image's marker leaves EVERY field of the card.
    func removePending(id: UUID) { attachments.remove(id: id) }

    var submittable: Bool { canSubmit() }

    /// The decision uploads the strip (`ChatCardAnswer.send`); the composer
    /// itself never sends a message in answer mode.
    func uploadAttachment(data: Data, filename: String, contentType: String) async throws -> UploadedAttachment {
        throw DecisionAttachmentsError.noSession
    }

    func sendMessage(_ text: String, attachmentIds: [String]?) async -> Bool { false }
}

/// THE session composer in answer mode for `answering`'s field.
struct DecisionAnswerComposer: View {
    let model: DecisionModel
    let answering: DecisionAnswering
    /// The card's answer is out (its controls wait).
    let busy: Bool
    let onSubmit: (ChatCardAnswer) -> Void

    @State private var attach = SessionComposerAttach()
    @Environment(\.motion) private var motion
    private var drafts: DecisionDrafts { .shared }

    var body: some View {
        let draft = drafts.answerDraft(answering, model: model)
        let card = drafts.draft(model.id)
        let editor = draft.draftEditor
        let key = answering.key
        FloatingComposer(
            placeholder: DecisionCard.Copy.answerPlaceholder,
            open: true,
            collapsedLabel: DecisionCard.Copy.answerPlaceholder,
            collapsedIdentifier: "agent-composer-collapsed",
            onExpand: {}
        ) {
            SessionComposerCard(
                draft: draft,
                placeholder: DecisionCard.Copy.answerPlaceholder,
                controls: Self.controls,
                attach: $attach,
                sendEnabled: !busy,
                onReturn: send,
                onSend: send,
                onEscape: {
                    leave()
                    return true
                },
                fieldIdentifier: "agent-composer-field",
                answering: DecisionAnsweringChip(label: answering.label, onLeave: leave)
            )
        }
        .onAppear {
            draft.canSubmit = { [model] in model.kind != .question || model.questionAnswer(card) != nil }
        }
        // Typing (and a marker landing) writes the field into the card's
        // draft; a pick that clears the typed text (a single choice) clears
        // the field.
        .onChange(of: editor.plainText) { _, _ in drafts.attachments(model.id, sessionId: nil).write(key) }
        .onChange(of: model.fieldText(key, draft: card)) { _, next in
            if editor.plainText != next { editor.setPlainText(next) }
        }
        .task(id: answering.at) {
            editor.setFocused(editor.blocks.first?.id)
        }
    }

    /// composer-menu.json surface `answer`: the "+" holds Photo or file only,
    /// no ring, no Model / Account / Teams.
    private static let controls = SessionComposerFooter.Controls(
        modelValue: nil, agent: "", onPickModel: { _ in },
        usageFraction: nil, usageSeverity: .normal, onUsage: {},
        surface: .answer
    )

    /// SEND = the field's step action.
    private func send() {
        let card = drafts.draft(model.id)
        if model.kind == .question {
            guard !busy, let answer = model.questionAnswer(card) else { return }
            onSubmit(answer)
        } else if answering.key == DecisionAttachments.notesKey {
            leave()
        } else {
            leave()
            withAnimation(motion.standard) {
                drafts.steps[model.id] = DecisionCard.clamp(answering.step + 1, steps: model.steps.count)
            }
        }
    }

    private func leave() {
        drafts.leaveAnswer(model.id)
    }
}
