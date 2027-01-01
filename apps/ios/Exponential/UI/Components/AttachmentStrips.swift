import ExpUI
import ExpCore
import PhotosUI
import QuickLook
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// EXP-554 — the shared attachment strips.
//
// Two shapes, one look. The PENDING strip is what a composer shows for things
// picked but not sent yet (the steer composer's original 64pt tile + black
// circle X, generalized to non-image files); the READ strip is what a posted
// comment shows below its body, driven straight off the synced `attachments`
// rows whose `comment_id` points at that comment.
//
// Comment attachments are NEVER inlined into the markdown body — that is the
// whole point of EXP-554. The bytes go up through the existing REST route
// (everything, images included, posts to /api/issues/{id}/files) and the ids
// are handed to `comments.create`/`comments.update`.

// MARK: - Pending model

/// One item queued in a comment composer. `uploadedId` is stamped the moment
/// its upload lands, so a mid-batch failure (or a rejected `comments.create`)
/// never re-uploads what already made it — the same retry contract
/// `PendingSteerImage` has for steering.
struct PendingCommentAttachment: Identifiable, Equatable, Sendable {
    let id: UUID
    let data: Data
    let filename: String
    let contentType: String
    var uploadedId: String?
    // EXP-824: a normalised video's poster + probed size/length (nil on
    // images and files), sent beside the bytes as `MediaUploadParts`.
    var poster: Data?
    var width: Int?
    var height: Int?
    var durationMs: Int?

    init(
        id: UUID = UUID(),
        data: Data,
        filename: String,
        contentType: String,
        uploadedId: String? = nil,
        poster: Data? = nil,
        width: Int? = nil,
        height: Int? = nil,
        durationMs: Int? = nil
    ) {
        self.id = id
        self.data = data
        self.filename = filename
        self.contentType = contentType
        self.uploadedId = uploadedId
        self.poster = poster
        self.width = width
        self.height = height
        self.durationMs = durationMs
    }

    /// The editor's queued form, mapped onto the comment strip's.
    init(_ pending: PendingImage) {
        self.init(
            data: pending.data,
            filename: pending.filename,
            contentType: pending.contentType,
            poster: pending.poster,
            width: pending.width,
            height: pending.height,
            durationMs: pending.durationMs
        )
    }

    var mediaUploadParts: MediaUploadParts? {
        guard AttachmentFiles.isInlineMedia(contentType: contentType) else { return nil }
        return MediaUploadParts(poster: poster, width: width, height: height, durationMs: durationMs)
    }
}

/// What the pending strip needs from a queued item. Derived, not stored: the
/// inline-image rule is a shared contract constant (`AttachmentFiles`), so a
/// tile and the upload route it takes can never disagree.
protocol PendingAttachmentItem: Identifiable where ID == UUID {
    var data: Data { get }
    var filename: String { get }
    var contentType: String { get }
    /// EXP-824: a queued video's poster frame; nil for everything else.
    var poster: Data? { get }
    var durationMs: Int? { get }
    /// Requirements (not just extension members) so a steer FILE can opt
    /// out: whatever its type, it is a file tile, never an inline preview.
    var isImage: Bool { get }
    var isVideo: Bool { get }
}

extension PendingAttachmentItem {
    var poster: Data? { nil }
    var durationMs: Int? { nil }
    var isImage: Bool { AttachmentFiles.isInlineImage(contentType: contentType) }
    var isVideo: Bool { AttachmentFiles.isInlineVideo(contentType: contentType) }
}

extension PendingCommentAttachment: PendingAttachmentItem {}
extension PendingSteerImage: PendingAttachmentItem {}

/// Wave D: a steer/start FILE always draws the Files-section file tile.
extension PendingSteerFile: PendingAttachmentItem {
    var isImage: Bool { false }
    var isVideo: Bool { false }
}

/// One tile of a mixed strip (the steer + launch composers queue images and
/// files in two lists, drawn as ONE strip: images first, then files).
struct PendingStripItem: PendingAttachmentItem {
    let id: UUID
    let data: Data
    let filename: String
    let contentType: String
    let isImage: Bool
    let isVideo: Bool

