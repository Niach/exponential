import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the session view's cards — questions, asks, elicitations, suggested tasks.

extension AgentSessionView {
    /// EXP-1398: a surface card's reply = the person's next message, through
    /// the one send path (ChatScreen `reply`).
    /// #EXP-2067 (chat-express.json ACTIONS): an exponential_show card's
    /// press = THE action card (`surfaceId` `show:<its message>`).
    func actFromSurface(_ event: ChatExpress.ActionEvent, messageId: String) {
        ExpressActions.post(
            event, origin: ChatExpress.showActionOrigin(messageId), sessionId: session.id, accountId: accountId,
            api: deps.sessionsApi, toaster: toaster
        )
    }

    /// EXP-1280: answer a tool-posted card (`sessions.answer`); a refusal
    /// toasts and the card stays answerable.
    func submitToolAnswer(_ card: ChatCardAnswer) {
        guard toolAnsweringId == nil else { return }
        toolAnsweringId = card.messageId
        let api = deps.sessionsApi
        let attachmentsApi = deps.attachmentsApi
        let accountId = accountId
        Task {
            do {
                // #EXP-2324: a decision uploads its card's strip first.
                try await card.send(accountId: accountId, sessionsApi: api, attachmentsApi: attachmentsApi)
            } catch {
                toaster.error(
                    card.dismissed
                        ? FeedbackStates.Errors.title(verb: "dismiss", thing: "the card")
                        : FeedbackStates.Errors.title(
                            verb: "answer", thing: card.decision == nil ? "the question" : "the plan"
                        ),
                    description: error.userFacingMessage
                )
            }
            toolAnsweringId = nil
        }
    }

    /// #NEW-146 (elicitation-card.json LIVE, `ElicitationCard.feedCard`): the
    /// posted elicitation card for this question frame; nil = the frame
    /// draws (no such card synced yet, or a withdrawn one).
    func elicitationFeedRow(_ question: AgentQuestion) -> SessionChatRow? {
        guard !elicitationMessages.isEmpty,
              let id = ElicitationCard.feedCard(
                  elicitationMessages, questionId: question.wireId, resolved: question.resolved
              )
        else { return nil }
        return elicitationRows[id]
    }

    /// A one-step ask's posted elicitation card (a longer ask = its stepper).
    func elicitationFeedRow(_ group: AgentAskGroup) -> SessionChatRow? {
        guard group.questions.count == 1, let question = group.questions.first else { return nil }
        return elicitationFeedRow(question)
    }

    /// #NEW-146: THE posted elicitation card in a frame's place, drawn and
    /// answered exactly as `inlineToolCards` draws a tool card
    /// (`sessions.answer`; the × = cancel).
    @ViewBuilder
    func elicitationCard(_ row: SessionChatRow) -> some View {
        ChatAskCard(
            row: row,
            canAnswer: (model?.mayPost ?? false) && !(model?.sessionEnded ?? true),
            answeringId: toolAnsweringId,
            markdownContext: markdownContext,
            onSubmit: submitToolAnswer
        )
        .waitingHighlight(highlightId == row.id)
        .id(row.id)
        .accessibilityIdentifier("session-tool-card")
    }

    /// A lone question card: a plan approval or a single-question ask.
    @ViewBuilder
    func questionCard(_ question: AgentQuestion, chromeless: Bool = false) -> some View {
        QuestionCard(
            question: question,
            localAnswer: model?.localAnswerSummary(question.lockKey),
            active: model?.activeQuestionIds.contains(question.id) ?? false,
            canAnswer: canAnswer,
            locked: model?.isAnswerLocked(question.lockKey) ?? false,
            pending: model?.isAnswerPending(question.lockKey) ?? false,
            failed: model?.isAnswerFailed(question.lockKey) ?? false,
            onAnswer: { keys, text in sendAnswer(question, keys: keys, text: text) },
            onAnswerThenSend: { keys, text in answerThenSend(question, keys: keys, text: text) },
            markdownContext: markdownContext,
            chromeless: chromeless
        )
        .id(question.id)
        // EXP-642: the store slide's pop-out rect is measured off the question
        // card (`PopRects`). `contain` keeps its option buttons queryable.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("feed-question")
    }

