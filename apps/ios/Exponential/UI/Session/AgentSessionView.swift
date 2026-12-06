import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The feed's scroll constants — outside the view (a generic type cannot hold
/// stored statics).
enum AgentSessionLayout {
    static let bottomAnchor = "feed-bottom"
    static let feedCoordSpace = "feed-scroll"
    /// EXP-787: the transcript's own inset, INSIDE the reading column.
    static let gutter: CGFloat = 16
    /// Within this many points of the bottom still counts as pinned. #EXP-1383
    /// (owner 2026-10-24: the chats' jump "exactly as in sessions"): the run
    /// view and every chat read the ONE fixture value, chats.json
    /// `transcript.followSlack`.
    static let followSlack = CGFloat(Chats.Transcript.followSlack)
}

// EXP-927 (wire doc §2c "Alignment"): the transcript is a reading measure, and
// everything stacked with it above the composer — the conversation tab row and
// every strip block — sits in the SAME column. One helper, the shared
// `DesignTokens.Transcript.maxWidth` cap: a second constant is how a phone's
// gutters and an iPad's column drift apart.
extension View {
    /// Gutter + cap, centred in whatever is wider.
    func transcriptColumn() -> some View {
        padding(.horizontal, AgentSessionLayout.gutter).transcriptColumnWidth()
    }

    /// The cap alone — for a row that must carry its gutter INSIDE itself (a
    /// horizontally scrolling tab strip: the padding belongs to the content,
    /// not to the scroll view).
    func transcriptColumnWidth() -> some View {
        frame(maxWidth: DesignTokens.Transcript.maxWidth, alignment: .leading)
            .frame(maxWidth: .infinity)
    }
}

/// EXP-1295: the `agentSession` route's screen — waits for the synced
/// `sessions` row, then hands it to `AgentSessionView` (whose model
/// observes it from there on); none yet = `run-not-found`.
struct AgentSessionScreen: View {
    let sessionId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var row: SessionEntity?
    @State private var missing = false

    var body: some View {
        Group {
            if let row {
                AgentSessionView(accountId: accountId, session: row)
            } else {
                ZStack {
                    AppBackground()
                    if missing {
                        EmptyState(.runNotFound)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .accessibilityIdentifier("session-not-found")
                    } else {
                        // EXP-1275 (D8): a first load is skeleton rows.
                        SkeletonRows(rows: 3, rowHeight: 28, dividers: false)
                            .transcriptColumn()
                            .frame(maxHeight: .infinity, alignment: .top)
                            .padding(.top, 8)
                    }
                }
            }
        }
        // OBSERVED, not read once: a push tap can land before the row syncs,
        // and the screen resolves the moment it arrives. Only the first row
        // is kept — the session view observes it from there on.
        .task(id: sessionId) {
            guard row == nil, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
            let id = sessionId
            let observation = ValueObservation.tracking { db in
                try SessionQueries.session(db: db, id: id)
            }
            do {
                for try await found in observation.values(in: pool) {
                    if let found {
                        row = found
                        return
                    }
                    missing = true
                }
            } catch {
                missing = true
            }
        }
    }
}

/// EXP-1295: a SESSION's raw work — today's session view, opened from its
/// card in a chat (or any session ref). A chat-style view of the session
/// over the scrubbed steer activity channel (eNet, VAPP-43): narration bubbles, compact tool
/// rows, collapsible subagent runs, question cards. NO terminal rendering.
///
/// The header is the back button, a back row naming the CHAT (its root,
/// EXP-1310) over the session's name (S-3: no Stop; the composer's
/// stop-turn is the one); the composer box sends a `messages` row
/// (`sessions.send({sessionId})`). The steer feed stays the LIVE layer (streaming
/// text, tool lines, usage). Read-only for a viewer who may not post (a
/// teammate's session on a private device).
struct AgentSessionView: View {
    let accountId: String
    /// The row the screen opened on — the model observes it from there on.
    let session: SessionEntity
    /// EXP-1343: a page of the chat screen — no header of its own (the
    /// chat's band + strip are the ONE header).
    var embedded = false
    /// EXP-1343: the claimed model, handed to the host (nil once the page
    /// left), keyed by this session's id.
    var onModel: ((String, AgentSessionModel?) -> Void)? = nil
    /// #EXP-1732 / #FEED-204: an app editor's Chat tab (its root's session
    /// view): the composer "+" Device row; a pick on a live root also moves
    /// it (`moveDevice`). nil = no Device row.
    var editorDevice: SessionComposerFooter.DeviceMenu? = nil
    /// #FEED-204 / #EXP-1732: an app editor's ended root, revived on another
    /// device: the next send is `sessions.send({appId, deviceId})`.
    var editorMove: ChatComposerDraft.AppMove? = nil
    /// #EXP-1729: an app editor's Account and Model rows (an ended root's
    /// = the launch picks riding its next send; a live root's are its own,
    /// `liveAccount` standing in when its switch offers no row).
    var editorPicks: ChatEditorPicks? = nil

