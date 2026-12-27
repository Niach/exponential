import ExpCore
import ExpUI
import GRDB
import SwiftUI

/// #FEED-191 NEEDS YOU, the phone's page (needs-you.json THE LIST): pushed from
/// the Chats list's first row, the page header with the back control (the
/// Archived page's), over every team. #EXP-2782: over every signed-in server
/// too, one list in THE order (`AllAccounts.needsYou`), each card answered
/// and opened in its own account. #EXP-2779: every entry IS THE decision
/// card, answered right here through THE answer path (`sessions.answer`;
/// a failure is THE toast and the card stays); a plan's corner button opens
/// THE plan page, a question's its chat at the card. #EXP-2776: never a PR.
/// `target` (needs-you.json `deepLink`, a widget row) scrolls its card to the
/// top once.
struct NeedsYouPage: View {
    var target: String?

    @Environment(AppDependencies.self) private var deps
    @Environment(SessionListsModel.self) private var lists
    @Environment(TeamState.self) private var teamState
    @Environment(\.accountId) private var accountId
    @Environment(\.accountScopes) private var scopes
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.toaster) private var toaster

    /// The clock the ages read.
    @State private var now = Date()
    /// Each server's rows' ONE messages (never a transcript), and the ids
    /// whose read landed, by account.
    @State private var messages: [String: [TreeMessage]] = [:]
    @State private var readKeys: [String: String] = [:]
    /// The cards whose answer is in flight or landed (until the entry leaves).
    @State private var pending: Set<String> = []

    /// One signed-in server's lists (the home account's first).
    private struct Source {
        let accountId: String
        let lists: SessionListsModel
        let teamState: TeamState
    }

    private var sources: [Source] {
        [Source(accountId: accountId, lists: lists, teamState: teamState)]
            + (scopes?.others ?? []).map { Source(accountId: $0.accountId, lists: $0.sessionLists, teamState: $0.teamState) }
    }

    var body: some View {
        ZStack {
            AppBackground()
            if lists.loaded {
                let sources = sources
                let tagged = AllAccounts.needsYou(sources.map { source in
                    AllAccounts.Tagged(
                        accountId: source.accountId,
                        value: source.lists.needsYou(me: deps.auth.userId(forAccountId: source.accountId), now: now)
                    )
                })
                let rows = tagged.map(\.value)
                let accountOf = Dictionary(tagged.map { ($0.value.messageId, $0.accountId) }, uniquingKeysWith: { a, _ in a })
                // Each server's read is keyed by its rows' ids.
                let keys = Dictionary(grouping: tagged, by: \.accountId)
                    .mapValues { $0.map(\.value.messageId).sorted().joined(separator: ",") }
                let ready = keys.allSatisfy { readKeys[$0.key] == $0.value }
                let landed = keys.keys.flatMap { messages[$0] ?? [] }
                // #EXP-1950: the installs waiting for this install's approval
                // sit on top; this install waiting itself shows its code.
                let trust = deps.installTrust.snapshot(accountId)
                NeedsYouPageContent(
                    entries: NeedsYou.entries(rows, messages: landed, ready: ready),
                    target: target,
                    waitingCode: trust.waiting ? trust.code : nil,
                    pendingInstalls: trust.rows.count,
                    pending: pending,
                    onOpen: { open($0, accountId: accountOf[$0.messageId] ?? accountId) },
                    onSubmit: { submit($0, accountId: accountOf[$0.messageId] ?? accountId) },
                    teamOf: { row in
                        let source = sources.first { $0.accountId == accountOf[row.messageId] } ?? sources[0]
                        return source.teamState.team(source.lists.chatRoots[row.rootId]?.teamId)
                            .map { ChatRowTeam(name: $0.name, iconUrl: $0.iconUrl) }
                    }
                ) {
                    LivePendingInstalls()
                }
                .background {
                    ForEach(keys.sorted { $0.key < $1.key }, id: \.key) { entry in
                        Color.clear.task(id: "\(entry.key)|\(entry.value)") { await read(accountId: entry.key, key: entry.value) }
                    }
                }
            } else {
                SkeletonRows()
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .pageHeader(NeedsYou.Copy.entry, pushed: true)
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                now = Date()
            }
        }
    }

    /// One server's rows' own messages off its synced store, live. A changed
    /// id set keeps the cards already drawn (an open answer field keeps its
    /// draft and focus) until the new read lands.
    private func read(accountId: String, key: String) async {
        let ids = key.isEmpty ? [] : key.components(separatedBy: ",")
        guard !ids.isEmpty, let pool = try? deps.db.pool(forAccountId: accountId) else {
            messages[accountId] = []
            readKeys[accountId] = key
            return
        }
        let observation = ValueObservation.tracking { db in
            try SessionQueries.messages(db: db, ids: ids).map(TreeMessage.init(messageRow:))
        }
        do {
            for try await next in observation.removeDuplicates().values(in: pool) {
                messages[accountId] = next
                readKeys[accountId] = key
            }
        } catch {}
    }

    /// A plan's corner button = THE plan page; a question's = its chat at the card.
    private func open(_ row: NeedsYou.Row, accountId: String) {
        Task { pushRoute(await AppRoute.openingNeedsYou(row, accountId: accountId, deps: deps)) }
    }

    /// THE answer path, one card at a time each (another card stays
    /// answerable meanwhile); the entry leaves once its message says so.
    private func submit(_ answer: ChatCardAnswer, accountId: String) {
        guard pending.insert(answer.messageId).inserted else { return }
        let attachmentsApi = deps.attachmentsApi
        let toaster = toaster
        Task {
            do {
                // A kept answer's lock is the outbox's.
                if try await !answer.send(accountId: accountId, attachmentsApi: attachmentsApi) { pending.remove(answer.messageId) }
            } catch {
                pending.remove(answer.messageId)
                toaster.error(
                    answer.dismissed
                        ? FeedbackStates.Errors.title(verb: "dismiss", thing: "the card")
                        : FeedbackStates.Errors.title(
                            verb: "answer", thing: answer.decision == nil ? "the question" : "the plan"
                        ),
                    description: error.userFacingMessage
                )
            }
        }
    }
}

