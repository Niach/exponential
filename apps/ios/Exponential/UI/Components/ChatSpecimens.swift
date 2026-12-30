import ExpCore
import ExpUI
import SwiftUI

// Session 58cb32df (chats.json): the iOS styleguide's chat entries (web
// `apps/styleguide` entries `chat-list`, `phone-tab-bar`, `chat-transcript`,
// `chat-menus`, `chat-selection`, the updated `schedule-picker`): the REAL views over specimen
// values. Capture only: `-uiTestingStyleguide <id>` (`ChatCardsScreen`).

/// `chat-list`: THE phone Chats screen over the bottom bar — the large
/// "Chats" headline with the search + inbox circles, the Agents and (#EXP-1733)
/// Apps sections, then
/// the rows under their section headers (#FEED-191; the web entry's and
/// Android's `ChatListSpecimenScreen` composition and data: the draft's list).
struct ChatListSpecimens: View {
    private struct Row: Identifiable {
        let id: String
        let title: String
        let group: String
        let lead: Chats.ChatLead
        let previewKind: Chats.ChatPreviewKind
        let preview: String
        let time: String
        var unread = 0
        var needsYou = false
        var word: ChatRowWord?
        /// S-3: a DONE chat stays, dimmed (`listCases[0]` `dim`).
        var dim = false
        /// #EDE-98: row i wears `marksCases[i % length]` (chats.json).
        var marks: [Chats.ChatMark] = []
    }

    // chats.json `listCases[0].expected` (the model every platform's
    // specimen paints; `ChatsTests` locks the Swift `chatList` to it).
    private static let rows = [
        Row(id: "b", title: "Running one", group: "running", lead: .working,
            previewKind: .working, preview: Chats.Copy.Preview.working, time: "09:25"),
        Row(id: "a", title: "Needs you one", group: "needs_you", lead: .needsYou,
            previewKind: .question, preview: "Question: Snapshot?", time: "09:10", needsYou: true,
            marks: [.team]),
        Row(id: "c", title: "Open PR", group: "recent", lead: .open,
            previewKind: .agent, preview: "Waiting for review", time: "08:30",
            unread: 1, word: .readyToMerge, marks: [.unencrypted]),
        Row(id: "d", title: "Merged", group: "recent", lead: .merged,
            previewKind: .you, preview: "You: ship it", time: Chats.Copy.Time.yesterday, dim: true,
            marks: [.team, .unencrypted]),
    ]

    /// S-3 chats.json `agentRowCases[0].expected`: the pinned agent rows,
    /// the Assistant first (the lead disc always holds the avatar; busy reads
    /// only in the preview).
    private static let agentRows = [
        Chats.AgentChatRow(
            agentId: "as", sessionId: "c-as", name: "Assistant", icon: "bot", color: "#6366f1",
            assistant: true, preview: Chats.ChatPreview(kind: .agent, text: "All chats are on track."),
            time: "09:00", activityAt: "2026-10-23T09:00:00.000Z", unreadCount: 1, needsYou: false, busy: false
        ),
        Chats.AgentChatRow(
            agentId: "ag1", sessionId: "c-ag1", name: "Triage", icon: "bug", color: "#a855f7",
            assistant: false, preview: Chats.ChatPreview(kind: .working, text: Chats.Copy.Preview.working),
            time: "08:00", activityAt: "2026-10-23T08:00:00.000Z", unreadCount: 0, needsYou: false, busy: true
        ),
        Chats.AgentChatRow(
            agentId: "ag2", sessionId: "c-ag2", name: "Designer", icon: "bot", color: "#6366f1",
            assistant: false, preview: Chats.ChatPreview(kind: .question, text: "Question: Which palette?"),
            time: "09:30", activityAt: "2026-10-23T09:30:00.000Z", unreadCount: 1, needsYou: true, busy: false
        ),
    ]

    /// #EXP-1733 chats.json `appRowCases[0].expected`: the Apps section,
    /// by name (Budget has no session yet).
    private static let appRows = [
        Chats.AppChatRow(
            appId: "ap1", slug: "budget", sessionId: nil, name: "Budget", icon: nil, color: nil,
            preview: Chats.ChatPreview(kind: .empty, text: Chats.Copy.Preview.empty),
            time: "", activityAt: nil, unreadCount: 0, needsYou: false, busy: false
        ),
        Chats.AppChatRow(
            appId: "ap3", slug: "triage-board", sessionId: "e-ap3", name: "Triage board", icon: "bug",
            color: "#a855f7", preview: Chats.ChatPreview(kind: .question, text: "Question: Which columns?"),
            time: "09:40", activityAt: "2026-10-23T09:40:00.000Z", unreadCount: 1, needsYou: true, busy: false
        ),
        Chats.AppChatRow(
            appId: "ap2", slug: "working-hours", sessionId: "e-ap2", name: "working hours", icon: "clock",
            color: "#22c55e", preview: Chats.ChatPreview(kind: .working, text: Chats.Copy.Preview.working),
            time: "09:30", activityAt: "2026-10-23T09:30:00.000Z", unreadCount: 1, needsYou: false, busy: true
        ),
    ]

    /// #EXP-1388 `chat-selection`: the selected ids (nil = not selecting):
    /// the Archived entry first, a selected row tinted full width with the
    /// check badge on its disc (nothing shifts) and
    /// THE BAR stands in the tab bar's slot.
    var selection: [String]?

    /// The specimen's archived count (the Archived entry's trailing slot).
    private static let archived = 2

    /// The selected rows as the bar reads them: `b` live (working),
    /// `c` ended with one unread, both the viewer's.
    private static func selectionRow(_ id: String) -> Chats.ChatSelectionRow {
        let row = rows.first { $0.id == id }
        return Chats.ChatSelectionRow(
            sessionId: id,
            rootStatus: row?.group == "recent" ? "ended" : "running",
            unreadCount: row?.unread ?? 0,
            canSteer: true,
            canDelete: true
        )
    }

    /// #FEED-191 `chatSections` over `listCases[0]`, in order.
    private static let sections: [(key: Chats.ChatSectionKey, rows: [Row])] = {
        func key(_ row: Row) -> Chats.ChatSectionKey {
            if row.group == "needs_you" { return .needsYou }
            if row.group == "running" { return .working }
            return row.unread > 0 ? .unread : .chats
        }
        return Chats.ChatSectionKey.allCases.compactMap { section in
            let own = rows.filter { key($0) == section }
            return own.isEmpty ? nil : (section, own)
        }
    }()

    var body: some View {
        NavigationStack {
            ZStack {
                AppBackground()
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        // EXP-1553: the Agents section STAYS while selecting
                        // (agents are never selectable), as in `ChatsView`.
                        ChatSectionHeader(Chats.Copy.Sections.agents)
                        ForEach(Self.agentRows) { row in
                            ChatRowView(
                                title: row.name,
                                time: row.time,
                                preview: row.preview.text,
                                empty: row.preview.kind == .empty,
                                previewLabel: row.preview.kind == .question ? "Question:" : nil,
                                previewItalic: row.preview.kind == .working,
                                needsYou: row.needsYou,
                                unreadCount: row.unreadCount
                            ) { AgentChatLead(row: row) }
                        }
                        ChatSectionHeader(Chats.Copy.Sections.apps)
                        ForEach(Self.appRows) { row in
                            ChatRowView(
                                title: row.name,
                                time: row.time,
                                preview: row.preview.text,
                                empty: row.preview.kind == .empty,
                                previewLabel: row.preview.kind == .question ? "Question:" : nil,
                                previewItalic: row.preview.kind == .working,
                                needsYou: row.needsYou,
                                unreadCount: row.unreadCount
                            ) { AgentChatLead(app: row) }
                        }
                        ForEach(Self.sections, id: \.key) { section in
                            ChatSectionHeader(Chats.Copy.Sections.title(section.key))
                            if section.key == .chats, selection != nil {
                                ChatArchivedRow(count: Self.archived)
                            }
                            ForEach(section.rows) { row in
                                ChatRowView(
                                    title: row.title,
                                    marks: row.marks,
                                    time: row.time,
                                    preview: row.preview,
                                    previewLabel: row.previewKind == .question ? "Question:" : nil,
                                    previewItalic: row.previewKind == .working,
                                    needsYou: row.needsYou,
                                    unreadCount: row.unread,
                                    word: row.word?.text,
                                    wordIcon: row.word == .stack ? AppIcons.prStack : nil,
                                    selected: selection?.contains(row.id) == true
                                ) { ChatLeadMark(lead: row.lead) }
                                .opacity(row.dim ? Chats.Shell.dimOpacity : 1)
                                .chatSelectedTint(selection?.contains(row.id) == true)
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.bottom, 16)
                }
            }
            .pageHeader(Chats.Copy.Headers.chats)
        }
        .environment(\.inboxUnreadCount, 3)
        .overlay(alignment: .bottom) {
            if let selection {
                ChatSelectionBar(
                    count: selection.count,
                    items: Chats.chatSelectionActions(rows: selection.map(Self.selectionRow)),
                    onClose: {},
                    onAction: { _ in }
                )
                .padding(.horizontal, 16)
                .padding(.bottom, 4)
            } else {
                PhoneDock(
                    selected: .chats, chatsBadge: NavBadges.Value(count: 2, tone: .muted), newOpen: .constant(false),
                    moreOpen: .constant(false)
                )
            }
        }
        .accessibilityIdentifier(selection == nil ? "chat-list-specimen" : "chat-selection-specimen")
    }
}

