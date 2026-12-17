import ExpCore
import ExpUI
import SwiftUI

/// EXP-1373 (chats.json `shell`): the INBOX page — pushed from a root
/// page's inbox circle; notifications only (no segments: My issues and
/// Drafts moved to the board's chips), every team's rows. Mark all read rides the header while any is unread.
struct InboxPage: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    /// #EXP-2782: every other signed-in server's rows follow.
    @Environment(\.accountScopes) private var scopes
    @State private var inboxViewModel: InboxViewModel?
    /// #EXP-2782: the other signed-in servers' inboxes, in `scopes` order.
    @State private var others: [InboxViewModel] = []

    var body: some View {
        ZStack {
            AppBackground()
            if let vm = inboxViewModel {
                InboxListContent(viewModel: vm, others: others)
            }
        }
        // #EXP-2168: the pushed page header (THE round back, the title
        // LEFT); Mark all read = the page's own round button, over every
        // signed-in server's rows (#EXP-2782).
        .pageHeader(Chats.Copy.inbox, pushed: true, glyph: nil) {
            let models = ([inboxViewModel].compactMap { $0 } + others).filter { $0.totalUnread > 0 }
            if !models.isEmpty {
                PageHeaderButton(icon: AppIcons.notificationMarkRead, label: "Mark all read") {
                    for model in models { model.markAllRead() }
                }
            }
        } more: {
            EmptyView()
        }
        .onAppear {
            if inboxViewModel == nil {
                inboxViewModel = InboxViewModel(
                    accountId: accountId,
                    db: deps.db,
                    auth: deps.auth,
                    notificationsApi: deps.notificationsApi
                )
            }
            // Re-arm on every appear: pushing an issue detail stops the
            // observation (onDisappear), popping back must resume it.
            inboxViewModel?.startObserving()
            syncOthers()
            for other in others { other.startObserving() }
        }
        .onChange(of: (scopes?.others ?? []).map(\.accountId)) { _, _ in syncOthers() }
        .onDisappear {
            inboxViewModel?.stopObserving()
            for other in others { other.stopObserving() }
        }
        .accessibilityIdentifier("inbox-page")
    }

    /// One inbox per other signed-in server (kept while it stays signed in).
    private func syncOthers() {
        let ids = (scopes?.others ?? []).map(\.accountId)
        let next = ids.map { id in
            others.first { $0.accountId == id } ?? {
                let model = InboxViewModel(accountId: id, db: deps.db, auth: deps.auth, notificationsApi: deps.notificationsApi)
                model.startObserving()
                return model
            }()
        }
        for gone in others where !ids.contains(gone.accountId) { gone.stopObserving() }
        others = next
    }
}
