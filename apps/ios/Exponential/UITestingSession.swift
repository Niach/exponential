#if DEBUG
import ExpCore
import ExpPush
import Foundation
import UIKit

/// CAPTURE-ONLY seam for the screenshot suites (EXP-1267), compiled into DEBUG
/// builds only and inert unless the process was launched with `-uiTesting`.
///
/// The suites used to erase the simulator before every run and type the demo
/// credentials into InstanceView → LoginView: a minute of every run, and a
/// springboard save-password sheet to dodge. Instead:
///
/// - `-uiTestingReset` returns the app to a fresh-install state at launch:
///   every keychain account is dropped and the app's UserDefaults domain is
///   cleared (segment choices, the per-run view prefs). Per-user SQLite caches
///   are KEPT on purpose — they are keyed by instance + userId, so the next
///   sign-in as the same user resumes its synced rows instead of
///   re-downloading every shape, and a reseed mints new user ids (a new file).
/// - `EXP_UITEST_SESSION` (launch environment, JSON
///   `{instanceUrl, token, user}`) then persists that session exactly like a
///   login does (`AuthRepository.setInstanceUrl` + `setToken`), so the app
///   boots straight into the main UI (or the wizard) of that account. The UI
///   test minted or re-validated the token over HTTP before launching; see
///   `ScreenshotSession` in ExponentialUITests/ScreenshotFlow.swift.
///
/// Nothing in the product reads or writes either: no route, no setting, no
/// deep link, and a release build does not contain this file.
enum UITestingSession {
    private static var isUITesting: Bool {
        ProcessInfo.processInfo.arguments.contains("-uiTesting")
    }

    /// Before `AuthRepository` reads the store: drop every account and the
    /// app's defaults when the suite asked for a fresh start.
    static func resetIfRequested(accountStore: AccountStore) {
        guard isUITesting, ProcessInfo.processInfo.arguments.contains("-uiTestingReset") else { return }
        accountStore.removeAccounts(ids: accountStore.accounts.map(\.id))
        if let domain = Bundle.main.bundleIdentifier {
            UserDefaults.standard.removePersistentDomain(forName: domain)
        }
        // #EXP-2976: the look of this run (`SHOTS_APPEARANCE`); none = dark,
        // the default. Kept in the app group, so the reset above misses it.
        Appearance.stored = .parse(ProcessInfo.processInfo.environment["EXP_UITEST_APPEARANCE"])
    }

    private struct Payload: Decodable {
        let instanceUrl: String
        let token: String
        let user: AuthUser
    }

    /// #NEW-136: a stand-in for the on-device model behind the search's
    /// `Translate to a search` row, so a capture does not depend on Apple
    /// Intelligence being on in the simulator. `EXP_UITEST_SEARCH_TRANSLATION`
    /// (launch environment) = the answer the model gives; the value `hang`
    /// never answers (the deadline's path) and `unavailable` is a device
    /// without the model (no row).
    struct FixedSearchTranslator: IssueSearchTranslating {
        let fixed: String
        var isAvailable: Bool { fixed != "unavailable" }

        func answer(prompt: String, instructions: String) async throws -> String {
            if fixed == "hang" {
                try await Task.sleep(for: .seconds(3600))
            }
            // Long enough for the row's spinner to be seen.
            try await Task.sleep(for: .milliseconds(600))
            return fixed
        }
    }

    static var searchTranslator: (any IssueSearchTranslating)? {
        guard isUITesting,
              let fixed = ProcessInfo.processInfo.environment["EXP_UITEST_SEARCH_TRANSLATION"]
        else { return nil }
        return FixedSearchTranslator(fixed: fixed)
    }

    /// EXP-1558: the Darwin notification the UI test posts to lower the
    /// keyboard (`dismissKeyboard`, ScreenshotFlow.swift). XCUITest has no
    /// hide-keyboard key on a phone, and a page that does not scroll (a draft
    /// app's starters) ignores the interactive drag, so the suite asks the
    /// app to resign its first responder, as its own tap-outside catchers do.
    static let endEditingNotification = "at.exponential.uitesting.end-editing"

    /// Register the end-editing hook (`-uiTesting` only).
    static func installEndEditingHook() {
        guard isUITesting else { return }
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(),
            nil,
            { _, _, _, _, _ in DispatchQueue.main.async { UIApplication.endEditing() } },
            endEditingNotification as CFString,
            nil,
            .deliverImmediately
        )
    }

    /// #VAPP-357: `simctl push` never starts the notification service
    /// extension, so `EXP_UITEST_PUSH_ACTIONS` (a push's `appActions`)
    /// registers the category it would register; the suite names it in `aps`.
    static func registerPushActions() {
        guard isUITesting, let raw = ProcessInfo.processInfo.environment["EXP_UITEST_PUSH_ACTIONS"] else { return }
        typealias Keys = NotificationActions.DataKeys
        NotificationActions.register(NotificationActions.notificationActions(
            data: [Keys.appId: "app", Keys.notificationId: "row", Keys.appActions: raw],
            keyHeld: false, openedAskText: nil
        )) { _ in }
    }

    /// After `AuthRepository` exists: persist the injected session, if any.
    /// #EXP-2782: `EXP_UITEST_SESSION_2` signs a second server in first, so
    /// `EXP_UITEST_SESSION` stays the home account (the last sign-in).
    static func injectIfProvided(into auth: AuthRepository) {
        guard isUITesting else { return }
        let environment = ProcessInfo.processInfo.environment
        if let second = environment["EXP_UITEST_SESSION_2"] { inject(second, into: auth) }
        if let raw = environment["EXP_UITEST_SESSION"] { inject(raw, into: auth) }
    }

    private static func inject(_ raw: String, into auth: AuthRepository) {
        guard let data = raw.data(using: .utf8) else { return }
        guard let payload = try? JSONDecoder().decode(Payload.self, from: data),
              !payload.token.isEmpty, !payload.user.id.isEmpty
        else {
            NSLog("EXP-1267 uiTesting: EXP_UITEST_SESSION did not decode — the suite falls back to the login UI")
            return
        }
        auth.setInstanceUrl(payload.instanceUrl)
        auth.setToken(
            payload.token,
            email: payload.user.email,
            name: payload.user.name,
            userId: payload.user.id,
            isAdmin: payload.user.isAdmin ?? false,
            onboardingCompletedAt: payload.user.onboardingCompletedAt,
            onboardingKnown: true
        )
        NSLog("EXP-1267 uiTesting: signed in as \(payload.user.email) without the login UI")
    }
}
#endif
