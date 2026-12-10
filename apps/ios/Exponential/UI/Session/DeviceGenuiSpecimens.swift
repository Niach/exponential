import ExpCore
import ExpUI
import SwiftUI

// #EXP-2524: the genUI block as Device settings draws it (capture only,
// `-uiTesting -uiTestingStyleguide device-genui`): the Computer use block,
// then THE `DeviceGenuiSection` of an owner's online, capable, signed-in
// device on Claude Haiku (the fallback row showing), picks kept local;
// #EXP-2302: then the owner's MacBook on a model pulled from their mint
// (genui-model.json "the owner's other devices' private models").
struct DeviceGenuiSpecimens: View {
    @State private var computerUse = true
    @State private var computerUseModel = DomainContract.deviceComputerUseDefaultsModel
    @State private var model = "haiku"
    @State private var fallback = GenuiModel.fallbackDefault
    @State private var peerModel = "local:r6-2b"
    @State private var peerFallback = GenuiModel.fallbackDefault

    private var view: GenuiModel.View {
        GenuiModel.view(GenuiModel.Context(
            settings: GenuiModel.Settings(genuiModel: model, genuiFallback: fallback),
            models: nil, claudeSignedIn: true, local: false, owner: true, online: true, capable: true,
            device: "Studio Mac"
        ))
    }

    private var peerView: GenuiModel.View {
        var report = DeviceModelsSpecimens.peerReport
        report.items[0].state = "installed"
        return GenuiModel.view(GenuiModel.Context(
            settings: GenuiModel.Settings(genuiModel: peerModel, genuiFallback: peerFallback),
            models: report, claudeSignedIn: true, local: false, owner: true, online: true, capable: true,
            device: "macbook", peers: DeviceModelsSpecimens.peers
        ))
    }

    var body: some View {
        GlassSheetChrome(
            title: "Device settings",
            height: .full,
            content: {
                Form {
                    Section {
                        GlassToggleRow("Computer use", isOn: $computerUse)
                        if computerUse {
                            ModelPickerRow("Computer use model", selection: $computerUseModel)
                        }
                    }
                    .listRowBackground(glassFormRowFill)
                    DeviceGenuiSection(view: view, model: $model, fallback: $fallback)
                    DeviceGenuiSection(view: peerView, model: $peerModel, fallback: $peerFallback)
                }
                .scrollContentBackground(.hidden)
                .listSectionSpacing(8)
            }
        )
        .tint(DesignTokens.Palette.primary)
    }
}