    /// A multi-question ask (EXP-249) as ONE stepper card, claude-style: one
    /// step at a time, the desktop's `answer_ack` advances it, and the ask's
    /// final review step submits the whole thing.
    ///
    /// EXP-820 "go back": while the ask is still open (`AgentFeed.askComplete`
    /// false) an answered step row is tappable and swaps THAT step back in —
    /// its options answerable again past its lock (`reanswer`), the recorded
    /// answer pre-selected, the current step folded into a muted row — and
    /// picking (or "Back to current step") returns to the current step. The
    /// engine re-records the step without moving the stepper.
    @ViewBuilder
    func askCard(_ group: AgentAskGroup, chromeless: Bool = false) -> some View {
        let stepIndex = AgentFeed.currentStepIndex(
            of: group, done: model?.answeredQuestionIds ?? []
        )
        // Every step done: keep the last one on screen with its resolution.
        let index = stepIndex ?? (group.questions.count - 1)
        let complete = AgentFeed.askComplete(group)
        // Editing is offered only while the ask is open and this client may
        // answer at all; a stale editing id (the ask completed, or the step
        // moved past `index`) simply falls back to the current step.
        let editable = canAnswer && !complete
        let editHandler: ((String) -> Void)? = editable
            ? { wireId in editingSteps[group.askId] = wireId }
            : nil
        let answered = Array(group.questions.prefix(index))
        let editingStep: AgentQuestion? = editable
            ? editingSteps[group.askId].flatMap { id in answered.first { $0.wireId == id } }
            : nil
        if group.questions.indices.contains(index) {
            let current = group.questions[index]
            if let editingStep {
                // The OTHER answered steps stay listed (each still tappable, so
                // the steerer can hop between them); the edited one is the
                // card's prompt.
                let others = answered.filter { $0.wireId != editingStep.wireId }
                QuestionCard(
                    question: editingStep,
                    stepLabel: stepLabel(for: editingStep, in: group),
                    priorSteps: others,
                    priorAnswers: others.map { step in
                        step.answerSummary ?? model?.localAnswerSummary(step.lockKey)
                    },
                    localAnswer: model?.localAnswerSummary(editingStep.lockKey),
                    active: true,
                    canAnswer: canAnswer,
                    // Answerable past its lock — `reanswer` on the send.
                    locked: false,
                    pending: false,
                    failed: false,
                    askOpen: true,
                    editing: true,
                    editingAnswer: editingStep.answerSummary
                        ?? model?.localAnswerSummary(editingStep.lockKey),
                    foldedCurrent: current,
                    onEditStep: editHandler,
                    onExitEditing: { editingSteps[group.askId] = nil },
                    onAnswer: { keys, text in
                        sendAnswer(editingStep, keys: keys, text: text, reanswer: true)
                        editingSteps[group.askId] = nil
                    },
                    markdownContext: markdownContext,
                    chromeless: chromeless
                )
                // Its own identity per edited step — the picked state starts
                // from the recorded answer, never from the current step's.
                .id("edit-\(editingStep.id)")
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("feed-question")
            } else {
                QuestionCard(
                    question: current,
                    stepLabel: stepLabel(for: current, in: group),
                    priorSteps: answered,
                    priorAnswers: answered.map { step in
                        step.answerSummary ?? model?.localAnswerSummary(step.lockKey)
                    },
                    localAnswer: model?.localAnswerSummary(current.lockKey),
                    active: stepIndex != nil && (model?.activeQuestionIds.contains(current.id) ?? false),
                    canAnswer: canAnswer,
                    locked: model?.isAnswerLocked(current.lockKey) ?? false,
                    pending: model?.isAnswerPending(current.lockKey) ?? false,
                    failed: model?.isAnswerFailed(current.lockKey) ?? false,
                    askOpen: !complete,
                    onEditStep: editHandler,
                    onAnswer: { keys, text in sendAnswer(current, keys: keys, text: text) },
                    markdownContext: markdownContext,
                    chromeless: chromeless
                )
                // A fresh identity per step — the card's local selection state must
                // never leak from one question into the next.
                .id(current.id)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("feed-question")
            }
        }
    }

