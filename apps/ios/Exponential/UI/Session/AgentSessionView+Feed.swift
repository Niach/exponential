import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's feed body — its no-feed placeholders and the agent tabs.

extension AgentSessionView {
    // MARK: - Feed

    func feedBody(_ model: AgentSessionModel) -> some View {
        // #EDE-130: find in chat runs with or without a feed (the store's
        // and the device's older hits still count).
        feedBodyContent(model)
            .modifier(TranscriptFindDriver(
                find: chatFind, transcriptFind: transcriptFind, model: model,
                inputs: noFeedPlaceholder(model) == nil || model.sessionEnded ? [] : noFeedInputs,
                synced: findSynced(model),
                accountId: accountId, rootId: session.rootId, sessionId: session.id
            ))
            // #EXP-1998: the chat closed: the synced tail draws its newest again.
            .onDisappear { model.resetFindTail() }
    }

    /// #EXP-1998 (find-in-chat.json `olderCases`): the synced messages the
    /// screen draws as bubbles: none for a live transcript (its own rows
    /// hold them) or an ended placeholder, the sent inputs above a
    /// placeholder, else the synced tail after the feed.
    private func findSynced(_ model: AgentSessionModel) -> FindInChat.Synced? {
        guard model.phase != .live else { return nil }
        guard noFeedPlaceholder(model) != nil else { return model.findSyncedTail }
        guard !model.sessionEnded else { return nil }
        return FindInChat.Synced(loaded: noFeedInputsRead.ids, drawable: noFeedInputs.map(\.id), more: noFeedInputsRead.more)
    }

    /// #EXP-1998: find lands on a sent input older than those drawn: read
    /// and draw one `inputsMax` more; false = none older.
    private func widenNoFeedInputs() -> Bool {
        guard noFeedInputsRead.more else { return false }
        noFeedInputsLimit += SteerNoFeed.inputsMax
        return true
    }

    private func feedBodyContent(_ model: AgentSessionModel) -> some View {
        Group {
            if let placeholder = noFeedPlaceholder(model) {
                noFeedBody(placeholder, model: model)
            } else {
                VStack(spacing: 0) {
                    agentTabStrip(model)
                    feedList(model)
                }
                // Only present once real activity has arrived — the store-screenshot
                // test waits on it so it never captures a placeholder state.
                // `children: .contain` keeps the feed's own elements queryable; a
                // bare identifier on a plain container never reaches the hierarchy.
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("agent-feed")
            }
        }
        .tabSwitchContent(.assistant, mark: "transcript", ready: transcriptSettled(model))
    }

    /// #EXP-2243 (the probe's `transcript` mark): past the first load.
    private func transcriptSettled(_ model: AgentSessionModel) -> Bool {
        if model.openWaiting { return false }
        if case .loading? = noFeedPlaceholder(model) { return false }
        return true
    }

    /// What a session view with no feed shows instead of its transcript; nil
    /// = the transcript.
    private enum NoFeedPlaceholder {
        case history(String)
        case deviceAway
        /// #EXP-2000 (steer-enet.json NEVER HELD): no device picked the row up
        /// yet: nothing to say.
        case waiting
        case queued
        case idle
        case loading
        case waitingForActivity
    }

    private func noFeedPlaceholder(_ model: AgentSessionModel) -> NoFeedPlaceholder? {
        guard !model.hasFeed else { return nil }
        if let status = historyStatus(model) {
            // #EXP-2119: an online device is never called offline.
            return SteerNoFeed.state(ended: true, busy: false, deviceOnline: model.hostDevice.online == true) == .idle ? .idle : .history(status)
        }
        if model.phase != .live,
           SteerNoFeed.state(
               ended: model.sessionEnded, busy: (model.session ?? session).busy,
               deviceOffline: model.hostDevice.offline
           ) == .away {
            return .deviceAway
        }
        // #EXP-2000 (steer-enet.json NEVER HELD): a row no device picked up
        // yet (`startedAt` null) says nothing, never "No live transcript":
        // only its sent inputs and own tail draw.
        if model.phase != .live,
           SteerNoFeed.state(
               ended: model.sessionEnded, busy: (model.session ?? session).busy,
               deviceOffline: model.hostDevice.offline,
               started: (model.session ?? session).startedAt != nil
           ) == .waiting {
            return .waiting
        }
        // Android 0.14.134 (steer-enet.json SENT INPUTS): a QUEUED row (sent,
        // its device not on it yet) reads "Starting on {device}", never the
        // idle state below.
        if !model.sessionEnded, (model.session ?? session).status == "queued",
           model.phase == .connecting || model.phase == .starting || model.phase == .idle {
            return .queued
        }
        if model.phase == .starting,
           SteerNoFeed.state(
               ended: model.sessionEnded, busy: (model.session ?? session).busy
           ) == .idle {
            return .idle
        }
        if model.phase == .connecting || model.phase == .starting || model.phase == .idle {
            return .loading
        }
        if model.phase == .live, model.latestDiff == nil { return .waitingForActivity }
        return nil
    }

