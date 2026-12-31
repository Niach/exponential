import ExpCore
import ExpUI
import SwiftUI
import UIKit

// #FEED-191 RESULTS TAB ×iOS (fixtures/results-tab.json; web
// `packages/ui/src/results-tab.tsx` + `components/chat/chat-results`): the
// session screen's Results tab (#EXP-1732). Top: the PR block while the chat has its
// ONE pull request (`guidePullRequest`): the Stack band + THE StackRail when it
// sits in a linear open stack, then ONE Changes row opening THE review page
// (the complete diff, back row `‹ Results`). Then the results INLINE
// (`ResultsTab.results`, off the tree's card rows `ChatRows.resultCards`,
// never the loaded window: no sync of its own). A
// press on a picture opens THE lightbox over that result's pictures at its index.

/// One picture's bytes in a thumbnail's frame, cropped from the top.
struct ResultThumbnailImage: View {
    let picture: ResultsTab.Picture
    /// A press opens THE lightbox.
    let onOpen: () -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var image: UIImage?

    private var src: String { "/api/attachments/\(picture.attachmentId)" }

    private var loader: AttachmentImageLoader {
        AttachmentImageLoader(
            baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
            accountId: accountId,
            httpClient: deps.httpClient,
            pendingImages: [:]
        )
    }

    var body: some View {
        // A clear ground: `.task` never fires on an empty view.
        ZStack(alignment: .top) {
            Color.clear
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
            }
        }
        // #EXP-1949: THE image menu once the picture rendered; the tap opens.
        .imageActionsMenu(enabled: image != nil, name: picture.label, onTap: onOpen) {
            if let sample = SpecimenPicture.image(picture.attachmentId), let png = sample.pngData() { return png }
            return try await loader.data(src)
        }
        .task(id: picture.attachmentId) {
            if let sample = SpecimenPicture.image(picture.attachmentId) {
                image = sample
                return
            }
            image = try? await loader.load(src)
        }
    }
}

/// THE lightbox's set over one result's pictures, at `index`.
func resultPictureSet(_ result: ResultsTab.Result, start index: Int) -> PictureViewerSet {
    PictureViewerSet(
        items: result.pictures.map { picture in
            PictureViewerItem(
                id: picture.attachmentId,
                src: "/api/attachments/\(picture.attachmentId)",
                label: ResultsTabMetrics.pictureText(picture)
            )
        },
        start: index
    )
}

/// One result's surface, inline: THE surface card, no title over it, presses
/// forwarded as in the chat (#EXP-2067 `surfaceAction`).
private struct ResultSurface: View {
    let surface: CardSurface
    let onAction: ((ChatExpress.ActionEvent) -> Void)?

    @State private var handle = PlanCardSurfaceHandle()

    var body: some View {
        if surface.readable {
            SurfaceCardFrame(title: nil, animate: false) {
                PlanCardSurfaceView(
                    surface: surface, handle: handle, editable: onAction != nil, onAction: onAction, bare: true
                )
            }
        } else {
            TranscriptMarkerRow(label: ChatExpress.Copy.blockFailed)
        }
    }
}

