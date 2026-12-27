import BackgroundTasks
import ExpCore
import ExpUI
import Foundation
import GRDB
import os
import UIKit

private let logger = Logger(subsystem: "at.exponential", category: "AnswerOutbox")

/// #EXP-2937: THE answer outbox's app side: its file, its server, its toasts.
enum AnswerOutboxHost {
    @MainActor
    static func make(auth: AuthRepository, db: DatabaseManager, sessionsApi: SessionsApi) -> AnswerOutbox.Host {
        let snapshot = MessageSnapshot(auth: auth, db: db)
        return AnswerOutbox.Host(
            file: URL.applicationSupportDirectory.appendingPathComponent("answer-outbox.json"),
            send: { accountId, answer in
                // The send outlives a trip to the home screen.
                let task = await UIApplication.shared.beginBackgroundTask(withName: "answer")
                defer { Task { @MainActor in UIApplication.shared.endBackgroundTask(task) } }
                try await sessionsApi.answer(accountId: accountId, answer)
            },
            signedIn: { Set(auth.accounts.filter { $0.token != nil }.map(\.id)) },
            card: { accountId, messageId in
                let pool = try db.pool(forAccountId: accountId)
                var row = try await pool.read { try MessageEntity.fetchOne($0, key: messageId) }
                if row == nil { row = try await snapshot.fetch(accountId: accountId, messageId: messageId) }
                guard let row else { return .gone }
                return row.answeredAt == nil ? .waiting : .answered
            },
            notice: { notice in
                switch notice {
                case let .kept(kind):
                    Toaster.shared.info(TransportErrors.keptTitle, description: kind.kept)
                case let .refused(verb, thing, message):
                    Toaster.shared.error(FeedbackStates.Errors.title(verb: verb, thing: thing), description: message)
                }
            },
            report: { kind, error in
                logger.error("answer kept: \(kind.rawValue, privacy: .public) \(String(describing: error), privacy: .public)")
                Observability.answerKept(kind, error)
            }
        )
    }
}

/// A kept answer while the app is closed: the OS's own window with a network
/// (Info.plist's `BGTaskSchedulerPermittedIdentifiers`, Project.swift).
enum AnswerOutboxBackground {
    static let identifier = "at.exponential.answer-outbox"

    /// Before the app finishes launching (ExponentialApp.init).
    static func register() {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: nil) { task in
            nonisolated(unsafe) let task = task
            let work = Task { @MainActor in
                let empty = await AnswerOutbox.shared.flush()
                if !empty { schedule() }
                task.setTaskCompleted(success: empty)
            }
            task.expirationHandler = { work.cancel() }
        }
    }

    /// On the way to the background, while an answer waits.
    @MainActor
    static func schedule() {
        guard !AnswerOutbox.shared.isEmpty else { return }
        let request = BGProcessingTaskRequest(identifier: identifier)
        request.requiresNetworkConnectivity = true
        do {
            try BGTaskScheduler.shared.submit(request)
        } catch {
            logger.info("window not scheduled: \(error.localizedDescription, privacy: .public)")
        }
    }
}
