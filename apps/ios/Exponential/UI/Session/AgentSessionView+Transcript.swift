import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's transcript — the feed list and its rows.

extension AgentSessionView {
    /// Bottom-anchored feed (a short feed sits above the input bar, not at the
    /// top of the screen) with follow-scroll: pinned to the bottom until the
    /// user scrolls up, then the round "Jump to bottom" button
    /// (`JumpToBottomButton`, EXP-1191) re-pins.
    ///
    /// Follow state is derived from scroll GEOMETRY and the pin is an explicit
    /// scrollTo — NOT from onAppear/onDisappear of a lazy sentinel and NOT
    /// from defaultScrollAnchor(.bottom). Both of those make layout depend on
    /// state the layout itself mutates (lazy realization ⇄ body invalidation,
    /// anchored re-scroll ⇄ lazy sizing), and once the feed outgrew the
    /// viewport that cycle wedged the main thread for good (EXP-70). Geometry
    /// comes from onScrollGeometryChange on iOS 18+ — the EXP-70 content-frame
    /// preference stopped updating during scrolls on current iOS, which left
    /// `atBottom` stuck true and the pill never appeared (EXP-212); the
    /// preference stays as the pre-18 fallback.
    func feedList(_ model: AgentSessionModel) -> some View {
        GeometryReader { geo in
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        // EXP-356: a selected agent tab focuses that subagent's
                        // conversation; Main keeps the grouped feed.
                        if let focused = agentTab.flatMap({ id in
                            model.subagents.first { $0.subagentId == id }
                        }) {
                            SubagentRow(
                                agentType: focused.agentType,
                                title: focused.title,
                                status: focused.done ? .completed : .started,
                                detail: focused.detail,
                                durationMs: model.subagentDurationMs(
                                    focused.subagentId, done: focused.done
                                ),
                                live: model.agentWorking
                            )
                            if focused.items.isEmpty {
                                EmptyState(.transcript)
                            } else {
                                // EXP-773: the run's prose and the turns
                                // addressed to it interleave with its tool
                                // calls, in publish order. EXP-916: its edit
                                // runs project into edited-files cards, exactly
                                // as they do in the main transcript.
                                // #FEED-256: a blank narration draws nothing
                                // and never breaks a group.
                                let laneRows = AgentFeed.laneRows(focused.items).filter { !Self.isBlankNarration($0) }
                                // #EXP-1736: the tab is a transcript too:
                                // its prose = THE message bubble under the
                                // subagent's avatar, the turns to it own.
                                let lane = Self.laneGrouping(laneRows, run: focused, ownAvatar: ownAvatar)
                                ForEach(
                                    Array(laneRows.enumerated()), id: \.element.id
                                ) { index, row in
                                    let layout = lane.layouts[row.id]
                                    TranscriptRow(
                                        side: layout?.side ?? .full,
                                        gap: lane.bubbleGaps[row.id] ?? Self.gapPoints(AgentFeed.transcriptGap(
                                            // The SubagentRow header above the
                                            // list is the first "previous row".
                                            prev: index == 0 ? .tool : laneRows[index - 1].rowClass,
                                            cur: row.rowClass
                                        )),
                                        avatar: lane.avatars[row.id]
                                    ) {
                                        SubagentLaneRow(
                                            row: row, context: markdownContext, nested: false,
                                            live: model.agentWorking, testResults: model.testResults,
                                            author: layout?.name == true ? layout?.sender?.displayName : nil,
                                            tail: layout?.tail == true,
                                            // #EXP-2074: the main lane's Express
                                            // path; FINAL once a row of this
                                            // lane follows, the turn ended or
                                            // the subagent is done.
                                            express: ExpressLane(
                                                key: { id, messageId in expressRowKey(id: id, messageId: messageId) },
                                                final: index < laneRows.count - 1 || !model.agentWorking || focused.done,
                                                onAction: expressActionHandler(model)
                                            )
                                        )
                                    }
                                }
                            }
                        } else {
                            // Consecutive tool calls collapse into "N tool
                            // calls" rows (EXP-97) — a render projection; the
                            // flat feed (and the trailing-question rule) stays
                            // the state.
                            // EXP-783: the run's transcript is kept WHOLE and
                            // rendered as a window; "Load earlier" grows it
                            // upward (and, past the feed's own first row, asks
                            // the device for the page below it).
                            if model.canLoadEarlier {
                                TranscriptLoadEarlierButton {
                                    loadEarlierMessages()
                                    model.loadEarlier()
                                }
                            }
                            // S-3 (dock.json): a waiting plan or question
                            // stays inline, answerable, never a DockCard.
                            // #EXP-1625: the model's immutable row snapshots.
                            // #EXP-1943: a call's later reports draw nothing
                            // (its ONE card sits at the first).
                            let feedCalls = FeedCalls.place(model.transcript, calls: callSessions)
                            let entries = feedCalls.hidden.isEmpty
                                ? model.transcript
                                : model.transcript.filter { !feedCalls.hidden.contains($0.id) }
                            let lastId = entries.last?.id
                            // EXP-1398 (ask-dock.json `anchorCases`): EVERY
                            // session card draws inline after the call that
                            // posted it (paired per kind), the ones older than
                            // the window up top (web `renderToolCards`).
                            // #FEED-327 HELD CARDS: while older transcript
                            // can still load, a card whose call is on a page
                            // not loaded yet is `held` (not drawn), never
                            // piled at the head.
                            let toolCardAnchors = AskDock.anchorSessionCards(
                                model.feedCalls, cards: sessionCards, older: model.canLoadEarlier
                            )
                            inlineToolCards(toolCardAnchors.unanchored, model: model)
                            // #EXP-1736 (transcript-grouping.json): who sent
                            // each row, its group, its avatar.
                            let grouping = feedGrouping(entries, anchors: toolCardAnchors, model: model)
                            // #EDE-130: the row find in chat is landing on.
                            let findEntry = findLink.flatMap { findEntryId($0.target, model: model) }
                            // EXP-787: every row's space above it comes from
                            // the shared gap ladder, keyed on the row BEFORE
                            // it — the rows themselves carry no outer margin
                            // any more, so the rhythm is one derivation
                            // instead of a padding per row kind.
                            // #EXP-1625: each row sits behind an equality gate
                            // on its own inputs, so a pass of this list that
                            // changed nothing for a row (a live tick) never
                            // re-evaluates it.
                            ForEach(entries) { entry in
                                let isLast = entry.id == lastId
                                let layout = grouping.layouts[entry.id]
                                // The EXP-787 ladder between rows; the
                                // grouping's 3 / 12 between two bubbles.
                                if let callId = feedCalls.anchors[entry.id] {
                                    // #EXP-1943: a call's report relay = THE call card.
                                    TranscriptRow(side: .full, gap: Self.gapPoints(entry.gap), avatar: nil) {
                                        feedCallCard(callId, caption: feedCalls.captions[callId])
                                    }
                                } else {
                                TranscriptRow(
                                    side: layout?.side ?? .full,
                                    gap: grouping.bubbleGaps[entry.id] ?? Self.gapPoints(entry.gap),
                                    avatar: grouping.avatars[entry.id]
                                ) {
                                    TranscriptRowSlot(key: rowKey(entry, isLast: isLast, layout: layout, model: model)) {
                                        if let ticks = entry.checkIns {
                                            // #EXP-1873 + #FEED-317: a quiet tick (or a run) = THE tool-group line.
                                            ScheduleRunRow(times: ticks.map(Self.checkInTime))
                                        } else {
                                            feedRow(entry.row, isLast: isLast, layout: layout)
                                        }
                                    }
                                    .equatable()
                                }
                                .deepLinkRow(entry.id == findEntry, frame: $findFrame)
                                }
                                inlineToolCards(
                                    Self.rowItemIds(entry.row).flatMap { toolCardAnchors.anchors[$0] ?? [] },
                                    model: model
                                )
                            }
                            // #EXP-1943: a running call with no report in the
                            // loaded feed: its card after the feed's last row.
                            ForEach(feedCalls.trailing, id: \.self) { callId in
                                TranscriptRow(side: .full, gap: Self.gapPoints(.turn), avatar: nil) {
                                    feedCallCard(callId, caption: nil)
                                }
                            }
                            // #EXP-2087 (ask-dock.json `tail`): an open card
                            // with no call in the feed draws after the last
                            // row, never above the first.
                            inlineToolCards(toolCardAnchors.tail, model: model)
                            // EXP-1323 / #EXP-1732: the root's suggested
                            // tasks with nothing open left (or for a reader).
                            inlineSuggestionCards(model)
                            // EXP-389: the agent-is-busy footer. EXP-848: the
                            // model's ONE working predicate — it used to read a
                            // looser local copy, so this row could pulse while
                            // the composer showed Send.
                            if model.agentWorking {
                                // EXP-850 §5: the turn's verb (or the running
                                // workflow's caption) with its duration and
                                // token count, beside the agent's own pulsing
                                // brand mark.
                                WorkingIndicatorRow(
                                    agent: model.session?.cli ?? session.cli,
                                    caption: { model.workingCaption(now: $0) }
                                )
                                    .padding(.top, Self.gapPoints(AgentFeed.transcriptGap(
                                        prev: entries.last?.row.rowClass, cur: .tool
                                    )))
                            }
                            // #FEED-237 (message-delivery.json ORDER): the
                            // viewer's own messages the device has not
                            // consumed, then the outbox, each with its mark.
                            ownPendingBubbles(model)
                            // #FEED-260 (steer-enet.json OFFLINE LINE): a
                            // transcript the live feed cannot reach ENDS with
                            // THE inline marker saying so, never silently
                            // after its last row.
                            if model.offlineLine {
                                TranscriptMarkerRow(label: SteerNoFeed.away(deviceName: model.hostDevice.label).title)
                                    .padding(.top, Self.gapPoints(.turn))
                                    .accessibilityIdentifier("transcript-offline-line")
                            }
                        }
                        // N-12: THE Queue left the transcript for THE Dock
                        // (`SessionDock`).
                        Color.clear
                            .frame(height: 1)
                            .id(AgentSessionLayout.bottomAnchor)
                            .onAppear { bottomShown = true }
                            .onDisappear { bottomShown = false }
                    }
                    .padding(.vertical, 8)
                    // EXP-787: a transcript is a reading measure. The 16pt
                    // screen inset stays, but the column caps at the shared
                    // `maxWidth` and centres inside whatever is wider — a
                    // landscape phone or an iPad must not stretch prose edge
                    // to edge. EXP-927: the tab row and the strips above the
                    // composer take the same column.
                    .transcriptColumn()
                    .frame(minHeight: geo.size.height, alignment: .bottom)
                    .background(
                        GeometryReader { content in
                            Color.clear.preference(
                                key: FeedBottomOverflowKey.self,
                                value: content.frame(in: .named(AgentSessionLayout.feedCoordSpace)).maxY
                                    - geo.size.height
                            )
                        }
                    )
                }
                // EXP-1162: no `stickyHeaderFade` — the Work screen's header
                // band hangs the top edge strip over every face itself.
                .coordinateSpace(name: AgentSessionLayout.feedCoordSpace)
                // #EDE-130: what the rows paint for find in chat.
                .environment(\.findPaint, transcriptFind.paint)
                // Large chats: the first layout starts at the bottom (the
                // initial offset only, never re-anchored on size changes,
                // EXP-70), so the opening pass sizes the newest rows, not the
                // oldest before the scroll-to-bottom.
                .modifier(InitialBottomOffset(keepBottom: sendSettling))
                .modifier(FollowPinTracker(
                    atBottom: $atBottom,
                    distance: feedDistance,
                    slack: AgentSessionLayout.followSlack,
                    hold: deepLink != nil || findLink != nil || transcriptFind.holding,
                    repin: { proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom) }
                ))
                // steer-enet.json REPLAY TAIL: within one viewport of the
                // top, older rows page in by themselves (the same action as
                // Load earlier, no new UI); the reader stays on the row they
                // were reading once the page lands above it.
                .modifier(LoadEarlierNearTop(
                    // A pending deep link pages for itself, one page at a time.
                    enabled: agentTab == nil && !atBottom && model.canLoadEarlier && deepLink == nil && findLink == nil,
                    load: {
                        let anchor = model.transcript.first?.id
                        loadEarlierMessages()
                        if model.loadEarlier(), let anchor { earlierAnchor = anchor }
                    }
                ))
                .onChange(of: model.transcript.first?.id) { _, first in
                    guard let anchor = earlierAnchor, first != anchor else { return }
                    earlierAnchor = nil
                    Task { @MainActor in proxy.scrollTo(anchor, anchor: .top) }
                }
                // waiting-cards.json DEEP LINKS: a jump into a card (a
                // Needs you row, a waiting pick) pages older rows in until
                // the card is loaded, centres it, then lights it; the follow
                // pin stays off while it is pending.
                .modifier(DeepLinkScroll(
                    focus: transcriptFocus, taken: $deepLinkTaken, link: $deepLink,
                    highlight: $highlightId, targetFrame: deepLinkFrame, proxy: proxy,
                    ready: cardsLoaded, found: { drawsCard($0, model: model) },
                    more: model.canLoadEarlier || transcriptRows?.messagesMore == true,
                    arrival: "\(model.transcript.first?.id ?? -1)|\(transcriptRows?.messages.count ?? -1)",
                    page: {
                        let more = transcriptRows?.messagesMore == true
                        loadEarlierMessages()
                        return model.loadEarlier() || more
                    },
                    onTake: {
                        atBottom = false
                        agentTab = nil
                    },
                    onMissing: {
                        atBottom = true
                        proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                    }
                ))
                // #EDE-130 (find-in-chat.json LANDING): THE deep-link path
                // lands on find's current stop: page an older row in, reveal
                // it, centre it, ring it (an output or paged-in stop only).
                .modifier(DeepLinkScroll(
                    focus: transcriptFind.focus, taken: $findTaken, link: $findLink,
                    highlight: Binding(get: { transcriptFind.ringKey }, set: { transcriptFind.ringKey = $0 }),
                    targetFrame: findFrame, proxy: proxy,
                    ready: true, found: { findEntryId($0, model: model) != nil || ownFindKey($0, model: model) },
                    // #EXP-1998: an older synced message widens the tail;
                    // an older event pages the feed (the landing's own key:
                    // the link is taken before this body sees it).
                    more: transcriptFind.focus?.id.hasPrefix("m:") == true
                        ? model.findSyncedTail?.more == true : model.canLoadEarlier,
                    arrival: "\(model.transcript.first?.id ?? -1)|\(model.findTailPage)",
                    page: {
                        transcriptFind.focus?.id.hasPrefix("m:") == true ? model.widenFindTail() : model.loadEarlier()
                    },
                    centre: { key, anchor in
                        if let entry = findEntryId(key, model: model) {
                            proxy.scrollTo(entry, anchor: anchor)
                        } else if ownFindKey(key, model: model) {
                            proxy.scrollTo(key, anchor: anchor)
                        }
                    },
                    onTake: {
                        atBottom = false
                        agentTab = nil
                    }
                ))
                .onAppear {
                    followTailId = model.transcript.last?.id
                    if deepLink == nil {
                        proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                    }
                    // Lazy rows can still be sizing on the first pass, landing
                    // the scroll short — re-assert once layout has settled.
                    Task { @MainActor in
                        try? await Task.sleep(for: .milliseconds(50))
                        if atBottom, deepLink == nil {
                            proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                        }
                    }
                }
                .onChange(of: bottomBandHeight) { old, new in
                    guard atBottom, new != old else { return }
                    // After the inset lands (one runloop hop), and again once
                    // the band's animation and the keyboard have settled.
                    for delay in [0.0, 0.05, DesignTokens.Motion.Duration.standard + 0.2] {
                        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
                            guard atBottom else { return }
                            proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                        }
                    }
                }
                // #EXP-2520 FOLLOW: new rows follow only within the jump
                // circle's slack of the bottom; up in the history the offset
                // holds (the scroll view keeps it, nothing scrolls) and the
                // rows count into the circle's hint.
                .onChange(of: model.feedCount) { _, _ in
                    // The rows past the tail row the reader last had: older
                    // rows paging in above, a tool run or a reply growing in
                    // place add none (they never light the hint).
                    let entries = model.transcript
                    let previous = followTailId
                    followTailId = entries.last?.id
                    let added: Int
                    if let previous, let index = entries.lastIndex(where: { $0.id == previous }) {
                        added = entries.count - 1 - index
                    } else {
                        added = entries.isEmpty ? 0 : 1
                    }
                    let follow = added > 0 ? followEvent(.rows, added: added) : followEvent(.grow)
                    guard follow else { return }
                    if !atBottom { atBottom = true }
                    proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                }
                // #FEED-237: a press puts the bubble at the bottom: follow it.
                // #EXP-3020: a press on THIS device is an outbox entry; the
                // viewer's message from elsewhere (spoken on an ARC, another
                // computer) and a teammate's arrive as rows and never move a
                // reader further up.
                .onChange(of: model.ownPending.count { $0.clientId != nil }) { old, new in
                    guard new > old else { return }
                    _ = followEvent(.send)
                    atBottom = true
                    // #EXP-1976: from a reader scrolled up over tall lazy
                    // rows the jump lands on their ESTIMATED heights; the
                    // real ones collapse the content under it, and a pin by
                    // scrollTo left the lazy stack with no row realised (an
                    // empty transcript until the next drag). While the jump
                    // settles, the scroll view itself keeps its bottom edge.
                    sendSettling = true
                    proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
                        sendSettling = false
                        // Still nothing realised at the end: move the offset
                        // for real (the newest row), then pin again.
                        guard atBottom, !bottomShown, let last = model.transcript.last?.id else { return }
                        proxy.scrollTo(last, anchor: .center)
                        DispatchQueue.main.async {
                            proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                        }
                    }
                }
                // Switching conversation tabs re-pins to the newest event
                // (EXP-356).
                // EXP-795: back at the bottom, the window slides with the stream
                // again (web/Android/desktop parity).
                .onChange(of: atBottom) { _, now in
                    // Back inside the slack: following again clears the hint.
                    if now {
                        earlierAnchor = nil
                        _ = followEvent(.scrollDown)
                    }
                    model.noteAtBottom(now)
                }
                .onChange(of: agentTab) { _, _ in
                    // A deep link taken closes the tab to reach its card.
                    guard deepLink == nil else { return }
                    _ = followEvent(.jump)
                    atBottom = true
                    proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                }
                .overlay(alignment: .bottom) {
                    // EXP-1191: the shared 32pt round jump button, centred
                    // 12pt above the bottom band's top edge (#EXP-1782: the
                    // feed's scroll view ends at that edge). Only while
                    // scrolled away from the newest row of a non-empty feed.
                    ZStack {
                        if !atBottom, model.hasFeed {
                            JumpToBottomButton(unseen: followUnseen) {
                                // Re-arm follow directly (Android parity: the
                                // tap sets follow=true) instead of waiting
                                // for the scroll geometry to flip atBottom —
                                // while the agent streams, the animated
                                // scrollTo targets the bottom as of the tap,
                                // the content keeps growing underneath it, and
                                // the animation lands short of the moving max
                                // offset, so the button never vanished
                                // (EXP-306). With atBottom set here the button
                                // hides at once and the growth observer keeps
                                // chasing the bottom.
                                _ = followEvent(.jump)
                                deepLink = nil
                                atBottom = true
                                withAnimation(motion.standard) {
                                    proxy.scrollTo(AgentSessionLayout.bottomAnchor, anchor: .bottom)
                                }
                            }
                            .jumpToBottomTransition(motion)
                            .padding(.bottom, JumpToBottomButton.bottomGap)
                            .accessibilityIdentifier("agent-jump-to-bottom")
                        }
                    }
                    .animation(motion.standard, value: atBottom)
                }
            }
        }
    }

    /// #EXP-2520 FOLLOW: one event through `Chats.Transcript.follow`
    /// (`followCases`): keeps the jump circle's hint count and says whether
    /// the feed scrolls to its bottom. The distance is the follow pin's: 0
    /// while pinned (growth under a following reader never unpins it), else
    /// the last geometry sample, taken before this event's rows laid out.
    func followEvent(_ event: Chats.Transcript.FollowEvent, added: Int = 1) -> Bool {
        let decision = Chats.Transcript.follow(
            distance: atBottom ? 0 : feedDistance.value,
            slack: Double(AgentSessionLayout.followSlack),
            event: event,
            held: deepLink != nil || findLink != nil || transcriptFind.holding,
            unseen: followUnseen,
            added: added
        )
        if decision.unseen != followUnseen { followUnseen = decision.unseen }
        return decision.follow
    }

    /// #EXP-1625: everything `feedRow` draws one row from, as a value. The
    /// rows that read live or per-view state beyond it (cards, a running
    /// subagent's clock, a workflow's Work card) are `volatile`: they
    /// re-evaluate with the list, exactly as before.
    private func rowKey(
        _ entry: TranscriptEntry, isLast: Bool, layout: TranscriptGrouping.RowLayout?, model: AgentSessionModel
    ) -> TranscriptRowKey {
        let ids = Self.rowItemIds(entry.row)
        // #EXP-1873: a check-in line re-evaluates with its count.
        var volatile = entry.checkIns != nil
        var working = false
        var callIds: [String] = []
        switch entry.row {
        case let .toolRun(items), let .edits(items), let .expRun(items):
            callIds = items.compactMap(Self.callId)
        case let .subagentRun(run):
            volatile = !run.done
        case .ask:
            volatile = true
        case let .single(item):
            switch item {
            case .question:
                volatile = true
            case let .userMessage(_, text, _, _):
                // #EXP-2741: a forwarded ask's card moves with its origin.
                volatile = TranscriptGrouping.crossSessionInput(text).map { relayAsks.card($0) != nil } ?? false
            case .subagent, .thought, .narration:
                working = model.agentWorking
            case let .tool(_, _, _, _, callId, _, _, _, _, _, _, _, _):
                volatile = model.workflow(for: callId) != nil
                callIds = callId.map { [$0] } ?? []
            default:
                break
            }
        }
        let live = model.phase == .live
        let liveTool = live ? model.openToolRowId.flatMap { ids.contains($0) ? $0 : nil } : nil
        return TranscriptRowKey(
            entry: entry,
            layout: layout,
            liveTail: isLast && live,
            liveTool: liveTool,
            working: working,
            testResults: callIds.map { model.testResults[$0] },
            agent: model.catalogAgent,
            cli: model.session?.cli ?? session.cli,
            volatile: volatile
        )
    }

    @ViewBuilder
    private func feedRow(_ row: AgentFeedRow, isLast: Bool, layout: TranscriptGrouping.RowLayout?) -> some View {
        switch row {
        case let .toolRun(items):
            ToolGroupRow(
                items: items,
                liveTail: isLast && model?.phase == .live,
                // EXP-846: an Exponential call's issue preview resolves and
                // navigates against the run's team.
                refs: markdownContext.issueRefs,
                testResults: model?.testResults ?? [:]
            )
        case let .edits(items):
            // EXP-916: a run of edit calls is ONE card — the same file cards
            // the Changes face draws, stacked flush, the live one open.
            EditedFilesCard(items: items, liveItemId: liveToolRowId)
        case let .expRun(items):
            // EXP-948: a run of calls to the SAME Exponential tool folds into
            // one contract-captioned row of our own ("Read 3 issues") instead
            // of hiding inside a generic "N other tools".
            ExpToolGroupRow(items: items, refs: markdownContext.issueRefs)
        case let .subagentRun(run):
            // EXP-1324: the subagent Trace line + its duration badge; a tap
            // opens the subagent's own tab.
            VStack(alignment: .leading, spacing: 4) {
                SubagentTraceLine(
                    label: SubagentTraceLine.label(run.agentType),
                    running: !run.done && model?.phase == .live,
                    durationMs: model?.subagentDurationMs(run.subagentId, done: run.done),
                    onOpen: { openAgentTab(run.subagentId) }
                )
                // EXP-856: a second copy of this agent — amber, verbatim.
                if let duplicate = run.duplicateDetail {
                    AgentDuplicateWarningRow(detail: duplicate)
                }
            }
        case let .ask(group):
            // #NEW-146: a one-step ask of an elicitation = THE posted card.
            if let row = elicitationFeedRow(group) {
                elicitationCard(row)
            } else {
                askCard(group)
            }
        case let .single(item):
            switch item {
            case let .narration(_, text, _, _, _) where TranscriptGrouping.isBlankText(text):
                // #FEED-256: a blank narration draws nothing.
                EmptyView()
            case let .narration(id, text, messageId, _, at):
                // #EXP-1736: the agent's prose = THE message bubble under its
                // avatar. #VAPP-258: the live tail is the reply being written.
                // #EXP-1864: its first fragment's `HH:mm`.
                let streaming = isLast && model?.agentWorking == true
                let time = at.map { GlassTimeRow.formatted(Date(timeIntervalSince1970: Double($0) / 1000)) }
                let key = expressRowKey(id: id, messageId: messageId)
                // #EXP-2067 (chat-express.json): a text with Express blocks =
                // its segments in ONE sender group.
                if let segments = ExpressRowStore.shared.segments(key: key.key, text: text, final: !streaming) {
                    ExpressSegmentsView(
                        rowKey: key.key, segments: segments, messageId: key.messageId,
                        onAction: expressActionHandler(model)
                    ) { prose, first, last in
                        senderBubble(
                            prose, layout: first ? layout : layout.map(Self.continuing),
                            streaming: streaming && last, time: last ? time : nil
                        )
                    }
                    .modifier(FindRowMark(id: id))
                } else {
                    senderBubble(text, layout: layout, streaming: streaming, time: time)
                        .modifier(FindRowMark(id: id))
                }
            case let .apiError(_, message, errorType, _):
                ApiErrorRow(message: message, errorType: errorType)
            case let .tool(_, name, _, _, _, _, _, _, _, _, _, _, _)
                where TranscriptGrouping.traceNotice(name) != nil:
                // #EXP-1864: a notice (`Ended turn quietly`) = THE inline
                // marker on its own line, never a trace beside the avatar.
                TranscriptMarkerRow(label: TranscriptGrouping.traceNotice(name) ?? "")
            case let .tool(
                id, name, detail, _, callId, kind, settled, failed, diff, preview, output, script,
                settledAt
            ):
                toolOrWorkflowRow(
                    item: item, name: name, kind: kind, detail: detail, callId: callId,
                    settled: settled, failed: failed, diff: diff,
                    preview: preview, output: output, live: id == liveToolRowId,
                    script: script, settledAt: settledAt
                )
            case let .userMessage(id, text, _, at):
                // #EXP-1756: the bubble's `HH:mm` (transcript-grouping.json).
                let time = at.map { GlassTimeRow.formatted(Date(timeIntervalSince1970: Double($0) / 1000)) }
                // EXP-724: a steered slash command is a control action, not
                // prose — it renders as a compact pill instead of a bubble.
                // NEW-2: the contract catalog alone (agent commands hidden).
                if let action = ChatExpress.parseActionInput(text) {
                    // #EXP-2067 (chat-express.json ACTIONS): a press = the
                    // person's bubble with its body, else THE inline marker.
                    if action.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        TranscriptMarkerRow(label: ChatExpress.actionMarker(name: action.card.name, author: nil))
                            .accessibilityIdentifier("express-action-marker")
                    } else {
                        UserMessageBubble(
                            text: action.body, context: markdownContext, caption: time, status: .read,
                            tail: layout?.tail == true
                        )
                        .modifier(FindRowMark(id: id))
                    }
                } else if case let .marker(_, label) = TranscriptGrouping.feedInput(text) {
                    // #EXP-1772: a system input = THE inline marker (a
                    // hidden one never reaches the transcript).
                    TranscriptMarkerRow(label: label)
                } else if let divider = Chats.commandDivider(text) {
                    // EXP-1373: `/new` and `/compact` = the centred divider.
                    TranscriptDividerPill(
                        icon: AppIcons.conceptOrName(divider.icon) ?? divider.icon,
                        text: divider.label
                    )
                } else if let command = SlashCommands.command(
                    for: text,
                    agent: model?.catalogAgent
                ) {
                    CommandPill(command: command, text: text)
                } else if case let .member(name, userId, line) = TranscriptGrouping.feedInput(text) {
                    // #EXP-1990: a member's line in a team agent's group chat:
                    // theirs (the viewer's own = their own bubble), the bubble
                    // holding the body alone. #EXP-2075: a member's press =
                    // its body, else THE inline marker under their name (a
                    // full row, so the line's member decides it).
                    let action = ChatExpress.parseActionInput(line)
                    let body = action?.body ?? line
                    if let action, body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        TranscriptMarkerRow(
                            label: ChatExpress.actionMarker(
                                name: action.card.name,
                                author: userId == deps.auth.userId(forAccountId: accountId) ? nil : transcriptRows?.user(id: userId)?.name ?? name
                            )
                        )
                        .accessibilityIdentifier("express-action-marker")
                    } else if layout?.side == .other {
                        senderBubble(body, layout: layout, streaming: false, time: time)
                            .modifier(FindRowMark(id: id))
                    } else {
                        UserMessageBubble(text: body, context: markdownContext, caption: time, status: .read, tail: layout?.tail == true)
                            .modifier(FindRowMark(id: id))
                    }
                } else if let input = TranscriptGrouping.crossSessionInput(text) {
                    // #EXP-1736: a parent's or child's message reaching this
                    // session = THAT session's bubble; #EXP-1772: a relay,
                    // its name ` ›` above it the only press; #FEED-238: it
                    // folds like every bubble. #EXP-2741: a child's
                    // forwarded ask = THE origin card under that name line,
                    // else its bubble without the agent-only lines.
                    if let card = relayAsks.card(input) {
                        relayAskCard(card, layout: layout)
                            .modifier(FindRowMark(id: id))
                    } else {
                        senderBubble(RelayAsks.bubbleText(input), layout: layout, streaming: false, time: time)
                            .modifier(FindRowMark(id: id))
                    }
                } else if layout?.side == .other {
                    // ONE origin rule: the feed's first prompt = the
                    // origin's bubble (the session that started this one).
                    senderBubble(text, layout: layout, streaming: false, time: time)
                        .modifier(FindRowMark(id: id))
                } else {
                    // #FEED-237: the live transcript's echo of the turn = two checks.
                    UserMessageBubble(text: text, context: markdownContext, caption: time, status: .read, tail: layout?.tail == true)
                        .modifier(FindRowMark(id: id))
                }
            case let .question(question):
                // #NEW-146: an elicitation's frame = THE posted card.
                if let row = elicitationFeedRow(question) {
                    elicitationCard(row)
                } else {
                    questionCard(question)
                }
            case let .subagent(_, _, agentType, status, detail, _, title, _):
                // A `started` whose `completed` never came reads settled
                // once the turn is over (the Reasoning line's rule).
                SubagentRow(
                    agentType: agentType, title: title, status: status, detail: detail,
                    live: model?.agentWorking == true
                )
            case let .permission(_, tool, detail):
                PermissionRow(tool: tool, detail: detail)
            case .compaction:
                TranscriptMarkerRow()
            case let .thought(_, _, running, durationMs, _):
                // EXP-1324: the Reasoning line. A `started` edge whose `ended`
                // never came reads settled once the turn is over.
                TraceLine(
                    Trace.reasoning(
                        running: running && model?.agentWorking == true,
                        durationMs: durationMs
                    ),
                    size: .sm
                )
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    /// #EXP-2067: a narration row's Express key: a synced-tail row's
    /// `m:<messages.id>`, a feed row's `n:<session>:<messageId>` (none =
    /// `e:<session>:<its first seq>`), and the synced row's id.
    private func expressRowKey(id: Int, messageId: String?) -> (key: String, messageId: String?) {
        if let messageId, messageId.hasPrefix("synced:") {
            let synced = String(messageId.dropFirst("synced:".count))
            return (ChatExpress.syncedRowKey(synced), synced)
        }
        return (ChatExpress.feedRowKey(sessionId: session.id, messageId: messageId, firstSeq: model?.findSeq(id) ?? id), nil)
    }

    /// #EXP-2067 (chat-express.json ACTIONS): a block's press posts THE
    /// action card into this session as the viewer; nil = the viewer may
    /// not post here.
    private func expressActionHandler(_ model: AgentSessionModel?) -> ((ChatExpress.ActionEvent, ChatExpress.ActionOrigin) -> Void)? {
        guard let model, model.mayPost, !model.sessionEnded else { return nil }
        let api = deps.sessionsApi
        let accountId = accountId
        let sessionId = session.id
        let toaster = toaster
        return { event, origin in
            ExpressActions.post(event, origin: origin, sessionId: sessionId, accountId: accountId, api: api, toaster: toaster)
        }
    }

    /// #EXP-1736: anyone-but-the-viewer's bubble in the feed: the group's
    /// first one names its sender; a cross-session sender's press pushes
    /// that session.
    func senderBubble(
        _ text: String,
        layout: TranscriptGrouping.RowLayout?,
        streaming: Bool,
        time: String? = nil
    ) -> some View {
        let author = layout?.name == true ? layout?.sender?.displayName : nil
        let link = layout?.sender?.link
        return MessageBubble(
            side: .other,
            author: author,
            time: time,
            onPress: link.map { sessionId -> () -> Void in { openSender(sessionId) } },
            // #EXP-1876: the group's first bubble wears THE tail.
            tail: layout?.tail == true
        ) {
            // #EXP-1888: every bubble whole, a relay's too.
            Group {
                AgentMarkdownText(text: text, context: markdownContext, streaming: streaming, hugsWidth: true)
            }
        }
    }

    /// #EXP-2741: a forwarded ask's origin card (`RelayAskCard`).
    func relayAskCard(_ row: SessionChatRow, layout: TranscriptGrouping.RowLayout?) -> some View {
        let link = layout?.sender?.link
        return RelayAskCard(
            row: row,
            name: layout?.name == true ? layout?.sender?.displayName : nil,
            onOpenSender: link.map { sessionId in { openSender(sessionId) } },
            canAnswer: model?.mayPost == true,
            answeringId: toolAnsweringId,
            docked: bandAsks.contains { $0.id == row.id },
            markdownContext: markdownContext,
            maxBodyHeight: max(160, faceHeight * CGFloat(DecisionCard.Layout.maxBodyFraction)),
            onOpenFull: { openRelayPlan(row) },
            onSubmit: submitToolAnswer
        )
    }

    /// The decision card's open-full glyph: THE origin's plan page.
    private func openRelayPlan(_ row: SessionChatRow) {
        guard case let .plan(card) = row else { return }
        let deps = deps
        let accountId = accountId
        Task { pushRoute(await AppRoute.openingPlan(card.sessionId, messageId: card.id, accountId: accountId, deps: deps)) }
    }

    private func openSender(_ sessionId: String) {
        pushRoute(
            transcriptRows?.sessionRoute(sessionId, accountId: accountId)
                ?? .agentSession(accountId: accountId, sessionId: sessionId)
        )
    }

    /// #EXP-1990 (transcript-grouping.json): the sent inputs through THE
    /// grouping by their synced author: the viewer's own group right, a
    /// teammate's (a team agent's group chat) left under their avatar and
    /// name; by input id.
    func sentInputLayouts(_ inputs: [NoFeedInput], model: AgentSessionModel) -> [String: TranscriptGrouping.RowLayout] {
        let viewerId = deps.auth.userId(forAccountId: accountId)
        let items = inputs.map {
            TranscriptGrouping.Item(
                id: $0.id, kind: .message, authorKind: DomainContract.messageAuthorKindUser,
                authorId: $0.authorId ?? viewerId
            )
        }
        let viewed = model.session ?? session
        let input = transcriptRows?.transcriptInput(
            items: items, viewerId: viewerId, chat: viewed, originSessionId: nil, fromStart: false
        ) ?? TranscriptGrouping.Input(
            viewerId: viewerId,
            chat: TranscriptGrouping.Chat(
                sessionId: viewed.id, title: viewed.title ?? SessionTitle.Copy.untitled,
                agentId: viewed.agentId, originSessionId: nil
            ),
            members: [], agents: [], sessions: [], items: items
        )
        return Dictionary(
            zip(items.map(\.id), TranscriptGrouping.transcriptLayout(input)).map { ($0, $1) },
            uniquingKeysWith: { a, _ in a }
        )
    }

    /// #EXP-1736: the feed's grouping — per entry id its layout, the
    /// avatar on a group's first row, and the grouping gap where a bubble
    /// follows a bubble (else the EXP-787 ladder stays).
    struct FeedGrouping {
        var layouts: [Int: TranscriptGrouping.RowLayout] = [:]
        var avatars: [Int: SenderAvatarModel] = [:]
        var bubbleGaps: [Int: CGFloat] = [:]
    }

    /// The raw feed as grouping items (the web mapping ×4): narration =
    /// the agent's message; a person's prompt = the viewer's own, unless
    /// it parses as a session input (`crossSessionInput`: that session's
    /// message); tool / thought / subagent / edits runs = `trace`;
    /// everything else (cards, pills, errors, a `Workflow` call's Work
    /// card) and the tool-posted cards = `full`. ONE origin rule (data first): the S-3 `origin` from the
    /// synced rows + `fromStart` (the window holds the feed's first row)
    /// go to the grouping, which reads the first prompt as the origin's.
    private func feedGrouping(
        _ entries: [TranscriptEntry],
        anchors: (anchors: [Int: [String]], unanchored: [String], tail: [String], held: [String]),
        model: AgentSessionModel
    ) -> FeedGrouping {
        let viewerId = deps.auth.userId(forAccountId: accountId)
        var items: [TranscriptGrouping.Item] = anchors.unanchored.map { TranscriptGrouping.Item(id: "card:\($0)", kind: .full) }
        var extraSessions: [TranscriptGrouping.KnownSession] = []
        // #EXP-1990: the members a group chat's lines name.
        var extraMembers: [TranscriptGrouping.Named] = []
        // #EXP-2049 (find-in-chat.json AFTER AN OLDER LANDING): the origin is
        // the FEED's first prompt; a synced-tail row (a paged-in older one
        // too) draws by the synced rule (the viewer's own = the own bubble).
        var firstInputSynced: Bool?
        for entry in entries {
            let id = "row:\(entry.id)"
            var item = TranscriptGrouping.Item(id: id, kind: .full)
            switch entry.row {
            // #FEED-317: THE schedule line is the chat's own agent's trace line.
            case _ where entry.checkIns != nil:
                item = TranscriptGrouping.Item(id: id, kind: .trace)
            case .toolRun, .edits, .expRun, .subagentRun:
                item = TranscriptGrouping.Item(id: id, kind: .trace)
            case .ask:
                break
            case let .single(feedItem):
                switch feedItem {
                case .narration:
                    item = TranscriptGrouping.Item(id: id, kind: .message, authorKind: DomainContract.messageAuthorKindAgent)
                case let .userMessage(rowId, text, _, _):
                    if Chats.commandDivider(text) != nil || SlashCommands.command(for: text, agent: model.catalogAgent) != nil {
                        break
                    }
                    if case .marker = TranscriptGrouping.feedInput(text) { break }
                    // #EXP-2075: a press without a body (the viewer's or a
                    // member's) = THE inline marker, a full row.
                    if Self.bodilessPress(text) { break }
                    // #EXP-1943: a call's report relay = its card, a full row.
                    if SessionTree.feedCallSession(text, callIds: Set(callSessions.map(\.id))) != nil { break }
                    if firstInputSynced == nil { firstInputSynced = model.findMessageId(rowId) != nil }
                    let prompt = TranscriptGrouping.feedPrompt(id: id, text: text, viewerId: viewerId) { userId in
                        transcriptRows?.user(id: userId)?.name
                    }
                    item = prompt.item
                    if let known = prompt.session { extraSessions.append(known) }
                    if let member = prompt.member, !extraMembers.contains(where: { $0.id == member.id }) {
                        extraMembers.append(member)
                    }
                case let .tool(_, name, _, _, callId, _, _, _, _, _, _, _, _):
                    // EXP-1750: a `Workflow` call draws as THE Work card,
                    // a full row (web, desktop, Android alike). #EXP-1864:
                    // a notice is THE inline marker, a full row too.
                    if model.workflow(for: callId) == nil, TranscriptGrouping.traceNotice(name) == nil {
                        item = TranscriptGrouping.Item(id: id, kind: .trace)
                    }
                case .thought, .subagent:
                    item = TranscriptGrouping.Item(id: id, kind: .trace)
                default:
                    break
                }
            }
            items.append(item)
            items += Self.rowItemIds(entry.row).flatMap { anchors.anchors[$0] ?? [] }
                .map { TranscriptGrouping.Item(id: "card:\($0)", kind: .full) }
        }
        let viewed = model.session ?? session
        let input = transcriptRows?.transcriptInput(
            items: items, viewerId: viewerId, chat: viewed, originSessionId: originSessionId,
            fromStart: model.transcriptFromStart && firstInputSynced != true, extraSessions: extraSessions,
            extraMembers: extraMembers
        ) ?? TranscriptGrouping.Input(
            viewerId: viewerId,
            chat: TranscriptGrouping.Chat(
                sessionId: viewed.id,
                title: viewed.title ?? SessionTitle.Copy.untitled,
                agentId: viewed.agentId,
                originSessionId: nil
            ),
            members: extraMembers, agents: [], sessions: extraSessions, items: items
        )
        var out = FeedGrouping()
        var previous: TranscriptGrouping.Item?
        for (item, layout) in zip(items, TranscriptGrouping.transcriptLayout(input)) {
            defer { previous = item }
            guard item.id.hasPrefix("row:"), let entryId = Int(item.id.dropFirst(4)) else { continue }
            out.layouts[entryId] = layout
            if layout.avatar, let sender = layout.sender {
                out.avatars[entryId] = transcriptRows?.senderAvatar(sender) ?? Self.fallbackAvatar(sender)
            } else if layout.avatar, layout.side == .own {
                // #FEED-239: the viewer's own group wears THEIR avatar.
                out.avatars[entryId] = ownAvatar
            }
            if item.kind == .message, previous?.kind == .message, layout.side != .full {
                out.bubbleGaps[entryId] = layout.gap
            }
        }
        return out
    }

    /// #FEED-239 (transcript-grouping.json): the viewer's OWN avatar right
    /// of their own group (their picture, else their initials in their hue).
    var ownAvatar: SenderAvatarModel? {
        guard let viewerId = deps.auth.userId(forAccountId: accountId) else { return nil }
        return .member(user: transcriptRows?.user(id: viewerId), id: viewerId)
    }

    /// EXP-850 §3: a `Workflow` call renders as its CARD — the latest-wins
    /// `workflow` event with the same id — never as a tool row plus a second
    /// card row. EXP-916: a call that is no card member and yet carries a PATCH
    /// draws a one-member edited-files card; everything else is the ordinary
    /// tool row.
    ///
    /// Its own method, not a branch inside `feedRow`: that switch is ONE
    /// expression to the type checker and spelling this out inline blew its
    /// budget outright ("failed to produce diagnostic for expression").
    @ViewBuilder
    private func toolOrWorkflowRow(
        item: AgentFeedItem,
        name: String,
        kind: String?,
        detail: String?,
        callId: String?,
        settled: Bool,
        failed: Bool,
        diff: String?,
        preview: AgentToolPreview?,
        output: String?,
        live: Bool,
        script: AgentScriptLog?,
        settledAt: Int?
    ) -> some View {
        if let workflow: AgentWorkflow = model?.workflow(for: callId) {
            // EXP-1240: THE Work card; a lane opens its agent's tab.
            WorkflowWorkCardRow(
                workflow: workflow,
                runFor: workflowAgentRun,
                onOpenAgent: openAgentTab
            )
        } else if ScriptCards.isScriptCall(item) {
            // EXP-1279: a code-mode call is its Script card.
            ScriptCallRow(settled: settled, failed: failed, script: script, diff: diff)
        } else if settled, !failed, isCommentCall(name) {
            // EXP-1241: a SETTLED comment call is the comment itself; running
            // or failed it keeps its ordinary row.
            CommentCallRow(
                detail: detail, preview: preview, settledAt: settledAt,
                agent: model?.session?.cli ?? session.cli,
                ownerName: runOwnerName,
                context: markdownContext
            )
        } else if let diff, !diff.isEmpty {
            // EXP-916: a call outside an edited-files card may still CARRY a
            // patch (an edit tagged with a workflow). The card is the only
            // place a patch renders now, so a ONE-member card draws it rather
            // than a row that drops it.
            EditedFilesCard(
                items: [item], liveItemId: live ? item.id : nil
            )
        } else {
            ToolRow(
                name: name, detail: detail, failed: failed,
                settled: settled, preview: preview,
                refs: markdownContext.issueRefs, output: output, live: live,
                kind: kind,
                testResults: callId.flatMap { model?.testResults[$0] },
                findId: item.id
            )
        }
    }

    /// EXP-895: the ONE row still RUNNING — the last feed item while it is an
    /// unsettled tool call, and only in a LIVE run (an ended run's trailing
    /// unsettled row is history, not a tail). EXP-1206: it is its headline
    /// alone. `AgentFeed`'s rule, shared ×4.
    private var liveToolRowId: Int? {
        guard model?.phase == .live else { return nil }
        return model?.openToolRowId
    }

    /// The nested run behind one workflow agent — a method rather than a
    /// closure literal at the call site, for the same budget reason.
    private func workflowAgentRun(_ agentId: String?) -> AgentSubagentRun? {
        model?.subagentRun(agentId: agentId)
    }

    /// EXP-1240: a Work card's lane (or a subagent card) opens that agent's
    /// own conversation tab — the transcript's existing nested view.
    private func openAgentTab(_ subagentId: String) {
        agentTab = subagentId
    }

    /// EXP-1241: an `exponential_comments_create` call.
    private func isCommentCall(_ name: String) -> Bool {
        ExpToolDisplay.resolve(toolName: name)?.row == CommentCallRow.tool
    }

    /// EXP-1241: whose key posted a comment call — the session's starter,
    /// named when that is the viewer.
    private var runOwnerName: String? {
        let row = model?.session ?? session
        guard row.userId == deps.auth.userId(forAccountId: accountId) else { return nil }
        return deps.auth.userName
    }

    /// #EDE-130: the transcript entry drawing find key `key` (nil = not in
    /// the painted window yet).
    private func findEntryId(_ key: String, model: AgentSessionModel) -> Int? {
        guard let id = transcriptFind.itemId(key) else { return nil }
        return model.transcript.first { Self.rowItemIds($0.row).contains(id) }?.id
    }

    /// #EXP-1975: find key `key` names one of the own tail's bubbles.
    private func ownFindKey(_ key: String, model: AgentSessionModel) -> Bool {
        model.ownBubbles.contains { TranscriptFind.ownKey($0) == key }
    }

    /// waiting-cards.json DEEP LINKS `found`: the card draws in the main
    /// transcript now, at the head (`unanchored`), after a rendered row or
    /// at the tail (#EXP-2087).
    private func drawsCard(_ id: String, model: AgentSessionModel) -> Bool {
        guard agentTab == nil, toolAsks.contains(where: { $0.id == id }) || surfaceRows[id] != nil else {
            return false
        }
        let placed = AskDock.anchorSessionCards(model.feedCalls, cards: sessionCards, older: model.canLoadEarlier)
        if placed.unanchored.contains(id) || placed.tail.contains(id) { return true }
        return model.transcript.contains { entry in
            Self.rowItemIds(entry.row).contains { placed.anchors[$0]?.contains(id) == true }
        }
    }

    /// EXP-1280: the session cards with these message ids, inline as THE
    /// chat card (`ChatAskCard`): a waiting one answerable by a viewer
    /// who may post, an answered one
    /// closed with its picks; a `surface` card = THE chat's
    /// `SurfaceCardRow`.
    @ViewBuilder
    func inlineToolCards(_ ids: [String], model: AgentSessionModel) -> some View {
        let canAnswerCards = model.mayPost && !model.sessionEnded
        // #EXP-2293: a waiting card is the band's while it waits.
        let docked = Set(bandAsks.map(\.id))
        ForEach(ids.filter { !docked.contains($0) }, id: \.self) { id in
            if case let .surface(_, _, title, surface)? = surfaceRows[id] {
                SurfaceCardRow(
                    surface: surface,
                    title: title,
                    animate: false,
                    onAction: canAnswerCards ? { event in actFromSurface(event, messageId: id) } : nil
                )
                .waitingHighlight(highlightId == id)
                .deepLinkRow(deepLink?.target == id, frame: $deepLinkFrame)
                .id(id)
                .padding(.top, DesignTokens.Transcript.gapBlock)
                .accessibilityIdentifier("session-surface-card")
            } else if let row = toolAsks.first(where: { $0.id == id }) {
                ChatAskCard(
                    row: row,
                    canAnswer: canAnswerCards,
                    answeringId: toolAnsweringId,
                    markdownContext: markdownContext,
                    onSubmit: submitToolAnswer
                )
                .waitingHighlight(highlightId == id)
                .deepLinkRow(deepLink?.target == id, frame: $deepLinkFrame)
                .id(id)
                .padding(.top, DesignTokens.Transcript.gapBlock)
                .accessibilityIdentifier("session-tool-card")
            }
        }
    }

    /// #EXP-1943: THE call card of one call session; its tap opens the call view.
    @ViewBuilder
    private func feedCallCard(_ callId: String, caption: String?) -> some View {
        if let call = callSessions.first(where: { $0.id == callId }) {
            FeedCallCard(session: call, caption: caption) {
                pushRoute(.callView(accountId: accountId, sessionId: callId))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// #FEED-237 (message-delivery.json): the viewer's own pending bubbles,
    /// the `HH:mm` of the row (an outbox entry's own until its row arrives)
    /// then the mark; the menu per `bubbleActions`.
    @ViewBuilder
    func ownPendingBubbles(_ model: AgentSessionModel) -> some View {
        let bubbles = model.ownBubbles
        // #EXP-2089: a teammate's not-consumed row sits left under their
        // avatar and name, through THE grouping the sent inputs use.
        let layouts = bubbles.contains { $0.memberId != nil }
            ? sentInputLayouts(bubbles.map { NoFeedInput(id: $0.id, text: $0.text, at: $0.at, authorId: $0.memberId) }, model: model)
            : [:]
        ForEach(Array(bubbles.enumerated()), id: \.element.id) { index, bubble in
            // The own group opens again after a teammate's bubble.
            let opens = index == 0 || bubbles[index - 1].memberId != nil
            if bubble.memberId != nil {
                let layout = layouts[bubble.id]
                TranscriptRow(
                    layout: layout,
                    avatar: { transcriptRows?.senderAvatar($0) ?? Self.fallbackAvatar($0) },
                    ownAvatar: ownAvatar
                ) {
                    senderBubble(bubble.text, layout: layout, streaming: false, time: bubble.at.map { GlassTimeRow.formatted($0) })
                        .modifier(FindRowMark(id: TranscriptFind.bubbleItemId(TranscriptFind.ownKey(bubble))))
                }
                .id(TranscriptFind.ownKey(bubble))
                .deepLinkRow(findLink?.target == TranscriptFind.ownKey(bubble), frame: $findFrame)
                // The tail's first row opens a group under the transcript.
                .padding(.top, index == 0 ? TranscriptGrouping.Layout.gapBetween : 0)
            } else {
            TranscriptRow(
                side: .own,
                gap: opens ? TranscriptGrouping.Layout.gapBetween : TranscriptGrouping.Layout.gapInGroup,
                // #FEED-239: the group's first bubble wears the viewer's avatar.
                avatar: opens ? ownAvatar : nil
            ) {
                if let name = bubble.actionName, bubble.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    // #EXP-2067 (chat-express.json ACTIONS): a press without
                    // a body = THE inline marker.
                    TranscriptMarkerRow(label: ChatExpress.actionMarker(name: name, author: nil))
                        .accessibilityIdentifier("express-action-marker")
                } else {
                    UserMessageBubble(
                        text: bubble.text,
                        context: markdownContext,
                        caption: bubble.at.map { GlassTimeRow.formatted($0) },
                        status: bubble.state,
                        actions: bubble.actions,
                        onAction: { action in ownBubbleAction(action, bubble: bubble, model: model) },
                        tail: opens
                    )
                    // #EXP-1975: the own tail is a loaded find row.
                    .modifier(FindRowMark(id: TranscriptFind.bubbleItemId(TranscriptFind.ownKey(bubble))))
                }
            }
            // #EXP-1975: its find key (where find centres it).
            .id(TranscriptFind.ownKey(bubble))
            .deepLinkRow(findLink?.target == TranscriptFind.ownKey(bubble), frame: $findFrame)
            }
        }
    }

    private func ownBubbleAction(_ action: MessageDelivery.Action, bubble: OwnPendingBubble, model: AgentSessionModel) {
        switch action {
        case .retry:
            if let clientId = bubble.clientId { model.retryOutbox(clientId) }
        case .delete:
            if let clientId = bubble.clientId { model.deleteOutbox(clientId) }
        case .cancel:
            Task {
                if await !model.cancelSending(bubble) {
                    toaster.error(MessageDelivery.Copy.cancelFailed)
                }
            }
        }
    }
}
