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