    /// #EXP-1785 (waiting-cards.json NO FEED): a placeholder has no transcript
    /// to hold the cards; the session's WAITING ones draw under it, so a
    /// header pick always reaches an answerable card.
    @ViewBuilder
    private func noFeedBody(_ placeholder: NoFeedPlaceholder, model: AgentSessionModel) -> some View {
        // #FEED-327 OPEN WAIT (steer-enet.json): while this install's stored
        // tail is still being read (at most `storedTailWaitMs`), nothing
        // draws: never the own bubbles alone before the agent's rows.
        if model.openWaiting {
            Color.clear
        } else {
            noFeedContent(placeholder, model: model)
        }
    }

    @ViewBuilder
    private func noFeedContent(_ placeholder: NoFeedPlaceholder, model: AgentSessionModel) -> some View {
        let waitingIds = sessionCards.filter(\.waiting).map(\.id)
        // Android 0.14.134 (steer-enet.json SENT INPUTS): what was sent shows
        // at once above the placeholder's copy, until the feed lands.
        let inputs = model.sessionEnded ? [] : noFeedInputs
        // #FEED-237 (message-delivery.json ORDER): ONE own-bubble mechanism:
        // the consumed inputs stand in for the transcript (`read`), then the
        // own tail (unconsumed rows, the outbox) with their marks.
        if waitingIds.isEmpty && inputs.isEmpty && model.ownBubbles.isEmpty {
            noFeedPlaceholderView(placeholder, model: model)
        } else {
            GeometryReader { geo in
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: 0) {
                            // #EXP-2000: nothing to say; the own bubbles sit at the bottom.
                            if case .waiting = placeholder { Spacer(minLength: 0) }
                            if !inputs.isEmpty {
                                let layouts = sentInputLayouts(inputs, model: model)
                                VStack(alignment: .trailing, spacing: 0) {
                                    ForEach(Array(inputs.enumerated()), id: \.element.id) { index, input in
                                        // #FEED-239: an own group under the viewer's avatar;
                                        // #EXP-1990: a teammate's (a group chat) under theirs.
                                        let key = FindInChat.messageKey(input.id)
                                        let layout = layouts[input.id]
                                        TranscriptRow(
                                            layout: layout,
                                            avatar: { transcriptRows?.senderAvatar($0) ?? Self.fallbackAvatar($0) },
                                            ownAvatar: ownAvatar
                                        ) {
                                            Group {
                                                if layout?.side == .other {
                                                    senderBubble(
                                                        input.text, layout: layout, streaming: false,
                                                        time: input.at.map { GlassTimeRow.formatted($0) }
                                                    )
                                                } else {
                                                    UserMessageBubble(
                                                        text: input.text,
                                                        context: markdownContext,
                                                        caption: input.at.map { GlassTimeRow.formatted($0) },
                                                        status: .read,
                                                        tail: layout?.tail ?? (index == 0)
                                                    )
                                                }
                                            }
                                            // #EXP-1975: a sent input is a loaded find row.
                                            .modifier(FindRowMark(id: TranscriptFind.bubbleItemId(key)))
                                        }
                                        .id(key)
                                        .deepLinkRow(findLink?.target == key, frame: $findFrame)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .trailing)
                                .padding(.top, 8)
                                .transcriptColumn()
                                .accessibilityElement(children: .contain)
                                .accessibilityIdentifier("transcript-sent-inputs")
                            }
                            if !model.ownBubbles.isEmpty {
                                VStack(spacing: 0) { ownPendingBubbles(model) }
                                    .padding(.top, 8)
                                    .transcriptColumn()
                            }
                            if case .waiting = placeholder {} else {
                                noFeedPlaceholderView(placeholder, model: model)
                            }
                            VStack(alignment: .leading, spacing: 0) {
                                inlineToolCards(waitingIds, model: model)
                            }
                            .padding(.vertical, 8)
                            .transcriptColumn()
                        }
                        .frame(minHeight: geo.size.height)
                    }
                    // #EXP-1975: the sent inputs and the own tail paint find's marks.
                    .environment(\.findPaint, transcriptFind.paint)
                    .modifier(DeepLinkScroll(
                        focus: transcriptFocus, taken: $deepLinkTaken, link: $deepLink,
                        highlight: $highlightId, targetFrame: deepLinkFrame, proxy: proxy,
                        ready: cardsLoaded, found: { waitingIds.contains($0) }
                    ))
                    // #EXP-1975 (find-in-chat.json LANDING): find's current
                    // stop centres here too.
                    .modifier(DeepLinkScroll(
                        focus: transcriptFind.focus, taken: $findTaken, link: $findLink,
                        highlight: Binding(get: { transcriptFind.ringKey }, set: { transcriptFind.ringKey = $0 }),
                        targetFrame: findFrame, proxy: proxy,
                        ready: true, found: { transcriptFind.itemId($0) != nil },
                        // #EXP-1998: an older sent input pages in here.
                        more: noFeedInputsRead.more,
                        arrival: "\(noFeedInputsPage)",
                        page: { widenNoFeedInputs() },
                        centre: { key, anchor in proxy.scrollTo(key, anchor: anchor) }
                    ))
                }
            }
        }
    }

    @ViewBuilder
    private func noFeedPlaceholderView(_ placeholder: NoFeedPlaceholder, model: AgentSessionModel) -> some View {
        switch placeholder {
        case let .history(status):
            // EXP-773: a finished session's transcript lives on the machine
            // that ran it. Say which machine when it can't answer (VAPP-43:
            // no device fed the join).
            centeredState {
                Text(status)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .multilineTextAlignment(.center)
            }
        case .deviceAway:
            // #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY): a live row
            // whose host is offline says so at once, never "starting"; a
            // cached feed shows as the transcript instead.
            let away = SteerNoFeed.away(deviceName: model.hostDevice.label)
            centeredState {
                EmptyState(title: away.title, description: away.text, icon: AppIcons.uiDeviceOffline)
            }
            .accessibilityIdentifier("transcript-device-away")
        case .waiting:
            // #EXP-2000: nothing to say before a device picked the row up.
            Color.clear
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityIdentifier("transcript-waiting")
        case .idle:
            // EXP-1487 (steer-enet.json NO FEED, EMPTY TRANSCRIPT): NO FEED on
            // a row that is not busy (idle, or on an open question) is never
            // "starting": the idle empty state, while the model keeps redialing.
            centeredState {
                EmptyState(title: SteerNoFeed.idleTitle, description: SteerNoFeed.idleText)
            }
        case .queued:
            VStack(alignment: .leading, spacing: 8) {
                SkeletonRows(rows: 3, rowHeight: 28, dividers: false)
                Text(FeedbackStates.Starting.label(device: hostLabel))
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            }
            .transcriptColumn()
            .frame(maxHeight: .infinity, alignment: .top)
            .padding(.top, 8)
            .accessibilityIdentifier("transcript-placeholder")
        case .loading:
            // EXP-1275 (D8): a first load is skeleton rows, never a spinner.
            SkeletonRows(rows: 3, rowHeight: 28, dividers: false)
                .transcriptColumn()
                .frame(maxHeight: .infinity, alignment: .top)
                .padding(.top, 8)
        case .waitingForActivity:
            centeredState {
                Text("Waiting for activity…")
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
            }
        }
    }

    /// EXP-356: conversation tabs — Main plus one per RUNNING subagent (ended
    /// tabs are dropped, EXP-387). Rendered only while a tab is visible; the
    /// strip scrolls horizontally on a fan-out.
    @ViewBuilder
    private func agentTabStrip(_ model: AgentSessionModel) -> some View {
        let agents = AgentFeed.visibleSubagentTabs(
            model.subagents, selected: agentTab
        )
        if !agents.isEmpty {
            let active = agents.contains { $0.subagentId == agentTab } ? agentTab : nil
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    agentTabChip(label: "Main", running: false, selected: active == nil) {
                        agentTab = nil
                    }
                    ForEach(agents) { run in
                        // EXP-847: what the spawn ASKED for, with the agent
                        // type as the fallback.
                        agentTabChip(
                            label: run.label,
                            running: !run.done,
                            selected: active == run.subagentId
                        ) {
                            agentTab = run.subagentId
                        }
                    }
                }
                .padding(.horizontal, AgentSessionLayout.gutter)
                .padding(.vertical, 6)
            }
            // EXP-927 §2c "Alignment": the tabs read in the transcript's
            // column — the gutter rides inside the scrolling content.
            .transcriptColumnWidth()
        }
    }

    private func agentTabChip(
        label: String,
        running: Bool,
        selected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        GlassPill(label, mode: .select(isSelected: selected, action: action)) {
            if running {
                InlineSpinner()
            }
        }
    }

    private func centeredState(@ViewBuilder content: () -> some View) -> some View {
        VStack(spacing: 8) {
            content()
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Nothing here scrolls (the Assistant tab's bar comes back with it).
        .dismissesKeyboard()
    }
}

/// Android 0.14.134 (steer-enet.json SENT INPUTS): one consumed person input
/// drawn under a no-feed placeholder.
struct NoFeedInput: Identifiable, Equatable {
    let id: String
    let text: String
    /// #FEED-237: the bubble's `HH:mm` (message-delivery.json).
    var at: Date? = nil
    /// #EXP-1990: who sent it (a group chat holds every member's inputs).
    var authorId: String? = nil
}
