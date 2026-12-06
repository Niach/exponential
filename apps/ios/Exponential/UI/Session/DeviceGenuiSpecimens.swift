import ExpCore
import ExpUI
import SwiftUI

// #EXP-2524: the genUI block as Device settings draws it (capture only,
// `-uiTesting -uiTestingStyleguide device-genui`): the Computer use block,
// then THE `DeviceGenuiSection` of an owner's online, capable, signed-in
// device on Claude Haiku (the fallback row showing), picks kept local.
struct DeviceGenuiSpecimens: View {
    @State private var computerUse = true
    @State private var computerUseModel = DomainContract.deviceComputerUseDefaultsModel
    @State private var model = "haiku"
    @State private var fallback = GenuiModel.fallbackDefault

    private var view: GenuiModel.View {
        GenuiModel.view(GenuiModel.Context(
            settings: GenuiModel.Settings(genuiModel: model, genuiFallback: fallback),
            models: nil, claudeSignedIn: true, local: false, owner: true, online: true, capable: true,
            device: "Studio Mac"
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
                }
                .scrollContentBackground(.hidden)
                .listSectionSpacing(8)
            }
        )
        .tint(DesignTokens.Palette.primary)
    }
}
