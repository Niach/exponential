import ExpCore
import ExpPush
import Foundation
import GRDB
import OSLog
import UserNotifications

private let logger = Logger(subsystem: "at.exponential", category: "NotificationActions")

/// #EXP-1641 (notification-actions.json WHAT THEY DO): a notification
/// action, run in the app's process without opening it. Every mutation goes
/// through THE app's answer / send code (`SessionsApi.answer` / `send`),
/// which re-seals a sealed card and seals into an encrypted chat with the
/// tree key exactly like the session page. A `sealed=1` push never leaves in
/// clear (`NotificationActions.route`): a reply is sealed for the push's
/// `rootId` without the session row, a card not synced here is read first
/// (`MessageSnapshot`) so the answer path can re-seal it. Success removes the
/// notification; a failure replaces it with `copy.failed`, opening the
/// session. The push's `userId` picks the account. #VAPP-357: an app's own
/// notification (`app:<i>`) names no session: the server runs the app's action
/// (`NotificationsApi.runAction`), and a failure opens the app's screen.
final class NotificationActionRunner: Sendable {
    private let auth: AuthRepository
    private let db: DatabaseManager
    private let sessionsApi: SessionsApi
    private let notificationsApi: NotificationsApi
    private let snapshot: MessageSnapshot

    init(auth: AuthRepository, db: DatabaseManager, sessionsApi: SessionsApi, notificationsApi: NotificationsApi) {
        self.auth = auth
        self.db = db
        self.sessionsApi = sessionsApi
        self.notificationsApi = notificationsApi
        self.snapshot = MessageSnapshot(auth: auth, db: db)
    }

    /// One tapped action, as the delegate hands it over.
    struct Tap: Sendable {
        let actionId: String
        let text: String?
        let data: [String: String]
        let optionLabels: [String: String]
        let requestId: String
    }

    /// The actions this runner takes (`open` is a tap: foreground).
    static func handles(_ actionId: String) -> Bool {
        actionId == NotificationActions.approve || actionId == NotificationActions.requestChanges
            || actionId == NotificationActions.answer || actionId == NotificationActions.reply
            || actionId.hasPrefix(NotificationActions.optionPrefix)
            || NotificationActions.appActionIndex(actionId) != nil
    }

    static func tap(_ response: UNNotificationResponse) -> Tap {
        let content = response.notification.request.content
        let text = (response as? UNTextInputNotificationResponse)?.userText
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return Tap(
            actionId: response.actionIdentifier,
            text: text,
            data: NotificationActions.data(content.userInfo),
            optionLabels: content.userInfo[NotificationActions.optionLabelsKey] as? [String: String] ?? [:],
            requestId: response.notification.request.identifier
        )
    }

    func run(_ tap: Tap) async {
        let outcome: Outcome
        do {
            outcome = try await perform(tap)
        } catch {
            // Offline, CONFLICT (answered elsewhere), a card it cannot re-seal.
            logger.error("Notification action failed: \(String(describing: error), privacy: .public)")
            outcome = .failed
        }
        let center = UNUserNotificationCenter.current()
        switch outcome {
        case .done: center.removeDeliveredNotifications(withIdentifiers: [tap.requestId])
        case .kept: await show(NotificationActions.Copy.kept, tap, center: center)
        case .failed: await show(NotificationActions.Copy.failed, tap, center: center)
        }
    }

    /// The signed-in account the push's `userId` names.
    func accountId(userId: String?) -> String? {
        guard let userId, !userId.isEmpty else { return nil }
        return auth.accounts.first { $0.userId == userId && $0.token != nil }?.id
    }

    /// What became of the press; `failed` = refused here (nothing was sent),
    /// `kept` = #EXP-2937 on the device, the outbox sends it.
    private enum Outcome { case done, kept, failed }

