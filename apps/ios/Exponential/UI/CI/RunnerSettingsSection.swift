import ExpCore
import ExpUI
import SwiftUI

// #EXP-1617 / #EXP-1804 (fixtures/runner-settings.json, view
// `machine-settings`): a device's CI runner section as the genUI tree web
// builds (`CiRunView.runnerSectionTree`, web `components/ci/runner-section.tsx`),
// as a PHONE client draws it (the phone notice always shows). One
// `ci.setRunner` per change (the whole settings object); every control
// disabled for a viewer who is not the device's owner.

/// The runner client this app is (`runnerNotice`).
private let runnerClient = "ios"

/// The live section of `device` inside its settings sheet.
struct RunnerSettingsSection: View {
    let device: SteerDevice

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster

    /// The last write wins locally until the synced row catches up.
    @State private var pending: RunnerSettings.Settings?

    var body: some View {
        RunnerSettingsView(
            caps: device.caps ?? [],
            kind: device.kind,
            platform: device.platform,
            settings: pending ?? device.runner,
            owner: device.isMine,
            onChange: save
        )
        .onChange(of: device.runner) { _, _ in pending = nil }
    }

    /// `ci.setRunner` with the WHOLE object; a failure toasts and hands the
    /// stored value back.
    private func save(_ next: RunnerSettings.Settings) {
        pending = next
        Task {
            // #EXP-2305: a settings edit leaves `enabled` (the teams) alone.
            if !(await Self.write(next, deviceId: device.deviceId, accountId: accountId, deps: deps, toaster: toaster, sendsEnabled: false)) {
                pending = nil
            }
        }
    }

    /// THE runner write (also the device-setup block's onboarding switch,
    /// #EXP-2175): `ci.setRunner` with the whole object; a failure toasts.
    static func write(
        _ next: RunnerSettings.Settings, deviceId: String, accountId: String, deps: AppDependencies, toaster: Toaster,
        sendsEnabled: Bool = true
    ) async -> Bool {
        do {
            try await deps.ciApi.setRunner(accountId: accountId, deviceId: deviceId, settings: next, sendsEnabled: sendsEnabled)
            return true
        } catch {
            toaster.error(FeedbackStates.Errors.title(verb: "save", thing: "the CI runner"), description: error.userFacingMessage)
            return false
        }
    }
}

/// The stateless section; also the `runner-settings` specimen.
struct RunnerSettingsView: View {
    let caps: [String]
    let kind: String?
    let platform: String?
    let settings: RunnerSettings.Settings
    let owner: Bool
    var client = runnerClient
    var onChange: (RunnerSettings.Settings) -> Void = { _ in }

    @State private var refused = false
    @State private var handle = CiSurfaceHandle()

    private static func labels(_ values: [String]) -> CardJSON { .array(values.map(CardJSON.string)) }

    var body: some View {
        let tree = CiRunView.runnerSectionTree(
            client: client, caps: caps, kind: kind, platform: platform, settings: settings, owner: owner, refused: refused
        )
        CiSurface(
            surfaceId: "runner-settings",
            tree: tree,
            data: ["labels": Self.labels(settings.labels)],
            handle: handle
        ) { name, _, payload in
            let (next, turnedDown) = CiRunView.runnerSettingsAfter(settings, event: name, payload: payload)
            if name == CiRunView.RunnerEvents.labels {
                refused = turnedDown
                // The stored labels win: a refused or normalized entry is
                // rewritten in the field.
                handle.setData(CiRunView.runnerLabelsPath, Self.labels((next ?? settings).labels))
            }
            if let next { onChange(next) }
        }
        .onChange(of: settings.labels) { _, labels in
            handle.setData(CiRunView.runnerLabelsPath, Self.labels(labels))
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(RunnerSettings.TestIds.section)
    }
}
