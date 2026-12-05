import ExpUI
import ExpCore
import SwiftUI

// MARK: - Label editor

// The web label editor's suggested palette (design-tokens `swatch.label`).
let suggestedLabelColors = LABEL_COLORS

/// Minimal name + color form — the iOS analog of Android's LabelEditorDialog
/// (EXP-331: same titles and button wordings on both platforms). Create flows
/// pass "New label"/"Create", the team-settings edit flow passes
/// "Edit label"/"Save" with the label's current name/color prefilled; the
/// caller's `onConfirm` closure decides what happens with the name + color.
struct LabelEditorSheet: View {
    let title: String
    let confirmLabel: String
    let onConfirm: (String, String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var color: String

    init(
        title: String = "New label",
        confirmLabel: String = "Create",
        initialName: String = "",
        initialColor: String = suggestedLabelColors[0],
        onConfirm: @escaping (String, String) -> Void
    ) {
        self.title = title
        self.confirmLabel = confirmLabel
        self.onConfirm = onConfirm
        _name = State(initialValue: initialName)
        _color = State(initialValue: initialColor)
    }

    private var trimmedName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        GlassSheetChrome(
            title: title,
            content: {
                VStack(alignment: .leading, spacing: 16) {
                    GlassTextField("Label name", text: $name)

                    ColorSwatchGrid(selection: $color, colors: suggestedLabelColors)
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 8)
            },
            primaryAction: {
                GlassSubmitButton(confirmLabel, enabled: !trimmedName.isEmpty) {
                    onConfirm(trimmedName, color)
                    dismiss()
                }
            }
        )
    }
}
