import ExpCore
import ExpUI
import SwiftUI

// #EXP-2746 (fixtures/phone-runner.json UI): Settings › This phone. Section
// `copy.section`: the Run switch and the Status row (`statusCopy`); the
// existing Models block (device-models.json) over `models_report`, where
// Download first asks the consent dialog, then `LocalRunner.accept` and the
// download with its progress; Section `copy.limits`: Only while charging,
// Pause when hot and Stop below (`stopBelowOptions`, 0 = Never).

struct ThisPhoneSection: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.toaster) private var toaster

    @State private var consent: LocalModelInfo?

    private typealias C = PhoneRunnerSpec.Copy

    var body: some View {
        let host = deps.phoneRunner
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 0) {
                GlassSectionBand(C.section)
                VStack(spacing: 0) {
                    GlassToggleRow(C.run, isOn: Binding(get: { host.settings.enabled }, set: { host.setEnabled($0) }))
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                        .accessibilityIdentifier("this-phone-run")
                    GlassDivider()
                    GlassPickerRowLabel(C.status, value: PhoneRunnerSpec.line(host.status), chevron: false)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                        .accessibilityIdentifier("this-phone-status")
                }
                .glassSection()
            }
            DeviceModelsView(
                report: host.report,
                context: DeviceModels.Context(local: false, owner: true, online: true, capable: true, device: C.section),
                onAction: { action, item, _ in run(action, item) }
            )
            VStack(alignment: .leading, spacing: 0) {
                GlassSectionBand(C.limits)
                VStack(spacing: 0) {
                    GlassToggleRow(
                        C.onlyWhileCharging,
                        isOn: Binding(get: { host.settings.onlyWhileCharging }, set: { host.setOnlyWhileCharging($0) })
                    )
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .accessibilityIdentifier("this-phone-only-while-charging")
                    GlassDivider()
                    GlassToggleRow(
                        C.pauseWhenHot,
                        isOn: Binding(get: { host.settings.pauseWhenHot }, set: { host.setPauseWhenHot($0) })
                    )
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .accessibilityIdentifier("this-phone-pause-when-hot")
                    GlassDivider()
                    stopBelowRow(host)
                }
                .glassSection()
            }
        }
        .background(
            Color.clear
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .glassAlert(item: $consent) { info in
                    GlassAlert(
                        title: C.consentTitle(name: info.name),
                        message: C.consentBody(size: DeviceModels.size(Int(info.bytes)), licence: info.licence),
                        actions: [
                            GlassAlertAction(C.consentCancel, role: .outline, isDefault: true, isCancel: true, id: "cancel") {},
                            GlassAlertAction(C.consentConfirm, role: .primary, id: "download") { download(info) },
                        ]
                    )
                }
        )
        .onAppear { host.refreshModels() }
    }

    private func stopBelowRow(_ host: PhoneRunnerHost) -> some View {
        let options = PhoneRunnerSpec.stopBelowOptions
        let current = host.settings.minBatteryPercent
        return GlassPicker(
            items: options.map { PickerItem(value: $0, label: C.stopBelow($0)) },
            mode: .single,
            value: [current],
            onChange: { picked in
                guard let value = picked.first else { return }
                host.setStopBelow(value)
            },
            title: C.stopBelow
        ) {
            GlassPickerRowLabel(C.stopBelow, value: C.stopBelow(current))
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
        }
        .accessibilityIdentifier("this-phone-stop-below")
    }

    /// The Models block's actions, run on the phone itself.
    private func run(_ action: String, _ item: DeviceModels.Item) {
        let host = deps.phoneRunner
        let modelId = PhoneRunnerSpec.modelId(itemId: item.id)
        switch action {
        case "download", "retry":
            if let info = host.info(modelId: modelId) { consent = info }
        case "activate":
            host.activate(modelId: modelId)
        case "remove":
            Task {
                do {
                    try await host.remove(modelId: modelId)
                } catch {
                    toaster.error(FeedbackStates.Errors.title(verb: action, thing: item.name), description: PhoneRunnerHost.reason(error))
                }
            }
        default:
            break
        }
    }

    private func download(_ info: LocalModelInfo) {
        let host = deps.phoneRunner
        Task {
            do {
                try await host.download(modelId: info.id)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: "download", thing: info.name), description: PhoneRunnerHost.reason(error))
            }
        }
    }
}