    @Environment(AppDependencies.self) var deps
    @Environment(\.openURL) var openURL
    @Environment(\.toaster) var toaster
    @Environment(\.pushRoute) var pushRoute
    /// #EXP-2293: the chat's plan page (the decision card's open-full glyph).
    @Environment(\.chatPlanOutlet) var planOutlet
    /// EXP-1347: inside a chat, an issue that is one of its tabs opens
    /// that tab (the innermost outlet).
    @Environment(\.chatIssueOutlet) var chatIssueOutlet
    /// #EXP-2369: the cloud device seam (the session's device's limit Alert).
    @Environment(\.cloudDeviceSource) var cloudSource
    /// A cache of the SteerSessionStore lookup (EXP-621) — the model itself is
    /// app-scoped, so this view neither creates nor tears it down.
    @State var model: AgentSessionModel?
    /// This view's ONE claim on that model (`attach` / `detach` are counted).
    @State private var claimed = false
    /// EXP-688: the Usage sheet — the per-window cards, opened by the usage
    /// RING.
    @State var showUsageSheet = false
    /// EXP-849: the usage wall's account picker.
    @State var showAccountSwitch = false
    /// #EXP-2370: the weekly Alert's `Use own account` picker.
    @State var showWeeklyAccountSwitch = false
    /// #EXP-1703: the offline banner's Move picker is open.
    @State var showDeviceMove = false
    /// Whether the feed is scrolled to (within slack of) its bottom —
    /// auto-scroll only while pinned; scrolling up pauses follow and surfaces
    /// the "Jump to bottom" pill.
    @State var atBottom = true
    /// #EXP-2520 FOLLOW: rows that landed while the reader was up in the
    /// history (the jump circle's CountBadge), and the feed's distance from
    /// its bottom as last measured.
    @State var followUnseen = 0
    @State var feedDistance = FeedDistance()
    /// The newest transcript row's id as the last arrival left it.
    @State var followTailId: Int?
    /// #EXP-1976: a send from a reader scrolled up is settling at the bottom.
    @State var sendSettling = false
    /// #EXP-1976: the transcript's bottom anchor is realised.
    @State var bottomShown = false
    /// steer-enet.json REPLAY TAIL: the row that headed the transcript when
    /// the reader's scroll near its top paged older rows in; the scroll
    /// lands back on it once they are above it (nil = no page pending).
    @State var earlierAnchor: Int?
    /// #EXP-1380: this chat's message limit as last read (`Chats.MessageLimits`).
    @State private var messageLimit = 0
    /// EXP-356: the selected conversation tab — nil is the main agent; a
    /// subagent id focuses that agent's stream. Falls back to Main whenever
    /// the id vanishes from the feed (an `activity_reset` replay).
    @State var agentTab: String?
    /// Wave D: the `+`'s Photo | File menu, the photo picker and the Files
    /// importer it opens (`SessionComposerCard` presents them).
    @State var attach = SessionComposerAttach()
    /// EXP-724: the draft the `/` menu was dismissed at (Escape / an accepted
    /// row). Keyed on the DRAFT, not a bool, so the menu comes back on its own
    /// the moment the text changes and no `onChange` has to race the accept.
    @State var slashDismissedFor: String?
    /// Keyboard-highlighted row of the `/` menu (hardware keyboards; ↑/↓ wrap).
    @State var slashHighlight = 0
    /// A confirm-gated command waiting on its dialog (`/clear`).
    @State var slashConfirm: SlashCommand?
    /// NEW-2: the team's prompts, listed after the builtins in the `/` menu.
    @State var slashPrompts = TeamSlashPrompts()
    /// EXP-790: the composer is a folded capsule until it is tapped, and
    /// folds again on blur when nothing would be lost (IssueDetailBottomBar's
    /// rule). A non-empty draft or a pending image keeps it open regardless.
    @State var composerExpanded = false
    /// EXP-1316: the bottom band's measured height (#EXP-1782: where the
    /// feed's scroll area ends) — a pinned feed re-pins as it changes.
    @State var bottomBandHeight: CGFloat = 0
    /// Set by `expandComposer`, cleared once the editor takes focus (or the
    /// retry window passes): the EXP-931 idle fold stands down meanwhile.
    @State var composerFocusPending = false
    /// EXP-820: per ask id, the wire id of the EARLIER step being re-answered
    /// ("go back" in the stepper), or absent while the current step shows.
    /// View state, not model state: it is a place in the card, and a fresh
    /// screen starts on the current step.
    @State var editingSteps: [String: String] = [:]
    /// EXP-1280: this session's OWN tool-posted cards (`exponential_plan_propose`
    /// / `exponential_sessions_ask`: a `plan` / `question` message with no
    /// mirrored ACP ask) — the relay has no open ask for them, so they answer
    /// through `sessions.answer`, in the ask dock like a chat's.
    @State var toolAsks: [SessionChatRow] = []
    /// #EXP-2293 (decision-card.json): THE TREE's waiting plans and
    /// questions for a root (ask-dock `chatPendingAsks`), this session's own
    /// otherwise: THE decision cards of the band; they leave the transcript.
    @State var treeAsks: [SessionChatRow] = []
    /// The asking session's name of a child's ask in a root's band.
    @State var askSessionNames: [String: String] = [:]
    /// The screen's height (the decision card's body caps at a fraction).
    @State var faceHeight: CGFloat = 700
    /// EXP-1398: this session's cards (`AskDock.sessionCards`: the tool-posted
    /// plan / question cards above plus its `surface` cards), oldest first.
    @State var sessionCards: [AskDock.SessionCard] = []
    /// #EXP-1943: the tree's call sessions (`sessions.voice_call` set): a
    /// call's report relay draws its call card (`FeedCalls`).
    @State var callSessions: [SessionEntity] = []
    /// #EXP-1562: the chat header's waiting pick and the card it lit.
    @Environment(\.waitingFocus) var waitingFocus
    @State var highlightId: String?
    /// waiting-cards.json DEEP LINKS: THE pending deep link into a card
    /// (`DeepLinkScroll`), the pick it came from, its row's frame.
    @State var deepLink: WaitingCards.DeepLink?
    @State var deepLinkTaken: WaitingFocus?
    @State var deepLinkFrame: CGRect?
    /// The session's cards have been read once (a link waits for them).
    @State var cardsLoaded = false
    /// #EDE-130 (find-in-chat.json): the chat screen's find (the ROOT's
    /// transcript only), this transcript's half of it, and its landing on
    /// THE deep-link scroll path (the stop's key as the link's target).
    @Environment(\.chatFind) var chatFind
    @State var transcriptFind = TranscriptFind()
    @State var findTaken: WaitingFocus?
    @State var findLink: WaitingCards.DeepLink?
    @State var findFrame: CGRect?
    /// Android 0.14.134 (steer-enet.json SENT INPUTS): the session's consumed
    /// person inputs, oldest first, drawn as the viewer's bubbles under a
    /// no-feed placeholder.
    @State var noFeedInputs: [NoFeedInput] = []
    /// #EXP-1998 (find-in-chat.json LANDING): how many sent inputs are read
    /// and drawn (find landing on an older one widens it one `inputsMax` at
    /// a time, until the chat closes), the ids read, older ones unread, and
    /// a bump per widened read landed.
    @State var noFeedInputsLimit = SteerNoFeed.inputsMax
    @State var noFeedInputsRead: (ids: [String], more: Bool) = ([], false)
    @State var noFeedInputsPage = 0
    /// EXP-1398: the `surface` cards' rows, by message id.
    @State var surfaceRows: [String: SessionChatRow] = [:]
    /// #NEW-146 (elicitation-card.json LIVE): this session's ENGINE-posted
    /// elicitation cards (`sessionCards` leaves them to their frame), the
    /// messages `ElicitationCard.feedCard` matches a frame against and
    /// their chat rows by message id.
    @State var elicitationMessages: [TreeMessage] = []
    @State var elicitationRows: [String: SessionChatRow] = [:]
    /// EXP-1323 / #EXP-1732: a ROOT's suggested tasks rows (`buildSessionChat`
    /// over its tree): a row with an open item rides THE Dock for a viewer
    /// who may post, otherwise it draws inline.
    @State var suggestionRows: [SessionChatRow] = []
    /// In-flight suggestion actions (`ChatSuggestionActions.key`).
    @State var suggestionPending: Set<String> = []
    /// #EXP-2443 (waits.json): THE "Waiting on" view's live subjects, its
    /// search and Show more, the optimistic stops.
    @State var waits = SessionWaitsModel()
    /// #EXP-1715: the Teams pick (nil = every team), seeded from the root's
    /// synced `scope_team_ids` and re-seeded when another client moves it.
    @State var teamsDraft = AgentSettings.TeamsPickDraft()
    var teamsPicked: [String]? { teamsDraft.picked(stored: model?.session?.scopeTeamIds ?? session.scopeTeamIds) }
    /// #EXP-1793: the MCP servers for an agent chat's "+" MCP servers page
    /// (`mcpServers.list`; #EXP-2079: of the chat's teams, team by team).
    @State var mcpServers = McpServers.ChatPick()
    /// #EXP-1714: optional, a specimen may mount the view without one.
    @Environment(TeamState.self) var teamState: TeamState?
    /// #EXP-1736: this session's tree snapshot (the senders' names and
    /// avatars, transcript-grouping.json) and its S-3 `origin` (the session
    /// that started it; nil = a person did).
    @State var transcriptRows: ChatRows?
    @State var originSessionId: String?
    /// #VAPP-229 (via-app.json): the synced, live app this session's
    /// `viaAppId` resolves to; nil = no "via <app>" line.
    @State var viaAppName: String?
    @State var toolAnsweringId: String?
    /// N-12: THE Dock's open sheet (a card id).
    @State var dockOpenId: String?
    @Environment(\.motion) var motion