private func specimenCaption(_ text: String) -> some View {
    Text(text)
        .font(.expCaption)
        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
        .padding(.horizontal, 16)
}

/// `phone-tab-bar` (#EXP-2109): the docked bar: Chats selected, Teams
/// selected, the Assistant selected (its glow), the New popup open, the
/// More menu open (#EXP-2171); the count badge on Chats.
struct PhoneTabBarSpecimens: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            specimenCaption("Chats selected")
            bar(.chats)
            specimenCaption("Teams selected")
            bar(.teams)
            specimenCaption("Assistant selected")
            bar(.assistant)
            specimenCaption("New open")
            bar(.chats, newOpen: true)
                .padding(.top, 2 * PhoneDockMetrics.menuRowHeight + 12 + PhoneDockMetrics.menuGap)
            specimenCaption("More open")
            bar(.more, moreOpen: true)
                .padding(
                    .top,
                    CGFloat(Self.moreItems.count) * PhoneDockMetrics.menuRowHeight + 12 + PhoneDockMetrics.menuGap
                )
        }
        .padding(.horizontal, -16)
        .accessibilityIdentifier("phone-tab-bar-specimen")
    }

    /// The rows this app has a page for.
    static let moreItems = Chats.Shell.MoreMenu.items(available: MainNavigator.morePages)
    /// #EXP-2665: CI's row = the scenario's running jobs (muted).
    static let moreBadges: [Chats.Shell.MoreMenu.Item: NavBadges.Value] = [
        .ci: CiPage.runningJobs(runs: CiPage.specimen.runs, jobs: CiPage.specimen.jobs),
    ]

    private func bar(_ selected: Chats.Shell.Tab, newOpen: Bool = false, moreOpen: Bool = false) -> some View {
        PhoneDock(
            selected: selected,
            chatsBadge: NavBadges.Value(count: 2, tone: .muted),
            assistantBadge: NavBadges.Value(count: 3, tone: .muted),
            newOpen: .constant(newOpen),
            moreOpen: .constant(moreOpen),
            moreItems: Self.moreItems,
            moreBadges: Self.moreBadges,
            specimen: true
        )
        .padding(.top, PhoneDockMetrics.raise + PhoneDockMetrics.ring)
    }
}

/// `team-avatar` (#EXP-1645, team-image.json): the marks (a transparent image
/// at 28 and 20, the glyph at 28, 20 and 18) and the Settings › General row with
/// and without an image. No border and no fill: the star's transparency shows
/// the page.
struct TeamAvatarSpecimens: View {
    /// Any non-blank `icon_url`; `sampleLoader` answers it with the star.
    static let sampleUrl = "/api/attachments/team-avatar-specimen"

    /// The styleguide entry's transparent vector mark.
    private static let star: UIImage = {
        let format = UIGraphicsImageRendererFormat()
        format.opaque = false
        return UIGraphicsImageRenderer(size: CGSize(width: 96, height: 96), format: format).image { context in
            let scale: CGFloat = 4
            let points: [(CGFloat, CGFloat)] = [
                (12, 2), (15, 9), (22, 9), (16.5, 13.5), (18.5, 21), (12, 16.5), (5.5, 21), (7.5, 13.5), (2, 9), (9, 9),
            ]
            let path = UIBezierPath()
            for (index, point) in points.enumerated() {
                let at = CGPoint(x: point.0 * scale, y: point.1 * scale)
                if index == 0 { path.move(to: at) } else { path.addLine(to: at) }
            }
            path.close()
            UIColor(red: 0xF9 / 255, green: 0x73 / 255, blue: 0x16 / 255, alpha: 1).setFill()
            context.cgContext.addPath(path.cgPath)
            context.cgContext.fillPath()
        }
    }()

    static let sampleLoader = TeamImageLoader(cached: { _, _ in star }, load: { _, _ in star })

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                TeamAvatar(iconUrl: Self.sampleUrl, size: 28)
                TeamAvatar(iconUrl: Self.sampleUrl, size: 20)
                TeamAvatar(iconUrl: nil, size: 28)
                TeamAvatar(iconUrl: nil, size: 20)
                TeamAvatar(iconUrl: nil, size: 18)
            }
            .foregroundStyle(.white)
            VStack(spacing: 0) {
                TeamImageRow(iconUrl: Self.sampleUrl)
                Rectangle()
                    .fill(GlassTokens.strokeCard)
                    .frame(height: GlassTokens.hairline)
                TeamImageRow(iconUrl: nil)
            }
            .glassSection()
        }
        .environment(\.teamImageLoader, Self.sampleLoader)
        .accessibilityIdentifier("team-avatar-specimen")
    }
}

/// `phone-page-header` (#EXP-1384): THE page header — the large title and
/// the native search + inbox circles, the inbox's count on and off;
/// Devices (pushed from Settings): the detail header.
struct PhonePageHeaderSpecimens: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            specimenCaption("Unread notifications (the inbox count)")
            header(Chats.Copy.Headers.chats, unread: true)
            specimenCaption("All read")
            header(Chats.Copy.Headers.settings, unread: false)
            specimenCaption("Pushed (Devices, the back control)")
            header(Chats.Copy.Headers.devices, unread: false, pushed: true)
        }
        .padding(.horizontal, -16)
        .accessibilityIdentifier("phone-page-header-specimen")
    }

    /// EXP-1647: each header sits straight on the page (web-mobile/Android
    /// draw no band): a bar-tall frame, no clip, the stack's own background
    /// cleared.
    private func header(_ title: String, unread: Bool, pushed: Bool = false) -> some View {
        PageHeaderFrame(title: title, pushed: pushed)
            .environment(\.inboxUnreadCount, unread ? 3 : 0)
            .frame(height: 64)
    }
}

/// One page header in its own navigation stack (pushed = one page deep).
private struct PageHeaderFrame: View {
    let title: String
    let pushed: Bool
    @State private var path: [Int] = []

    var body: some View {
        NavigationStack(path: $path) {
            page(pushed ? Chats.Copy.Headers.settings : title, pushed: false)
                .navigationDestination(for: Int.self) { _ in page(title, pushed: true).bareBackButton() }
        }
        .onAppear { if pushed { path = [1] } }
    }

    private func page(_ title: String, pushed: Bool) -> some View {
        Color.clear
            .modifier(ClearNavigationBackground())
            .pageHeader(title, pushed: pushed)
    }
}

/// The specimen's stacks paint nothing of their own: the styleguide page's
/// background shows through (no band per header).
private struct ClearNavigationBackground: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content
                .containerBackground(.clear, for: .navigation)
                .toolbarBackgroundVisibility(.hidden, for: .navigationBar)
        } else {
            content.toolbarBackground(.hidden, for: .navigationBar)
        }
    }
}