    private func stepLabel(for question: AgentQuestion, in group: AgentAskGroup) -> String? {
        guard let index = question.index else { return nil }
        let total = question.total ?? group.stepCount
        return total > 1 ? "\(index) of \(total)" : nil
    }

    /// The picked labels (a typed free-text reply wins over its row's "Type
    /// something" label) — what the stepper shows for this step until the
    /// desktop resolves the ask (EXP-588).
    private func answerLabels(_ question: AgentQuestion, keys: [String], text: String?) -> [String] {
        keys.compactMap { key in
            guard let option = question.options.first(where: { $0.key == key }) else { return nil }
            if option.freeText, let text, !text.isEmpty { return text }
            return option.label
        }
    }

    private func sendAnswer(
        _ question: AgentQuestion, keys: [String], text: String? = nil, reanswer: Bool = false
    ) {
        model?.sendAnswer(
            questionId: question.wireId, askId: question.askId,
            keys: keys, text: text, labels: answerLabels(question, keys: keys, text: text),
            reanswer: reanswer
        )
    }

    /// EXP-820: a plan's inline feedback — deny on the reject row, then the
    /// text as the next message (`AgentSessionModel.answerThenSend`).
    private func answerThenSend(_ question: AgentQuestion, keys: [String], text: String) {
        model?.answerThenSend(
            questionId: question.wireId, askId: question.askId,
            keys: keys, labels: answerLabels(question, keys: keys, text: nil), text: text
        )
    }

    /// Whether this client may answer questions at all — a question card is
    /// answerable when this holds AND it is still active per
    /// `activeQuestionIds` (EXP-78/EXP-174).
    var canAnswer: Bool {
        guard let model else { return false }
        return model.phase == .live && !model.sessionEnded
    }

    // MARK: - Suggested tasks (EXP-1323, the root's)

    /// A viewer who may post acts on the suggestions (and they dock).
    func canSuggest(_ model: AgentSessionModel) -> Bool { model.mayPost }

    var suggestionActions: ChatSuggestionActions {
        ChatSuggestionActions(
            onStart: { rowId, itemId in startSuggestion(rowId, itemId, where: .child) },
            onStartAll: { [db = deps.db] rowId in
                runSuggestion(ChatSuggestionActions.key(rowId), verb: "start", thing: "the tasks") { api, accountId in
                    let card = SealedSuggestionTap.card(db: db, accountId: accountId, rowId: rowId)
                    switch CardItemWire.wire(card?.cardSealStatus ?? .plain, action: .startAll) {
                    case .server, .stamp:
                        try await api.startAllSuggestions(accountId: accountId, messageId: rowId)
                    case .sealed:
                        // #EXP-1958: one sealed Start per open item, in card order.
                        guard let card else { throw CardItemGone() }
                        for item in card.card?.items ?? [] where item.isOpen {
                            try await SealedSuggestionTap.start(db: db, api: api, accountId: accountId, card: card, item: item)
                        }
                    case .refused:
                        throw SealRefusal()
                    }
                }
            },
            onMenu: { rowId, itemId, action in runSuggestionMenu(rowId, itemId, action) },
            // #EXP-2079 (`deviceCases`): the Assistant's conversation (a team
            // never synced, mine) starts on my OWN machines; else the team rule.
            devices: { [teamId = suggestionDevicesTeamId] in await loadSuggestionDevices(teamId: teamId) },
            pending: suggestionPending
        )
    }

    /// The suggestions rows that draw INLINE: every one for a reader who
    /// cannot act, else the ones with no open item left (the rest dock).
    private func inlineSuggestions(_ model: AgentSessionModel) -> [SessionChatRow] {
        guard canSuggest(model) else { return suggestionRows }
        return suggestionRows.filter { Dock.suggestionSources([$0]).isEmpty }
    }