    /// EXP-746: Usage opens on EITHER half — the machine's rate-limit report
    /// (EXP-484) or this session's own context/spend off the relay.
    var hasUsage: Bool {
        model?.runUsage != nil || model?.sessionUsage != nil || model?.runAccount != nil
            || model?.weeklyView != nil
    }

    // Three small chains instead of one long one. The whole modifier chain is
    // ONE expression to the type checker, and at this view's size that budget
    // has been blown twice already (#644, #656) — each time by a condition
    // spelled out inside one of its closures, and each fix bought exactly one
    // wave of headroom. Every group below is its own inference context, so a
    // new modifier costs its group and not the whole view. Nesting reads
    // inside out; the order of application is unchanged.
    var body: some View {
        withChrome(withSheets(withLifecycle(withAlerts(sessionContent))))
            // EXP-1172: a settled `sessions_show` row finds its picture in
            // the chat's Guide (the ROOT's `guide`).
            .environment(\.sessionResultsRaw, model?.root?.guide)
            // #EXP-2079: the cards' `~/` and `#IDENT` links read the chat's teams.
            .cardChatTeams(chatTeamIds, ownTeamSynced: sessionTeamSynced)
    }

    private var sessionContent: some View {
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                if let model {
                    runFace(model)
                } else {
                    Spacer()
                }
            }
        }
    }

    /// #VAPP-229 (via-app.json): the app whose tool started this session,
    /// pinned over the transcript (web `InPlaceSession`'s header, desktop's):
    /// it never scrolls away. #EXP-1736: who started it is no header any
    /// more: its prompt is that session's bubble.
    @ViewBuilder
    private var sessionLinks: some View {
        if let caption = viaAppCaption(viaAppName) {
            Text(caption)
                .font(.expCaption)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier("session-via-app")
                .transcriptColumn()
                // Web's `pt-3 pb-1`.
                .padding(.top, 12)
                .padding(.bottom, 4)
        }
    }

    /// The transcript and the composer band UNDER it (#EXP-1782,
    /// fixtures/dock.json): the feed's scroll view ENDS at the band's top
    /// edge (the composer's when no card waits) and clips there; nothing
    /// scrolls under or behind the band, no edge fade. The band's measured
    /// height re-pins a pinned feed when it changes, and the "Jump to
    /// bottom" circle rides 12pt above its top.
    @ViewBuilder
    private func runFace(_ model: AgentSessionModel) -> some View {
        // #EXP-1623: the transcript is its own observation scope too, so a
        // feed write re-renders the transcript, never this view's chrome,
        // header and modifiers around it.
        VStack(spacing: 0) {
            sessionLinks
            BodySlice {
                feedBody(model)
            }
            .frame(maxHeight: .infinity)
            .clipped()
            // EXP-1358: the band is its OWN observation scope. Built
            // inline, every draft read it makes (`trimmedDraft`,
            // `slashMatches`, `hasContent`) was tracked by THIS view's
            // body, so each keystroke re-rendered the whole transcript.
            BodySlice {
                bottomBand(model)
            }
            // #EXP-2379: the band (composer first, then the card) is sized
            // before the transcript, which takes what is left; it never
            // grows over the header.
            .layoutPriority(1)
            // EXP-1316: the band's measured height is where the feed's
            // scroll area ends; a pinned feed re-pins when it changes
            // (the composer expanding, a card landing, late layout).
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { height in
                bottomBandHeight = height
            }
        }
        .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { height in
            if abs(height - faceHeight) > 1 { faceHeight = height }
        }
    }

    /// N-12: THE Dock on the feed's bottom edge (fixtures/dock.json): the
    /// waiting cards (the relay's own ask, the tool-posted ones), THE Queue,
    /// the queued messages and the status banners as DockCards, then the
    /// quick replies and THE composer (always: it never yields its slot).
    /// The cards are opaque; #EXP-1782: the band sits under the feed, no
    /// edge strip, fade or shadow.
    private func bottomBand(_ model: AgentSessionModel) -> some View {
        let rows = dockRows(model)
        return DockView(
            rows: rows,
            openId: $dockOpenId,
            renderSheet: { row, close in dockSheet(row, model: model, close: close) },
            renderAction: { row in dockAction(row, model: model) },
            renderDecision: { row, fold in decisionCard(row, model: model, fold: fold) },
            // #EXP-2382: entering answer mode (the plan page's way back too)
            // brings that card to the band's front, open.
            focus: answerTarget(model).map { WaitingFocusRequest(id: $0.answering.cardId, at: $0.answering.at) }
                ?? waitingFocus.flatMap { focus in
                    Date().timeIntervalSince(focus.at) < WaitingFocus.freshness
                        ? WaitingFocusRequest(id: focus.id, at: focus.at) : nil
                }
        ) {
            if let target = answerTarget(model) {
                // #EXP-2382 ANSWER MODE: THE composer types the card's answer;
                // nothing else rides with it (no alert, replies, menus).
                DecisionAnswerComposer(
                    model: target.model,
                    answering: target.answering,
                    busy: toolAnsweringId == target.model.id,
                    onSubmit: submitToolAnswer
                )
            } else {
                // #EXP-2370 (weekly-usage.json ALERT): the week used up on the
                // Exponential AI account, at the composer's top edge.
                // #EXP-2369 (cloud-device.json AT A SESSION): ONE Alert in
                // that slot, the cloud device's limit winning over the week.
                if !bandRetired(model) {
                    composerAlert(model)
                }
                // EXP-1211: the agent's quick replies, directly above the
                // composer; gone whenever the composer is.
                // Web's `/` menu floats over them: they yield while it is up.
                if AgentSessionGates.showsReplies(bandRetired: bandRetired(model), menu: composerMenu(model)) {
                    SessionComposerReplies(sessionId: session.id)
                        .environment(\.accountId, accountId)
                }
                bottomBar(model)
            }
        }
        .task(id: session.id) {
            await waits.observe(deps: deps, accountId: accountId, sessionId: session.id)
        }
    }

    /// #EXP-2382: the card field THE composer answers, while that card waits
    /// in this band and the viewer may answer it (else the chat's composer).
    private func answerTarget(_ model: AgentSessionModel) -> (answering: DecisionAnswering, model: DecisionModel)? {
        guard let answering = DecisionDrafts.shared.answering, !bandRetired(model),
              model.mayPost, !model.sessionEnded,
              let ask = bandAsks.first(where: { $0.id == answering.cardId }),
              let decision = DecisionModel(ask)
        else { return nil }
        return (answering, decision)
    }

    // MARK: - Header

    /// The nav bar: THE round back, a two-line title, LEFT (EXP-1310, web
    /// `session-header`, Android `SessionHeaderBar`): the back row naming
    /// the CHAT over the session's name (S-3: no Stop).
    @ViewBuilder
    private func withChrome(_ content: some View) -> some View {
        if embedded {
            content
        } else {
            standaloneChrome(content)
        }
    }

    private func standaloneChrome(_ content: some View) -> some View {
        content
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.hidden, for: .navigationBar)
            // #EXP-2168: the title LEFT, after THE round back.
            .detailHeaderTitle("\(model?.chatTitle ?? "")|\(model?.title ?? session.title ?? "")|\(sandboxKey)") { headerTitle }
    }

    /// #EXP-2231: the header redraws when the chip's device label lands.
    private var sandboxKey: String {
        (model?.session ?? session).sandboxed ? (model?.hostDevice.label ?? "") : "-"
    }

    private var headerTitle: some View {
        VStack(alignment: .leading, spacing: 1) {
            // The way back to the chat (a chat already on the stack is
            // popped back to — `pushRoute`'s rule).
            if let chatTitle = model?.chatTitle, !chatTitle.isEmpty {
                Button {
                    pushRoute(.chat(accountId: accountId, chatId: session.rootId))
                } label: {
                    HStack(spacing: 2) {
                        AppIcon(AppIcons.uiChevronLeft, size: 11)
                        Text(chatTitle)
                            .font(.expCaption)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("session-back")
            }
            HStack(spacing: 6) {
                Text(model?.title ?? session.title ?? SessionTitle.Copy.untitled)
                    .font(.expHeadline)
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .accessibilityIdentifier("session-title")
                // #EXP-2231: a sandboxed session says so, with its device.
                if (model?.session ?? session).sandboxed {
                    SandboxSessionChip(device: model?.hostDevice.label)
                }
            }
        }
    }

    /// The confirm a `/`-command asks for.
    private func withAlerts(_ content: some View) -> some View {
        content
            // EXP-724: `/clear` discards the conversation, so confirm rows
            // confirm before the message goes out. Copy is byte-identical ×4.
            // EXP-240: on a zero-size node of its own.
            .background {
                Color.clear
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .glassAlert(item: $slashConfirm) { command in
                        GlassAlert(
                            title: SlashCommands.confirmTitle(command),
                            message: SlashCommands.confirmBody,
                            actions: [
                                GlassAlertAction("Cancel", role: .outline, isDefault: true, isCancel: true, id: "cancel") {},
                                GlassAlertAction(SlashCommands.confirmButton(command), role: .destructive, id: "confirm") {
                                    if let model {
                                        prepareSend(model)
                                        Task { await model.sendDraft() }
                                    }
                                },
                            ]
                        )
                    }
            }
    }

    /// Attach/detach, the photo picker, and the state changes the screen
    /// reacts to. Their bodies live in methods below for the same reason the
    /// chain is split at all.
    private func withLifecycle(_ content: some View) -> some View {
        content
            .task(id: session.id) { await observeToolAsks() }
            .task(id: "\(session.id)#\(noFeedInputsLimit)") { await observeNoFeedInputs() }
            .onChange(of: session.id) { _, _ in noFeedInputsLimit = SteerNoFeed.inputsMax }
            .task(id: session.id) { await observeCallSessions() }
            // #EXP-1380: a widened message limit (Load earlier) re-reads.
            .task(id: "\(session.id)#\(messageLimit)") { await observeTranscriptSenders() }
            .onReceive(NotificationCenter.default.publisher(for: Chats.MessageLimits.changed)) { note in
                let rootId = session.rootId.isEmpty ? session.id : session.rootId
                guard (note.object as? String) == rootId else { return }
                messageLimit = Chats.MessageLimits.shared.limit(rootId)
            }
            .onChange(of: model?.session?.scopeTeamIds ?? session.scopeTeamIds) { _, _ in teamsDraft.reseed() }
            .onChange(of: session.id) { _, _ in teamsDraft.reseed() }
            .task(id: session.viaAppId) { await observeViaApp() }
            // #EXP-2370 (weekly-usage.json): the weekly feed while the
            // composer is on screen, once a minute.
            .task(id: "\(session.id)|\(model == nil)") {
                guard let model else { return }
                while !Task.isCancelled {
                    await model.refreshWeeklyUsage()
                    try? await Task.sleep(for: .seconds(WeeklyUsage.refreshSeconds))
                }
            }
            // This client's own lost connection: the synced tail stands in.
            .onChange(of: model != nil && SyncDebug.shared.disconnected.contains(accountId), initial: true) { _, offline in
                if model?.clientOffline != offline { model?.clientOffline = offline }
            }
            .task(id: "\(session.id)|\(model == nil)|\(chatTeamIds)") { await loadMcpPick() }
            // #FEED-316: the conversation's synced Computer use seeds the "+" toggle.
            .onChange(of: "\(session.id)|\(model == nil)|\(model?.session?.computerUse ?? session.computerUse)", initial: true) {
                seedComputerUsePick()
            }
            // #EXP-2079: the `/` prompts of the chat's teams, team by team.
            .task(id: chatTeamIds) {
                slashPrompts.bind(accountId: accountId, teamIds: chatTeamIds, db: deps.db)
            }
            // #EXP-2079: the model's `#` refs, `@` members and device list.
            .onChange(of: "\(model == nil)|\(sessionTeamSynced)|\(chatTeamIds)", initial: true) { _, _ in
                model?.chatTeamIds = chatTeamIds
                model?.sessionTeamSynced = sessionTeamSynced
            }
            // EXP-1031: the transient outcomes land as toasts.
            .onChange(of: model?.stopError) { _, message in
                guard let message else { return }
                toaster.error(Chats.Copy.StopTurn.failed, description: message)
            }
            .onChange(of: model?.stopNotDeliveredAt) { _, at in
                guard at != nil else { return }
                toaster.warning(Chats.Copy.StopTurn.notDelivered)
            }
            .onChange(of: model?.sendError) { _, message in
                guard let message else { return }
                toaster.error(FeedbackStates.Errors.title(verb: "send", thing: "the message"), description: message)
            }
            .onChange(of: model?.switchError) { _, message in
                guard let message else { return }
                toaster.error(FeedbackStates.Errors.title(verb: "switch", thing: "the account"), description: message)
            }
            .onChange(of: model?.moveError) { _, message in
                guard let message else { return }
                toaster.error(SessionDeviceMove.failureToast, description: message)
            }
            // EXP-790: blur collapses the composer ONLY when nothing would be
            // lost — empty draft, no pending images, no picker mid-flight
            // (presenting one resigns first responder). Copied from
            // IssueDetailBottomBar.
            // EXP-802: the composer's focus lives on its editor model now (a
            // UITextView owns first responder), not in a `@FocusState`.
            .onChange(of: model?.draftEditor.isEditing) { _, editing in
                draftEditingChanged(editing)
            }
            // EXP-931: and the same fold the moment the agent starts a turn
            // under an empty, unfocused composer.
            .onChange(of: model?.agentWorking) { _, _ in
                if let model { collapseIdleComposer(model) }
            }
            .onAppear {
                // The socket owner is app-scoped (EXP-621): popping back to this
                // screen re-attaches to the SAME model, so the feed is already
                // there, the composer still holds its draft, and there is no
                // connect phase to sit through. ONE claim per view.
                guard !claimed else { return }
                claimed = true
                model = deps.attachSteerModel(accountId: accountId, session: session)
                onModel?(session.id, model)
                // EXP-1323: opening a session view reads it (the Chats
                // list's bold child row).
                markRead()
            }
            // A newer agent message read here is read: re-stamp the session
            // (the Android/Chat rule — keyed on the newest agent message).
            .onChange(of: model?.newestAgentMessageKey) { _, newest in
                if newest != nil { markRead() }
            }
            .onDisappear {
                // EXP-802: the DRAFT outlives this screen, its focus must not —
                // the editor model would otherwise hand first responder straight
                // back on return and pop the keyboard over a screen nobody typed
                // into. (The text is untouched; only the caret's claim goes.)
                model?.draftEditor.setFocused(nil)
                guard claimed else { return }
                claimed = false
                onModel?(session.id, nil)
                // NOT a teardown: the store keeps the socket up while the session
                // runs and retires it once it is over (or falls off the cap).
                deps.steerSessions.detach(accountId: accountId, sessionId: session.id)
            }
    }

    // MARK: - Lifecycle handlers

    // EXP-790: blur collapses the composer ONLY when nothing would be lost —
    // empty draft, no pending images, no picker mid-flight (presenting one
    // resigns first responder). Copied from IssueDetailBottomBar.
    private func draftEditingChanged(_ editing: Bool?) {
        // The focus `expandComposer` asked for has landed: the idle fold may
        // consider the composer again.
        if editing == true { composerFocusPending = false }
        guard composerExpanded, editing == false, let model else { return }
        guard !attach.busy, !model.hasContent else { return }
        withAnimation(motion.standard) { composerExpanded = false }
    }

    /// EXP-931: once the agent picks the turn up, an expanded composer with
    /// nothing in it and nobody typing in it is just a lid over the work bar —
    /// it stands down so the bar comes back. A focused field, a draft, a
    /// pending image or an open menu all keep it open; focusing or typing
    /// expands it again.
    private func collapseIdleComposer(_ model: AgentSessionModel) {
        guard composerExpanded, model.agentWorking else { return }
        // A composer the reader JUST opened: its focus lands a runloop later,
        // so the field still reads as unfocused — never fold it under them.
        guard !composerFocusPending else { return }
        guard model.draftEditor.isEditing == false else { return }
        guard !attach.busy, !model.hasContent else { return }
        guard composerMenu(model) == .none, slashConfirm == nil else { return }
        withAnimation(motion.standard) { composerExpanded = false }
    }

    // MARK: - Host

    /// #EXP-2079 (agent-settings.json `assistant.chatTeams`): the teams every
    /// list of this chat reads (`#` refs, `@` members, the MCP pick, the `/`
    /// prompts, the "+" Issue page): the session's own team while it is a
    /// synced one, else the turn's teams (the conversation root's Teams pick
    /// ∩ the synced teams, else all of them). The Assistant's conversation
    /// lives in a personal team that never syncs. #EXP-2094: the composer's
    /// Teams pick while it has one (a removed chip widens at once).
    var chatTeamIds: [String] {
        guard let teamState else { return [session.teamId] }
        let root = transcriptRows?.root ?? (session.parentId == nil ? model?.session ?? session : nil)
        let picked = teamsPick != nil ? teamsPicked : root?.scopeTeamIds
        return teamState.chatTeamIds(ownTeamId: session.teamId, pickedTeamIds: picked)
    }

    /// #EXP-2079 (`deviceCases`): the session's team is one the viewer
    /// syncs; no team state (a specimen) or no team synced yet = the team
    /// rule.
    var sessionTeamSynced: Bool {
        guard let teams = teamState?.teams, !teams.isEmpty else { return true }
        return teams.contains { $0.id == session.teamId }
    }

    /// Everything an `AgentMarkdownText` needs to render embedded images —
    /// agent prose can carry `![](/api/attachments/{id})` and those fetches are
    /// authenticated (EXP-440).
    var markdownContext: AgentMarkdownContext {
        AgentMarkdownContext(
            baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
            accountId: accountId,
            httpClient: deps.httpClient,
            // EXP-760: narration, messages, plans and question prompts chip
            // issue identifiers the agent names — `#EXP-1` AND the bare
            // `EXP-1` agents actually write — scoped to the chat's teams
            // (#EXP-2079: the session's own while it is a synced one).
            issueRefs: AgentIssueRefContext(
                teamIds: chatTeamIds,
                db: deps.db,
                onOpen: { [chatIssueOutlet] issueId in
                    openIssueInnermost(issueId, outlet: chatIssueOutlet, deps: deps, accountId: accountId)
                },
                mentionMembers: ChatMentionMembers.members(
                    teamIds: chatTeamIds, db: deps.db, accountId: accountId)
            )
        )
    }

    /// EXP-549: the CURRENT machine label off the synced devices row.
    var hostLabel: String {
        model?.hostDevice.displayLabel ?? SessionHostDevice(label: nil, online: nil).displayLabel
    }

    /// EXP-773: why an ended run shows no transcript — which machine holds
    /// it. Nil while a device feeds the session. Mirrored ×4.
    func historyStatus(_ model: AgentSessionModel) -> String? {
        switch model.history {
        case .deviceOffline:
            return "\(hostLabel) is offline. The transcript lives on that machine."
        case nil: return nil
        }
    }
}

extension AppDependencies {
    /// EXP-1152: the ONE claim on a run's socket owner (EXP-621's
    /// ref-counted `SteerSessionStore.attach`), shared by the Run page and
    /// the Changes page: each holds its own claim while it is up, so a
    /// FINISHED run's model (and its diff) survives whichever page the pager
    /// happens to unmount first. Pair every call with
    /// `steerSessions.detach`.
    @MainActor
    func attachSteerModel(accountId: String, session: SessionEntity) -> AgentSessionModel {
        let model = steerSessions.attach(accountId: accountId, sessionId: session.id) {
            AgentSessionModel(
                accountId: accountId,
                session: session,
                currentUserId: auth.userId,
                // #EXP-1956: the install's api, the one holding the sealer
                // (a fresh `SessionsApi` sends in clear).
                sessionsApi: sessionsApi,
                attachmentsApi: attachmentsApi,
                issuesApi: issuesApi,
                db: db
            )
        }
        // EXP-909: the overlay's one-shot usage refresh rides the device
        // command queue. Set on every claim — a reattached model was built on
        // an earlier one.
        model.devicesApi = devicesApi
        model.steerEnet = installNode?.steer
        model.steerTunnel = steerTunnelApi
        model.connStats = connStats
        return model
    }
}
