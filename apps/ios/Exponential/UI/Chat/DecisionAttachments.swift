import ExpCore
import ExpUI
internal import ExponentialUIPrimitives
import PhotosUI
import SwiftUI
import UIKit

// #EXP-2324 (decision-card.json ATTACH, plan-card.json ANSWER ATTACHMENTS):
// a waiting card's answer takes pictures and files exactly like THE
// composer. #EXP-2550: every answer TEXT field (a question's or a plan
// question's free text, Review's notes) is typed IN the card
// (`DecisionAnswerField`: a row that expands in place), whose paperclip and
// paste stage here; files dropped on the card stage too. ONE strip per card (part of its draft,
// shared by the band's card and the plan page, never synced): THE composer's
// strip, its X dropping the image's marker from EVERY field. The decision
// uploads the strip (the composer's session upload) and sends the ids as the
// answer's `attachmentIds`.

/// #EXP-2740 (annotation.json): a staged drawing: its source picture (`item`
/// = where it loads from on this client, to reopen it), the source's
/// pixels, the marks as sent and the viewer target it was drawn under.
struct DecisionAnnotation {
    let source: AnnotationSource
    let item: PictureViewerItem
    let width: Double
    let height: Double
    let marks: [AnnotationMark]
    let target: PictureAnnotateTarget
}

/// One card's answer strip and the editors of its answer fields.
@MainActor
@Observable
final class DecisionAttachments: ComposerAttachmentStaging {
    typealias Attachment = PendingCommentAttachment

    nonisolated static let notesKey = "notes"
    nonisolated static func customKey(_ questionId: String) -> String { "custom:\(questionId)" }

    var pendingImages: [PendingSteerImage] = []
    var pendingFiles: [PendingSteerFile] = []
    /// #EXP-2740: the strip's ANNOTATED images (by pending image id).
    var annotated: [UUID: DecisionAnnotation] = [:]
    /// A drawing's marker lands at the END of its field, not at the caret.
    @ObservationIgnored private var caretAtEnd = false
    /// The session the card lives in (the picks upload there).
    @ObservationIgnored var sessionId: String?
    /// The field a pick, paste or drop drops its marker into (nil = none:
    /// a drop on a step without a field stages without a marker).
    @ObservationIgnored var target: String?
    @ObservationIgnored private var editors: [String: IssueEditorModel] = [:]
    /// Each field's write-back into the card's draft (the picks' text).
    @ObservationIgnored private var writers: [String: (String) -> Void] = [:]

    var isEmpty: Bool { pendingImages.isEmpty && pendingFiles.isEmpty }
    /// One of the card's fields has the focus.
    var focused: Bool { editors.values.contains(where: \.isEditing) }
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

    /// #EXP-2324: the answer keeps its own caps (plan-card.json
    /// `answerAttachmentsCaps`, the server's answer check), not the
    /// composer's shared `maxAttachments`.
    var attachmentKindCaps: ComposerAttachments.KindCaps? {
        ComposerAttachments.KindCaps(
            images: PlanCard.AnswerAttachmentsCaps.images,
            files: PlanCard.AnswerAttachmentsCaps.files,
            toast: PlanCard.Copy.answerAttachmentsLimit
        )
    }

    var stagingText: String { target.flatMap { editors[$0]?.plainText } ?? "" }
    var stagingCaret: Int? { caretAtEnd ? nil : target.flatMap { editors[$0]?.plainTextCaret } }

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
        annotated[id] = nil
    }

    // MARK: #EXP-2740 annotated entries

    /// The staged drawing on `source` (an attachment id), if any.
    func annotation(source: String) -> DecisionAnnotation? {
        annotated.values.first { $0.source.attachmentId == source }
    }

    /// Add to answer: a drawing on a source that already has an entry
    /// REPLACES it in place (same position, same marker); else it stages as
    /// a new image (THE caps and toasts) with its marker at the end of
    /// `field` (none when nil).
    func stageAnnotated(png: Data, entry: DecisionAnnotation, field: String?) {
        let name = "\(entry.source.label.map(Self.fileStem) ?? "annotated").png"
        if let existing = annotated.first(where: { $0.value.source.attachmentId == entry.source.attachmentId })?.key,
           let index = pendingImages.firstIndex(where: { $0.id == existing }) {
            let image = PendingSteerImage(data: png, filename: name, contentType: "image/png", uploadedId: nil)
            pendingImages[index] = image
            annotated[existing] = nil
            annotated[image.id] = entry
            return
        }
        let before = Set(pendingImages.map(\.id))
        target = field
        caretAtEnd = true
        stageAttachments([.image(PendingCommentAttachment(data: png, filename: name, contentType: "image/png"))])
        caretAtEnd = false
        if let added = pendingImages.first(where: { !before.contains($0.id) }) { annotated[added.id] = entry }
    }

    private static func fileStem(_ label: String) -> String {
        let stem = label.unicodeScalars.map { CharacterSet.alphanumerics.contains($0) || $0 == "-" ? String($0) : "-" }.joined()
        return stem.isEmpty ? "annotated" : stem
    }

    /// The decision's `annotations` once the strip is up (each PNG's id).
    var uploadedAnnotations: [Annotation] {
        pendingImages.compactMap { image in
            guard let entry = annotated[image.id], let id = image.uploadedId else { return nil }
            return Annotation(
                attachmentId: id, source: entry.source, width: entry.width, height: entry.height, marks: entry.marks
            )
        }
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
        annotated = [:]
    }
}

