import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2293 `decision-card` / `decision-card-question` / `decision-card-folded`
/// (capture only, decision-card.json): a phone chat whose waiting plan (or
/// question) is THE decision card in THE Dock band over the composer, drawn
/// by the real `DockView` + `DecisionCardView`; folded = THE folded DockCard;
/// review = its Review step (6 / 6); paged = a paged card on its first page
/// (its picture).
struct DecisionCardSpecimens: View {
    static let kinds: Set<String> = [
        "decision-card", "decision-card-review", "decision-card-question", "decision-card-folded", "decision-card-paged",
    ]

    let kind: String

    private static let lazy = ChatPlanQuestion(id: "q-lazy", prompt: "Lazy-load the markdown editor in this PR?", options: [
        TreeQuestionOption(label: "Yes, in this PR"),
        TreeQuestionOption(label: "Separate PR"),
    ])
    private static let devices = ChatPlanQuestion(
        id: "q-devices", prompt: "Which devices must pass before merge?", multi: true, custom: false, options: [
            TreeQuestionOption(label: "Pixel 6a", description: "CI device"),
            TreeQuestionOption(label: "Galaxy A54", description: "Slowest we support"),
        ]
    )

    /// THE canonical content (packages/ui ask-dock-specimen.tsx): a plan
    /// whose h1-only intro is its own titled page, so 5 pages + Review
    /// (#EXP-2296: pages only; `plan` = their markdown).
    static let plan: ChatPlanRow = {
        let pages = [
            ChatPlanPage(title: nil, text: "# Lazy-load the markdown editor"),
            ChatPlanPage(
                title: "Where we are",
                text: "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target."
            ),
            ChatPlanPage(
                title: "The markdown editor",
                text: "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point."
            ),
            ChatPlanPage(title: nil, text: nil, questionId: lazy.id),
            ChatPlanPage(title: nil, text: nil, questionId: devices.id),
        ]
        return ChatPlanRow(
            id: "sg-decision-plan",
            sessionId: "sg-root",
            plan: PlanCard.markdown(pages: pages, title: nil),
            questions: [lazy, devices],
            pages: pages
        )
    }()

    /// A PAGED card (#EXP-2294) read through THE card path
    /// (`SessionChatRow.askCard`): the stored title + pages, page 1's picture
    /// resolved through `pictures`.
    static let paged: ChatPlanRow = {
        func question(_ q: ChatPlanQuestion) -> [String: Any] {
            ["id": q.id, "prompt": q.prompt, "multi": q.multi, "custom": q.custom,
             "options": q.options.map { ["label": $0.label, "description": $0.description ?? NSNull()] as [String: Any] }]
        }
        let card = TreeMessageCard(object: [
            "kind": "plan",
            "title": "Lazy-load the markdown editor",
            "pages": [
                [
                    "title": "Where we are",
                    "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.",
                    "pictures": ["editor"],
                ],
                [
                    "title": "The markdown editor",
                    "text": "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.",
                ],
                ["question": question(lazy)],
                ["question": question(devices)],
            ],
            "pictures": [["label": "editor", "attachmentId": "sg-1", "width": 1440, "height": 900]],
        ])
        let message = TreeMessage(
            id: "sg-decision-paged", sessionId: "sg-root", authorKind: "agent", authorId: nil, body: "",
            card: card, answeredAt: nil, consumedAt: nil, createdAt: "2027-01-15T07:36:00.000Z"
        )
        guard case let .plan(row) = SessionChatRow.askCard(message) else {
            return ChatPlanRow(id: "sg-decision-paged", sessionId: "sg-root", plan: "")
        }
        return row
    }()

    static let question = ChatQuestionRow(
        id: "sg-decision-question",
        sessionId: "sg-root",
        question: "Cold start is at **740 ms** on the Pixel 6a, under the 800 ms target, and the Galaxy A54 run is still going (about two more minutes). Lazy-loading the markdown editor would save another ~90 ms, but it touches the editor entry point that #EXP-2283 also changes, so the diff gets bigger and the review slower.\n\nOpen the PR now with what we have, or also lazy-load the editor first?",
        options: [
            TreeQuestionOption(label: "Also lazy-load the editor", description: "~90 ms more, touches the editor entry point"),
            TreeQuestionOption(label: "Open the PR with what we have", description: "Target is met; keep the diff small"),
        ],
        answered: false
    )