    @ViewBuilder
    func inlineSuggestionCards(_ model: AgentSessionModel) -> some View {
        ForEach(inlineSuggestions(model), id: \.id) { row in
            if case let .suggestions(id, _, header, startAll, items) = row {
                ChatSuggestionsCard(
                    rowId: id,
                    header: header,
                    startAll: startAll,
                    items: items,
                    actions: canSuggest(model) ? suggestionActions : nil,
                    onOpenSession: { sessionId in openSuggestionSession(sessionId) },
                    onOpenIssue: { issueId in
                        openIssueInnermost(issueId, outlet: chatIssueOutlet, deps: deps, accountId: accountId)
                    }
                )
                .padding(.top, DesignTokens.Transcript.gapBlock)
            }
        }
    }

    /// A started item's session (inbox-route.json `sessionTarget`).
    func openSuggestionSession(_ sessionId: String) {
        Task { pushRoute(await AppRoute.openingSession(sessionId, accountId: accountId, deps: deps)) }
    }

    private func startSuggestion(
        _ rowId: String, _ itemId: String, where target: SuggestionStartWhere,
        deviceId: String? = nil, model: String? = nil
    ) {
        let db = deps.db
        runSuggestion(ChatSuggestionActions.key(rowId, itemId), verb: "start", thing: "the task") { api, accountId in
            let card = SealedSuggestionTap.card(db: db, accountId: accountId, rowId: rowId)
            switch CardItemWire.wire(card?.cardSealStatus ?? .plain, action: target == .here ? .here : .start) {
            case .server, .stamp:
                try await api.startSuggestion(
                    accountId: accountId, messageId: rowId, itemId: itemId, where: target,
                    deviceId: deviceId, model: model
                )
            case .sealed:
                guard let card else { throw CardItemGone() }
                let item = try CardItemWire.item(itemId, in: card.card?.items)
                if target == .here {
                    try await api.send(
                        accountId: accountId,
                        CardItemWire.message(sessionId: card.sessionId, text: CardItemWire.request(title: item.title, text: item.text)),
                        cardItem: CardItemRef(messageId: card.id, itemId: item.id)
                    )
                } else {
                    try await SealedSuggestionTap.start(
                        db: db, api: api, accountId: accountId, card: card, item: item, deviceId: deviceId, model: model
                    )
                }
            case .refused:
                throw SealRefusal()
            }
        }
    }

    private func dismissSuggestion(_ rowId: String, _ itemId: String) {
        let db = deps.db
        runSuggestion(ChatSuggestionActions.key(rowId, itemId), verb: "dismiss", thing: "the task") { api, accountId in
            let card = SealedSuggestionTap.card(db: db, accountId: accountId, rowId: rowId)
            switch CardItemWire.wire(card?.cardSealStatus ?? .plain, action: .dismiss) {
            case .server, .sealed:
                break
            case .stamp:
                // #EXP-1958: the server cannot tell which ids the card carries.
                _ = try CardItemWire.item(itemId, in: card?.card?.items)
            case .refused:
                throw SealRefusal()
            }
            try await api.dismissSuggestion(accountId: accountId, messageId: rowId, itemId: itemId)
        }
    }

    private func fileSuggestion(_ rowId: String, _ itemId: String) {
        let db = deps.db
        runSuggestion(ChatSuggestionActions.key(rowId, itemId), verb: "file", thing: "the issue") { api, accountId in
            let card = SealedSuggestionTap.card(db: db, accountId: accountId, rowId: rowId)
            switch CardItemWire.wire(card?.cardSealStatus ?? .plain, action: .file) {
            case .server, .sealed:
                try await api.fileSuggestion(accountId: accountId, messageId: rowId, itemId: itemId)
            case .stamp:
                // #EXP-1958: the server cannot read the item: it names the issue.
                let item = try CardItemWire.item(itemId, in: card?.card?.items)
                try await api.fileSuggestion(
                    accountId: accountId, messageId: rowId, itemId: itemId, title: item.title, text: item.text
                )
            case .refused:
                throw SealRefusal()
            }
        }
    }