/// `chat-header` (#EXP-1688, chats.json `shell.chatHeader`): THE chat header:
/// a chat waiting on you (#EXP-1732: THE tabs under it), a working one, an
/// agent chat with its telephone and THE `…` (#FEED-239: no gear).
struct ChatHeaderSpecimens: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            specimenCaption(
                "A chat that needs you (\(Int(Chats.Shell.ChatHeader.row))px, always leading)"
            )
            ChatHeader {
                ChatHeaderTitle(
                    title: "Reduce cold start",
                    subtitle: SessionScreen.subtitle(status: SessionScreen.Copy.Status.needsInput, device: "Alex's MacBook", trigger: nil),
                    subtitleTone: .needsYou,
                    marks: [.team, .unencrypted],
                    cli: "claude",
                    mark: .needsYou
                )
            } trailing: {
                more
            }
            SessionScreenTabs(
                tabs: SessionScreen.screen(
                    kind: .session, requested: .chat, open: nil,
                    counts: SessionScreen.Counts(issues: 1, sessions: 6, results: 4)
                ).tabs,
                selection: .chat
            ) { _ in }
            specimenCaption("A working chat")
            ChatHeader {
                ChatHeaderTitle(
                    title: "A title long enough that it truncates on one line",
                    subtitle: SessionScreen.Copy.Status.working,
                    subtitleTone: .working,
                    marks: [.team],
                    cli: "claude",
                    mark: .working
                )
            } trailing: {
                more
            }
            specimenCaption("An agent chat (the telephone)")
            ChatHeader {
                ChatHeaderTitle(
                    title: "Triage",
                    subtitle: SessionScreen.subtitle(status: SessionScreen.Copy.Status.idle, device: "Alex's MacBook", trigger: "every 30 min"),
                    agentIcon: BoardTypeDisplay.iconName(for: "bug"),
                    agentColor: "#a855f7"
                )
            } trailing: {
                HeaderCircleButton(icon: AppIcons.voiceCall, label: "Call") {}
                more
            }
        }
        .padding(.horizontal, -16)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-header-specimen")
    }

    private var more: some View {
        HeaderCircleButton(icon: AppIcons.uiMore, label: "More") {}
    }
}

/// `chat-transcript`: the web entry's phone column — #EXP-1736 ONE
/// transcript read like a group chat (`TranscriptGrouping.transcriptLayout`
/// over the specimen rows): the viewer's own bubbles right, a member's
/// bubble under their initials, the agent's group of two bubbles under its
/// mark, a child session's report as that session's bubble (`›`), each time
/// inside bottom-right; the superseded plan card, the agent's inline preview
/// (THE surface card through the real renderer, its two `reply` presses),
/// the divider pills. #FEED-237 (message-delivery.json): the viewer's own
/// bubbles carry their delivery mark: two checks on the consumed ones, one
/// check (sent), the clock (sending) and the red mark (failed).
struct ChatTranscriptSpecimens: View {
    @Environment(AppDependencies.self) private var deps
    @State private var replied: String?

    /// The web entry's `LAUNCH_SURFACE` (the core catalog).
    static let launchSurface: CardSurface? = {
        func press(_ text: String) -> [String: Any] {
            ["press": ["event": ["name": Chats.SurfaceEnter.replyEvent, "context": ["text": text]]]]
        }
        let root: [String: Any] = [
            "id": "root", "component": "Stack", "props": ["gap": "md"],
            "children": [
                [
                    "id": "stat", "component": "StatTile",
                    "props": [
                        "label": "Cold start, Pixel 6a", "value": "740 ms", "delta": "−47 %", "tone": "success",
                        "trend": [1400, 1310, 1180, 980, 820, 740],
                    ],
                    "children": [] as [Any],
                ],
                [
                    "id": "actions", "component": "Stack", "props": ["direction": "horizontal", "gap": "sm"],
                    "children": [
                        ["id": "ship", "component": "Button", "props": ["label": "Ship snapshot"],
                         "children": [] as [Any], "on": press("Ship the snapshot")],
                        ["id": "keep", "component": "Button", "props": ["label": "Keep profiling", "variant": "secondary"],
                         "children": [] as [Any], "on": press("Keep profiling")],
                    ] as [Any],
                ],
            ] as [Any],
        ]
        return CardSurface.parse(["version": "1.0", "root": root, "data": [String: Any]()])
    }()

    private var context: AgentMarkdownContext {
        AgentMarkdownContext(baseURL: nil, accountId: "", httpClient: deps.httpClient)
    }

    /// The specimen's rows in order (`text` nil = a card drawn below).
    private struct Row {
        let item: TranscriptGrouping.Item
        let text: String?
        let time: String?
        /// #EXP-1772: an `event` row's line (THE inline marker).
        var marker: String? = nil
        /// #FEED-237: an own bubble's delivery mark.
        var status: MessageDelivery.State? = nil
    }

    private static let member = UserEntity(
        id: "u2", name: "Dana Reyes", email: "dana@example.com", image: nil, createdAt: "", updatedAt: ""
    )

    /// #FEED-239: the viewer (Alex) whose own bubbles wear their avatar.
    private static let viewer = UserEntity(
        id: "u1", name: "Alex", email: "alex@example.com", image: nil, createdAt: "", updatedAt: ""
    )

    private static func message(
        _ id: String, _ kind: String, author: String? = nil, session: String? = nil, _ text: String, _ time: String,
        status: MessageDelivery.State? = nil
    ) -> Row {
        Row(
            item: TranscriptGrouping.Item(id: id, kind: .message, authorKind: kind, authorId: author, authorSessionId: session),
            text: text, time: time, status: status
        )
    }

    private static func card(_ id: String) -> Row {
        Row(item: TranscriptGrouping.Item(id: id, kind: .full), text: nil, time: nil)
    }

    private static func event(_ id: String, _ text: String) -> Row {
        Row(item: TranscriptGrouping.Item(id: id, kind: .full), text: nil, time: nil, marker: text)
    }

    private static let rows: [Row] = [
        message("m1", "user", author: "u1", "Cold start is at 1.4 s on the Pixel 6a. Profile the launch path and cut the sync bootstrap out of it.", "21:02", status: .read),
        // #FEED-237: the viewer's own bubbles in every delivery state, high
        // enough to sit in the captured viewport.
        message("o1", "user", author: "u1", "Use the Pixel 6a numbers as the baseline.", "21:02", status: .sent),
        message("o2", "user", author: "u1", "And keep the cache behind a flag.", "21:03", status: .sending),
        message("o3", "user", author: "u1", "Ping me when it's under a second.", "21:03", status: .failed),
        message("m2", "user", author: "u2", "Seeing the same on the Galaxy A54.", "21:04"),
        // #EXP-1864: a notice (the agent's quiet turn) = THE inline marker
        // on its own line, never a trace beside the avatar.
        event("q1", TranscriptGrouping.traceNotice("mcp__exponential__exponential_session_self_quiet") ?? ""),
        message("m3", "agent", "Deferred the shape subscribe until after the first frame and added a board snapshot cache.", "21:14"),
        message("m4", "agent", "Here's where the time went:", "21:14"),
        card("surface"),
        message("m5", "agent", session: "c1", "Measured on the Galaxy A54: 760 ms cold, 310 ms warm.", "21:31"),
        card("superseded"),
        card("compact"),
        message("m6", "user", author: "u1", "Anything new overnight?", "09:02", status: .read),
        message("m7", "agent", "Three reports, all about the iPad sign-in. I linked them to #APP-19.", "09:03"),
        // #EXP-1772: a busy agent chat: a schedule fire above the reply it
        // got, a merge event, a session's relay.
        event("e1", SessionTree.ChatCopy.events["trigger_schedule"] ?? "Schedule"),
        message("m8", "agent", "PR #412 merged overnight; the iPad sign-in reports stopped.", "07:00"),
        event("e2", "Merged PR #412"),
        message("x2", "agent", session: "c-fix", "Verified on the iPad: sign-in keeps the return URL, and the redirect loop is gone on Safari too.", "08:41"),
        card("new"),
    ]

