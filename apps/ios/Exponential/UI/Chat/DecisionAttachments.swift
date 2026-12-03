import ExpCore
import ExpUI
internal import ExponentialUIPrimitives
import PhotosUI
import SwiftUI
import UIKit

// #EXP-2324 (decision-card.json ATTACH, plan-card.json ANSWER ATTACHMENTS):
// a waiting card's answer takes pictures and files exactly like THE
// composer. Every answer TEXT field (a question's or a plan question's free
// text, Review's notes) is THE composer's caret-bearing field with a trailing
// ghost paperclip (Camera | Photos | File), a pasted image stages; files
// dropped on the card stage too. ONE strip per card (part of its draft,
// shared by the band's card and the plan page, never synced): THE composer's
// strip, its X dropping the image's marker from EVERY field. The decision
// uploads the strip (the composer's session upload) and sends the ids as the
// answer's `attachmentIds`.

/// One card's answer strip and the editors of its answer fields.
@MainActor
@Observable
final class DecisionAttachments: ComposerAttachmentStaging {
    typealias Attachment = PendingCommentAttachment

    nonisolated static let notesKey = "notes"
    nonisolated static func customKey(_ questionId: String) -> String { "custom:\(questionId)" }

    var pendingImages: [PendingSteerImage] = []
    var pendingFiles: [PendingSteerFile] = []
    /// The session the card lives in (the picks upload there).
    @ObservationIgnored var sessionId: String?
    /// The field a pick, paste or drop drops its marker into (nil = none:
    /// a drop on a step without a field stages without a marker).
    @ObservationIgnored var target: String?
    @ObservationIgnored private var editors: [String: IssueEditorModel] = [:]
    /// Each field's write-back into the card's draft (the picks' text).
    @ObservationIgnored private var writers: [String: (String) -> Void] = [:]

    var isEmpty: Bool { pendingImages.isEmpty && pendingFiles.isEmpty }
    var stripItems: [PendingStripItem] { PendingStripItem.steer(images: pendingImages, files: pendingFiles) }

    /// The field `key`'s editor, made once from the draft's text.
    func editor(_ key: String, text: String, write: @escaping (String) -> Void) -> IssueEditorModel {
        writers[key] = write
        if let editor = editors[key] { return editor }
        let editor = IssueEditorModel()
        if !text.isEmpty { editor.setPlainText(text) }
        editors[key] = editor
        return editor
    }

    /// A field's text changed (typed, or a marker landed): into the draft.
    func write(_ key: String) {
        guard let editor = editors[key] else { return }
        writers[key]?(editor.plainText)
    }

    // MARK: ComposerAttachmentStaging

    var stagingText: String { target.flatMap { editors[$0]?.plainText } ?? "" }
    var stagingCaret: Int? { target.flatMap { editors[$0]?.plainTextCaret } }

    func setStagingText(_ text: String, caret: Int) {
        guard let target, let editor = editors[target] else { return }
        editor.setPlainText(text, caret: caret)
        write(target)
    }

    var stagedImageIds: [UUID] { pendingImages.map(\.id) }
    var stagedFileCount: Int { pendingFiles.count }

    func appendStaged(_ picked: PendingCommentAttachment, as kind: ComposerAttachments.Kind) {
        switch kind {
        case .image:
            pendingImages.append(PendingSteerImage(
                data: picked.data, filename: picked.filename, contentType: picked.contentType, uploadedId: nil
            ))
        case .file:
            pendingFiles.append(PendingSteerFile(
                data: picked.data, filename: picked.filename, contentType: picked.contentType
            ))
        }
    }

    func removeStaged(id: UUID) {
        pendingImages.removeAll { $0.id == id }
        pendingFiles.removeAll { $0.id == id }
    }

