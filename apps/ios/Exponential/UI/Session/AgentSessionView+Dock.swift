import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's Dock — THE band's rows, decision cards and waits.

extension AgentSessionView {
    /// N-12: THE Dock's rows: THE Queue and the banners (`SessionDock`).
    /// #EXP-2293 (dock.json): the waiting plans and questions are back in
    /// the band, last (oldest first), painted as THE decision card (the
    /// front one open, the rest folded: `Needs you · Plan`, the counts line).
    func dockRows(_ model: AgentSessionModel) -> [Dock.Row] {
        // EXP-1323 / #EXP-1732: a root's suggested tasks with an open item
        // lead (the old Conversation's order), for a viewer who may act.
        let suggestions = canSuggest(model) ? Dock.suggestionSources(suggestionRows) : []
        let asks = bandAsks
        let sources = asks.enumerated().compactMap { index, row -> Dock.Source? in
            switch row {
            case let .plan(card):
                .plan(id: card.id, text: card.plan, sessionName: nil, questions: 0, createdAt: Double(index))
            case let .question(card):
                .question(id: card.id, text: card.question, sessionName: nil, createdAt: Double(index))
            default:
                nil
            }
        }
        let models = Dictionary(asks.compactMap { DecisionModel($0) }.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let waitsStrip = waits.view(now: Date())?.strip
        return Dock.rows(suggestions + SessionDock.sources(model, session: session, waits: waitsStrip) + sources).map { row in
            guard let decision = models[row.id], row.kind == .plan || row.kind == .question else { return row }
            return decision.dockRow(row, sessionName: askSessionNames[row.id])
        }
    }

    /// #EXP-2293: the band's waiting asks (no elicitation: it keeps its own
    /// card), the tree's for a root, this session's own otherwise.
    var bandAsks: [SessionChatRow] {
        AgentSessionGates.bandAsks(treeAsks: treeAsks, toolAsks: toolAsks, onAgentTab: agentTab != nil)
    }

    /// The pick the transcript scrolls to: a waiting card opens in the band,
    /// the reading position stays (#EXP-2974).
    var transcriptFocus: WaitingFocus? {
        guard let waitingFocus, !bandAsks.contains(where: { $0.id == waitingFocus.id }) else { return nil }
        return waitingFocus
    }

    /// #EXP-2293: THE decision card of a band row (nil = not an ask).
    func decisionCard(_ row: Dock.Row, model: AgentSessionModel, fold: @escaping () -> Void) -> AnyView? {
        guard let ask = bandAsks.first(where: { $0.id == row.id }), let decision = DecisionModel(ask) else { return nil }
        let sessionId: String? = switch ask {
        case let .plan(card): card.sessionId
        case let .question(card): card.sessionId
        default: nil
        }
        return AnyView(DecisionCardView(
            model: decision,
            sessionName: askSessionNames[row.id],
            canAnswer: model.mayPost && !model.sessionEnded,
            busy: toolAnsweringId == row.id || AnswerOutbox.shared.locked.contains(row.id),
            markdownContext: markdownContext,
            maxBodyHeight: max(160, faceHeight * CGFloat(DecisionCard.Layout.maxBodyFraction)),
            onFold: fold,
            onOpenFull: { openPlanPage(row.id, sessionId: sessionId ?? session.id) },
            onSubmit: submitToolAnswer
        ))
    }

    /// The open-full glyph: THE plan page (the chat's own item when inside it).
    private func openPlanPage(_ messageId: String, sessionId: String) {
        UIApplication.endEditing()
        if planOutlet?.open(messageId) == true { return }
        let deps = deps
        let accountId = accountId
        Task { pushRoute(await AppRoute.openingPlan(sessionId, messageId: messageId, accountId: accountId, deps: deps)) }
    }

    /// The waits surface's events (waits.json `events`): open a row's
    /// subject, its ⋯ menu (Open · Stop waiting), search, Show more, the bulk
    /// stop.
    func waitsEvent(_ name: String, context: [String: CardJSON]?, payload: [String: CardJSON]?, sessionId: String) {
        func value(_ key: String) -> String? {
            for map in [payload, context] { if case let .string(v)? = map?[key] { return v } }
            return nil
        }
        switch name {
        case Waits.Events.open:
            if let id = value("id") { openWait(id) }
        case Waits.Events.menu:
            guard let id = value("id") else { return }
            switch value("value") {
            case "open": openWait(id)
            case "stop": stopWaits([id], sessionId: sessionId)
            default: break
            }
        case Waits.Events.search:
            waits.query = value("value") ?? ""
        case Waits.Events.more:
            if let kind = value("kind").flatMap(Waits.SectionKind.init(rawValue:)), !waits.expanded.contains(kind) {
                waits.expanded.append(kind)
            }
        case Waits.Events.bulk:
            if let view = waits.view(now: Date()) { stopWaits(Waits.bulkIds(view), sessionId: sessionId) }
        default:
            break
        }
    }

    /// A row's subject: the session in place, the issue, the PR's page.
    private func openWait(_ watchId: String) {
        guard let row = waits.view(now: Date())?.sections.flatMap(\.rows).first(where: { $0.id == watchId }),
              let target = row.target
        else { return }
        dockOpenId = nil
        switch target.kind {
        case .session:
            Task { pushRoute(await AppRoute.openingSession(target.id, accountId: accountId, deps: deps)) }
        case .issue:
            pushRoute(.issue(accountId: accountId, id: target.id))
        case .pr:
            if let url = waits.pullRequestUrls[target.id].flatMap(URL.init(string:)) { openURL(url) }
        }
    }

    /// `sessions.unwatch`, optimistic: the rows leave at once, a refusal
    /// brings them back with the failed action toast (feedback-states.json).
    private func stopWaits(_ ids: [String], sessionId: String) {
        guard !ids.isEmpty else { return }
        waits.stop(ids)
        let api = deps.sessionsApi
        let accountId = accountId
        Task {
            do {
                try await api.unwatch(accountId: accountId, sessionId: sessionId, ids: ids)
            } catch {
                waits.restore(ids)
                toaster.error(Waits.Copy.stopFailed, description: error.userFacingMessage)
            }
        }
    }

    /// A banner's one button: Reconnect, the usage wall's account switch.
    func dockAction(_ row: Dock.Row, model: AgentSessionModel) -> AnyView? {
        switch row.id {
        case "banner:closed": SessionDock.reconnect(model)
        case "banner:blocked" where row.action != nil: AnyView(accountSwitchControl(model))
        case "banner:offline" where row.action != nil: deviceMoveControl(model, label: row.action ?? "")
        default: nil
        }
    }
}
