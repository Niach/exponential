import Combine
import ExpUI
import ExpCore
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// What the bar's right-hand circle does (EXP-240). Computed by the host
/// from the readiness model so the bar stays dumb. EXP-1295: the Start
/// circle is the ONLY trailing candidate — the issue's one way into a session.
enum IssueBarTrailing: Equatable {
    case hidden
    /// EXP-1121: Start coding, always drawn for a member while remote start
    /// is on. Ready = the plain circle; not ready = a dashed edge + an amber
    /// dot (the tap opens "Ready to code?"); loading = plain, muted, inert.
    case start(CodingReadiness.Readiness)
}

/// The issue-detail floating bottom bar (EXP-240): properties circle +
/// expanding comment pill + the trailing Start coding circle, on the ONE
/// `FloatingBottomBar` recipe (EXP-893).
/// Tapping the pill expands it into the docked comment composer — a
/// full-width glass card that rides the keyboard (the bar lives in a bottom
/// `safeAreaInset`). Collapse on blur only when the draft is empty (drafts
/// are never lost) and after a successful submit. While another editor owns
/// the keyboard (title / description / comment edit) the collapsed bar hides
/// itself — but stays mounted at zero height so the draft state survives.
struct IssueDetailBottomBar: View {
    let issue: IssueEntity
    let mentionMembers: [MentionMember]
    /// Solo teams hide the composer's @ button (nobody to mention but
    /// yourself, EXP-246) — same gate as the assignee chip.
    let singleMemberTeam: Bool
    let isModerator: Bool
    let trailing: IssueBarTrailing
    let onOpenProperties: () -> Void
    let onStartCoding: () -> Void
    /// EXP-741: the comment this composer replies to. Setting it expands the
    /// composer in reply mode ("Replying to …" + `parentId` on send); the ✕,
    /// a send and a collapse clear it.
    @Binding var replyTarget: CommentReplyTarget?
    /// #FEED-219: the issue's team — the composer's synced draft files under it.
    let teamId: String?
    /// SLOP-4: the widget submission behind this issue (server-only, fetched
    /// by the detail view model). A reporter EMAIL on it offers the "Reply to
    /// reporter" pill; its name fills the placeholder.
    var widgetSubmission: WidgetSubmissionRow? = nil

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.motion) private var motion
    @Environment(\.toaster) private var toaster

    @State private var composerEditor = IssueEditorModel()
    /// EXP-892 — the `#` menu's server half, kept across re-renders so its
    /// debounce survives a keystroke.
    @State private var issueRefAugmentor: IssueRefAugmentor?
    @State private var expanded = false
    @State private var submitting = false
    @State private var composerHasText = false
    /// #FEED-219: bumped on every edit — the synced draft reads the
    /// markdown only then (serialising per render is the costly part).
    @State private var draftRevision = 0
    /// SLOP-4: the "Reply to reporter" pill — OFF by default, per composer;
    /// ON sends the comment with `audience: reporter` (emailed to them).
    @State private var replyToReporter = false
    @State private var showPhotoPicker = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var showFileImporter = false
    /// EXP-551: the emoji picker sheet resigns the composer's first responder,
    /// so the block to re-focus on dismiss is captured before it opens.
    @State private var showEmojiPicker = false
    @State private var emojiRefocusTarget: UUID?
    /// EXP-554: photos and files picked for THIS comment. They are never inlined
    /// into the markdown body — they upload on send and ride `attachmentIds`.
    @State private var pendingAttachments: [PendingCommentAttachment] = []
    /// FEED-79: a rejected PICK (type, size, the per-comment cap) is input
    /// and stays inline; a failed upload or send is a toast.
    @State private var attachmentError: String?
    // True while ANY keyboard is up (title, description, or a comment-edit
    // editor included — they all install the markdown toolbar as the keyboard
    // accessory). The bar hides then, unless its own composer is expanded.
    @State private var keyboardVisible = false

    /// Android-parity visibility: `composerExpanded || !imeVisible`. Hiding
    /// renders a zero-height placeholder INSTEAD of unmounting so the bar's
    /// @State (the composer draft + pending images) always survives.
    private var barVisible: Bool { expanded || !keyboardVisible }

    var body: some View {
        Group {
            if barVisible {
                if expanded {
                    VStack(spacing: 8) {
                        // EXP-581: the `@`/`#`/`:` menu lives ABOVE the
                        // card — inside it, the height-bounded editor
                        // clipped the menu and it covered the typed line.
                        if composerEditor.showsAutocompleteMenu {
                            EditorAutocompleteMenu(model: composerEditor)
                        }
                        expandedComposer
                    }
                    .padding(.horizontal, 12)
                    .padding(.top, FloatingBarTokens.topPadding)
                    .padding(.bottom, FloatingBarTokens.bottomPadding)
                } else {
                    // EXP-1162: the bottom edge strip rides the COLLAPSED bar
                    // alone — the expanded composer is an opaque card over the
                    // keyboard and needs no wash behind it.
                    collapsedBar
                        .floatingBarEdge()
                }
            } else {
                Color.clear.frame(height: 0)
            }
        }
        .animation(motion.standard, value: expanded)
        .onChange(of: replyTarget) { _, target in
            if target != nil, !expanded { expand() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            keyboardVisible = true
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            keyboardVisible = false
        }
        .photosPicker(
            isPresented: $showPhotoPicker,
            selection: $photoItems,
            maxSelectionCount: AttachmentFiles.maxCommentAttachments,
            // EXP-824: videos too — normalised to 720p and queued as a media tile.
            matching: .any(of: [.images, .videos])
        )
        .onChange(of: photoItems) { _, newItems in
            guard !newItems.isEmpty else { return }
            Task { await ingestPhotos(newItems) }
        }
        .fileImporter(
            isPresented: $showFileImporter,
            allowedContentTypes: [.item],
            allowsMultipleSelection: true
        ) { result in
            guard case let .success(urls) = result else { return }
            Task { await ingestFiles(urls) }
        }
        .sheet(isPresented: $showEmojiPicker, onDismiss: refocusAfterEmojiPicker) {
            EmojiPickerSheet { unicode in
                composerEditor.insertTextAtCaret(unicode)
            }
        }
        // Blur collapses the composer ONLY when nothing would be lost: empty
        // draft, no pending attachments, and no picker mid-flight (presenting a
        // picker resigns first responder).
        .onChange(of: composerEditor.focusedBlockId) { _, focused in
            guard expanded, focused == nil, !submitting else { return }
            guard !showPhotoPicker, photoItems.isEmpty, !showFileImporter, !showEmojiPicker else { return }
            let draft = composerEditor.currentMarkdown().trimmingCharacters(in: .whitespacesAndNewlines)
            guard draft.isEmpty, pendingAttachments.isEmpty, composerEditor.pendingImages.isEmpty else { return }
            collapse()
        }
        .onAppear { configureComposer() }
        // #FEED-219 (composer-draft.json): the field keeps a synced draft per
        // target — the issue's comment, or the thread a reply goes under.
        .composerDraft(
            replyTarget.map { .reply($0.parentId) } ?? .comment(issue.id),
            teamId: teamId,
            revision: draftRevision,
            read: { composerEditor.currentMarkdown() },
            apply: { text in
                composerEditor.load(
                    markdown: text, baseURL: deps.auth.instanceBaseURL(forAccountId: accountId)
                )
                composerEditor.onEdit?()
            }
        )
    }

    // MARK: - Collapsed bar

    private var collapsedBar: some View {
        FloatingBottomBar {
            if isModerator {
                FloatingBarCircle(accessibilityLabel: "Properties", action: onOpenProperties) {
                    AppIcon(AppIcons.uiProperties, size: FloatingBarTokens.glyph, weight: .medium)
                        .foregroundStyle(.white)
                }
                // The sheet it opens carries the SAME "Properties" title, so
                // the styleguide capture addresses the trigger by identifier
                // (EXP-566; Android's twin uses the "Issue properties"
                // contentDescription).
                .accessibilityIdentifier("issue-properties-button")
            }
        } center: {
            FloatingBarCapsule(accessibilityLabel: "Comment", action: expand) {
                AppIcon(AppIcons.uiAdd, size: AppIcon.Size.medium, weight: .medium)
                Text("Comment")
                    .font(.expSubheadline)
            }
        } trailing: {
            trailingSlot
        }
    }

    @ViewBuilder
    private var trailingSlot: some View {
        switch trailing {
        case .hidden:
            EmptyView()
        case let .start(readiness):
            StartCodingCircle(readiness: readiness, onStart: onStartCoding)
        }
    }

    // MARK: - Expanded composer

    /// EXP-554: an attachment-only comment is legal (the server accepts an empty
    /// body when `attachmentIds` is non-empty), so text is no longer required.
    private var canSend: Bool { composerHasText || !pendingAttachments.isEmpty }

    private var attachmentsFull: Bool {
        pendingAttachments.count >= AttachmentFiles.maxCommentAttachments
    }

    /// SLOP-4: the pill shows only on an issue whose submission carries a
    /// reporter email, and never on a reply-under-a-card composer (replies
    /// are team-only).
    private var offersReporterReply: Bool {
        guard replyTarget == nil, let email = widgetSubmission?.reporterEmail else { return false }
        return !email.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var placeholder: String {
        if replyTarget != nil { return "Leave a reply…" }
        if offersReporterReply && replyToReporter {
            return ReporterReply.placeholder(name: widgetSubmission?.reporterName)
        }
        return "Write a comment…"
    }

    private var expandedComposer: some View {
        // EXP-698: the ONE composer card. Opaque — it floats over the feed.
        GlassComposer(isOpaque: true) {
            // SLOP-4: the ONE "Reply to reporter" toggle, in the leading row
            // the composer of the helpdesk (gone, SLOP-4) gave its Reply /
            // Note pills (a `.select` pill, same look).
            if offersReporterReply {
                HStack(spacing: 4) {
                    GlassPill(
                        ReporterReply.toggleLabel,
                        mode: .select(isSelected: replyToReporter) { replyToReporter.toggle() }
                    )
                    .accessibilityLabel(ReporterReply.toggleLabel)
                    .accessibilityIdentifier("comment-reply-to-reporter")
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 12)
                .padding(.top, 10)
                .padding(.bottom, 2)
            }
            // EXP-741: the reply target rides the composer's leading row.
            if let target = replyTarget {
                HStack(spacing: 8) {
                    Text("Replying to \(target.authorName)")
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    Button {
                        replyTarget = nil
                    } label: {
                        AppIcon(AppIcons.uiClose, size: 14)
                            .foregroundStyle(.white.opacity(TextOpacity.secondary))
                            .frame(width: 28, height: 28)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Stop replying")
                }
                .padding(.leading, 12)
                .padding(.trailing, 4)
                .padding(.top, 6)
            }
        } field: {
            MarkdownEditor(
                model: composerEditor,
                placeholder: placeholder,
                baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                accountId: accountId,
                httpClient: deps.httpClient,
                mentionMembers: mentionMembers,
                onIssueRefTap: { issueId in deps.deepLinkBus.navigateToIssue(issueId) },
                // The composer keeps only its own photo/@/# row — no
                // formatting strip (EXP-246).
                showsFormattingToolbar: false,
                imageMaxHeight: 120
            )
            .boundedEditorHeight(minHeight: 44, maxHeight: 140)
        } strip: {
            // EXP-554: queued attachments live INSIDE the card, between the
            // editor and the action row — never inlined into the body
            // markdown.
            if !pendingAttachments.isEmpty {
                PendingAttachmentStrip(items: pendingAttachments) { id in
                    pendingAttachments.removeAll { $0.id == id }
                    attachmentError = nil
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 4)
            }

            if let attachmentError {
                Text(attachmentError)
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 4)
            }
        } tools: {
            GlassComposerToolButton(
                AppIcons.editorImage,
                accessibilityLabel: "Add photo",
                enabled: !attachmentsFull
            ) {
                showPhotoPicker = true
            }

            GlassComposerToolButton(
                AppIcons.uiAttach,
                accessibilityLabel: "Attach a file",
                enabled: !attachmentsFull
            ) {
                showFileImporter = true
            }

            if !singleMemberTeam {
                GlassComposerToolButton(
                    AppIcons.editorMention,
                    accessibilityLabel: "Mention a member"
                ) {
                    composerEditor.insertTextAtCaret("@")
                }
            }

            GlassComposerToolButton(
                AppIcons.editorIssueRef,
                accessibilityLabel: "Reference an issue"
            ) {
                composerEditor.insertTextAtCaret("#")
            }

            // EXP-551 — same picker sheet as the formatting toolbar's
            // emoji button; inserts unicode at the composer's caret.
            GlassComposerToolButton(
                AppIcons.editorEmoji,
                accessibilityLabel: "Insert emoji"
            ) {
                emojiRefocusTarget = composerEditor.insertionTargetBlockId
                showEmojiPicker = true
            }
        } submit: {
            GlassComposerSubmitButton(
                AppIcons.uiSubmit,
                accessibilityLabel: "Send comment",
                enabled: !submitting && canSend
            ) {
                Task { await submit() }
            }
        }
        // #EXP-2253: files dropped on the card attach like a Files pick.
        .composerFileDrop { urls in await ingestFiles(urls) }
    }

    // MARK: - Expand / collapse

    /// Hand first responder back to the composer after the emoji sheet closes
    /// (EXP-551) — otherwise the keyboard stays down and the blur-collapse
    /// guard above would have to keep the composer open forever.
    private func refocusAfterEmojiPicker() {
        guard let target = emojiRefocusTarget else { return }
        emojiRefocusTarget = nil
        DispatchQueue.main.async {
            composerEditor.setFocused(target)
        }
    }

    private func expand() {
        withAnimation(motion.standard) { expanded = true }
        // Programmatic focus needs the text view mounted — one runloop hop,
        // with a 150ms retry in case the first lands before layout.
        DispatchQueue.main.async {
            composerEditor.setFocused(composerEditor.blocks.first?.id)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            if expanded, composerEditor.focusedBlockId == nil {
                composerEditor.setFocused(composerEditor.blocks.first?.id)
            }
        }
    }

    private func collapse() {
        withAnimation(motion.standard) { expanded = false }
        // A folded composer replies to nothing (EXP-741).
        replyTarget = nil
    }

    // MARK: - Composer plumbing (ported from the old CommentChatView composer)

    private func configureComposer() {
        composerEditor.onEdit = {
            draftRevision &+= 1
            // EXP-1358: emptiness off the typed text and the block kinds —
            // serialising the whole draft to markdown per keystroke was the
            // comment composer's biggest per-key cost.
            composerHasText = !composerEditor.plainText
                .trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                || composerEditor.blocks.contains { block in
                    if case .text = block { return false }
                    return true
                }
        }
        composerEditor.issueRefResolver = { resolveIssueRef($0) }
        composerEditor.issueRefTitleResolver = { resolveIssueRefTitle($0) }
        composerEditor.issueRefStatusResolver = { resolveIssueRefStatus($0) }
        // EXP-892: locally ranked rows now, the server's full-text hits
        // (comment bodies included) spliced in behind them a beat later.
        let augmentor = issueRefAugmentor ?? IssueRefAugmentor(
            scope: .issue(id: issue.id),
            db: deps.db,
            accountId: accountId,
            issuesApi: deps.issuesApi
        )
        issueRefAugmentor = augmentor
        augmentor.attach(to: composerEditor)
        // EXP-824: a pasted `[clip.mp4](/api/attachments/{id})` renders as a
        // player in the composer too.
        composerEditor.attachmentResolver = AttachmentInfoCache.resolver(db: deps.db, accountId: accountId)
    }

    private func resetComposer() {
        composerEditor = IssueEditorModel()
        composerHasText = false
        draftRevision &+= 1
        pendingAttachments = []
        attachmentError = nil
        // The pill is per composer: a sent reply puts it back OFF.
        replyToReporter = false
        configureComposer()
    }

    /// EXP-554 — upload on send, then link. Pending items stamp their
    /// `uploadedId` as they land, so a failure half-way keeps the strip and a
    /// retry only uploads what is left. EXP-1543 (`composer-send.json`): the
    /// field stays editable while the comment is out; once `comments.create`
    /// succeeds `ComposerSend` decides what it keeps (text typed meanwhile
    /// stays, only the sent picks leave); a failure leaves it as it is now.
    private func submit() async {
        guard !submitting else { return }
        submitting = true
        defer { submitting = false }
        // What Send saw: the UNTRIMMED markdown and the picks.
        let sentMarkdown = composerEditor.currentMarkdown()
        let sentEditor = composerEditor
        let md = sentMarkdown.trimmingCharacters(in: .whitespacesAndNewlines)
        var sentAttachments = pendingAttachments
        guard !md.isEmpty || !sentAttachments.isEmpty else { return }
        attachmentError = nil

        var attachmentIds: [String] = []
        if !sentAttachments.isEmpty {
            let outcome = await CommentAttachmentUploads.uploadAll(
                sentAttachments,
                accountId: accountId,
                issueId: issue.id,
                attachmentsApi: deps.attachmentsApi
            )
            sentAttachments = outcome.items
            pendingAttachments = CommentAttachmentUploads.restamp(pendingAttachments, from: outcome.items)
            if let failure = outcome.failure {
                toaster.error(
                    FeedbackStates.Errors.title(verb: "upload", thing: "the attachments"),
                    description: failure
                )
                return
            }
            attachmentIds = outcome.items.compactMap(\.uploadedId)
        }

        // SLOP-4: `audience: reporter` ONLY off the pill, never on a reply.
        let toReporter = offersReporterReply && replyToReporter
        let parentId = replyTarget?.parentId
        do {
            let result = try await deps.commentsApi.create(
                accountId: accountId,
                issueId: issue.id,
                text: md,
                attachmentIds: attachmentIds,
                parentId: parentId,
                audience: toReporter ? DomainContract.commentAudienceReporter : nil
            )
            settleComposer(
                sent: ComposerSend.Content(
                    text: sentMarkdown,
                    attachments: sentAttachments.map(\.id.uuidString)
                ),
                sentEditor: sentEditor,
                parentId: parentId
            )
            // true → emailed; false → saved, no transport; nil → a team
            // comment, nothing to say.
            switch result.reporterEmailed {
            case true?: toaster.success(ReporterReply.sentToast)
            case false?: toaster.warning(ReporterReply.notSentToast)
            case nil: break
            }
        } catch {
            toaster.error(
                FeedbackStates.Errors.title(verb: "send", thing: "the comment"),
                description: error.userFacingMessage
            )
        }
    }

    /// EXP-1543: the comment is in — the CURRENT field keeps what
    /// `ComposerSend` leaves. A field left exactly as sent resets (and folds
    /// when nothing else is queued); one typed into meanwhile stays open.
    private func settleComposer(sent: ComposerSend.Content, sentEditor: IssueEditorModel, parentId: String?) {
        // A reset composer (another issue, a collapse) already let the draft go.
        guard composerEditor === sentEditor else { return }
        let after = ComposerSend.afterSend(
            outcome: .sent,
            sent: sent,
            current: ComposerSend.Content(
                text: composerEditor.currentMarkdown(),
                attachments: pendingAttachments.map(\.id.uuidString)
            )
        )
        // #FEED-219: the sent target's draft keeps what the field keeps.
        deps.composerDrafts.settle(
            parentId.map { .reply($0) } ?? .comment(issue.id),
            teamId: teamId, accountId: accountId, text: after.text
        )
        let keep = Set(after.attachments)
        let remaining = pendingAttachments.filter { keep.contains($0.id.uuidString) }
        if after.text.isEmpty {
            resetComposer()
            pendingAttachments = remaining
            if remaining.isEmpty { collapse() }
        } else {
            pendingAttachments = remaining
            // The pill is per comment: a sent reply puts it back OFF.
            replyToReporter = false
        }
        if replyTarget?.parentId == parentId { replyTarget = nil }
    }

    private func resolveIssueRef(_ identifier: String) -> String? {
        IssueRefChipCache.chip(identifier, scope: .issue(id: issue.id), db: deps.db, accountId: accountId)?
            .issueId
    }

    private func resolveIssueRefTitle(_ identifier: String) -> String? {
        IssueRefChipCache.chip(identifier, scope: .issue(id: issue.id), db: deps.db, accountId: accountId)?
            .title
    }

    /// The status glyph a resolved chip paints over its `#` (EXP-423).
    private func resolveIssueRefStatus(_ identifier: String) -> IssueRefStatusInfo? {
        IssueRefChipCache.statusInfo(
            identifier, scope: .issue(id: issue.id), db: deps.db, accountId: accountId)
    }


    /// EXP-554: a photo pick becomes a PENDING attachment, not an inline
    /// `![](…)` in the body. Normalization (HEIC→JPEG) and the 10 MB cap are the
    /// shared ones the steer composer uses.
    private func ingestPhotos(_ items: [PhotosPickerItem]) async {
        defer { photoItems = [] }
        attachmentError = nil
        for item in items {
            guard !attachmentsFull else {
                attachmentError = "A comment can carry \(AttachmentFiles.maxCommentAttachments) attachments."
                break
            }
            let outcome = await AttachmentPicks.ingestPhotoItem(item)
            if let attachment = outcome.attachment {
                pendingAttachments.append(attachment)
            } else {
                attachmentError = outcome.failure
            }
        }
    }

    private func ingestFiles(_ urls: [URL]) async {
        attachmentError = nil
        for url in urls {
            guard !attachmentsFull else {
                attachmentError = "A comment can carry \(AttachmentFiles.maxCommentAttachments) attachments."
                break
            }
            let outcome = await AttachmentPicks.readPickedFile(at: url)
            if let attachment = outcome.attachment {
                pendingAttachments.append(attachment)
            } else {
                attachmentError = outcome.failure
            }
        }
    }
}

/// EXP-1121: the Start circle in its three looks — the issue bar's trailing
/// circle. The tap always reaches the host (`onStart`), which starts when
/// ready and opens the checklist otherwise; while loading the circle is inert.
struct StartCodingCircle: View {
    let readiness: CodingReadiness.Readiness
    let onStart: () -> Void

    var body: some View {
        let notReady = !readiness.loading && !readiness.ready
        FloatingBarCircle(
            accessibilityLabel: CodingReadiness.Copy.start,
            dashed: notReady,
            action: { if !readiness.loading { onStart() } }
        ) {
            AppIcon(AppIcons.actionRun, size: FloatingBarTokens.glyph, weight: .medium)
                .foregroundStyle(.white.opacity(readiness.ready ? TextOpacity.primary : TextOpacity.tertiary))
        } badge: {
            if notReady {
                CodingReadinessBadgeDot()
            }
        }
        .accessibilityValue(readiness.caption ?? "")
        .accessibilityIdentifier("issue-start-coding")
    }
}