    private static let layouts: [String: TranscriptGrouping.RowLayout] = {
        let input = TranscriptGrouping.Input(
            viewerId: "u1",
            chat: TranscriptGrouping.Chat(sessionId: "a1", title: "Triage", agentId: "ag1", originSessionId: nil),
            members: [TranscriptGrouping.Named(id: "u1", name: "Alex"), TranscriptGrouping.Named(id: "u2", name: "Dana Reyes")],
            agents: [TranscriptGrouping.Named(id: "ag1", name: "Triage")],
            sessions: [
                TranscriptGrouping.KnownSession(id: "c1", title: "Measure on the Galaxy A54", agentId: nil),
                TranscriptGrouping.KnownSession(id: "c-fix", title: "Fix the sign-in redirect", agentId: nil),
            ],
            items: rows.map(\.item)
        )
        return Dictionary(uniqueKeysWithValues: TranscriptGrouping.transcriptLayout(input).map { ($0.id, $0) })
    }()

    private static func avatar(_ sender: TranscriptGrouping.Sender) -> SenderAvatarModel {
        switch sender.kind {
        case .member: .member(user: sender.id == member.id ? member : nil, id: sender.id)
        case .agent: .agent(UserAvatarAgent(icon: "bug", color: "#f59e0b"))
        case .session: .session
        }
    }

    @ViewBuilder
    private func rowContent(_ row: Row, layout: TranscriptGrouping.RowLayout?) -> some View {
        if let text = row.text {
            if layout?.side == .own {
                UserMessageBubble(
                    text: text, context: context, caption: row.time, status: row.status,
                    actions: row.status.map { MessageDelivery.bubbleActions(state: $0, stored: $0 != .failed) } ?? [],
                    tail: layout?.tail == true
                )
            } else {
                MessageBubble(
                    side: .other,
                    author: layout?.name == true ? layout?.sender?.displayName : nil,
                    time: row.time,
                    onPress: layout?.sender?.link.map { _ -> () -> Void in {} },
                    tail: layout?.tail == true
                ) {
                    AgentMarkdownText(text: text, context: context, hugsWidth: true)
                }
            }
        } else if let marker = row.marker {
            TranscriptMarkerRow(label: marker)
        } else {
            switch row.item.id {
            case "surface":
                if let surface = Self.launchSurface {
                    SurfaceCardRow(surface: surface, title: "Launch path", animate: false) { event in
                        if case let .post(body, _)? = ChatExpress.surfaceAction(event, origin: ChatExpress.showActionOrigin("launch")) {
                            replied = body
                        }
                    }
                }
                if let replied {
                    Text("reply → \(replied)")
                        .font(.expMono(.caption))
                        .foregroundStyle(DesignTokens.Semantic.green)
                        .accessibilityIdentifier("surface-reply-echo")
                }
            case "superseded":
                SupersededPlanCard()
            case "compact":
                TranscriptDividerPill(icon: AppIcons.codingCompact, text: "\(Chats.Copy.Dividers.compact) · 18:20")
            default:
                TranscriptDividerPill(icon: AppIcons.uiClean, text: "\(Chats.Copy.Dividers.new) · 09:30")
            }
        }
    }

    /// #EXP-1873 + #FEED-317 (transcript-grouping.json `checkInSpecimen`):
    /// an agent chat's ticks through `feedRows`: quiet runs = ONE tool-group
    /// line each (the agent's trace line beside its avatar, its work folded),
    /// the one that answered keeps its marker above the bubble.
    private var checkIns: some View {
        let rows = TranscriptGrouping.checkInSpecimen
        let kinds = rows.map(\.kind)
        let shown = TranscriptGrouping.feedRows(kinds)
        let agent = TranscriptGrouping.checkInSpecimenAgent
        let avatar = SenderAvatarModel.agent(UserAvatarAgent(icon: agent.icon, color: agent.color))
        // The agent's group: a run line or the bubble after a full row opens it.
        let opens = Self.checkInGroupOpens(rows, shown: shown)
        return VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                switch shown[index] {
                case .hidden:
                    EmptyView()
                case .row where row.kind == .work:
                    // #FEED-317: the agent's work is never drawn here.
                    EmptyView()
                case let .checkIn(count):
                    TranscriptRow(side: .other, gap: 0, avatar: opens.contains(index) ? avatar : nil) {
                        ScheduleRunRow(
                            times: TranscriptGrouping.checkInTicks(kinds, index: index, count: count).map { rows[$0].time }
                        )
                    }
                case .row:
                    if row.kind == .schedule {
                        TranscriptMarkerRow(label: TranscriptGrouping.Copy.markers["schedule"] ?? "")
                    } else if row.kind == .quiet {
                        TranscriptMarkerRow(label: TranscriptGrouping.traceNotice("exponential_session_self_quiet") ?? "")
                    } else {
                        // A real agent bubble: its avatar, name and tail.
                        TranscriptRow(side: .other, gap: 0, avatar: avatar) {
                            MessageBubble(side: .other, author: agent.name, time: row.time, tail: true) {
                                AgentMarkdownText(text: row.text ?? "", context: context, hugsWidth: true)
                            }
                        }
                    }
                }
            }
        }
        .padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-check-in-specimen")
    }

    /// The specimen rows that open the agent's group (wear its avatar): a
    /// run line or a bubble after a full row (a marker, a notice).
    private static func checkInGroupOpens(
        _ rows: [TranscriptGrouping.CheckInSpecimenRow], shown: [TranscriptGrouping.FeedRowShown]
    ) -> Set<Int> {
        var opens: Set<Int> = []
        var open = false
        for (index, row) in rows.enumerated() where row.kind != .work {
            switch shown[index] {
            case .hidden: continue
            case .checkIn:
                if !open { opens.insert(index) }
                open = true
            case .row:
                if row.kind == .schedule || row.kind == .quiet {
                    open = false
                } else {
                    opens.insert(index)
                    open = true
                }
            }
        }
        return opens
    }

    /// #EXP-2074 (chat-express.json, the ×4 sample): a subagent tab's
    /// narration with one Express block, drawn by THE lane row the focused
    /// tab draws (`SubagentLaneRow` over the main lane's Express path): the
    /// subagent's name + tail on the first prose bubble, the block in place,
    /// the time on the last prose bubble.
    static let expressSample = "Checked the three lanes.\n<a2ui>\nroot = Stack(children=[title, ship])\ntitle = Text(text=\"Build 1482 is green\")\nship = Button(label=\"Ship it\", on={press: Event(\"reply\", userMessage=\"Ship it\")})\n</a2ui>\nAll green."

    private var subagentLane: some View {
        TranscriptRow(side: .other, gap: 0, avatar: .session) {
            SubagentLaneRow(
                row: .single(.narration(
                    id: 1, text: Self.expressSample, messageId: "msg_sub_1", subagentId: "sub-1",
                    at: 1_763_457_000_000
                )),
                context: context, nested: false, live: false,
                author: "Explore", tail: true,
                express: ExpressLane(
                    key: { _, messageId in
                        (ChatExpress.feedRowKey(sessionId: "s-subagent-specimen", messageId: messageId, firstSeq: 1), nil)
                    },
                    final: true
                )
            )
        }
        .padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("subagent-lane-express-specimen")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // #EXP-1943: the call card + call view on top (the shot's first screen).
            CallSpecimens()
            // #EXP-2074: a subagent tab's narration with one Express block.
            subagentLane
            // #EXP-1873: the check-ins first, the shot's first screen.
            checkIns
            ForEach(Self.rows, id: \.item.id) { row in
                let layout = Self.layouts[row.item.id]
                // #FEED-239: the viewer's own group wears Alex's avatar right.
                TranscriptRow(layout: layout, avatar: Self.avatar, ownAvatar: .member(user: Self.viewer, id: "u1")) {
                    rowContent(row, layout: layout)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-transcript-specimen")
    }
}

/// `chat-menus` (web `ChatMenusSpecimen`'s set + captions ×4): #FEED-239
/// THE session screen menu (`SessionScreen.menu`) of a chat, an agent for
/// its owner and for a member, an app on a phone, then the delete confirm
/// (THE `GlassAlert`).
struct ChatMenuSpecimens: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            captioned("A chat") {
                menu("Spike: offline queue", screenMenu(.session, settings: false, delete: true))
            }
            captioned("The agent menu (owner)") {
                menu("Triage", screenMenu(.agent, settings: true))
            }
            captioned("The agent menu (member)") {
                menu("Triage", screenMenu(.agent, settings: false))
            }
            captioned("An app on a phone") {
                menu("Arbeitsstunden", screenMenu(.app, settings: true, publish: true, export: true, delete: true))
            }
            captioned("The delete confirm") {
                GlassAlert(
                    title: Chats.chatDeleteTitle(1),
                    message: Chats.Copy.ConfirmDelete.body,
                    actions: [
                        GlassAlertAction(PullRequestStack.cancelLabel, role: .outline, isCancel: true, id: "cancel") {},
                        GlassAlertAction(Chats.Copy.Menu.delete, role: .destructive, id: "delete") {},
                    ]
                )
            }
        }
        .accessibilityIdentifier("chat-menus-specimen")
    }

    private func captioned(_ text: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(text)
                .font(.expCaption)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            content()
        }
    }

    private func screenMenu(
        _ kind: SessionScreen.Kind, settings: Bool, publish: Bool = false, export: Bool = false, delete: Bool = false
    ) -> [ChatMenuSheet.Entry] {
        ChatMenuSheet.screenEntries(
            SessionScreen.menu(
                kind: kind, phone: true, member: true, linkIssue: kind != .app, settings: settings,
                publish: publish, export: export, delete: delete
            ),
            kind: kind
        )
    }

    private func menu(_ title: String, _ entries: [ChatMenuSheet.Entry]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.expHeadline)
                .foregroundStyle(.white)
                .padding(.horizontal, 12)
                .padding(.top, 12)
            ForEach(Array(entries.enumerated()), id: \.element) { index, entry in
                // The live sheet's own separator rule (Stop / Agent settings
                // sit apart from the conversation pair).
                if index > 0, ChatMenuSheet.separates(entries[index - 1], entry) {
                    GlassDivider().padding(.vertical, 4)
                }
                GlassMenuItemLabel(
                    ChatMenuSheet.label(entry),
                    icon: ChatMenuSheet.icon(entry),
                    destructive: ChatMenuSheet.destructive(entry),
                    chevron: ChatMenuSheet.opensSheet(entry)
                )
            }
        }
        .padding(.bottom, 6)
        .background(GlassSheetTokens.background, in: RoundedRectangle(cornerRadius: GlassSheetTokens.cornerRadius))
    }
}

