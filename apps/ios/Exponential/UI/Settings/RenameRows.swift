import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2767 (renames.json): a settings row holding a URL slug or a prefix
/// (the Name row's look): the label, the field saving itself on blur and
/// Enter, and the inline invalid/taken line under it.
struct SlugSettingsRow<Field: Hashable>: View {
    let label: String
    @Binding var text: String
    let error: String?
    let saving: Bool
    let enabled: Bool
    let accessibilityIdentifier: String
    let focus: FocusState<Field?>.Binding
    let field: Field
    var autocapitalization: TextInputAutocapitalization = .never
    let onSubmit: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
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
            if let error {
                Text(error)
                    .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                    .foregroundStyle(DesignTokens.Semantic.red)
                    .accessibilityIdentifier("\(accessibilityIdentifier)-error")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}
