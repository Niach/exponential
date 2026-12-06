import ExpCore
import ExpUI
import SwiftUI

// #EXP-2524 (fixtures/genui-model.json): a device's genUI block, right after
// the Computer use block of its settings sheet: a group headed `title` with
// its icon, the notice as THE genUI Alert, the model as ONE row picker (the
// shared `GlassPicker` + `GlassPickerRowLabel` the Computer use model row
// opens), then the fallback row (title + subtitle) while the model is not
// Off. A phone is never the device (`local` false). The sheet owns the
// drafts and their save (`launchDefaults.genuiModel` / `genuiFallback`).
struct DeviceGenuiSection: View {
    let view: GenuiModel.View
    @Binding var model: String
    @Binding var fallback: String

    var body: some View {
        Section {
            if let notice = view.notice {
                CiSurface(surfaceId: GenuiModel.TestIds.notice, tree: Self.noticeTree(notice)) { _, _, _ in }
                    .accessibilityIdentifier(GenuiModel.TestIds.notice)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
            }
            pickerRow(
                title: view.model.label, subtitle: nil, value: view.model.value,
                disabled: view.model.disabled, options: view.model.options, selection: $model
            )
            .accessibilityIdentifier(GenuiModel.TestIds.model)
            if let row = view.fallback {
                pickerRow(
                    title: row.title, subtitle: row.subtitle, value: row.value,
                    disabled: row.disabled, options: row.options, selection: $fallback
                )
                .accessibilityIdentifier(GenuiModel.TestIds.fallback)
            }
        } header: {
            GlassSectionBand(view.title) {
                AppIcon(view.icon, size: 14)
                    .foregroundStyle(.white.opacity(0.85))
            } trailing: {
                EmptyView()
            }
            .listRowInsets(EdgeInsets())
        }
        .listRowBackground(glassFormRowFill)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(GenuiModel.TestIds.section)
    }

    /// THE picker row: each option with its disabled + description.
    private func pickerRow(
        title: String, subtitle: String?, value: String, disabled: Bool,
        options: [GenuiModel.Choice], selection: Binding<String>
    ) -> some View {
        GlassPicker(
            items: options.map {
                PickerItem(value: $0.value, label: $0.label, description: $0.description, disabled: $0.disabled)
            },
            mode: .single,
            value: [value],
            onChange: { picked in picked.first.map { selection.wrappedValue = $0 } },
            title: title,
            disabled: disabled
        ) {
            GlassPickerRowLabel(
                title,
                value: options.first { $0.value == value }?.label ?? value,
                enabled: !disabled,
                subtitle: subtitle
            )
        }
    }

    /// The notice as a one-node genUI tree (the Models section's Alert).
    static func noticeTree(_ notice: GenuiModel.Notice) -> CardJSON {
        .object([
            "id": .string(GenuiModel.TestIds.notice),
            "component": .string("Alert"),
            "props": .object([
                "type": .string(notice.type), "title": .string(notice.title), "message": .string(notice.message),
            ]),
        ])
    }
}