/// `schedule-picker`: THE trigger rows on the new `minutes` repeat.
struct SchedulePickerSpecimens: View {
    @State private var minutes = ScheduleDraft(cron: "*/10 * * * *", tz: "Europe/Vienna")
    @State private var daily = ScheduleDraft(cron: "0 9 * * 1-5", tz: "Europe/Vienna")

    var body: some View {
        // The trigger sheet's own form chrome (`TriggerForm`).
        Form {
            Section { ScheduleFields(draft: $minutes) }
                .listRowBackground(glassFormRowFill)
            Section { ScheduleFields(draft: $daily) }
                .listRowBackground(glassFormRowFill)
        }
        .scrollContentBackground(.hidden)
        .frame(height: 460)
        .padding(.horizontal, -16)
        .accessibilityIdentifier("schedule-picker-specimen")
    }
}

/// `mention-pill` (session e4a04d22): a chat's `@email` renders as the
/// comments' round name pill once it resolves to a team member; an address
/// that is no member stays text. The real markdown path
/// (`AgentIssueRefContext.mentionMembers`).
struct MentionPillSpecimens: View {
    @Environment(AppDependencies.self) private var deps

    static let members = [MentionMember(name: "Ada Lovelace", email: "ada@example.com")]

    private var context: AgentMarkdownContext {
        AgentMarkdownContext(
            baseURL: nil, accountId: "", httpClient: deps.httpClient,
            issueRefs: AgentIssueRefContext(
                teamId: "", db: deps.db, onOpen: { _ in }, mentionMembers: Self.members
            )
        )
    }

    /// EXP-1553: THE web styleguide entry ×4 — a member's pill in a chat
    /// line, an unresolved address left as written; no bubbles, no card.
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            AgentMarkdownText(text: "Ready for review, @ada@example.com", context: context)
            AgentMarkdownText(text: "cc @x@y.com", context: context)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("mention-pill-specimen")
    }
}

/// #EXP-2742 `inline-refs` (capture only): agent prose through THE
/// tokenizer, every chip kind (issue, PR by state, branch, commit, CI run
/// and job, repo, session, mention) over inline-refs.json's world, and a
/// link to nothing synced left plain.
struct InlineRefsSpecimens: View {
    @Environment(AppDependencies.self) private var deps

    static let world: InlineRefs.World = {
        var world = InlineRefs.World()
        let repos = [RepoPage.LinkRepo(id: "r-tools", slug: "tools", fullName: "acme/tools", provider: "ecode")]
        let pulls: [Int: InlineRefs.Pull] = [
            106: InlineRefs.Pull(title: "Inline refs", state: "open"),
            7: InlineRefs.Pull(title: "Old work", state: "merged"),
            8: InlineRefs.Pull(title: "Dropped", state: "closed"),
        ]
        world.issue = { $0 == "EXP-42" ? (identifier: "EXP-42", title: "Fix the flicker") : nil }
        world.member = { $0 == "ana@acme.dev" ? "Ana" : nil }
        world.session = { $0 == "s1" ? "Fix the flicker" : nil }
        world.repos = { repos }
        world.pull = { _, number in pulls[number] }
        world.ciRun = { $0 == "r1" ? InlineRefs.CiRunRef(name: "test", number: 42, status: .failed) : nil }
        world.ciJob = { $0 == "j1" ? InlineRefs.CiJobRef(runId: "r1", name: "gate", status: .failed) : nil }
        return world
    }()

    static let lines = [
        "Opened ~/repos/tools/pulls/106 for #EXP-42 on ~/repos/tools/tree/exp/inline-refs, at ~/repos/tools/commits/9c72e28c6f.",
        "CI: ~/ci/r1?job=j1 failed in ~/ci/r1; ~/repos/tools/pulls/7 landed, ~/repos/tools/pulls/8 was dropped.",
        "Everything lives in ~/repos/tools, picked up from ~/sessions/s1. cc @ana@acme.dev",
        "Not synced here, so a plain link: ~/repos/tools/pulls/404",
    ]

    private var context: AgentMarkdownContext {
        AgentMarkdownContext(
            baseURL: URL(string: "https://app.exponential.at"), accountId: "", httpClient: deps.httpClient,
            specimenWorld: (team: "acme", world: Self.world)
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Self.lines, id: \.self) { line in
                AgentMarkdownText(text: line, context: context)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("inline-refs-specimen")
    }
}

/// #EXP-1662 `plan-page` capture (`-uiTestingStyleguide plan-page`, presented
/// by the navigator beside `ChatCardsScreen`).
struct PlanPageSpecimenScreen: View {
    static let kinds: Set<String> = ["plan-page"]