/// THE list in its scroll; a pure painter (the `needs-you`,
/// `install-approval` and `install-waiting` specimens too). #EXP-1950: the
/// pending installs' band (`band`, `pendingInstalls` rows) above the list;
/// an install waiting for approval shows THE waiting EmptyState instead.
struct NeedsYouPageContent<Band: View>: View {
    let entries: [NeedsYou.Entry]
    var target: String?
    var waitingCode: String?
    var pendingInstalls = 0
    var pending: Set<String> = []
    var lead: AnyView?
    let onOpen: (NeedsYou.Row) -> Void
    var onSubmit: ((ChatCardAnswer) -> Void)?
    var teamOf: (NeedsYou.Row) -> ChatRowTeam? = { _ in nil }
    @ViewBuilder var band: () -> Band

    /// The deep link's card, once scrolled to.
    @State private var reached: String?
    /// The page's height without the keyboard: a card body's cap.
    @State private var height: CGFloat = 0

    var body: some View {
        if entries.isEmpty, waitingCode == nil, pendingInstalls == 0, lead == nil {
            NeedsYouList(entries: []) { _ in EmptyView() }
                .frame(maxHeight: .infinity)
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: InstallApprovalView.Waiting.listGap) {
                        if let lead { lead }
                        if let waitingCode {
                            InstallWaiting(code: waitingCode)
                        } else {
                            band()
                        }
                        if !entries.isEmpty {
                            NeedsYouList(entries: entries) { entry in
                                card(entry)
                                    // #EXP-2550 KEYBOARD-SAFE: a card's focused
                                    // answer field brings its card above the keyboard.
                                    .environment(\.decisionRevealField, DecisionRevealField { _ in
                                        withAnimation { proxy.scrollTo(entry.id, anchor: .bottom) }
                                    })
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.top, 4)
                    .padding(.bottom, 16)
                }
                .scrollContentBackground(.hidden)
                .scrollDismissesKeyboard(.interactively)
                .onAppear { reach(proxy) }
                .onChange(of: entries) { _, _ in reach(proxy) }
            }
            .background {
                GeometryReader { geometry in
                    Color.clear.onAppear { height = geometry.size.height }
                        .onChange(of: geometry.size.height) { _, next in height = next }
                }
                .ignoresSafeArea(.keyboard)
            }
        }
    }

    /// needs-you.json DEEP LINK: the target's entry at the top, once (when its
    /// card is drawn at its real height); an entry that is gone = the list.
    private func reach(_ proxy: ScrollViewProxy) {
        guard let target, reached != target,
              let entry = entries.first(where: { $0.id == target }), !entry.loading else { return }
        reached = target
        Task { @MainActor in
            await Task.yield()
            proxy.scrollTo(target, anchor: .top)
        }
    }

    @ViewBuilder
    private func card(_ entry: NeedsYou.Entry) -> some View {
        let row = entry.row
        let list = DecisionListEntry(age: row.age, team: teamOf(row), onOpenChat: { onOpen(row) })
        let busy = pending.contains(row.messageId) || AnswerOutbox.shared.locked.contains(row.messageId)
        if let card = entry.card, let model = DecisionModel(card) {
            DecisionCardView(
                model: model,
                sessionName: row.chat,
                canAnswer: onSubmit != nil,
                busy: busy,
                maxBodyHeight: max(160, height * CGFloat(DecisionCard.Layout.maxBodyFraction)),
                onOpenFull: { onOpen(row) },
                list: list,
                onSubmit: { onSubmit?($0) }
            )
        } else {
            NeedsYouCardShell(
                row: row,
                loading: entry.loading,
                busy: busy,
                list: list,
                onOpenFull: { onOpen(row) },
                onDismiss: onSubmit.map { submit in { submit(ChatCardAnswer(messageId: row.messageId, dismissed: true)) } }
            )
        }
    }
}

extension NeedsYouPageContent where Band == EmptyView {
    init(entries: [NeedsYou.Entry], onOpen: @escaping (NeedsYou.Row) -> Void) {
        self.init(entries: entries, onOpen: onOpen) { EmptyView() }
    }
}