    private var row: SessionChatRow {
        switch kind {
        case "decision-card-question": .question(Self.question)
        case "decision-card-paged": .plan(Self.paged)
        default: .plan(Self.plan)
        }
    }

    @State private var openId: String?

    var body: some View {
        let model = DecisionModel(row)!
        let source: Dock.Source = switch row {
        case let .question(card): .question(id: card.id, text: card.question, sessionName: nil, createdAt: 1)
        case let .plan(card): .plan(id: card.id, text: card.plan, sessionName: nil, questions: 2, createdAt: 1)
        default: .plan(id: Self.plan.id, text: Self.plan.plan, sessionName: nil, questions: 2, createdAt: 1)
        }
        let rows = Dock.rows([source]).map { model.dockRow($0, sessionName: nil) }
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                header
                transcript
                    .frame(minHeight: 0, maxHeight: .infinity, alignment: .bottom)
                    .clipped()
                if kind == "decision-card-folded" {
                    VStack(spacing: DockMetrics.bandGap) {
                        DockCard(row: rows[0], onOpen: {})
                            .padding(.horizontal, DockMetrics.gutter)
                        composer
                    }
                } else {
                    DockView(
                        rows: rows,
                        openId: $openId,
                        renderSheet: { _, _ in nil },
                        renderDecision: { _, fold in
                            AnyView(DecisionCardView(
                                model: model, canAnswer: true, busy: false, maxBodyHeight: 320,
                                onFold: fold, onOpenFull: {}, onSubmit: { _ in }
                            ))
                        }
                    ) {
                        // #EXP-2382: an answer row's tap = THE composer in
                        // answer mode (the real one).
                        if let answering = DecisionDrafts.shared.answering, answering.cardId == model.id {
                            DecisionAnswerComposer(model: model, answering: answering, busy: false, onSubmit: { _ in })
                        } else {
                            composer
                        }
                    }
                    .layoutPriority(1)
                }
            }
        }
        .preferredColorScheme(.dark)
        .onAppear {
            // web `initialDraft`: the plan on its second page with the first
            // answer picked; Review with both answered.
            let drafts = DecisionDrafts.shared
            guard case let .plan(card) = row, card.id == Self.plan.id, drafts.steps[card.id] == nil else { return }
            let draft = drafts.draft(card.id)
            draft.toggle("q-lazy", label: "Yes, in this PR", multi: false, order: Self.lazy.options.map(\.label))
            if kind == "decision-card-review" {
                drafts.steps[card.id] = model.steps.count - 1
                for label in ["Pixel 6a", "Galaxy A54"] {
                    draft.toggle("q-devices", label: label, multi: true, order: Self.devices.options.map(\.label))
                }
            } else {
                drafts.steps[card.id] = 1
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-cards-screen")
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("#APP-5 Reduce cold start")
                .font(.expHeadline)
                .foregroundStyle(.white)
            HStack(spacing: 6) {
                DecisionStatusDot()
                Text("needs you · Alex's MacBook")
                    .font(.expCaption)
                    .foregroundStyle(DesignTokens.Palette.mutedForeground)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 12)
    }

    private var transcript: some View {
        VStack(spacing: 10) {
            bubble("Get cold start under 800 ms on Android.", own: true)
            bubble("Deferred the shape subscribe and added a board snapshot cache: 740 ms on the Pixel 6a. The markdown editor is still eager (~90 ms).", own: false)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 12)
    }

    private func bubble(_ text: String, own: Bool) -> some View {
        Text(text)
            .font(.expSubheadline)
            .foregroundStyle(.white)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(own ? DesignTokens.Palette.secondary : GlassTokens.opaqueCardFill, in: RoundedRectangle(cornerRadius: 14))
            .frame(maxWidth: 290, alignment: own ? .trailing : .leading)
            .frame(maxWidth: .infinity, alignment: own ? .trailing : .leading)
    }

    private var composer: some View {
        Text("Type / for commands")
            .font(.expSubheadline)
            .foregroundStyle(DesignTokens.Palette.mutedForeground)
            .frame(maxWidth: .infinity, minHeight: 72, alignment: .topLeading)
            .padding(12)
            .glassCard()
            .padding(.horizontal, DockMetrics.gutter)
            .padding(.bottom, 8)
    }
}
