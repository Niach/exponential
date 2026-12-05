import SwiftUI

/// S-3: the catalog `Kbd` geometry (web `KBD_CLASSES`): `$control.badge`, `$spacing.xs`.
public enum KbdMetrics {
    /// `h-5` / `min-w-5`.
    public static let height: CGFloat = 20
    /// `px-1`.
    public static let horizontalPadding: CGFloat = 4
    /// `gap-1` between the caps of a `KbdGroup`.
    public static let gap: CGFloat = 4
}

/// THE keycap outside a surface (the painter draws the `Kbd` macro inside
/// one): 20pt tall, at least 20pt wide, 4pt side padding, the `radius.sm`
/// corner, the `accent` fill with no border (the theme's `recipes.Kbd`),
/// muted text in the sans at `type.size.xs` / `type.weight.medium` (Inter
/// 12 / 500 in the `exponential` theme, web `text-xs font-medium`).
public struct KbdView: View {
    @Environment(\.primitiveTokens) private var tokens
    let label: String

    public init(_ label: String) {
        self.label = label
    }

    public var body: some View {
        Text(label)
            .font(tokens.sans(tokens.type.xs, weight: tokens.type.medium))
            .foregroundStyle(tokens.mutedForeground)
            .lineLimit(1)
            .padding(.horizontal, KbdMetrics.horizontalPadding)
            .frame(minWidth: KbdMetrics.height, minHeight: KbdMetrics.height, maxHeight: KbdMetrics.height)
            .background(tokens.accent, in: RoundedRectangle(cornerRadius: tokens.radiusSm, style: .continuous))
    }
}

/// `KbdGroup`: the caps of a chord in a row, 4pt apart.
public struct KbdGroup<Content: View>: View {
    let content: Content

    public init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    public var body: some View {
        HStack(spacing: KbdMetrics.gap) { content }
    }
}