    /// One suggestion call: its key waits while it is out (the Electric echo
    /// moves the item), a refusal toasts `Couldn't <verb> <thing>`.
    private func runSuggestion(
        _ key: String, verb: String, thing: String,
        _ call: @escaping @Sendable (SessionsApi, String) async throws -> Void
    ) {
        guard !suggestionPending.contains(key) else { return }
        suggestionPending.insert(key)
        let api = deps.sessionsApi
        let accountId = accountId
        Task {
            do {
                try await call(api, accountId)
            } catch {
                toaster.error(
                    FeedbackStates.Errors.title(verb: verb, thing: thing),
                    description: error.userFacingMessage
                )
            }
            suggestionPending.remove(key)
        }
    }

    /// A pick of the item's ⋯ menu (run once its sheet has dismissed).
    private func runSuggestionMenu(_ rowId: String, _ itemId: String, _ action: SuggestionOptionsSheet.Action) {
        switch action {
        case .here:
            startSuggestion(rowId, itemId, where: .here)
        case let .startOn(deviceId):
            startSuggestion(rowId, itemId, where: .child, deviceId: deviceId)
        case let .startWith(model):
            startSuggestion(rowId, itemId, where: .child, model: model)
        case .file:
            fileSuggestion(rowId, itemId)
        case .dismiss:
            dismissSuggestion(rowId, itemId)
        }
    }

    /// #EXP-2079 (agent-settings.json `assistant.chatTeams` `deviceCases`):
    /// the team Start on…'s devices list for; nil = the viewer's own
    /// machines whatever teams they are shared with, no teammate's server.
    private var suggestionDevicesTeamId: String? {
        AgentSettings.ownDevices(
            sessionTeamSynced: sessionTeamSynced,
            starterIsViewer: deps.auth.userId(forAccountId: accountId) != nil && session.userId == deps.auth.userId(forAccountId: accountId)
        ) ? nil : session.teamId
    }

    /// Start on…'s rows: the machines a start can reach right now with an
    /// agent to run (the composer's pool).
    private func loadSuggestionDevices(teamId: String?) async -> [SuggestionOptionsSheet.Device] {
        let devices = await DeviceQueries.onlineStartTargets(
            db: deps.db, accountId: accountId, teamId: teamId, userId: deps.auth.userId(forAccountId: accountId)
        )
        // #EXP-2746: a phone runs only the launch composer's `local` agent.
        return devices.filter { $0.hasRunnableAgent && !$0.isPhone }.map {
            SuggestionOptionsSheet.Device(
                id: $0.deviceId, name: $0.deviceLabel, icon: DeviceIconDisplay.iconName(for: $0)
            )
        }
    }
}

/// #EXP-1958 (sealed-content.json `cardStamps`): a suggestions card as
/// this install opened it, and a SEALED card's Start through the composer's
/// sealing writer (`sessions.send` + `cardItem`).
enum SealedSuggestionTap {
    /// The card message behind a suggestions row (nil = not synced).
    static func card(db: DatabaseManager, accountId: String, rowId: String) -> TreeMessage? {
        guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
        return (try? pool.read { db in
            try SessionQueries.messages(db: db, ids: [rowId]).first.map(TreeMessage.init(messageRow:))
        }) ?? nil
    }

    /// Start = a child of the card's session, named by the item's title,
    /// its `#IDENT` issue refs resolved by the issue store.
    static func start(
        db: DatabaseManager, api: SessionsApi, accountId: String, card: TreeMessage, item: TreeSuggestionItem,
        deviceId: String? = nil, model: String? = nil
    ) async throws {
        let idents = item.issueIds.filter { UUID(uuidString: $0) == nil }.map(CardItemWire.identifier)
        var resolved: [String: String] = [:]
        if !idents.isEmpty, let pool = try? db.pool(forAccountId: accountId) {
            resolved = (try? await pool.read { conn in
                try SessionQueries.issueIds(db: conn, identifiers: idents, sessionId: card.sessionId)
            }) ?? [:]
        }
        try await api.send(
            accountId: accountId,
            CardItemWire.start(
                parentId: card.sessionId, title: item.title, text: item.text, issueIds: item.issueIds,
                resolved: resolved, deviceId: deviceId, model: model
            ),
            cardItem: CardItemRef(messageId: card.id, itemId: item.id)
        )
    }
}

// MARK: - Feed rows