    init(_ item: some PendingAttachmentItem) {
        id = item.id
        data = item.data
        filename = item.filename
        contentType = item.contentType
        isImage = item.isImage
        isVideo = item.isVideo
    }

    static func steer(images: [PendingSteerImage], files: [PendingSteerFile]) -> [PendingStripItem] {
        images.map(PendingStripItem.init) + files.map(PendingStripItem.init)
    }
}

// MARK: - The "Add file or image" sub-choice (wave D, iOS only)

/// EXP-1635 (composer-menu.json `addFile.phoneChoices`, the same glass menu
/// ×3 on phones): Camera (the system camera, one shot; only with `onCamera`
/// on a device that has one) | Photos (the photo picker, many) | File
/// (`fileImporter(.item)`, many). Floats from `anchor` (the trigger's global
/// frame).
struct SteerAttachChoiceMenu: ViewModifier {
    @Binding var isPresented: Bool
    let anchor: CGRect
    let onCamera: (() -> Void)?
    let onPhoto: () -> Void
    let onFile: () -> Void

    func body(content: Content) -> some View {
        content.glassMenuOverlay(isPresented: $isPresented, anchor: anchor) {
            if let onCamera, SystemCamera.isAvailable {
                GlassMenuItem(ComposerMenu.AddFileChoice.camera.label, icon: AppIcons.uiCamera) { Self.afterDismiss(onCamera) }
                    .accessibilityIdentifier("composer-attach-camera")
            }
            GlassMenuItem(ComposerMenu.AddFileChoice.photos.label, icon: AppIcons.uiPhotos) { Self.afterDismiss(onPhoto) }
                .accessibilityIdentifier("composer-attach-photo")
            GlassMenuItem(ComposerMenu.AddFileChoice.file.label, icon: AppIcons.uiFile) { Self.afterDismiss(onFile) }
                .accessibilityIdentifier("composer-attach-file")
        }
    }

    /// The menu rides a full-screen cover; a picker presented in the same
    /// beat as its dismissal is dropped, so the pick lands a beat later.
    private static func afterDismiss(_ action: @escaping () -> Void) {
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            action()
        }
    }
}

extension View {
    func steerAttachChoiceMenu(
        isPresented: Binding<Bool>,
        anchor: CGRect,
        onCamera: (() -> Void)? = nil,
        onPhoto: @escaping () -> Void,
        onFile: @escaping () -> Void
    ) -> some View {
        modifier(SteerAttachChoiceMenu(
            isPresented: isPresented, anchor: anchor, onCamera: onCamera, onPhoto: onPhoto, onFile: onFile
        ))
    }

    /// EXP-1635: the system camera, one shot; the photo lands in `onCapture`.
    func systemCamera(isPresented: Binding<Bool>, onCapture: @escaping (UIImage) -> Void) -> some View {
        fullScreenCover(isPresented: isPresented) {
            SystemCamera(onCapture: onCapture)
                .ignoresSafeArea()
        }
    }
}

// MARK: - The system camera (EXP-1635)

/// `UIImagePickerController` on `.camera`: one shot, then it closes. No
/// SwiftUI camera exists; the picker's own UI (and its permission prompt,
/// `NSCameraUsageDescription`) is the whole screen.
struct SystemCamera: UIViewControllerRepresentable {
    let onCapture: (UIImage) -> Void

    @Environment(\.dismiss) private var dismiss

    /// A simulator has no camera: `-uiTestingCameraRow` forces the row for
    /// the capture specimen.
    static var isAvailable: Bool {
        UIImagePickerController.isSourceTypeAvailable(.camera)
            || ProcessInfo.processInfo.arguments.contains("-uiTestingCameraRow")
    }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        if UIImagePickerController.isSourceTypeAvailable(.camera) { picker.sourceType = .camera }
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ uiViewController: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        private let parent: SystemCamera

        init(_ parent: SystemCamera) { self.parent = parent }

        func imagePickerController(
            _ picker: UIImagePickerController,
            didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
        ) {
            if let image = info[.originalImage] as? UIImage { parent.onCapture(image) }
            parent.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            parent.dismiss()
        }
    }
}

// MARK: - A steered message's file line (wave D)