/// The chat's Results page: the PR block, the results, THE lightbox, and the
/// review page (the PR's complete diff) in place of them while open.
struct ChatResultsPage: View {
    let rootId: String
    let rows: ChatRows
    /// A member may answer a surface and merge through a rail member.
    let canEdit: Bool
    @Binding var mergeState: WorkMergeState
    /// The PR on the review page: the chat's own, or one of its stack (the
    /// header pill opens it too: changes the person looks at first).
    @Binding var reviewId: String?
    /// The tab the review page goes back to.
    let backLabel: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.toaster) private var toaster

    /// The ages follow the clock.
    @State private var now = Date()
    @State private var lightbox: PictureViewerSet?
    @State private var prChanges: ChangesViewModel?
    /// The changes of a reviewed PR that is not the chat's own.
    @State private var otherChanges: ChangesViewModel?
    @Environment(\.scenePhase) private var scenePhase
    @State private var focusPath: String?
    @State private var fileSheet = false
    @State private var mergeThrough: MergeThrough?

    /// A merge through a rail member, asked: its confirm and the commits seen
    /// when it opened (`MergeTrain.approvalCall`).
    private struct MergeThrough {
        let confirm: PullRequestStack.Confirm
        let seen: MergeTrain.ApprovalCall
    }

    /// The reviewed PR's changes.
    private var reviewed: ChangesViewModel? {
        guard let reviewId else { return nil }
        return reviewId == prChanges?.pullRequestId ? prChanges : otherChanges
    }

    /// THE fold over the tree's card rows (`ChatRows.resultInputs`, opened
    /// off main in `load`), and each result's card (its surface).
    private var fold: (results: [ResultsTab.Result], cards: [String: TreeMessageCard]) {
        Self.foldResults(rootId: rootId, rows: rows, now: now)
    }

    /// #EXP-1732: the Results tab's results (the header tab's count).
    static func results(rootId: String, rows: ChatRows, now: Date) -> [ResultsTab.Result] {
        foldResults(rootId: rootId, rows: rows, now: now).results
    }

    private static func foldResults(
        rootId: String, rows: ChatRows, now: Date
    ) -> (results: [ResultsTab.Result], cards: [String: TreeMessageCard]) {
        let results = ResultsTab.results(
            now: now.timeIntervalSince1970 * 1000,
            rootId: rootId,
            sessions: rows.sessions.map { ResultsTab.SessionInput(id: $0.id, rootId: $0.rootId, name: $0.title ?? "") },
            messages: rows.resultInputs
        )
        return (results, rows.resultCardsById)
    }

    var body: some View {
        Group {
            if reviewId != nil {
                if let changes = reviewed, let files = changes.loadedFiles {
                    reviewPage(files)
                        // Their commit is what an approval names from now on.
                        .onChange(of: changes.loadedHead, initial: true) { _, _ in changes.noteShown() }
                } else {
                    SkeletonRows(rows: 3, rowHeight: 40)
                        .padding(.horizontal, 16)
                        .padding(.top, 24)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                }
            } else {
                let fold = fold
                ScrollView {
                    ResultsTabView(
                        results: fold.results,
                        onOpenPicture: { result, index in lightbox = resultPictureSet(result, start: index) },
                        lead: { lead },
                        thumbnail: { ResultThumbnailImage(picture: $0, onOpen: $1) },
                        surface: { result in
                            if let surface = fold.cards[result.id]?.surface {
                                ResultSurface(
                                    surface: surface,
                                    onAction: canEdit ? { event in act(event, on: result) } : nil
                                )
                            }
                        }
                    )
                    .padding(.horizontal, 16)
                    .padding(.top, 24)
                    .padding(.bottom, 40)
                }
                .scrollIndicators(.hidden)
            }
        }
        .onChange(of: rows.guidePullRequest?.id, initial: true) { _, _ in syncPrChanges() }
        .onChange(of: reviewId, initial: true) { _, _ in syncReview() }
        // A PR joined or left the stack: the next press asks anew.
        .onChange(of: mergeThroughMoved) { _, moved in
            if moved { mergeThrough = nil }
        }
        // The person opened the page: a load that failed says so.
        .onChange(of: reviewed?.failure) { _, message in
            // (One that failed before the page opened is loading again.)
            guard let message, reviewed?.failure != nil else { return }
            reviewId = nil
            toaster.error(FeedbackStates.Errors.title(verb: "load", thing: "the changes"), description: message)
        }
        // Back from a page that covered it.
        .onAppear {
            prChanges?.startObserving()
            otherChanges?.startObserving()
        }
        .onDisappear {
            prChanges?.stopObserving()
            otherChanges?.stopObserving()
        }
        .pictureViewer($lightbox)
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                now = Date()
            }
        }
    }

    // MARK: - The PR block

    @ViewBuilder
    private var lead: some View {
        if rows.guidePullRequest != nil {
            VStack(alignment: .leading, spacing: 12) {
                stackBlock
                if let changes = prChanges?.loadedFiles, !changes.isEmpty {
                    ResultsChangesRow(files: changes) {
                        reviewId = prChanges?.pullRequestId
                    }
                } else if prChanges?.loadedFiles == nil, case .loading = prChanges?.load {
                    SkeletonRows(rows: 1, rowHeight: 40)
                }
            }
        }
    }

    /// The `Stack` band over THE `StackRail`, top first, this chat's PR in
    /// the current wash, down to the base branch. None = no linear open stack.
    @ViewBuilder
    private var stackBlock: some View {
        if let view = rows.guideStackView {
            let members = view.rows.map {
                StackRailMember(id: $0.pullRequestId, identifier: $0.identifier, title: $0.title, current: $0.isCurrent)
            }
            let roots = Dictionary(
                view.rows.compactMap { row in row.rootSessionId.map { (row.pullRequestId, $0) } },
                uniquingKeysWith: { first, _ in first }
            )
            VStack(alignment: .leading, spacing: 0) {
                GlassSectionBand(ResultsTab.Tab.Copy.stack) {
                    AppIcon(AppIcons.prStack, size: AppIcon.Size.small)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                } trailing: {
                    EmptyView()
                }
                StackRail(
                    members: members,
                    baseBranch: view.baseBranch ?? "default branch",
                    onOpen: { member in
                        // The chat on screen is already open.
                        guard let other = roots[member.id], other != rootId else { return }
                        pushRoute(.chat(accountId: accountId, chatId: other, child: .results))
                    },
                    onMergeThrough: canEdit && !mergeState.merging
                        ? { member in openMergeThrough(member.id) }
                        : nil
                )
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(ResultsTab.Tab.TestIds.stack)
            // THE stack confirm, on a zero-size node of its own (EXP-240).
            .background {
                Color.clear
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .glassAlert(item: $mergeThrough) { asked in
                        let confirm = asked.confirm
                        return GlassAlert(
                            title: confirm.title,
                            message: confirm.body,
                            actions: [
                                GlassAlertAction(
                                    PullRequestStack.cancelLabel, role: .outline, isCancel: true, id: "cancel"
                                ) {},
                                GlassAlertAction(confirm.title, role: .primary, id: "merge-through") {
                                    merge(asked)
                                },
                            ]
                        )
                    }
            }
        }
    }

    /// The asked merge lands other PRs than now: they changed under its
    /// confirm, or while the commits were read, before it opened.
    private var mergeThroughMoved: Bool {
        guard let asked = mergeThrough?.confirm else { return false }
        return rows.mergeThroughConfirm(pullRequestId: asked.throughId)?.landing != asked.landing
    }

    private func openMergeThrough(_ pullRequestId: String) {
        guard let confirm = rows.mergeThroughConfirm(pullRequestId: pullRequestId) else { return }
        Task {
            let call = await ApprovalHead.call(confirm.landing, stack: true, accountId: accountId, db: deps.db)
            if let look = call.look {
                reviewId = look
            } else {
                mergeThrough = MergeThrough(confirm: confirm, seen: call)
            }
        }
    }

    /// Merge through a rail member: `pullRequests.merge({stack: true})`;
    /// shares the header pill's in-flight state.
    private func merge(_ asked: MergeThrough) {
        mergeState.merging = true
        MergeTrainActions(deps: deps, accountId: accountId, toaster: toaster).approve(
            pullRequestId: asked.confirm.throughId,
            stack: true,
            landing: asked.confirm.landing,
            seen: asked.seen,
            onStart: { mergeState.merging = true },
            onSettled: { mergeState.merging = false }
        )
    }

    /// The review page opened, closed or moved on to another PR.
    private func syncReview() {
        focusPath = nil
        guard let reviewId, reviewId != rows.guidePullRequest?.id else {
            otherChanges?.stopObserving()
            otherChanges = nil
            // A load that failed: again.
            if reviewId != nil, prChanges?.failure != nil { prChanges?.reload() }
            return
        }
        otherChanges?.stopObserving()
        let changes = ChangesViewModel(
            accountId: accountId, pullRequestId: reviewId, db: deps.db, pullRequestsApi: deps.pullRequestsApi
        )
        otherChanges = changes
        changes.startObserving()
    }

    /// The review page counts the chat PR's files (open, else merged).
    private func syncPrChanges() {
        let wanted = rows.guidePullRequest?.id
        guard prChanges?.pullRequestId != wanted else {
            prChanges?.startObserving()
            otherChanges?.startObserving()
            return
        }
        // Another PR became the chat's (never the first one: a press may have
        // opened its changes already).
        if prChanges != nil { reviewId = nil }
        prChanges?.stopObserving()
        prChanges = nil
        guard let wanted else { return }
        let changes = ChangesViewModel(
            accountId: accountId, pullRequestId: wanted, db: deps.db, pullRequestsApi: deps.pullRequestsApi
        )
        prChanges = changes
        changes.startObserving()
    }

    // MARK: - The review page

    private func reviewPage(_ files: [Diff.File]) -> some View {
        DiffFileList(
            files: files,
            emptyLabel: .changedFiles,
            focusPath: focusPath,
            accessibilityId: "chat-results-review",
            headerFade: false,
            review: diffReview,
            header: { EmptyView() }
        )
        // Read again on opening and on coming back: a push may have changed a
        // patch, another device may have marked one.
        .task(id: reviewId) { await reviewed?.refresh() }
        .onChange(of: scenePhase) { _, phase in
            guard phase == .active, let reviewed else { return }
            Task { await reviewed.refresh() }
        }
        .safeAreaInset(edge: .top, spacing: 0) { reviewBackRow(files) }
        .safeAreaInset(edge: .bottom) {
            if files.count > 1 {
                FloatingBarCluster {
                    DiffFilesBarCircle(count: files.count) { fileSheet = true }
                } center: {
                    EmptyView()
                } trailing: {
                    EmptyView()
                }
                .floatingBarEdge()
            }
        }
        .sheet(isPresented: $fileSheet) {
            DiffFileListSheet(
                files: files, selected: focusPath, viewed: diffReview?.viewed ?? [], onSelect: { focusPath = $0 }
            )
        }
    }

    /// #EXP-2975: the reader's marks; nil from a server that has none.
    private var diffReview: DiffReview? {
        guard let reviewed, reviewed.marks.available else { return nil }
        return DiffReview(
            viewed: reviewed.marks.viewed,
            markable: reviewed.marks.files.map { $0.key != nil },
            onViewedChange: setViewed
        )
    }

    private func setViewed(_ index: Int, _ viewed: Bool) {
        reviewed?.setViewed(index, viewed) { error, retry in
            toaster.error(
                FeedbackStates.Errors.title(
                    verb: "mark", thing: viewed ? "the file as viewed" : "the file as unread"
                ),
                description: error.userFacingMessage,
                action: ToastAction(label: FeedbackStates.Errors.retry) { Task { @MainActor in retry() } }
            )
        }
    }

    private func reviewBackRow(_ files: [Diff.File]) -> some View {
        HStack(spacing: 8) {
            Button { reviewId = nil } label: {
                HStack(spacing: 4) {
                    AppIcon(AppIcons.uiChevronLeft, size: 14, weight: .medium)
                    Text(backLabel)
                        .font(.expSubheadline.weight(.medium))
                }
                .foregroundStyle(.white)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("chat-results-review-back")
            Rectangle()
                .fill(GlassTokens.strokeCard)
                .frame(width: GlassTokens.hairline, height: 14)
            Text(ResultsTab.Tab.Copy.changes)
                .font(.expSubheadline.weight(.medium))
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .lineLimit(1)
            Spacer(minLength: 4)
            DiffCountsLabel(
                additions: files.reduce(0) { $0 + $1.additions },
                deletions: files.reduce(0) { $0 + $1.deletions }
            )
            if let marks = reviewed?.marks, marks.available {
                HStack(spacing: 6) {
                    if marks.all { DiffViewedMark() }
                    Text(marks.label)
                        .font(.expCaption)
                        .monospacedDigit()
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                }
                .fixedSize()
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("review-viewed-progress")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        // The cards scroll under it.
        .background(GlassTokens.backgroundTop)
        .accessibilityElement(children: .contain)
    }

    /// An inline surface's reply press: THE chat's, sent to the result's
    /// session (`sessions.send`); a refusal toasts.
    /// #EXP-2067: a result surface's press = THE action card into its session.
    private func act(_ event: ChatExpress.ActionEvent, on result: ResultsTab.Result) {
        ExpressActions.post(
            event, origin: ChatExpress.showActionOrigin(result.id), sessionId: result.sessionId, accountId: accountId,
            api: deps.sessionsApi, toaster: toaster
        )
    }
}

/// The PR block's ONE `Changes` row — `<> Changes · n files +a −d ›` (web
/// `GuideChangesRow` with the tab's label): opens THE review page.
struct ResultsChangesRow: View {
    let files: [Diff.File]
    let onOpen: () -> Void

    var body: some View {
        let additions = files.reduce(0) { $0 + $1.additions }
        let deletions = files.reduce(0) { $0 + $1.deletions }
        VStack(spacing: 0) {
            Button(action: onOpen) {
                HStack(spacing: 10) {
                    AppIcon(AppIcons.guideChanges, size: 15, weight: .medium)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    Text(ResultsTab.Tab.Copy.changes)
                        .font(.expSubheadline)
                        .foregroundStyle(.white)
                    Spacer(minLength: 8)
                    Text(guideFileCountLabel(files.count))
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                    DiffCountsLabel(additions: additions, deletions: deletions)
                    AppIcon(AppIcons.uiChevronRight, size: 12)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                .padding(.horizontal, 4)
                .frame(minHeight: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            GlassDivider()
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(ResultsTab.Tab.Copy.changes), \(guideFileCountLabel(files.count))")
        .accessibilityIdentifier(ResultsTab.Tab.TestIds.changes)
    }
}