    /// THE strip's X: an image's markers leave EVERY field of the card and
    /// the higher ones slide down; a file's leaves the text alone.
    func remove(id: UUID) {
        guard let position = stagedImageIds.firstIndex(of: id) else {
            removeStaged(id: id)
            return
        }
        let strip = attachmentStrip
        for (key, editor) in editors {
            let text = editor.plainText
            let dropped = ComposerAttachments.drop(
                strip: strip, at: position, text: text, caret: editor.plainTextCaret ?? (text as NSString).length
            )
            guard dropped.text != text else { continue }
            editor.setPlainText(dropped.text, caret: dropped.caret)
            write(key)
        }
        removeStaged(id: id)
    }

    /// Upload what is not up yet (the composer's session upload, stamps
    /// kept for a retry); the ids images first, then files, in strip order.
    func uploadAll(accountId: String, api: AttachmentsApi) async throws -> [String] {
        guard !isEmpty else { return [] }
        guard let sessionId else { throw DecisionAttachmentsError.noSession }
        for index in pendingImages.indices where pendingImages[index].uploadedId == nil {
            let image = pendingImages[index]
            let id = try await api.uploadSessionImage(
                accountId: accountId, sessionId: sessionId,
                data: image.data, filename: image.filename, contentType: image.contentType
            ).id
            if let at = pendingImages.firstIndex(where: { $0.id == image.id }) { pendingImages[at].uploadedId = id }
        }
        for index in pendingFiles.indices where pendingFiles[index].uploadedId == nil {
            let file = pendingFiles[index]
            let uploaded = try await api.uploadSessionImage(
                accountId: accountId, sessionId: sessionId,
                data: file.data, filename: file.filename, contentType: file.contentType
            )
            if let at = pendingFiles.firstIndex(where: { $0.id == file.id }) { pendingFiles[at].stamp(uploaded) }
        }
        return pendingImages.compactMap(\.uploadedId) + pendingFiles.compactMap(\.uploadedId)
    }

    /// The answer went out: the strip empties.
    func clear() {
        pendingImages = []
        pendingFiles = []
    }
}

enum DecisionAttachmentsError: Error {
    case noSession
}

extension ChatCardAnswer {
    /// THE answer path (`sessions.answer`): a decision first uploads its
    /// card's strip and carries the ids; a dismiss carries none. A failure
    /// throws (the caller's failure toast) and the strip stays.
    @MainActor
    func send(accountId: String, sessionsApi: SessionsApi, attachmentsApi: AttachmentsApi) async throws {
        if dismissed {
            try await sessionsApi.dismissCard(accountId: accountId, messageId: messageId)
            return
        }
        let staged = DecisionDrafts.shared.stagedAttachments(messageId)
        let attachmentIds = try await staged?.uploadAll(accountId: accountId, api: attachmentsApi) ?? []
        try await sessionsApi.answer(
            accountId: accountId, messageId: messageId, answer: answer, decision: decision,
            fresh: fresh, feedback: feedback, answers: answers, surfaceData: surfaceData,
            attachmentIds: attachmentIds
        )
        staged?.clear()
    }
}

/// An answer text field: THE composer's caret-bearing field in the field
/// chrome, the ghost paperclip trailing (Camera | Photos | File); a pasted
/// image stages at the caret.
struct DecisionAnswerField: View {
    let attachments: DecisionAttachments
    let key: String
    let text: String
    let placeholder: String
    let identifier: String
    var lines = 1
    let write: (String) -> Void

    @State private var menu = false
    @State private var photoPicker = false
    @State private var fileImporter = false
    @State private var camera = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var anchor: CGRect = .zero