/// A sent steer/start message's `[<filename>](/api/attachments/<id>)` line,
/// drawn as the comment's file row (glyph + name, tap = Quick Look
/// over a temp download) — never a broken image. Session files are not
/// synced rows, so the glyph reads the filename's extension.
/// #EXP-2969: an encrypted file opens through `SealedFilePresenter`; an
/// encrypted video with a first picture is drawn as that picture.
struct SteerFileLinkRow: View {
    let file: SteerImageMessage.File

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster
    @State private var previewURL: URL?
    @State private var downloading = false
    @State private var poster: UIImage?
    @State private var opening: Task<Void, Never>?

    private var sealed: Bool { SealedFileRef.isSealed(file.id) }

    private var contentType: String {
        AttachmentFiles.canonicalContentType(
            UTType(filenameExtension: (file.name as NSString).pathExtension)?.preferredMIMEType
        )
    }

    var body: some View {
        if sealed, let hint = SealedFileHints.shared.hint(file.id), hint.hasPoster {
            video(hint)
        } else {
            row
        }
    }

    private func video(_ hint: SealedFileHints.Hint) -> some View {
        let size = SealedPictures.size(AttachmentLinks.pathPrefix + file.id, baseURL: nil)
        return Button {
            open()
        } label: {
            VideoPosterTile(
                poster: poster, aspectRatio: size.map { $0.width / $0.height } ?? 16 / 9,
                durationMs: hint.durationMs, dimmed: downloading
            )
            .frame(maxHeight: AppMarkdownStyle.chatImageMaxHeight, alignment: .leading)
            .overlay { if downloading { InlineSpinner(size: InlineSpinner.regular, color: .white) } }
            .clipShape(RoundedRectangle(cornerRadius: GlassTokens.fieldRadius))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(file.name)
        .accessibilityIdentifier("steer-file-\(file.id)")
        .onDisappear { opening?.cancel() }
        .task(id: file.id) {
            poster = try? await SealedPictures.image(SealedFileRef(id: file.id, poster: true), accountId: accountId)
        }
    }

    private var row: some View {
        Button {
            open()
        } label: {
            HStack(spacing: 8) {
                Image(systemName: AttachmentFiles.sfSymbolName(forContentType: contentType))
                    .font(.exp(size: 13))
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(file.name)
                    .font(.expCaption)
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if downloading {
                    InlineSpinner(size: InlineSpinner.compact, color: .ink)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .glassRow()
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(file.name)
        .accessibilityIdentifier("steer-file-\(file.id)")
        .quickLookPreview($previewURL)
        .onDisappear { opening?.cancel() }
    }

    private func open() {
        guard !downloading else { return }
        downloading = true
        if sealed {
            opening = Task {
                defer { downloading = false }
                await SealedFilePresenter.open(file.id, accountId: accountId, deps: deps, toaster: toaster)
            }
            return
        }
        Task {
            defer { downloading = false }
            let directory = FileManager.default.temporaryDirectory
                .appendingPathComponent("attachments", isDirectory: true)
                .appendingPathComponent(file.id, isDirectory: true)
            let destination = directory
                .appendingPathComponent(AttachmentFiles.sanitizedFilename(file.name))
            if !FileManager.default.fileExists(atPath: destination.path) {
                // A failed download (401, offline, a full disk) says so
                // instead of a silent no-op tap; a file that is gone (404)
                // says that.
                let data: Data
                do {
                    data = try await deps.attachmentsApi.download(
                        accountId: accountId, relativeUrl: "/api/attachments/\(file.id)"
                    )
                } catch AttachmentsError.httpError(404, _) {
                    toaster.error(AttachmentFiles.goneMessage)
                    return
                } catch {
                    toaster.error(FeedbackStates.Errors.title(verb: "download", thing: "the file"))
                    return
                }
                try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                guard (try? data.write(to: destination, options: .atomic)) != nil else {
                    toaster.error(FeedbackStates.Errors.title(verb: "download", thing: "the file"))
                    return
                }
            }
            previewURL = destination
        }
    }
}

// MARK: - Pending strip

/// The composer strip: 64pt tiles with a remove overlay. Images center-crop;
/// everything else gets a type glyph and a truncated name. Extracted verbatim
/// from `AgentSessionView.pendingImageStrip` (EXP-511) so steering and comments
/// queue attachments through one look.
struct PendingAttachmentStrip<Item: PendingAttachmentItem>: View {
    let items: [Item]
    /// #EXP-2740: the tiles wearing THE annotated badge.
    var badged: Set<UUID> = []
    /// #EXP-2740: a press on an image tile (nil = inert).
    var onOpen: ((UUID) -> Void)? = nil
    let onRemove: (UUID) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(items) { item in
                    ZStack(alignment: .topTrailing) {
                        tile(item)
                            .overlay(alignment: .bottomLeading) {
                                if badged.contains(item.id) { AnnotationBadge().padding(4) }
                            }
                            .onTapGesture { if item.isImage { onOpen?(item.id) } }
                        Button {
                            onRemove(item.id)
                        } label: {
                            AppIcon(AppIcons.uiClose, size: 10, weight: .semibold)
                                .foregroundStyle(.white)
                                .frame(width: 20, height: 20)
                                .background(Circle().fill(Color.black.opacity(0.6)))
                        }
                        .buttonStyle(.plain)
                        .padding(2)
                        .accessibilityLabel("Remove attachment")
                    }
                }
            }
            .padding(.vertical, 2)
        }
    }

    @ViewBuilder
    private func tile(_ item: Item) -> some View {
        if item.isImage, let uiImage = UIImage(data: item.data) {
            Image(uiImage: uiImage)
                .resizable()
                .scaledToFill()
                .frame(width: 64, height: 64)
                .clipShape(RoundedRectangle(cornerRadius: 8))
        } else if item.isVideo {
            // EXP-824: the poster crop with a play glyph and the duration.
            ZStack {
                if let poster = item.poster.flatMap(UIImage.init(data:)) {
                    Image(uiImage: poster)
                        .resizable()
                        .scaledToFill()
                } else {
                    Color.ink(0.06)
                }
                MediaPlayGlyph(size: 26)
            }
            .frame(width: 64, height: 64)
            .overlay(alignment: .bottomTrailing) {
                if let durationMs = item.durationMs, durationMs > 0 {
                    Text(MediaDuration.format(ms: durationMs))
                        .font(.exp(size: 9, weight: .medium).monospacedDigit())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 4)
                        .padding(.vertical, 2)
                        .background(.black.opacity(0.6), in: Capsule())
                        .padding(3)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 8))
        } else {
            AttachmentFileTile(filename: item.filename, contentType: item.contentType)
        }
    }
}

