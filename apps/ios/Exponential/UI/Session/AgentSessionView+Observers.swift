import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's synced-row observers.

extension AgentSessionView {
    /// #EXP-1380 (TS `loadEarlierMessages`): the transcript's Load earlier
    /// also widens the chat's loaded messages by one `windowStep` while
    /// older ones exist unloaded.
    func loadEarlierMessages() {
        guard let rows = transcriptRows, rows.messagesMore else { return }
        Chats.MessageLimits.shared.loadEarlier(rows.root.id)
    }

    /// #EXP-1736: this session's tree snapshot (the transcript's senders)
    /// and S-3 `origin` (`buildSessionChat` focused on it), re-read only
    /// when its root's digest moves (`ChatRows.signature`).
    func observeTranscriptSenders() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let rootId = session.rootId.isEmpty ? session.id : session.rootId
        let id = session.id
        let observation = ValueObservation
            .tracking { db in try ChatRows.signature(db: db, rootId: rootId) }
            .removeDuplicates()
        // #PERF-9: inside a chat already on screen, its snapshot draws the
        // senders from the first frame; the digest's own read follows.
        if transcriptRows == nil, let rows = await ChatRowsLoads.shared.latest(
            pool: pool, rootId: rootId, limit: Chats.MessageLimits.shared.limit(rootId)
        ) {
            transcriptRows = rows
        }
        do {
            for try await signature in observation.values(in: pool) {
                // Large chats: the chat screen hosting this view observes the
                // same digest; one read serves both.
                guard let rows = try await ChatRowsLoads.shared.load(
                    pool: pool, rootId: rootId, signature: signature,
                    limit: Chats.MessageLimits.shared.limit(rootId)
                ) else {
                    transcriptRows = nil
                    originSessionId = nil
                    continue
                }
                let (link, suggestions, asks, names, relays) = await Task.detached(priority: .utility) {
                    let view = rows.view(now: Date(), focus: id == rows.root.id ? nil : id)
                    // EXP-1323: only a ROOT's own Conversation holds them.
                    let suggestions: [SessionChatRow] = id == rows.root.id
                        ? view.rows.filter { row in
                            if case .suggestions = row { return true }
                            return false
                        }
                        : []
                    // #EXP-2293: a root's band holds THE TREE's waiting asks.
                    let asks: [SessionChatRow] = id == rows.root.id
                        ? view.rows.filter { row in
                            switch row {
                            case let .plan(card): return card.decision == nil
                            case let .question(card): return !card.answered && card.elicitation == nil
                            default: return false
                            }
                        }
                        : []
                    var names: [String: String] = [:]
                    for row in asks {
                        let sessionId: String? = switch row {
                        case let .plan(card): card.sessionId
                        case let .question(card): card.sessionId
                        default: nil
                        }
                        if let sessionId, sessionId != rows.root.id {
                            names[row.id] = rows.session(id: sessionId)?.title ?? SessionTitle.Copy.untitled
                        }
                    }
                    return (view.origin, suggestions, asks, names, RelayAsks.read(rows.messages, sessionId: id))
                }.value
                transcriptRows = rows
                originSessionId = link?.sessionId
                suggestionRows = suggestions
                noteAskTimes(asks, messages: rows.messages.map { ($0.id, $0.createdAt) })
                if asks != treeAsks { treeAsks = asks }
                if names != askSessionNames { askSessionNames = names }
                if relays != relayAsks { relayAsks = relays }
            }
        } catch {}
    }

    /// #EXP-2974: an ask made before this view opened was already waiting,
    /// however late it loads.
    private func noteAskTimes(_ asks: [SessionChatRow], messages: [(id: String, createdAt: String)]) {
        let ids = Set(asks.compactMap { DecisionModel($0)?.id }).subtracting(askTimes.keys)
        guard !ids.isEmpty else { return }
        for message in messages where ids.contains(message.id) {
            askTimes[message.id] = SessionTree.ms(message.createdAt)
        }
    }

    /// #VAPP-229: the name of the live app `viaAppId` names (a deleted or
    /// unknown app = nil, no caption).
    func observeViaApp() async {
        guard let appId = session.viaAppId, let pool = try? deps.db.pool(forAccountId: accountId) else {
            viaAppName = nil
            return
        }
        let observation = ValueObservation.tracking { db in
            try AppEntity.filter(Column("id") == appId && Column("deleted_at") == nil).fetchOne(db)?.name
        }
        do {
            for try await name in observation.values(in: pool) {
                viaAppName = name
            }
        } catch {}
    }

    /// EXP-1280: observe this session's own synced card messages; keep its
    /// cards (EXP-1398 `AskDock.sessionCards`) as rows.
    func observeToolAsks() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let id = session.id
        // Large chats: only the session's card rows, opened off main (a
        // chat's whole conversation, re-opened per write, held the main
        // thread ~120 ms on an 8.5k-message chat).
        let observation = ValueObservation.tracking { db in
            try SessionQueries.cardRows(db: db, sessionId: id).map(TreeMessage.init(messageRow:))
        }
        do {
            for try await tree in observation.values(in: pool) {
                let byId = Dictionary(tree.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
                let cards = AskDock.sessionCards(tree)
                var asks: [SessionChatRow] = []
                var surfaces: [String: SessionChatRow] = [:]
                for card in cards {
                    guard let message = byId[card.id] else { continue }
                    if card.kind == .surface {
                        surfaces[card.id] = SessionChatRow.surfaceCard(message)
                    } else if let row = SessionChatRow.askCard(message) {
                        asks.append(row)
                    }
                }
                // #NEW-146: the engine's elicitation cards, drawn for their
                // live frames (`elicitationFeedRow`).
                let elicitations = tree.filter { message in
                    message.card?.kind == "question" && message.card?.elicitation != nil
                }
                var elicitationById: [String: SessionChatRow] = [:]
                for message in elicitations {
                    if let row = SessionChatRow.askCard(message) { elicitationById[message.id] = row }
                }
                sessionCards = cards.filter { $0.kind != .surface || surfaces[$0.id] != nil }
                noteAskTimes(asks, messages: tree.map { ($0.id, $0.createdAt) })
                toolAsks = asks
                surfaceRows = surfaces
                elicitationMessages = elicitations
                elicitationRows = elicitationById
                if !cardsLoaded { cardsLoaded = true }
            }
        } catch {}
    }

    /// #EXP-1943: the tree's call sessions, kept for the feed's call cards.
    func observeCallSessions() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let rootId = session.rootId.isEmpty ? session.id : session.rootId
        let observation = ValueObservation.tracking { db in
            try SessionQueries.tree(db: db, rootId: rootId).filter { $0.voiceCall != nil }
        }
        do {
            for try await calls in observation.values(in: pool) where calls != callSessions {
                callSessions = calls
            }
        } catch {}
    }

    /// Android 0.14.134 (steer-enet.json SENT INPUTS): the session's consumed
    /// card-less person inputs (`SteerNoFeed.inputs`), opened off main; a
    /// locked body reads the sealed placeholder copy.
    func observeNoFeedInputs() async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let id = session.id
        let limit = noFeedInputsLimit
        let observation = ValueObservation.tracking { db in
            try SessionQueries.consumedInputRows(db: db, sessionId: id, limit: limit)
                .map(TreeMessage.init(messageRow:))
        }
        var widened = limit != SteerNoFeed.inputsMax
        do {
            for try await rows in observation.values(in: pool) {
                let picked = SteerNoFeed.inputs(rows, max: limit) { m in
                    SteerNoFeed.InputRow(
                        id: m.id, authorKind: m.authorKind, hasCard: m.card != nil,
                        consumedAt: m.consumedAt, createdAt: m.createdAt
                    )
                }
                let inputs: [NoFeedInput] = picked.compactMap { m in
                    let text = m.locked.map(SealedPlaceholder.copy) ?? m.body
                    return TranscriptGrouping.isBlankText(text) ? nil : NoFeedInput(id: m.id, text: text, at: WireTimestamps.parse(m.createdAt), authorId: m.authorId)
                }
                if inputs != noFeedInputs { noFeedInputs = inputs }
                let read = (ids: rows.map(\.id), more: rows.count >= limit)
                if read.ids != noFeedInputsRead.ids || read.more != noFeedInputsRead.more { noFeedInputsRead = read }
                // #EXP-1998: a widened read landed (find pages on).
                if widened {
                    widened = false
                    noFeedInputsPage &+= 1
                }
            }
        } catch {}
    }
}