    /// plan-page.json `specimen.card` (THE styleguide plan-page specimen ×4).
    static let planPageCard: TreeMessageCard? = TreeMessageCard.parse(###"{"kind": "plan", "pages": [{"title": null, "text": "# Plan: editor-first app creation\n\nA new app opens straight in the editor; every app gets an MCP endpoint.", "pictures": [], "question": {"id": "endpoint", "prompt": "How should clients address the MCP endpoint for a team's apps?", "multi": false, "custom": true, "options": [{"label": "One endpoint per team", "description": "/mcp/t/acme, tools prefixed by app", "picture": null}, {"label": "One endpoint per app", "description": "/mcp/apps/:id", "picture": null}]}}, {"title": "Current state", "text": "- Creating an app starts from a form.\n- The editor opens only after the first save.", "pictures": [], "question": null}, {"title": "Part A: editor-first creation", "text": "The editor opens on an empty canvas with the chat docked.\n\n![web editor new](/api/attachments/sg-1)\n![web editor preview](/api/attachments/sg-2)\n![web editor data](/api/attachments/sg-3)\n![web editor versions](/api/attachments/sg-4)", "pictures": [], "question": null}, {"title": "Part B: MCP for eApps", "text": "Each team's apps answer at one MCP endpoint, scoped by a team token.", "pictures": [], "question": null}, {"title": "Phased issues", "text": "1. The contract\n2. The editor\n3. The MCP endpoint", "pictures": [], "question": null}, {"title": null, "text": null, "pictures": [], "question": {"id": "chat", "prompt": "Keep the floating chat layout in the editor?", "multi": false, "custom": false, "options": [{"label": "Keep it", "description": null, "picture": null}, {"label": "Dock it right", "description": null, "picture": null}]}}], "decision": null, "pictures": [{"label": "web-editor-1", "attachmentId": "sg-1", "width": 1440, "height": 900}, {"label": "web-editor-2", "attachmentId": "sg-2", "width": 1440, "height": 900}, {"label": "web-editor-3", "attachmentId": "sg-3", "width": 1440, "height": 900}, {"label": "web-editor-4", "attachmentId": "sg-4", "width": 1440, "height": 900}]}"###)

    var body: some View {
        ZStack {
            AppBackground()
            PlanPageSpecimen(card: Self.planPageCard)
        }
        .preferredColorScheme(.dark)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-cards-screen")
    }
}

/// #FEED-191 `needs-you` (#EXP-2779, needs-you.json `specimenCases`,
/// hardcoded ×4): the phone entry row, then THE list of full decision cards
/// (each `draft` = its step and picks), answered in place.
struct NeedsYouSpecimens: View {
    private struct Specimen {
        let messageId: String
        let chat: String
        let age: String
        let step: Int
        /// The picks by question id (a question card's own = "").
        let picks: [String: [String]]
        let card: String
    }

    private static let specimens = [
        Specimen(
            messageId: "ny-plan", chat: "Cold start", age: "24m", step: 0,
            picks: [:],
            card: ###"{"kind": "plan", "title": "Lazy-load the markdown editor", "pages": [{"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.\n\nThe editor still loads eagerly with the first screen. Loading it on first focus saves another ~90 ms, but it touches the editor entry point.", "pictures": [], "question": null}, {"title": "The markdown editor", "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null}, {"label": "Separate PR", "description": null}]}}, {"title": "Devices", "text": null, "pictures": [], "question": {"id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [{"label": "Pixel 6a", "description": "CI device"}, {"label": "Galaxy A54", "description": "Slowest we support"}]}}]}"###
        ),
        Specimen(
            messageId: "ny-question", chat: "Release page", age: "1h", step: 0,
            picks: ["": ["Keep zinc"]],
            card: ###"{"kind": "question", "question": "Which palette should the release page use?", "multi": false, "custom": true, "options": ["Keep zinc", "Warm gray"], "optionDescriptions": ["Matches the app today", "Closer to the new website"]}"###
        ),
        Specimen(
            messageId: "ny-review", chat: "Galaxy A54", age: "2h", step: 3,
            picks: ["q-lazy": ["Yes, in this PR"], "q-devices": ["Pixel 6a", "Galaxy A54"]],
            card: ###"{"kind": "plan", "title": "Ship the editor change", "pages": [{"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.\n\nThe editor still loads eagerly with the first screen. Loading it on first focus saves another ~90 ms, but it touches the editor entry point.", "pictures": [], "question": null}, {"title": "The markdown editor", "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null}, {"label": "Separate PR", "description": null}]}}, {"title": "Devices", "text": null, "pictures": [], "question": {"id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [{"label": "Pixel 6a", "description": "CI device"}, {"label": "Galaxy A54", "description": "Slowest we support"}]}}]}"###
        ),
    ]

    private static let entries: [NeedsYou.Entry] = specimens.map { specimen in
        let card = TreeMessageCard.parse(specimen.card)
        let plan = card?.kind == "plan"
        let message = TreeMessage(
            id: specimen.messageId, sessionId: specimen.messageId, authorKind: "agent", authorId: nil, body: "",
            card: card, answeredAt: nil, consumedAt: nil, createdAt: ""
        )
        return NeedsYou.Entry(
            row: NeedsYou.Row(
                messageId: specimen.messageId, sessionId: specimen.messageId, rootId: specimen.messageId,
                kind: plan ? .plan : .question, opens: plan ? .plan : .card, title: "", chat: specimen.chat,
                meta: "", age: specimen.age, createdAt: ""
            ),
            card: SessionChatRow.askCard(message)
        )
    }

    var body: some View {
        ZStack {
            AppBackground()
            NeedsYouPageContent(
                entries: Self.entries,
                lead: AnyView(NeedsYouEntryRow(count: Self.entries.count)),
                onOpen: { _ in },
                onSubmit: { _ in }
            ) {
                EmptyView()
            }
        }
        .onAppear {
            // web `initialDraft`: each card's step and picks.
            let drafts = DecisionDrafts.shared
            for specimen in Self.specimens where drafts.steps[specimen.messageId] == nil {
                drafts.steps[specimen.messageId] = specimen.step
                let draft = drafts.draft(specimen.messageId)
                for (questionId, labels) in specimen.picks {
                    draft.picks[questionId] = labels
                }
            }
        }
    }
}

/// #FEED-191 `results-tab` (results-tab.json `tab.specimen` = `cases[1]`,
/// hardcoded ×4): the tab body, no PR block, THE committed sample pictures.
/// `results-tab-lightbox` = the same with THE lightbox open on picture 1.
struct ResultsTabSpecimens: View {
    var lightbox = false

    private static let results = [
        ResultsTab.Result(
            id: "res-web", sessionId: "c1", sessionName: "Web draft", createdAt: 1_799_992_800_000, age: "2h",
            title: "Label picker", description: nil,
            pictures: [
                ResultsTab.Picture(label: "web picker", attachmentId: "att-w", width: 1600, height: 1000, caption: "Mixed state"),
                ResultsTab.Picture(label: "ios picker", attachmentId: "att-i", width: 1179, height: 2556, caption: nil),
            ],
            surface: true
        ),
        ResultsTab.Result(
            id: "old-result", sessionId: "r1", sessionName: "Batch-edit labels", createdAt: 1_799_222_400_000, age: "9d",
            title: "First draft", description: nil, pictures: [], surface: true
        ),
    ]

    @State private var opened: PictureViewerSet?

    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                ResultsTabView(
                    results: Self.results,
                    onOpenPicture: { result, index in opened = resultPictureSet(result, start: index) },
                    lead: { EmptyView() },
                    thumbnail: { ResultThumbnailImage(picture: $0, onOpen: $1) },
                    surface: { _ in EmptyView() }
                )
                .padding(16)
            }
        }
        .pictureViewer($opened)
        .onAppear {
            if lightbox { opened = resultPictureSet(Self.results[0], start: 1) }
        }
    }
}

/// #EXP-1662 `plan-page`, the phone form (web `PlanPageSpecimen`): #EXP-1732
/// the plan as an OPENED item (a page pushed over the chat): THE chat header
/// with its back and the plan's title, the plan page's body under it, waiting.
private struct PlanPageSpecimen: View {
    let card: TreeMessageCard?

    private var row: ChatPlanRow? {
        let message = TreeMessage(
            id: "plan-specimen", sessionId: "plan-specimen-session", authorKind: "agent", authorId: nil, body: "",
            card: card, answeredAt: nil, consumedAt: nil, createdAt: "1970-01-01T00:00:00.000Z",
            authorSessionId: "plan-specimen-session"
        )
        if case let .plan(row)? = SessionChatRow.askCard(message) { return row }
        return nil
    }

    var body: some View {
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                ChatHeader {
                    Text(PlanPage.Copy.title)
                        .font(.exp(size: CGFloat(Chats.Shell.ChatHeader.title), weight: .semibold))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                } trailing: {
                    EmptyView()
                }
                Rectangle()
                    .fill(GlassTokens.strokeCard)
                    .frame(height: GlassTokens.hairline)
                if let row {
                    PlanPageBody(card: row, pictureSizes: card?.pictures ?? [], onSubmit: { _ in })
                }
            }
        }
    }
}