enum DecisionAttachmentsError: Error {
    case noSession
}

extension ChatCardAnswer {
    /// THE answer path (`sessions.answer`, through THE answer outbox): a
    /// decision first uploads its card's strip and carries the ids; a dismiss
    /// carries none. A failure throws (the caller's failure toast) and the
    /// strip stays. #EXP-2937: false = kept on the device (the outbox locks
    /// the card and says so).
    @MainActor
    @discardableResult
    func send(accountId: String, attachmentsApi: AttachmentsApi) async throws -> Bool {
        if dismissed {
            return try await AnswerOutbox.shared.answer(accountId: accountId, .dismiss(messageId: messageId)) == .sent
        }
        let staged = DecisionDrafts.shared.stagedAttachments(messageId)
        let attachmentIds = try await staged?.uploadAll(accountId: accountId, api: attachmentsApi) ?? []
        let result = try await AnswerOutbox.shared.answer(accountId: accountId, CardAnswer(
            messageId: messageId, answer: answer, decision: decision,
            fresh: fresh, feedback: feedback, answers: answers, surfaceData: surfaceData,
            attachmentIds: attachmentIds,
            annotations: staged?.uploadedAnnotations ?? []
        ))
        guard result == .sent else { return false }
        staged?.clear()
        return true
    }
}

/// #EXP-2550 INLINE ANSWER FIELD (decision-card.json): an answer text field
/// IN the card. At rest the one-line row (`DecisionAnswerFieldBox`); a tap
/// expands it in place (`layout.fieldExpandMs`, reduce motion: none) into
/// THE composer's caret-bearing field (`fieldMinLines`...`fieldMaxLines`,
/// then it scrolls) with the ghost paperclip bottom-right (Camera | Photos |
/// File), a pasted image staging at the caret. Return = a newline. On blur
/// an EMPTY field collapses; one holding text stays open while its step is
/// shown. Focus scrolls it into view (`decisionRevealField`).
struct DecisionAnswerField: View {
    let attachments: DecisionAttachments
    /// false = text only: no paperclip, no pasted picture.
    var takesFiles = true
    let key: String
    let text: String
    let placeholder: String
    let write: (String) -> Void

    @State private var expanded = false
    @State private var menu = false
    @State private var photoPicker = false
    @State private var fileImporter = false
    @State private var camera = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var anchor: CGRect = .zero
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.decisionRevealField) private var reveal

    /// One line of THE composer field's text (its font + leading).
    private static var line: CGFloat { MarkdownStyle.bodyFont.lineHeight + MarkdownStyle.editorLeading }
    private static var insets: CGFloat { 2 * MarkdownStyle.tableCellPadY }

    var body: some View {
        let editor = attachments.editor(key, text: text, write: write)
        DecisionAnswerFieldBox(
            text: text,
            placeholder: placeholder,
            expanded: expanded,
            focused: editor.isEditing,
            onExpand: { expand(editor) }
        ) {
            MarkdownComposerField(
                model: editor,
                placeholder: placeholder,
                // Return = a newline (the field stays ONE block).
                onReturn: { newline(editor) },
                onPasteImage: { image in
                    guard takesFiles else { return }
                    attachments.target = key
                    attachments.ingestPastedImage(image)
                },
                minHeight: Self.line * CGFloat(DecisionCard.Layout.fieldMinLines) + Self.insets,
                maxHeight: Self.line * CGFloat(DecisionCard.Layout.fieldMaxLines) + Self.insets,
                returnKeyType: .default
            )
        } trailing: {
            if takesFiles {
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
                .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { anchor = $0 }
                .accessibilityIdentifier(DecisionCard.TestIds.attach)
            }
        }
        .id(key)
        // Typing (and a marker landing) writes the field into the draft;
        // a pick that clears the typed text (a single choice) clears it here.
        .onChange(of: editor.plainText) { _, _ in attachments.write(key) }
        .onChange(of: text) { _, next in
            if editor.plainText != next, !editor.isEditing { editor.setPlainText(next) }
        }
        .onChange(of: editor.isEditing) { _, editing in
            if editing {
                if !expanded { setExpanded(true) }
                revealSoon()
            } else if !menu, !photoPicker, !fileImporter, !camera,
                      editor.plainText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                // An EMPTY field collapses on blur (the picker's own blur keeps it).
                setExpanded(false)
            }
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
            // The answer's image room (≥ 1: 0 = no limit).
            maxSelectionCount: max(1, attachments.attachmentRoom),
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

    private func setExpanded(_ next: Bool) {
        withAnimation(DecisionAnswerFieldBox<EmptyView, EmptyView>.animation(reduceMotion: reduceMotion)) {
            expanded = next
        }
    }

    /// A tap on the row: expand in place, the caret at the end, keyboard up.
    private func expand(_ editor: IssueEditorModel) {
        setExpanded(true)
        Task { @MainActor in
            await Task.yield()
            editor.setFocused(editor.blocks.first?.id)
        }
    }

    private func newline(_ editor: IssueEditorModel) {
        let text = editor.plainText
        let caret = min(editor.plainTextCaret ?? (text as NSString).length, (text as NSString).length)
        editor.setPlainText((text as NSString).replacingCharacters(in: NSRange(location: caret, length: 0), with: "\n"), caret: caret + 1)
        revealSoon()
    }

    /// Scroll the field into view now and once the keyboard (and the
    /// expand) has settled.
    private func revealSoon() {
        guard let reveal else { return }
        let id = key
        reveal(id)
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(Int(DecisionCard.Layout.fieldExpandMs) + 250))
            reveal(id)
        }
    }
}

