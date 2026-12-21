import ExpCore
import ExpUI
import SwiftUI

/// #VAPP-358: the placed widget and button whose value is asked for.
struct AppWidgetInputTarget: Equatable {
    let pick: AppWidgets.Pick
    let action: Int
}

/// #VAPP-358 (home-widgets.json APP `typed`): the small input an app widget's
/// button opens, THE alert with THE text field: the widget's title, the
/// value, Cancel + the button's title. The value goes the way of a plain tap
/// (`AppWidgets.run`); a failure asks again with what was typed.
struct AppWidgetInput: ViewModifier {
    @Environment(AppDependencies.self) private var deps

    private struct Question {
        let target: AppWidgetInputTarget
        let title: String
        let unit: String?
        let action: HomeWidgets.AppCard.Action
        var failed = false

        var number: Bool { action.input?.kind == "number" }
    }

    @State private var question: Question?
    @State private var value = ""
    @FocusState private var focused: Bool

    private var trimmed: String { value.trimmingCharacters(in: .whitespacesAndNewlines) }

    func body(content: Content) -> some View {
        content
            .background(
                Color.clear
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .glassAlert(item: $question) { question in
                        GlassAlert(
                            title: question.title,
                            message: question.failed ? HomeWidgets.Copy.failed : nil,
                            actions: [
                                GlassAlertAction(HomeWidgets.Copy.cancel, role: .outline, isCancel: true, id: "cancel") {},
                                GlassAlertAction(
                                    question.action.title, role: .primary, enabled: !trimmed.isEmpty, id: "save"
                                ) { save(question) },
                            ]
                        ) {
                            field(question)
                        }
                    }
            )
            .onChange(of: deps.deepLinkBus.pendingAppWidgetInput, initial: true) { _, target in
                if let target { ask(target) }
            }
    }

    private func field(_ question: Question) -> some View {
        GlassTextField(
            question.action.input?.placeholder ?? "", text: $value, accessibilityIdentifier: "app-widget-value"
        ) {
            EmptyView()
        } trailing: {
            if question.number, let unit = question.unit {
                Text(unit).foregroundStyle(DesignTokens.Palette.mutedForeground)
            }
        }
        .keyboardType(question.number ? .decimalPad : .default)
        .focused($focused)
        .onAppear { focused = true }
    }

    private func ask(_ target: AppWidgetInputTarget) {
        deps.deepLinkBus.pendingAppWidgetInput = nil
        guard let card = AppWidgets.Store().load(target.pick)?.answer?.card,
              card.actions.indices.contains(target.action), card.actions[target.action].input != nil else { return }
        value = ""
        question = Question(target: target, title: card.title, unit: card.unit, action: card.actions[target.action])
    }

    private func save(_ asked: Question) {
        let typed = trimmed
        guard !typed.isEmpty else { return }
        let account = deps.auth.accounts.first { $0.id == asked.target.pick.accountId }
        Task { @MainActor in
            let saved = await AppWidgets.run(
                asked.target.pick, action: asked.target.action, title: asked.action.title, value: typed, account: account
            )
            HomeWidgetsPublisher.reloadApps()
            guard !saved, question == nil else { return }
            value = typed
            question = asked
            question?.failed = true
        }
    }
}
