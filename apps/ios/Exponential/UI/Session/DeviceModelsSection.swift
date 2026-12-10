import ExpCore
import ExpUI
import SwiftUI

// #EXP-2248 (fixtures/device-models.json): a device's Models section as the
// genUI tree every client draws (`DeviceModels.tree`), right after the CI
// runner section of the device's settings. A phone is never the device
// (`local` false): every action queues `devices.modelCommand`; a failure is
// the error toast, Remove asks the confirm first. NULL report = no section.
// #EXP-2302: on the viewer's OWN device the private `ui` items come back
// through `devices.privateModels` (`OwnerModels`) and the other own
// devices' imported models show as peer rows, whose Download sends
// `fromDeviceId`.

/// #EXP-2302 (device-models.json STORAGE + PEERS): what the viewer feeds the
/// views for a device: its report with the private `ui` items put back (OWN
/// devices only) and the viewer's OTHER own devices as peers (their reports
/// merged the same way). A teammate's device: the synced report, no peers.
struct OwnerModels {
    let models: DeviceModels.Report?
    let peers: [DeviceModels.Peer]?

    init(device: SteerDevice, ownDevices: [SteerDevice], privateModels: [String: [DeviceModels.Item]]) {
        guard device.isMine else {
            models = device.models
            peers = nil
            return
        }
        models = DeviceModels.withPrivate(device.models, privateModels[device.deviceId])
        peers = ownDevices
            .filter { $0.isMine && $0.deviceId != device.deviceId }
            .map { peer in
                DeviceModels.Peer(
                    deviceId: peer.deviceId,
                    device: peer.deviceLabel.isEmpty ? peer.deviceId : peer.deviceLabel,
                    online: peer.isOnline,
                    models: DeviceModels.withPrivate(peer.models, privateModels[peer.deviceId])
                )
            }
    }
}

/// The live section of `device` inside its settings sheet.
struct DeviceModelsSection: View {
    let device: SteerDevice
    let owned: OwnerModels

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.toaster) private var toaster

    var body: some View {
        DeviceModelsView(
            report: owned.models,
            context: DeviceModels.Context(
                local: false,
                owner: device.isMine,
                online: device.isOnline,
                capable: (device.caps ?? []).contains(DeviceModels.cap),
                device: device.deviceLabel,
                peers: owned.peers
            ),
            onAction: run
        )
    }

    /// `devices.modelCommand`; the device re-reports and completes the row.
    private func run(_ action: String, _ item: DeviceModels.Item, _ fromDeviceId: String?) {
        let api = deps.devicesApi
        let account = accountId
        let deviceId = device.deviceId
        Task {
            do {
                try await api.modelCommand(
                    accountId: account, deviceId: deviceId, action: action, modelId: item.id, fromDeviceId: fromDeviceId
                )
            } catch {
                toaster.error(FeedbackStates.Errors.title(verb: action, thing: item.name), description: error.userFacingMessage)
            }
        }
    }
}

/// The stateless section (also the capture specimen): the view over
/// `report`, the Remove confirm, `onAction(action, item, fromDeviceId)` for
/// the rest (`fromDeviceId` = a peer row's source on Download, #EXP-2302).
struct DeviceModelsView: View {
    let report: DeviceModels.Report?
    let context: DeviceModels.Context
    var onAction: (String, DeviceModels.Item, String?) -> Void = { _, _, _ in }

    @State private var removing: DeviceModels.Item?

    var body: some View {
        if let view = DeviceModels.view(report, context) {
            CiSurface(surfaceId: DeviceModels.TestIds.section, tree: DeviceModels.tree(view)) { name, ctx, payload in
                // The report's items plus the peer rows (#EXP-2302).
                guard case let .string(id)? = ctx?["id"],
                      let entry = DeviceModels.items(report, context).first(where: { $0.item.id == id }) else { return }
                let item = entry.item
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
                    onAction(action, item, action == "download" ? entry.source?.deviceId : nil)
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
                                    onAction("remove", item, nil)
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
/// one downloading; then (#EXP-2302) an owner's device with peer rows.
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

    /// #EXP-2302 (device-models.json "private UI models on the owner's other
    /// devices"): the owner's MacBook, an imported 4B and the UI runtime not
    /// yet downloaded; the 2B and 0.8B live on their other devices.
    static let peerReport = DeviceModels.Report(
        dir: "~/Library/Application Support/Exponential/models",
        freeBytes: 200_000_000_000,
        hardware: .init(gpu: "Apple M3", ramMb: 24576),
        items: [
            .init(id: "runtime.genui", kind: "runtime", role: "uiRuntime", name: "llama.cpp", version: "b7000", quant: "Metal",
                  bytes: 60_000_000, state: "absent"),
            .init(id: "r6-4b", kind: "ui", role: "ui", name: "Express 4B", version: "r6", quant: "Q4_K_M",
                  bytes: 2_710_000_000, state: "installed", active: false, needs: .init(ramMb: 6144), sha256: "4b1e"),
        ]
    )

    static let peers: [DeviceModels.Peer] = [
        .init(deviceId: "dev-old", device: "old-laptop", online: false, models: .init(
            dir: "~/.local/share/exponential/models",
            items: [
                .init(id: "r6-2b", kind: "ui", role: "ui", name: "Express 2B", version: "r6", quant: "Q4_K_M",
                      bytes: 1_310_000_000, state: "installed", active: false, needs: .init(ramMb: 3072), sha256: "9f2c"),
                .init(id: "r5-2b", kind: "ui", role: "ui", name: "Express 2B r5", version: "r5", quant: "Q4_K_M",
                      bytes: 1_300_000_000, state: "installed", active: false, needs: .init(ramMb: 3072), sha256: "5555"),
            ]
        )),
        .init(deviceId: "dev-mint", device: "mint", online: true, models: .init(
            dir: "~/.local/share/exponential/models",
            freeBytes: 90_000_000_000,
            items: [
                .init(id: "voice.stt", kind: "voice", role: "stt", name: "Whisper", bytes: 600_000_000, state: "installed", active: true),
                .init(id: "r6-2b", kind: "ui", role: "ui", name: "Express 2B", version: "r6", quant: "Q4_K_M",
                      bytes: 1_310_000_000, state: "installed", active: true, needs: .init(ramMb: 3072), sha256: "9f2c"),
                .init(id: "r6-4b", kind: "ui", role: "ui", name: "Express 4B", version: "r6", quant: "Q4_K_M",
                      bytes: 2_710_000_000, state: "installed", active: false, needs: .init(ramMb: 6144), sha256: "4b1e"),
                .init(id: "r6-08", kind: "ui", role: "ui", name: "Express 0.8B", version: "r6", quant: "Q4_K_M",
                      bytes: 530_000_000, state: "installed", active: false, needs: .init(ramMb: 1024)),
                .init(id: "runtime.genui", kind: "runtime", role: "uiRuntime", name: "llama.cpp", version: "b7000", quant: "CUDA",
                      bytes: 210_000_000, state: "installed"),
            ]
        )),
    ]

    var body: some View {
        VStack(spacing: 24) {
            DeviceModelsView(
                report: Self.report,
                context: .init(local: false, owner: true, online: true, capable: true, device: "mint")
            )
            DeviceModelsView(
                report: Self.peerReport,
                context: .init(local: false, owner: true, online: true, capable: true, device: "macbook", peers: Self.peers)
            )
        }
        .accessibilityIdentifier("device-models-specimen")
    }
}