/// A non-image tile: SF-symbol type glyph over a truncated filename, squared to
/// the same 64pt box the image thumbs use so a mixed strip stays on one rhythm.
/// The glyph is deliberately an SF Symbol, not a registry icon — the shared
/// Lucide registry carries no file-type glyphs (see `AttachmentFiles`).
struct AttachmentFileTile: View {
    let filename: String
    let contentType: String

    var body: some View {
        VStack(spacing: 4) {
            Image(systemName: AttachmentFiles.sfSymbolName(forContentType: contentType))
                .font(.exp(size: 18))
                .foregroundStyle(.ink(TextOpacity.secondary))
            Text(filename)
                .font(.exp(size: 9))
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .lineLimit(1)
                .truncationMode(.middle)
                .padding(.horizontal, 4)
        }
        .frame(width: 64, height: 64)
        .background(Color.ink(0.06))
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8).stroke(Color.ink(0.1), lineWidth: 0.5)
        )
    }
}

// MARK: - Posted-comment strip

/// The read side: a comment's linked attachments. Images render as LARGE
/// inline tiles stacked vertically (EXP-723 activity redesign — a comment's
/// screenshot is usually its point, and a 64pt crop showed none of it);
/// everything else stays a chip. An image taps through to THE picture viewer
/// (EXP-1586, zoomable, over the comment's images); a chip to Quick Look over
/// the same download-to-temp path the Files section uses; EXP-1003: a markdown chip
/// opens the in-app `AttachmentMarkdownPreviewSheet` instead, whose Download
/// is the save route. Passing `onRemove` turns it
/// into the edit-mode strip (an X on every tile — removals become permanent
/// when the edit saves).
struct CommentAttachmentsStrip: View {
    let attachments: [AttachmentEntity]
    var onRemove: ((String) -> Void)?

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId

    @State private var previewURL: URL?
    @State private var downloadingId: String?
    /// EXP-1586: the open picture viewer, nil when closed.
    @State private var viewer: PictureViewerSet?
    /// EXP-1003: the markdown chip shown in the in-app preview sheet.
    @State private var markdownPreview: AttachmentEntity?

    private var images: [AttachmentEntity] {
        attachments.filter { AttachmentFiles.isInlineImage(contentType: $0.contentType) }
    }

    /// EXP-824: video/audio rows get their own inline player tile.
    private var media: [AttachmentEntity] {
        attachments.filter { AttachmentFiles.isInlineMedia(contentType: $0.contentType) }
    }

    private var files: [AttachmentEntity] {
        attachments.filter { AttachmentFiles.isFile(contentType: $0.contentType) }
    }

    var body: some View {
        if !attachments.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                if !images.isEmpty || !media.isEmpty {
                    VStack(spacing: 8) {
                        ForEach(images) { attachment in
                            imageTile(attachment)
                        }
                        ForEach(media) { attachment in
                            mediaTile(attachment)
                        }
                    }
                }
                ForEach(files) { attachment in
                    fileChip(attachment)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .quickLookPreview($previewURL)
            .pictureViewer($viewer)
            .sheet(item: $markdownPreview) { attachment in
                AttachmentMarkdownPreviewSheet(attachment: attachment)
            }
        }
    }

    // MARK: - Rows

    /// EXP-824: a comment's video plays inline (poster + play + duration,
    /// fullscreen through the player's own control); audio is a player row.
    /// Same views the description's media blocks use.
    @ViewBuilder
    private func mediaTile(_ attachment: AttachmentEntity) -> some View {
        let info = AttachmentMediaInfo(attachment)
        ZStack(alignment: .topTrailing) {
            if info.isVideo {
                InlineVideoPlayerView(
                    attachmentId: attachment.id,
                    url: attachment.url,
                    info: info,
                    baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                    accountId: accountId,
                    httpClient: deps.httpClient,
                    maxHeight: 480
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8)
                        .stroke(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
                )
            } else {
                InlineAudioPlayerView(
                    url: attachment.url,
                    label: attachment.filename,
                    info: info,
                    baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                    accountId: accountId
                )
            }
            removeButton(attachment)
        }
        .accessibilityLabel(attachment.filename)
    }

    private func imageTile(_ attachment: AttachmentEntity) -> some View {
        ZStack(alignment: .topTrailing) {
            LargeAttachmentImage(
                attachment: attachment,
                baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                accountId: accountId,
                httpClient: deps.httpClient
            ) {
                let items = images.map { PictureViewerItem(id: $0.id, src: $0.url, label: $0.filename) }
                viewer = PictureViewerSet(items: items, start: images.firstIndex { $0.id == attachment.id } ?? 0)
            }
            .accessibilityLabel(attachment.filename)
            removeButton(attachment)
        }
    }

