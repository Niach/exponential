import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2293 `decision-card` / `decision-card-question` / `decision-card-folded`
/// (capture only, decision-card.json): a phone chat whose waiting plan (or
/// question) is THE decision card in THE Dock band over the composer, drawn
/// by the real `DockView` + `DecisionCardView`; folded = THE folded DockCard.
struct DecisionCardSpecimens: View {
    static let kinds: Set<String> = ["decision-card", "decision-card-question", "decision-card-folded"]

    let kind: String

    static let plan = ChatPlanRow(
        id: "sg-decision-plan",
        sessionId: "sg-root",
        plan: [
            "## Lazy-load the markdown editor",
            "Deferred the shape subscribe and added a board snapshot cache: cold start is **740 ms** on the Pixel 6a.",
            "",
            "## The markdown editor",
            "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.",
        ].joined(separator: "\n"),
        questions: [
            ChatPlanQuestion(id: "q1", prompt: "Lazy-load the markdown editor in this PR?", options: [
                TreeQuestionOption(label: "Yes, in this PR"),
                TreeQuestionOption(label: "Separate PR"),
            ]),
            ChatPlanQuestion(id: "q2", prompt: "Which devices before merge?", multi: true, custom: false, options: [
                TreeQuestionOption(label: "Pixel 6a"),
                TreeQuestionOption(label: "Galaxy A54"),
                TreeQuestionOption(label: "iPhone 13"),
            ]),
        ]
    )

    static let question = ChatQuestionRow(
        id: "sg-decision-question",
        sessionId: "sg-root",
        question: "Open the PR now?\n\nCold start is at 740 ms (target < 800 ms).",
        options: [
            TreeQuestionOption(label: "Also lazy-load the editor"),
            TreeQuestionOption(label: "Open the PR with what we have"),
        ],
        answered: false
    )

    private var row: SessionChatRow { kind == "decision-card-question" ? .question(Self.question) : .plan(Self.plan) }

    @State private var openId: String?

    var body: some View {
        let model = DecisionModel(row)!
        let source: Dock.Source = switch row {
        case let .question(card): .question(id: card.id, text: card.question, sessionName: nil, createdAt: 1)
        default: .plan(id: Self.plan.id, text: Self.plan.plan, sessionName: nil, questions: 2, createdAt: 1)
        }
        let rows = Dock.rows([source]).map { model.dockRow($0, sessionName: nil) }
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                header
                transcript
                    .frame(maxHeight: .infinity, alignment: .bottom)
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
                        composer
                    }
                }
            }
        }
        .preferredColorScheme(.dark)
        .onAppear {
            // The plan on its second page with the first answer picked.
            let drafts = DecisionDrafts.shared
            if case .plan = row, drafts.steps[Self.plan.id] == nil {
                drafts.steps[Self.plan.id] = 2
                drafts.draft(Self.plan.id).toggle("q1", label: "Yes, in this PR", multi: false, order: ["Yes, in this PR", "Separate PR"])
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