    private func perform(_ tap: Tap) async throws -> Outcome {
        guard let accountId = accountId(userId: tap.data["userId"]) else { return .failed }
        if let action = NotificationActions.appActionIndex(tap.actionId) {
            // A text action's empty value is never sent.
            guard let id = tap.data[NotificationActions.DataKeys.notificationId], !id.isEmpty,
                  tap.text?.isEmpty != true else { return .failed }
            try await notificationsApi.runAction(accountId: accountId, id: id, action: action, value: tap.text)
            return .done
        }
        guard let sessionId = tap.data["sessionId"], !sessionId.isEmpty else { return .failed }
        let sealed = tap.data[NotificationActions.DataKeys.sealed] == "1"
        let messageId = tap.data[NotificationActions.DataKeys.messageId].flatMap { $0.isEmpty ? nil : $0 }
        let cardLocal = messageId.map { cardIsLocal(accountId: accountId, messageId: $0) } ?? false
        let route = NotificationActions.route(
            actionId: tap.actionId, sealed: sealed, rootId: tap.data[QuestionPush.rootIdKey], cardLocal: cardLocal
        )
        switch route {
        case .refuse:
            return .failed
        case .send, .sendSealed:
            guard let text = tap.text, !text.isEmpty else { return .failed }
            let input = SessionsSendInput.message(sessionId: sessionId, text: text)
            if case let .sendSealed(rootId) = route {
                try await sessionsApi.sendSealed(accountId: accountId, input, rootId: rootId)
            } else {
                try await sessionsApi.send(accountId: accountId, input)
            }
            return .done
        case .fetchThenAnswer:
            // The card off the shape on demand; still none = nothing to re-seal.
            guard let messageId, try await snapshot.fetch(accountId: accountId, messageId: messageId)?.card != nil else {
                return .failed
            }
        case .answer:
            break
        }
        guard let messageId else { return .failed }
        let answer: CardAnswer
        switch tap.actionId {
        case NotificationActions.approve:
            answer = CardAnswer(messageId: messageId, decision: .approved, sealedOnly: sealed)
        case NotificationActions.requestChanges:
            guard let text = tap.text, !text.isEmpty else { return .failed }
            answer = CardAnswer(messageId: messageId, decision: .rejected, feedback: text, sealedOnly: sealed
            )
        case NotificationActions.answer:
            guard let text = tap.text, !text.isEmpty else { return .failed }
            answer = CardAnswer(messageId: messageId, answer: text, sealedOnly: sealed)
        default:
            guard tap.actionId.hasPrefix(NotificationActions.optionPrefix),
                  let label = tap.optionLabels[tap.actionId] ?? optionLabel(tap) else { return .failed }
            if tap.data[NotificationActions.DataKeys.cardKind] == "plan",
               let questionId = tap.data[NotificationActions.DataKeys.questionId], !questionId.isEmpty {
                // #EXP-2292: a paged plan's one question: the option answers and approves.
                answer = CardAnswer(messageId: messageId, decision: .approved,
                    answers: .plan([questionId: [label]]), sealedOnly: sealed
                )
            } else {
                answer = CardAnswer(messageId: messageId, answer: label, answers: .question([label]), sealedOnly: sealed
                )
            }
        }
        return try await AnswerOutbox.shared.answer(accountId: accountId, answer) == .sent ? .done : .kept
    }

    /// A plaintext card's option label off the push's own `options`.
    private func optionLabel(_ tap: Tap) -> String? {
        guard let index = Int(tap.actionId.dropFirst(NotificationActions.optionPrefix.count)),
              let raw = tap.data[NotificationActions.DataKeys.options],
              let options = try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String],
              options.indices.contains(index) else { return nil }
        return options[index]
    }

    private func cardIsLocal(accountId: String, messageId: String) -> Bool {
        guard let pool = try? db.pool(forAccountId: accountId) else { return false }
        return ((try? pool.read { try MessageEntity.fetchOne($0, key: messageId) })??.card) != nil
    }

    /// Replaces the push with `title`; a tap opens the session, an
    /// app's own notification the app's screen.
    private func show(_ title: String, _ tap: Tap, center: UNUserNotificationCenter) async {
        let content = UNMutableNotificationContent()
        content.title = title
        var info: [String: String] = [:]
        let appKeys = InboxRoute.PushAppKeys.self
        for key in ["sessionId", "userId", "teamId", "type", appKeys.appId, appKeys.screen, appKeys.params] {
            info[key] = tap.data[key]
        }
        content.userInfo = info
        content.sound = .default
        do {
            try await center.add(UNNotificationRequest(identifier: tap.requestId, content: content, trigger: nil))
        } catch {
            logger.error("Failed notification not shown: \(error.localizedDescription, privacy: .public)")
        }
    }
}