/// EXP-1459 `sealed-locked` (sealed-content.json `placeholder`): content this
/// install can't open (yet), the web entry's composition: in the transcript
/// THE divider pill with the lock (no time), never a bubble; in the chats
/// list the preview line italic muted, like `working`.
struct SealedLockedSpecimens: View {
    @Environment(AppDependencies.self) private var deps

    private var context: AgentMarkdownContext {
        AgentMarkdownContext(baseURL: nil, accountId: "", httpClient: deps.httpClient)
    }

    private func pill(_ reason: LockedReason) -> some View {
        TranscriptDividerPill(
            icon: AppIcons.conceptOrName(SealedPlaceholder.icon) ?? SealedPlaceholder.icon,
            text: SealedPlaceholder.copy(reason)
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 14) {
                UserMessageBubble(
                    text: "Cold start is at 1.4 s on the Pixel 6a. Profile the launch path and cut the sync bootstrap out of it.",
                    context: context,
                    caption: "21:02"
                )
                pill(.noKey)
                MessageBubble(side: .other, time: "21:14") {
                    AgentMarkdownText(text: "Deferred the shape subscribe until after the first frame.", context: context, hugsWidth: true)
                }
                pill(.unreadable)
            }
            VStack(alignment: .leading, spacing: 0) {
                ChatRowView(
                    title: "Running one", time: "09:25",
                    preview: SealedPlaceholder.copy(.noKey), previewItalic: true
                ) { ChatLeadMark(lead: .working) }
                ChatRowView(
                    title: "Needs you one", time: "09:10",
                    preview: "Question: Snapshot?", previewLabel: "Question:", needsYou: true
                ) { ChatLeadMark(lead: .needsYou) }
                ChatRowView(
                    title: "Open PR", time: "08:30",
                    preview: SealedPlaceholder.copy(.unreadable), previewItalic: true,
                    unreadCount: 1, word: ChatRowWord.readyToMerge.text
                ) { ChatLeadMark(lead: .open) }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sealed-locked-specimen")
    }
}

/// #EXP-1611 (styleguide `pr-checks`, pr-checks.json): THE header pill —
/// since #EXP-1710 the merge train's STATUS pill (merge-train.json
/// `statusPill`), every case in fixture order — then the Checks panel the
/// pill's tap opens, over the fixture's `specimen` (checks + now).
struct PrChecksSpecimens: View {
    /// pr-checks.json `specimen.checks`.
    static let checks: [PrChecks.Check] = [
        PrChecks.Check(
            name: "lint", status: "completed", conclusion: "success",
            startedAt: "2026-11-01T12:00:00.000Z", completedAt: "2026-11-01T12:00:38.000Z",
            detailsUrl: "https://github.com/o/r/actions/runs/1/job/5"
        ),
        PrChecks.Check(
            name: "e2e", status: "in_progress", startedAt: "2026-11-01T12:07:57.000Z",
            detailsUrl: "https://github.com/o/r/actions/runs/1/job/2"
        ),
        PrChecks.Check(name: "docs", status: "completed", conclusion: "skipped"),
        PrChecks.Check(
            name: "gate", status: "completed", conclusion: "failure",
            startedAt: "2026-11-01T12:00:00.000Z", completedAt: "2026-11-01T12:04:12.000Z",
            detailsUrl: "https://github.com/o/r/actions/runs/1/job/1"
        ),
        PrChecks.Check(
            name: "android", status: "queued",
            detailsUrl: "https://github.com/o/r/actions/runs/1/job/3"
        ),
    ]

    /// pr-checks.json `specimen.now`.
    static let now = WireTimestamps.parse("2026-11-01T12:10:00.000Z") ?? Date()

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            // #EXP-1710: EVERY merge-train.json `statusPill` case, fixture
            // order, in one wrapping row (`MergeTrain.specimen`).
            FlowLayout(spacing: 8, centersLines: true) {
                ForEach(Array(MergeTrain.specimen.enumerated()), id: \.offset) { index, input in
                    let pill = input.pill
                    MergeStatusPill(
                        view: pill, action: pill.tap == nil ? nil : Optional({}), identifier: "pr-checks-pill-\(index)"
                    )
                }
            }
            // The pill's tap: the check rows ARE the menu (no back row).
            panel {
                PrChecksMenuRows(rows: PrChecks.checksList(Self.checks, now: Self.now))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pr-checks-specimen")
    }

    /// THE Menu's sheet ground, as the chat-menus specimen draws it.
    private func panel(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            content()
        }
        .padding(.vertical, 12)
        .padding(.horizontal, GlassSheetTokens.headerHPadding - GlassMenuTokens.itemHPadding)
        .background(GlassSheetTokens.background, in: RoundedRectangle(cornerRadius: GlassSheetTokens.cornerRadius))
    }
}

/// #NEW-146: THE elicitation card specimen (`sg_elicitation-card`, web
/// `ElicitationCardSpecimen`, elicitation-card.json ×4): the fixture's
/// device-built cards (`ElicitationCard.Specimen`, locked to `cardCases`)
/// through the REAL row model and `ChatAskCard`: the waiting form, the clean
/// url review, the warned one and the form answered.
struct ElicitationCardSpecimens: View {
    private static func row(_ id: String, _ json: String, answered: Bool = false) -> SessionChatRow? {
        guard var object = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] else { return nil }
        if answered {
            let defaults = ((object["surface"] as? [String: Any])?["data"] as? [String: Any])?["form"] as? [String: Any] ?? [:]
            let stamped = defaults.merging(ElicitationCard.Specimen.answeredData.mapValues(\.any)) { _, person in person }
            object["answer"] = ElicitationCard.Copy.submit
            object["answers"] = [ElicitationCard.Copy.submit]
            object["surfaceData"] = [ElicitationCard.formKey: stamped]
        }
        return SessionChatRow.askCard(TreeMessage(
            id: id,
            sessionId: "s-1",
            authorKind: "agent",
            authorId: nil,
            body: "",
            card: TreeMessageCard(object: object),
            answeredAt: answered ? "2026-11-26T12:00:00.000Z" : nil,
            consumedAt: nil,
            createdAt: "2026-11-26T11:59:00.000Z",
            authorSessionId: nil
        ))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            section(ElicitationCard.Copy.Specimen.form, Self.row("e1", ElicitationCard.Specimen.form))
            section(ElicitationCard.Copy.Specimen.url, Self.row("e2", ElicitationCard.Specimen.url))
            section(ElicitationCard.Copy.Specimen.warned, Self.row("e3", ElicitationCard.Specimen.warned))
            section(ElicitationCard.Copy.Specimen.answered, Self.row("e4", ElicitationCard.Specimen.form, answered: true))
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("elicitation-card-specimen")
    }

    private func section(_ title: String, _ row: SessionChatRow?) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.expCaption)
                .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            if let row {
                ChatAskCard(row: row)
            }
        }
    }
}

/// #EXP-2740 `annotate` (annotation.json `specimen`, hardcoded ×4): THE
/// viewer in annotate mode over the committed sample picture `sg-1`, the
/// specimen's marks drawn, the note tool and red picked, note 2's row open
/// over the toolbar.
struct AnnotateSpecimen: View {
    private static let marks: [AnnotationMark] = [
        .pen(color: "red", points: [
            [0.24, 0.08], [0.3, 0.03], [0.5, 0.02], [0.7, 0.04], [0.74, 0.12], [0.72, 0.33],
            [0.6, 0.37], [0.35, 0.37], [0.25, 0.33], [0.23, 0.2], [0.25, 0.07],
        ].map { AnnotationPoint($0[0], $0[1]) }),
        .arrow(color: "yellow", from: AnnotationPoint(0.54, 0.88), to: AnnotationPoint(0.68, 0.88)),
        .box(color: "blue", from: AnnotationPoint(0.8, 0.18), to: AnnotationPoint(0.97, 0.29)),
        .note(color: "red", n: 1, at: AnnotationPoint(0.74, 0.04), text: "Hero half as tall"),
        .note(color: "yellow", n: 2, at: AnnotationPoint(0.53, 0.88), text: "Primary button here"),
    ]

