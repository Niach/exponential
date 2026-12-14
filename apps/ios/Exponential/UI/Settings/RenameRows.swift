import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2767 (renames.json): a settings row holding a URL slug or a prefix
/// (the Name row's look): the label and the field saving itself on blur and
/// Enter; the invalid/taken line sits under the group (`RenameErrorLine`).
struct SlugSettingsRow<Field: Hashable>: View {
    let label: String
    @Binding var text: String
    let saving: Bool
    let enabled: Bool
    let accessibilityIdentifier: String
    let focus: FocusState<Field?>.Binding
    let field: Field
    var autocapitalization: TextInputAutocapitalization = .never
    let onSubmit: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(label)
                .foregroundStyle(.white.opacity(TextOpacity.primary))
            Spacer(minLength: 8)
            GlassTextField(
                label, text: $text, bordered: false, accessibilityIdentifier: accessibilityIdentifier,
                foreground: .white.opacity(TextOpacity.secondary)
            ) {
                EmptyView()
            } trailing: {
                if saving { InlineStatus(FeedbackStates.Inline.saving) }
            }
            .multilineTextAlignment(.trailing)
            .autocorrectionDisabled()
            .textInputAutocapitalization(autocapitalization)
            .submitLabel(.done)
            .focused(focus, equals: field)
            .onSubmit(onSubmit)
            .disabled(!enabled)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}

/// #EXP-2767: a URL or Prefix row's invalid/taken line, under its group.
struct RenameErrorLine: View {
    let text: String?
    let accessibilityIdentifier: String

    var body: some View {
        if let text {
            Text(text)
                .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                .foregroundStyle(DesignTokens.Semantic.red)
                .padding(.top, 4)
                .accessibilityIdentifier(accessibilityIdentifier)
        }
    }
}