    var body: some View {
        let editor = attachments.editor(key, text: text, write: write)
        HStack(alignment: .bottom, spacing: 6) {
            MarkdownComposerField(
                model: editor,
                placeholder: placeholder,
                onReturn: nil,
                onPasteImage: { image in
                    attachments.target = key
                    attachments.ingestPastedImage(image)
                },
                minHeight: CGFloat(PlanCard.Card.rowMinHeight) * CGFloat(max(1, lines)) - 8 * CGFloat(max(0, lines - 1)),
                maxHeight: 120,
                returnKeyType: .done
            )
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(identifier)
            GhostIconButton(
                AppIcons.uiAttach, accessibilityLabel: DecisionCard.Copy.attach,
                size: 24, glyphSize: 14, tint: DesignTokens.Palette.mutedForeground,
                enabled: !attachments.attachFull
            ) {
                attachments.target = key
                UIApplication.endEditing()
                var transaction = Transaction()
                transaction.disablesAnimations = true
                withTransaction(transaction) { menu = true }
            }
            .padding(.bottom, 4)
            .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { anchor = $0 }
            .accessibilityIdentifier(DecisionCard.TestIds.attach)
        }
        .padding(.leading, 4)
        .padding(.trailing, 4)
        .fieldChrome(
            fill: GlassTokens.fillCard,
            stroke: GlassTokens.strokeCard,
            focusedStroke: GlassTokens.strokeActive,
            strokeWidth: GlassTokens.hairline,
            radius: GlassTokens.fieldRadius,
            focused: editor.isEditing,
            strokeCentered: true
        )
        // Typing (and a marker landing) writes the field into the draft;
        // a pick that clears the typed text (a single choice) clears it here.
        .onChange(of: editor.plainText) { _, _ in attachments.write(key) }
        .onChange(of: text) { _, next in
            if editor.plainText != next, !editor.isEditing { editor.setPlainText(next) }
        }
        .steerAttachChoiceMenu(
            isPresented: $menu,
            anchor: anchor,
            onCamera: { camera = true },
            onPhoto: { photoPicker = true },
            onFile: { fileImporter = true }
        )
        .photosPicker(
            isPresented: $photoPicker,
            selection: $photoItems,
            maxSelectionCount: SteerImageMessage.maxImages,
            matching: .images
        )
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            Task {
                attachments.target = key
                await attachments.ingestPhotos(items)
                photoItems = []
            }
        }
        .background {
            Color.clear.systemCamera(isPresented: $camera) { image in
                attachments.target = key
                attachments.ingestPastedImage(image)
            }
        }
        .background {
            Color.clear.fileImporter(
                isPresented: $fileImporter, allowedContentTypes: [.item], allowsMultipleSelection: true
            ) { result in
                guard case let .success(urls) = result else { return }
                Task {
                    attachments.target = key
                    await attachments.ingestFiles(urls)
                }
            }
        }
    }
}

/// THE composer's strip for a card (drawn only while it holds something).
struct DecisionAttachmentStrip: View {
    let attachments: DecisionAttachments

    var body: some View {
        if !attachments.isEmpty {
            PendingAttachmentStrip(items: attachments.stripItems) { id in attachments.remove(id: id) }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(DecisionCard.TestIds.attachments)
        }
    }
}

/// A closed card's answer attachments, read-only: images as THE inline
/// thumbnails (a press opens the lightbox), files as THE file rows.
struct AnswerAttachmentsView: View {
    let attachments: [PlanCard.AnswerAttachment]
    var markdownContext: AgentMarkdownContext?

    var body: some View {
        let images = attachments.filter(\.image).map(\.id)
        let files = attachments.filter { !$0.image }
        if !attachments.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                if !images.isEmpty {
                    AgentMarkdownText(
                        text: SteerImageMessage.build(text: "", attachmentIds: images),
                        context: markdownContext,
                        hugsWidth: true
                    )
                }
                ForEach(files) { file in
                    SteerFileLinkRow(file: SteerImageMessage.File(id: file.id, name: file.name))
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("answer-attachments")
        }
    }
}

extension View {
    /// Files dropped on a waiting card stage into its strip (a marker in the
    /// current step's field, `field`); the card paints the drop state.
    func decisionFileDrop(_ attachments: DecisionAttachments, field: String?, enabled: Bool) -> some View {
        composerFileDrop(enabled: enabled) { urls in
            attachments.target = field
            await attachments.ingestFiles(urls)
        }
    }
}