    var body: some View {
        PictureViewer(
            pictures: PictureViewerSet(
                items: [PictureViewerItem(id: "sg-1", src: "/api/attachments/sg-1", label: "Part A · editor mockup")],
                annotate: PictureAnnotateTarget(
                    cardId: "annotate-specimen", sessionId: nil, field: nil, start: Self.marks,
                    tool: .note, color: "red", editing: 2
                )
            ),
            onClose: {}
        )
    }
}

/// #EXP-2741 (`sg_relay-ask`, transcript-grouping.json ASK INPUTS): the
/// Assistant's chat after its children forwarded their asks, each relay line
/// read through the REAL path (`crossSessionInput`, `askInput`, `askOrigin`
/// over the chat's `ask` mirrors, `RelayAskCard`): a waiting plan = THE
/// decision card under the child's name line, an answered question = the
/// chat row, a private plan with no synced origin = its bubble without the
/// agent-only lines.
struct RelayAskSpecimens: View {
    @Environment(AppDependencies.self) private var deps

    private static let decide = #"Decide with exponential_sessions_send({sessionId: "c1", answer: {…}}) where answer = {decision: "approved" | "rejected", answers: {"<question id>": ["<option>"]}, feedback: "<text>"} if it is yours to decide; otherwise end your turn, a person decides in the card."#
    private static let planBody = "Proposes a plan:\n\n## Billing schema\n1. Add `invoices` and `invoice_lines`\n2. Backfill from Stripe\n\nQuestions:\n- db: Where do the invoices live? (Postgres | SQLite)\n\n" + decide
    private static let questionBody = "Asks: Which currency first?\nOptions: EUR | USD (free text allowed)\nAnswer with exponential_sessions_send({sessionId: \"c2\", answer: {…}}) where answer = {answers: [\"<option>\"]} or {answer: \"<text>\"} if you know it; otherwise end your turn, a person answers in the card."
    private static let privateBody = "Proposes a plan in a private chat.\nRead it with exponential_sessions({op: \"get\", id: \"c3\"}) and answer with exponential_sessions_send({sessionId: \"c3\", answer: {…}}) if you may see it; otherwise end your turn, a person answers in the card."

    private static let plan = #"""
    {"kind":"plan","title":"Billing schema",
     "pages":[{"title":null,"text":"## Billing schema\n\n1. Add `invoices` and `invoice_lines`\n2. Backfill the last 12 months from Stripe\n3. Read totals through one view","pictures":[],"question":null},
              {"title":null,"text":null,"pictures":[],
               "question":{"id":"db","prompt":"Where do the invoices live?","multi":false,"custom":true,
                           "options":[{"label":"Postgres","description":"Next to the issues","picture":null},
                                      {"label":"SQLite","description":"Per device","picture":null}]}}],
     "pictures":[],"decision":null,"fresh":null,"feedback":null,"answers":null,"surfaceData":null}
    """#

    private static let question = #"""
    {"kind":"question","question":"Which currency first?","options":["EUR","USD"],"multi":false,"custom":true,
     "answer":"EUR","answers":["EUR"]}
    """#

    private static func message(
        _ id: String, session: String, body: String = "", card: String?, answered: Bool = false, author: String? = nil
    ) -> TreeMessage {
        TreeMessage(
            id: id, sessionId: session, authorKind: "agent", authorId: nil, body: body,
            card: TreeMessageCard.parse(card), answeredAt: answered ? "2026-12-12T17:50:00.000Z" : nil,
            consumedAt: nil, createdAt: "2026-12-12T17:44:00.000Z", authorSessionId: author
        )
    }

    /// The chat's `ask` mirrors and, by id, the children's origin cards.
    private static let asks: RelayAsks = {
        let origins = [
            message("p1", session: "c1", card: plan),
            message("q2", session: "c2", card: question, answered: true),
        ]
        let mirrors = [
            message("a1", session: "a", body: planBody, card: #"{"kind":"ask","sessionId":"c1","messageId":"p1"}"#, author: "c1"),
            message("a2", session: "a", body: questionBody, card: #"{"kind":"ask","sessionId":"c2","messageId":"q2"}"#, author: "c2"),
        ]
        return RelayAsks.read(mirrors: mirrors) { id in origins.first { $0.id == id } }
    }()

    private struct Row {
        let id: String
        let item: TranscriptGrouping.Item
        let text: String
        let time: String
    }

    private static let rows: [Row] = [
        Row(id: "m1", item: .init(id: "m1", kind: .message, authorKind: "user", authorId: "u1"),
            text: "Split the billing work out and plan it before anyone writes code.", time: "17:40"),
        Row(id: "m2", item: .init(id: "m2", kind: .message, authorKind: "agent"),
            text: "Started three sessions for it; their plans and questions land here.", time: "17:41"),
        Row(id: "r1", item: .init(id: "r1", kind: .message, authorKind: "agent", authorSessionId: "c1"),
            text: "Message from Billing schema (session c1): " + planBody, time: "17:44"),
        Row(id: "r2", item: .init(id: "r2", kind: .message, authorKind: "agent", authorSessionId: "c2"),
            text: "Message from Currency rules (session c2): " + questionBody, time: "17:45"),
        Row(id: "r3", item: .init(id: "r3", kind: .message, authorKind: "agent", authorSessionId: "c3"),
            text: "Message from Payroll export (session c3): " + privateBody, time: "17:46"),
    ]

    private static let layouts: [String: TranscriptGrouping.RowLayout] = {
        let input = TranscriptGrouping.Input(
            viewerId: "u1",
            chat: TranscriptGrouping.Chat(sessionId: "a", title: "Assistant", agentId: "ag1", originSessionId: nil),
            members: [TranscriptGrouping.Named(id: "u1", name: "Alex")],
            agents: [TranscriptGrouping.Named(id: "ag1", name: "Assistant")],
            sessions: [
                TranscriptGrouping.KnownSession(id: "c1", title: "Billing schema", agentId: nil),
                TranscriptGrouping.KnownSession(id: "c2", title: "Currency rules", agentId: nil),
                TranscriptGrouping.KnownSession(id: "c3", title: "Payroll export", agentId: nil),
            ],
            items: rows.map(\.item)
        )
        return Dictionary(uniqueKeysWithValues: TranscriptGrouping.transcriptLayout(input).map { ($0.id, $0) })
    }()

    private var context: AgentMarkdownContext {
        AgentMarkdownContext(baseURL: nil, accountId: "", httpClient: deps.httpClient)
    }

    private static func avatar(_ sender: TranscriptGrouping.Sender) -> SenderAvatarModel {
        switch sender.kind {
        case .member: .member(user: nil, id: sender.id)
        case .agent: .agent(UserAvatarAgent(icon: "bot", color: "#6366f1"))
        case .session: .session
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Self.rows, id: \.id) { row in
                let layout = Self.layouts[row.id]
                TranscriptRow(layout: layout, avatar: Self.avatar, ownAvatar: .member(user: nil, id: "u1")) {
                    content(row, layout: layout)
                }
            }
        }
        .padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("relay-ask-specimen")
    }

    @ViewBuilder
    private func content(_ row: Row, layout: TranscriptGrouping.RowLayout?) -> some View {
        if let input = TranscriptGrouping.crossSessionInput(row.text) {
            if let card = Self.asks.card(input) {
                RelayAskCard(
                    row: card,
                    name: layout?.name == true ? layout?.sender?.displayName : nil,
                    onOpenSender: {},
                    canAnswer: true,
                    markdownContext: context,
                    onSubmit: { _ in }
                )
            } else {
                MessageBubble(
                    side: .other,
                    author: layout?.name == true ? layout?.sender?.displayName : nil,
                    time: row.time,
                    onPress: {},
                    tail: layout?.tail == true
                ) {
                    AgentMarkdownText(text: RelayAsks.bubbleText(input), context: context, hugsWidth: true)
                }
            }
        } else if layout?.side == .own {
            UserMessageBubble(text: row.text, context: context, caption: row.time, status: .read, tail: layout?.tail == true)
        } else {
            MessageBubble(
                side: .other,
                author: layout?.name == true ? layout?.sender?.displayName : nil,
                time: row.time,
                tail: layout?.tail == true
            ) {
                AgentMarkdownText(text: row.text, context: context, hugsWidth: true)
            }
        }
    }
}
