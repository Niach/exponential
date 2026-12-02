import ExpCore
import ExpUI
import SwiftUI

// #EXP-2248 (fixtures/device-models.json): a device's Models section as the
// genUI tree every client draws (`DeviceModels.tree`), right after the CI
// runner section of the device's settings. A phone is never the device
// (`local` false): every action queues `devices.modelCommand`; a failure is
// the error toast, Remove asks the confirm first. NULL report = no section.

/// The live section of `device` inside its settings sheet.
struct DeviceModelsSection: View {
    let device: SteerDevice

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster

    var body: some View {
        DeviceModelsView(
            report: device.models,
            context: DeviceModels.Context(
                local: false,
                owner: device.isMine,
                online: device.isOnline,
                capable: (device.caps ?? []).contains(DeviceModels.cap),
                device: device.deviceLabel
            ),
            onAction: run
        )
    }

    /// `devices.modelCommand`; the device re-reports and completes the row.
    private func run(_ action: String, _ item: DeviceModels.Item) {
        let api = deps.devicesApi
        let account = accountId
        let deviceId = device.deviceId
        Task {
            do {
                try await api.modelCommand(accountId: account, deviceId: deviceId, action: action, modelId: item.id)
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: action, thing: item.name), description: error.userFacingMessage)
            }
        }
    }
}

/// The stateless section (also the capture specimen): the view over
/// `report`, the Remove confirm, `onAction(action, item)` for the rest.
struct DeviceModelsView: View {
    let report: DeviceModels.Report?
    let context: DeviceModels.Context
    var onAction: (String, DeviceModels.Item) -> Void = { _, _ in }

    @State private var removing: DeviceModels.Item?

    var body: some View {
        if let view = DeviceModels.view(report, context) {
            CiSurface(surfaceId: DeviceModels.TestIds.section, tree: DeviceModels.tree(view)) { name, ctx, payload in
                guard case let .string(id)? = ctx?["id"], let item = report?.items.first(where: { $0.id == id }) else { return }
                let action: String?
                switch name {
                case DeviceModels.Events.button:
                    if case let .string(value)? = ctx?["action"] { action = value } else { action = nil }
                case DeviceModels.Events.menu:
                    if case let .string(value)? = payload?["value"] { action = value } else { action = nil }
                default:
                    action = nil
                }
                guard let action else { return }
                if action == "remove" {
                    removing = item
                } else if DeviceModels.commands[action] != nil {
                    onAction(action, item)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(DeviceModels.TestIds.section)
            .background(
                Color.clear
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .glassAlert(item: $removing) { item in
                        GlassAlert(
                            title: DeviceModels.Copy.removeConfirm(name: item.name),
                            actions: [
                                GlassAlertAction("Cancel", role: .outline, isDefault: true, isCancel: true, id: "cancel") {},
                                GlassAlertAction(DeviceModels.actions["remove"]!.label, role: .destructive, id: "remove") {
                                    onAction("remove", item)
                                },
                            ]
                        )
                    }
            )
        }
    }
}

/// Capture only (`-uiTestingStyleguide device-models`): mint's report as a
/// phone sees it (owner, online, capable) over device-models.json's case
/// data: the voice models in use, UI generation with one to download and
/// one downloading.
struct DeviceModelsSpecimens: View {
    private static let report = DeviceModels.Report(
        dir: "~/.local/share/exponential/talk",
        freeBytes: 120_000_000_000,
        hardware: .init(gpu: "RTX 4090", vramMb: 24564, ramMb: 65536),
        items: [
            .init(id: "voice.stt", kind: "voice", role: "stt", name: "Parakeet TDT 0.6B v3", quant: "Q8_0",
                  bytes: 674_342_336, state: "installed", active: true, needs: .init(vramMb: 1638)),
            .init(id: "voice.tts", kind: "voice", role: "tts", name: "Qwen3-TTS 0.6B", quant: "F16",
                  bytes: 2_193_270_528, state: "installed", active: true, needs: .init(vramMb: 4096)),
            .init(id: "voice.wake", kind: "voice", role: "wake", name: "openWakeWord", version: "0.5.1",
                  bytes: 3_547_198, state: "failed", error: "Checksum mismatch: the file was discarded."),
            .init(id: "ui.0_8b", kind: "ui", role: "ui", name: "Express 0.8B", quant: "Q4_K_M",
                  bytes: 511_000_000, state: "installed", active: true, needs: .init(ramMb: 1024)),
            .init(id: "ui.2b", kind: "ui", role: "ui", name: "Express 2B", quant: "Q4_K_M",
                  bytes: 1_250_000_000, state: "downloading", received: 812_000_000, needs: .init(ramMb: 3072)),
            .init(id: "ui.4b", kind: "ui", role: "ui", name: "Express 4B", quant: "Q4_K_M",
                  bytes: 2_670_000_000, state: "absent", needs: .init(ramMb: 6144)),
            .init(id: "runtime.speech", kind: "runtime", role: "runtime", name: "CrispASR", version: "0.8.45", quant: "CUDA",
                  bytes: 781_000_000, state: "installed"),
        ]
    )

    var body: some View {
        DeviceModelsView(
            report: Self.report,
            context: .init(local: false, owner: true, online: true, capable: true, device: "mint")
        )
        .accessibilityIdentifier("device-models-specimen")
    }
}