    private func fileChip(_ attachment: AttachmentEntity) -> some View {
        HStack(spacing: 8) {
            Button {
                if AttachmentFiles.isMarkdown(
                    contentType: attachment.contentType,
                    filename: attachment.filename
                ) {
                    markdownPreview = attachment
                } else {
                    preview(attachment)
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: AttachmentFiles.sfSymbolName(forContentType: attachment.contentType))
                        .font(.exp(size: 13))
                        .foregroundStyle(.ink(TextOpacity.secondary))
                    Text(attachment.filename)
                        .font(.expCaption)
                        .foregroundStyle(.ink)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text(Int64(attachment.sizeBytes).formatted(.byteCount(style: .file)))
                        .font(.expCaption2)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                    if downloadingId == attachment.id {
                        InlineSpinner(size: InlineSpinner.compact, color: .ink)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .glassRow()
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if onRemove != nil {
                Button {
                    onRemove?(attachment.id)
                } label: {
                    AppIcon(AppIcons.uiClose, size: 11, weight: .semibold)
                        .foregroundStyle(.ink(TextOpacity.secondary))
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Remove attachment")
            }
        }
    }

    @ViewBuilder
    private func removeButton(_ attachment: AttachmentEntity) -> some View {
        if onRemove != nil {
            Button {
                onRemove?(attachment.id)
            } label: {
                AppIcon(AppIcons.uiClose, size: 10, weight: .semibold)
                    .foregroundStyle(.white)
                    .frame(width: 20, height: 20)
                    .background(Circle().fill(Color.black.opacity(0.6)))
            }
            .buttonStyle(.plain)
            .padding(2)
            .accessibilityLabel("Remove attachment")
        }
    }

    // MARK: - Quick Look

    /// Same contract as `IssueDetailViewModel.downloadForPreview`: the bytes land
    /// in a per-attachment temp folder and are reused on a second tap.
    private func preview(_ attachment: AttachmentEntity) {
        guard downloadingId == nil else { return }
        downloadingId = attachment.id
        Task {
            let url = await download(attachment)
            downloadingId = nil
            if let url { previewURL = url }
        }
    }

    private func download(_ attachment: AttachmentEntity) async -> URL? {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("attachments", isDirectory: true)
            .appendingPathComponent(attachment.id, isDirectory: true)
        let destination = directory
            .appendingPathComponent(AttachmentFiles.sanitizedFilename(attachment.filename))
        if FileManager.default.fileExists(atPath: destination.path) { return destination }
        do {
            let data = try await deps.attachmentsApi.download(
                accountId: accountId,
                relativeUrl: attachment.url
            )
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try data.write(to: destination, options: .atomic)
            return destination
        } catch {
            return nil
        }
    }
}

/// A posted comment's image, full column width (EXP-723): the placeholder
/// holds the attachment's PROBED aspect ratio so the row never jumps when the
/// bytes land, and the tile is bounded at 480pt tall like every other client.
/// Same loader (and process cache) as the thumb below.
private struct LargeAttachmentImage: View {
    let attachment: AttachmentEntity
    let baseURL: URL?
    let accountId: String
    let httpClient: HTTPClient?
    /// A tap opens THE picture viewer.
    let onOpen: () -> Void

    @State private var image: UIImage?

    private var loader: AttachmentImageLoader {
        AttachmentImageLoader(baseURL: baseURL, accountId: accountId, httpClient: httpClient, pendingImages: [:])
    }

    /// Probed dimensions when the server has them; a neutral 4:3 otherwise.
    private var aspectRatio: CGFloat {
        guard let width = attachment.width, let height = attachment.height,
              width > 0, height > 0 else { return 4.0 / 3.0 }
        return CGFloat(width) / CGFloat(height)
    }

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
            } else {
                Color.ink(0.06)
                    .aspectRatio(aspectRatio, contentMode: .fit)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: 480)
        .clipShape(RoundedRectangle(cornerRadius: GlassTokens.fieldRadius))
        .overlay(
            RoundedRectangle(cornerRadius: GlassTokens.fieldRadius)
                .stroke(GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
        )
        // #EXP-1949: THE image menu once the picture rendered; the tap opens.
        .imageActionsMenu(enabled: image != nil, name: attachment.filename, onTap: onOpen) {
            try await loader.original(ImageActions.originalSrc(attachment.url))
        }
        .task(id: attachment.id) {
            image = try? await loader.load(attachment.url)
        }
    }
}

// MARK: - Picking

/// The outcome of turning one pick into a pending attachment: exactly one of the
/// two is set.
struct AttachmentPickOutcome: Sendable {
    var attachment: PendingCommentAttachment?
    var failure: String?
}

/// Shared pick normalization (EXP-554). Both comment composers and the steer
/// composer run picks through here so the HEIC→JPEG transcode, the canonical
/// content type, and the size caps have exactly one implementation.
enum AttachmentPicks {
    /// Normalize a photo pick: anything the server's inline-image pipeline
    /// doesn't accept (notably HEIC) is transcoded to JPEG, exactly as the share
    /// extension does.
    static func normalizedPhoto(
        data: Data,
        contentTypeHint: String?,
        filenameExtensionHint: String?
    ) -> AttachmentPickOutcome {
        let contentType = AttachmentFiles.canonicalContentType(contentTypeHint ?? "image/jpeg")
        let stamp = Int(Date().timeIntervalSince1970)
        let normalized: (data: Data, filename: String, contentType: String)
        if AttachmentFiles.isInlineImage(contentType: contentType) {
            let ext = filenameExtensionHint ?? "jpg"
            normalized = (data, "image-\(stamp).\(ext)", contentType)
        } else if let image = UIImage(data: data),
                  let jpeg = image.jpegData(compressionQuality: 0.9) {
            normalized = (jpeg, "image-\(stamp).jpg", "image/jpeg")
        } else {
            return AttachmentPickOutcome(failure: "That image type isn't supported.")
        }
        guard normalized.data.count <= AttachmentFiles.maxImageUploadBytes else {
            return AttachmentPickOutcome(failure: "That image is too large.")
        }
        return AttachmentPickOutcome(
            attachment: PendingCommentAttachment(
                data: normalized.data,
                filename: normalized.filename,
                contentType: normalized.contentType
            )
        )
    }

    /// EXP-824: one photo-library item, image OR video. A video is loaded as
    /// a file and normalised (720p H.264/AAC MP4 + poster + probe) by
    /// `MediaUploadPrep`; an image goes through `normalizedPhoto`.
    static func ingestPhotoItem(_ item: PhotosPickerItem) async -> AttachmentPickOutcome {
        let type = item.supportedContentTypes.first
        if MediaUploadPrep.isMedia(item.supportedContentTypes) {
            let contentType = AttachmentFiles.canonicalContentType(type?.preferredMIMEType ?? "video/quicktime")
            let ext = type?.preferredFilenameExtension ?? "mov"
            let filename = "clip-\(Int(Date().timeIntervalSince1970)).\(ext)"
            guard let picked = try? await item.loadTransferable(type: PickedMediaFile.self) else {
                return AttachmentPickOutcome(failure: "Couldn't read this video.")
            }
            return await prepareMedia(fileURL: picked.url, filename: filename, contentType: contentType)
        }
        guard let data = try? await item.loadTransferable(type: Data.self) else {
            return AttachmentPickOutcome(failure: "Couldn't read this image.")
        }
        return normalizedPhoto(
            data: data,
            contentTypeHint: type?.preferredMIMEType,
            filenameExtensionHint: type?.preferredFilenameExtension
        )
    }

    /// Normalise a temp media file off-main into a pending attachment; the
    /// temp file is removed afterwards.
    private static func prepareMedia(fileURL: URL, filename: String, contentType: String) async -> AttachmentPickOutcome {
        await Task.detached { () -> AttachmentPickOutcome in
            defer { try? FileManager.default.removeItem(at: fileURL) }
            do {
                let media = try await MediaUploadPrep.prepare(
                    fileURL: fileURL, filename: filename, contentType: contentType
                )
                return AttachmentPickOutcome(attachment: PendingCommentAttachment(media))
            } catch {
                return AttachmentPickOutcome(
                    failure: (error as? MediaUploadPrep.PrepError)?.errorDescription
                        ?? "Couldn't process this video."
                )
            }
        }.value
    }

    /// Wave D: a steer/start composer's FILE pick — raw bytes, no media
    /// transcode (the agent reads the file as it is). An inline image stays
    /// an image (the caller queues it with its `[Image #N]` marker); any
    /// other type is a file. Over its cap (images 10 MB, files 50 MB) =
    /// the ONE rejection copy ×4.
    static func readPickedSteerFile(at url: URL) async -> AttachmentPickOutcome {
        let filename = AttachmentFiles.sanitizedFilename(url.lastPathComponent)
        let contentType = AttachmentFiles.canonicalContentType(
            UTType(filenameExtension: url.pathExtension)?.preferredMIMEType
        )
        let limit = AttachmentFiles.isInlineImage(contentType: contentType)
            ? AttachmentFiles.maxImageUploadBytes
            : AttachmentFiles.maxFileUploadBytes
        return await Task.detached { () -> AttachmentPickOutcome in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize
            if let size, size > limit {
                return AttachmentPickOutcome(failure: SteerImageMessage.attachmentRejectedMessage)
            }
            guard let data = try? Data(contentsOf: url) else {
                return AttachmentPickOutcome(failure: "Couldn't read this file.")
            }
            guard data.count <= limit else {
                return AttachmentPickOutcome(failure: SteerImageMessage.attachmentRejectedMessage)
            }
            return AttachmentPickOutcome(
                attachment: PendingCommentAttachment(
                    data: data, filename: filename, contentType: contentType
                )
            )
        }.value
    }

    /// Read a `.fileImporter` pick. The security-scoped access is started and
    /// stopped off-main around the read (mirroring
    /// `IssueDetailViewModel.uploadFile`) so a 50 MB, possibly cloud-backed file
    /// can never freeze the main thread. EXP-824: a video/audio pick is copied
    /// out and normalised instead (no pre-read cap — the export is what brings
    /// a recording under 50 MB).
    static func readPickedFile(at url: URL) async -> AttachmentPickOutcome {
        let filename = AttachmentFiles.sanitizedFilename(url.lastPathComponent)
        // Canonical (lowercased, parameter-free) so the stored row classifies
        // identically on every client.
        let contentType = AttachmentFiles.canonicalContentType(
            UTType(filenameExtension: url.pathExtension)?.preferredMIMEType
        )
        if AttachmentFiles.isInlineMedia(contentType: contentType) {
            let copied: URL? = await Task.detached {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                return try? MediaUploadPrep.copyToTemp(url)
            }.value
            guard let copied else { return AttachmentPickOutcome(failure: "Couldn't read this file.") }
            return await prepareMedia(fileURL: copied, filename: filename, contentType: contentType)
        }
        let isImage = AttachmentFiles.isInlineImage(contentType: contentType)
        let limit = isImage
            ? AttachmentFiles.maxImageUploadBytes
            : AttachmentFiles.maxFileUploadBytes
        let tooLarge = isImage
            ? "Images must be 10 MB or smaller."
            : "Files must be 50 MB or smaller."

        return await Task.detached { () -> AttachmentPickOutcome in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }

            // Size check before buffering — never read bytes the cap rejects.
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize
            if let size, size > limit {
                return AttachmentPickOutcome(failure: tooLarge)
            }
            guard let data = try? Data(contentsOf: url) else {
                return AttachmentPickOutcome(failure: "Couldn't read this file.")
            }
            guard data.count <= limit else {
                return AttachmentPickOutcome(failure: tooLarge)
            }
            return AttachmentPickOutcome(
                attachment: PendingCommentAttachment(
                    data: data,
                    filename: filename,
                    contentType: contentType
                )
            )
        }.value
    }
}

// MARK: - Upload on send

/// Upload-on-send for comment attachments (EXP-554). Sequential and
/// retry-safe: every item that already carries an `uploadedId` is skipped, and a
/// failure returns the partially-stamped list so the composer can keep its strip
/// and retry only what is left.
enum CommentAttachmentUploads {
    struct Outcome: Sendable {
        var items: [PendingCommentAttachment]
        var failure: String?
    }

