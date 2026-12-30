import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2975 (fixtures/diff/viewed.json): the reader's viewed marks, one entry
/// per file.
struct DiffReview {
    let viewed: [Bool]
    /// False = the file has no key to mark.
    let markable: [Bool]
    let onViewedChange: (Int, Bool) -> Void
}

/// EXP-895: the ONE diff view as a page — the summary over `DiffFileCard`s, the
/// publisher's cut note under them. `DiffFileList` is what the run's Changes
/// face (the live worktree diff) and the issue's PR files both draw; the file
/// column that sits beside it on a desktop is a bottom SHEET here
/// (`DiffFileListSheet`), so this only reacts to the path it picked.
struct DiffFileList<Header: View>: View {
    let files: [Diff.File]
    /// The publisher's OWN dropped-line count (`Diff.Parsed.truncatedLines`).
    var truncatedLines: Int?
    /// Every card starts closed rather than open. EXP-916: nothing asks for
    /// this any more — every Changes surface opens its cards, and only the
    /// SIZE rule (`DiffPresentation.diffOpensByDefault`) folds one away.
    var defaultCollapsed = false
    /// What an EMPTY file set says.
    var emptyLabel: EmptyStateCopy.State?
    /// The file the reader picked in the sheet: expand it and scroll to it. A
    /// CHANGE jumps; re-picking the file in view is a no-op.
    var focusPath: String?
    /// What the surface answers to in a UI test.
    var accessibilityId = "session-diff-list"
    /// The 24pt top wash under a translucent nav bar. EXP-1162: off on the
    /// Work screen's faces, whose header band hangs its own edge strip.
    var headerFade = true
    /// The reader's marks: a viewed card starts folded, an unread one ends in
    /// `Viewed & next`, and the list opens at the first unread file.
    var review: DiffReview?
    /// Anything the surface puts above the cards (the PR/branch header).
    @ViewBuilder var header: () -> Header

    /// Sparse reader overrides on top of the default, keyed by path — a refresh
    /// replaces `files` without discarding the toggles.
    @State private var overrides: [String: Bool] = [:]
    @Environment(\.motion) private var motion

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    header()
                    if files.isEmpty, let emptyLabel {
                        EmptyState(emptyLabel)
                    }
                    ForEach(Array(files.enumerated()), id: \.element.id) { index, file in
                        DiffFileCard(
                            file: file,
                            expanded: isExpanded(file, at: index),
                            viewed: isViewed(index),
                            onMarkUnread: { mark(index, false) },
                            footer: footer(index, proxy: proxy),
                            onToggle: { overrides[file.path] = !isExpanded(file, at: index) }
                        )
                        .id(file.path)
                    }
                    if let truncatedLines, truncatedLines > 0 {
                        Text(AgentFeed.diffTruncationNote(truncatedLines))
                            .font(.expCaption2)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .padding(.horizontal, 4)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 4)
                .padding(.bottom, 24)
            }
            .overlay(alignment: .top) {
                if headerFade { StickyHeaderFade() }
            }
            // EXP-1154: keyed on the path AND whether its card exists, from
            // the first render — a Results file row lands here with the path
            // already set, often before the files have loaded.
            .onChange(of: focusKey, initial: true) { _, key in
                guard let path = key, !path.isEmpty else { return }
                jump(to: path, proxy: proxy)
            }
            // Coming back to a review: the first unread file, once, on opening.
            .onAppear {
                guard let review, focusPath == nil, let index = DiffViewed.resume(review.viewed),
                      files.indices.contains(index) else { return }
                jump(to: files[index].path, proxy: proxy)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(accessibilityId)
    }

    /// The focused path once its card is in the list, else nil.
    private var focusKey: String? {
        guard let focusPath, files.contains(where: { $0.path == focusPath }) else { return nil }
        return focusPath
    }

    private func jump(to path: String, proxy: ScrollViewProxy) {
        overrides[path] = true
        Task { @MainActor in
            withAnimation(motion.standard) { proxy.scrollTo(path, anchor: .top) }
        }
    }

    private func isViewed(_ index: Int) -> Bool {
        guard let review, review.viewed.indices.contains(index) else { return false }
        return review.viewed[index]
    }

    /// A mark changes the card's default, so the reader's fold gives way.
    private func mark(_ index: Int, _ viewed: Bool) {
        overrides[files[index].path] = nil
        review?.onViewedChange(index, viewed)
    }

    private func footer(_ index: Int, proxy: ScrollViewProxy) -> DiffViewedFooter? {
        guard let review, review.markable.indices.contains(index), review.markable[index], !isViewed(index) else {
            return nil
        }
        let next = DiffViewed.next(review.viewed, from: index)
        return DiffViewedFooter(
            position: DiffViewed.position(index, total: files.count),
            label: DiffViewed.action(review.viewed, from: index),
            moves: next != nil
        ) {
            if let next, files.indices.contains(next) {
                mark(index, true)
                jump(to: files[next].path, proxy: proxy)
            } else {
                // To the card's top BEFORE it folds, and unanimated: folding a
                // long last card under the reader left the list empty.
                proxy.scrollTo(files[index].path, anchor: .top)
                Task { @MainActor in mark(index, true) }
            }
        }
    }

    /// EXP-916: a file opens by ITSELF unless it is huge — the ONE size rule,
    /// shared ×4. A reader's own tap still wins over it.
    private func isExpanded(_ file: Diff.File, at index: Int) -> Bool {
        overrides[file.path]
            ?? !isViewed(index) && DiffPresentation.diffOpensByDefault(file, defaultCollapsed: defaultCollapsed)
    }
}

extension DiffFileList where Header == EmptyView {
    /// The headerless list — cards and nothing above them.
    init(
        files: [Diff.File],
        truncatedLines: Int? = nil,
        defaultCollapsed: Bool = false,
        emptyLabel: EmptyStateCopy.State? = nil,
        focusPath: String? = nil,
        accessibilityId: String = "session-diff-list"
    ) {
        self.init(
            files: files,
            truncatedLines: truncatedLines,
            defaultCollapsed: defaultCollapsed,
            emptyLabel: emptyLabel,
            focusPath: focusPath,
            accessibilityId: accessibilityId,
            header: { EmptyView() }
        )
    }
}
