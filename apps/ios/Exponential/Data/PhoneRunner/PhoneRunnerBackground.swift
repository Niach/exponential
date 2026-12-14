import BackgroundTasks
import ExpCore
import Foundation
import os

private let logger = Logger(subsystem: "at.exponential", category: "PhoneRunner")

/// #EXP-2746 (phone-runner.json BACKGROUND): while Run sessions on this phone
/// is on, the app asks for a `BGProcessingTask` (`backgroundTaskId`, network
/// on, external power NOT required) and runs the pickup in it until the
/// system ends the window. The identifier is listed in Info.plist's
/// `BGTaskSchedulerPermittedIdentifiers` (Project.swift).
enum PhoneRunnerBackground {
    static let identifier = PhoneRunnerSpec.backgroundTaskId
    /// The earliest a window is asked for after the last one.
    static let interval: TimeInterval = 15 * 60

    /// Before the app finishes launching (ExponentialApp.init).
    @MainActor
    static func register(host: PhoneRunnerHost) {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: nil) { task in
            guard let task = task as? BGProcessingTask else {
                task.setTaskCompleted(success: false)
                return
            }
            nonisolated(unsafe) let processing = task
            Task { @MainActor in run(processing, host: host) }
        }
    }

    /// Asks for the next window (on the way to the background), only while
    /// the runner is on.
    @MainActor
    static func schedule(host: PhoneRunnerHost) {
        guard host.settings.enabled else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier)
            return
        }
        let request = BGProcessingTaskRequest(identifier: identifier)
        request.requiresNetworkConnectivity = true
        request.requiresExternalPower = false
        request.earliestBeginDate = Date(timeIntervalSinceNow: interval)
        do {
            try BGTaskScheduler.shared.submit(request)
        } catch {
            logger.info("phone runner window not scheduled: \(error.localizedDescription, privacy: .public)")
        }
    }

    @MainActor
    private static func run(_ task: BGProcessingTask, host: PhoneRunnerHost) {
        schedule(host: host)
        let work = Task { @MainActor in await host.runInBackground() }
        task.expirationHandler = { work.cancel() }
        nonisolated(unsafe) let task = task
        Task {
            await work.value
            task.setTaskCompleted(success: !work.isCancelled)
        }
    }
}