    static func uploadAll(
        _ items: [PendingCommentAttachment],
        accountId: String,
        issueId: String,
        attachmentsApi: AttachmentsApi
    ) async -> Outcome {
        var result = items
        for index in result.indices {
            let item = result[index]
            if item.uploadedId != nil { continue }
            do {
                // EXP-613: inline images and files share the one /files route.
                result[index].uploadedId = try await attachmentsApi.upload(
                    accountId: accountId,
                    issueId: issueId,
                    data: item.data,
                    filename: item.filename,
                    contentType: item.contentType,
                    // EXP-824: poster + probed size/length for a video.
                    media: item.mediaUploadParts
                ).id
            } catch {
                return Outcome(items: result, failure: error.userFacingMessage)
            }
        }
        return Outcome(items: result, failure: nil)
    }

    /// EXP-1543: carry the upload stamps onto the picks STILL in the strip
    /// (one removed meanwhile stays gone, one added meanwhile stays
    /// unstamped), so a retry uploads only the rest.
    static func restamp(
        _ live: [PendingCommentAttachment],
        from uploaded: [PendingCommentAttachment]
    ) -> [PendingCommentAttachment] {
        let stamps = Dictionary(uniqueKeysWithValues: uploaded.map { ($0.id, $0) })
        return live.map { stamps[$0.id] ?? $0 }
    }
}