/// THE composer's strip for a card (drawn only while it holds something).
/// #EXP-2740: an annotated picture wears the badge; pressed, it reopens the
/// viewer in annotate mode with its marks; a plain picture opens the viewer.
struct DecisionAttachmentStrip: View {
    let attachments: DecisionAttachments

    @State private var viewer: PictureViewerSet?

    var body: some View {
        if !attachments.isEmpty {
            PendingAttachmentStrip(
                items: attachments.stripItems,
                badged: Set(attachments.annotated.keys),
                onOpen: open
            ) { id in attachments.remove(id: id) }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier(DecisionCard.TestIds.attachments)
                .pictureViewer($viewer)
        }
    }

    private func open(_ id: UUID) {
        if let entry = attachments.annotated[id] {
            var target = entry.target
            target.start = entry.marks
            viewer = PictureViewerSet(items: [entry.item], annotate: target)
        } else if let image = attachments.pendingImages.first(where: { $0.id == id }) {
            viewer = PictureViewerSet(items: [
                PictureViewerItem(id: id.uuidString, src: "", label: image.filename, data: image.data),
            ])
        }
    }
}

/// A closed card's answer attachments, read-only: images as THE inline
/// thumbnails (a press opens the lightbox), files as THE file rows.
struct AnswerAttachmentsView: View {
    let attachments: [PlanCard.AnswerAttachment]
    /// #EXP-2740: the answer's annotated pictures (thumbnail + badge + notes).
    var annotations: [Annotation] = []
    var markdownContext: AgentMarkdownContext?

    var body: some View {
        let drawn = annotations.filter { annotation in attachments.contains { $0.image && $0.id == annotation.attachmentId } }
        let images = attachments.filter(\.image).map(\.id).filter { id in !drawn.contains { $0.attachmentId == id } }
        let files = attachments.filter { !$0.image }
        if !attachments.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(drawn, id: \.attachmentId) { annotation in
                    ClosedAnnotationRow(annotation: annotation)
                }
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

/// #EXP-2740 CLOSED CARD: an annotated picture's thumbnail (THE answer
/// thumbnail with its badge; a press opens the viewer) beside its notes.
private struct ClosedAnnotationRow: View {
    let annotation: Annotation

    @State private var viewer: PictureViewerSet?

    var body: some View {
        let side = CGFloat(Annotations.Layout.closedThumb)
        HStack(alignment: .top, spacing: 8) {
            Button {
                let src = "/api/attachments/\(annotation.attachmentId)"
                viewer = PictureViewerSet(items: [PictureViewerItem(id: annotation.attachmentId, src: src, label: annotation.source.label ?? "")])
            } label: {
                PlanCardPicture(attachmentId: annotation.attachmentId)
                    .frame(width: side, height: side * annotation.height / max(1, annotation.width))
                    .background(Color.ink(0.06))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .overlay(alignment: .bottomLeading) { AnnotationBadge().padding(4) }
            }
            .buttonStyle(.plain)
            let notes = annotation.marks.compactMap { mark -> (n: Int, color: String, text: String)? in
                if case let .note(color, n, _, text) = mark { return (n, color, text) }
                return nil
            }
            if !notes.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(notes, id: \.n) { note in
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Text("\(note.n)")
                                .font(.exp(size: 11, weight: .semibold))
                                .foregroundStyle(Color(AnnotationDrawing.color(Annotations.swatch(note.color).hex)))
                            Text(note.text)
                                .font(.exp(size: 11))
                                .foregroundStyle(DesignTokens.Palette.foreground)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
        .pictureViewer($viewer)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Annotations.TestIds.closed)
    }
}

/// #EXP-2740: THE annotated badge (`layout.badge`, `icons.annotate`).
struct AnnotationBadge: View {
    var body: some View {
        AppIcon(AppIcons.annotate, size: 12, weight: .medium)
            .foregroundStyle(.white)
            .frame(width: CGFloat(Annotations.Layout.badge), height: CGFloat(Annotations.Layout.badge))
            .background(Color.black.opacity(0.7), in: RoundedRectangle(cornerRadius: 6))
            .accessibilityIdentifier(Annotations.TestIds.badge)
    }
}
