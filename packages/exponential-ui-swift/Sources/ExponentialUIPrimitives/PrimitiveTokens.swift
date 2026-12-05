import SwiftUI

/// The colours and sizes the generic primitives paint with. The painter
/// fills one from the surface's resolved theme; an embedding app fills one
/// from its own tokens (the Exponential app's `ExpUI` does, SLOP-18). Every
/// primitive reads it from the environment (`\.primitiveTokens`), so one
/// value themes a whole subtree.
public struct PrimitiveTokens: Sendable, Equatable {
    public var foreground: Color
    public var mutedForeground: Color
    public var background: Color
    public var card: Color
    public var muted: Color
    public var border: Color
    public var input: Color
    public var primary: Color
    public var primaryForeground: Color
    public var accent: Color
    /// The secondary fill (a hovered tile).
    public var secondary: Color
    public var destructive: Color
    public var success: Color
    public var warning: Color
    public var info: Color
    public var ring: Color
    /// The theme's hairline width (`control.hairline`).
    public var hairline: CGFloat
    /// The pill (`control.pill`), input (`control.input`) and row heights.
    public var pillHeight: CGFloat
    public var inputHeight: CGFloat
    public var rowHeight: CGFloat
    public var radiusSm: CGFloat
    public var radiusMd: CGFloat
    public var radiusLg: CGFloat
    /// The sans and mono families by NAME (nil = the system font; the
    /// default sans is the bundled Inter, the `exponential` theme's).
    public var sansFamily: String?
    public var monoFamily: String?
    /// #EXP-2421: the theme's type scale and weights (`type.size.*`,
    /// `type.weight.*`); primitives set their text through `sans(_:weight:)`.
    public var type: PrimitiveType

    public init(
        foreground: Color = .primary,
        mutedForeground: Color = .secondary,
        background: Color = .clear,
        card: Color = .clear,
        muted: Color = Color.gray.opacity(0.15),
        border: Color = Color.gray.opacity(0.3),
        input: Color = Color.gray.opacity(0.25),
        primary: Color = .accentColor,
        primaryForeground: Color = .white,
        accent: Color = Color.gray.opacity(0.2),
        secondary: Color = Color.gray.opacity(0.12),
        destructive: Color = .red,
        success: Color = .green,
        warning: Color = .orange,
        info: Color = .blue,
        ring: Color = .accentColor,
        hairline: CGFloat = 1,
        pillHeight: CGFloat = 24,
        inputHeight: CGFloat = 36,
        rowHeight: CGFloat = 32,
        radiusSm: CGFloat = 4,
        radiusMd: CGFloat = 6,
        radiusLg: CGFloat = 8,
        sansFamily: String? = InterFont.family,
        monoFamily: String? = nil,
        type: PrimitiveType = PrimitiveType()
    ) {
        self.foreground = foreground
        self.mutedForeground = mutedForeground
        self.background = background
        self.card = card
        self.muted = muted
        self.border = border
        self.input = input
        self.primary = primary
        self.primaryForeground = primaryForeground
        self.accent = accent
        self.secondary = secondary
        self.destructive = destructive
        self.success = success
        self.warning = warning
        self.info = info
        self.ring = ring
        self.hairline = hairline
        self.pillHeight = pillHeight
        self.inputHeight = inputHeight
        self.rowHeight = rowHeight
        self.radiusSm = radiusSm
        self.radiusMd = radiusMd
        self.radiusLg = radiusLg
        self.sansFamily = sansFamily
        self.monoFamily = monoFamily
        self.type = type
    }

    /// The default tokens (system colours, the `exponential` theme's type).
    public static let system = PrimitiveTokens()

    /// The sans family at `size` pt and a CSS `weight` (`type.weight.*`):
    /// Inter = the bundled faces, another family by name, nil = the system.
    public func sans(_ size: CGFloat, weight: Int) -> Font {
        let w = PrimitiveType.fontWeight(weight)
        guard let sansFamily else { return .system(size: size, weight: w) }
        if sansFamily == InterFont.family { return .inter(size: size, weight: w) }
        let base = Font.custom(sansFamily, fixedSize: size)
        return w == .regular ? base : base.weight(w)
    }
}

/// #EXP-2421: the theme's type scale in pt (`type.size.*`) and its weights
/// as CSS numbers (`type.weight.*`); the defaults are the `exponential`
/// theme's. The painter fills it from the surface's theme.
public struct PrimitiveType: Sendable, Equatable {
    public var xs: CGFloat
    public var sm: CGFloat
    public var base: CGFloat
    public var lg: CGFloat
    public var xl: CGFloat
    public var regular: Int
    public var medium: Int
    public var semibold: Int
    public var bold: Int

    public init(xs: CGFloat = 12, sm: CGFloat = 14, base: CGFloat = 16, lg: CGFloat = 18, xl: CGFloat = 20, regular: Int = 400, medium: Int = 500, semibold: Int = 600, bold: Int = 700) {
        self.xs = xs
        self.sm = sm
        self.base = base
        self.lg = lg
        self.xl = xl
        self.regular = regular
        self.medium = medium
        self.semibold = semibold
        self.bold = bold
    }

    /// A CSS weight as a SwiftUI weight (CSS font matching over 100…900).
    public static func fontWeight(_ css: Int) -> Font.Weight {
        switch css {
        case ..<150: .ultraLight
        case ..<250: .thin
        case ..<350: .light
        case ..<450: .regular
        case ..<550: .medium
        case ..<650: .semibold
        case ..<750: .bold
        case ..<850: .heavy
        default: .black
        }
    }
}

private struct PrimitiveTokensKey: EnvironmentKey {
    static let defaultValue = PrimitiveTokens.system
}

public extension EnvironmentValues {
    var primitiveTokens: PrimitiveTokens {
        get { self[PrimitiveTokensKey.self] }
        set { self[PrimitiveTokensKey.self] = newValue }
    }
}

public extension View {
    /// Theme every primitive below with `tokens`.
    func primitiveTokens(_ tokens: PrimitiveTokens) -> some View {
        environment(\.primitiveTokens, tokens)
    }
}

/// The semantic tone a primitive may be tinted with.
public enum PrimitiveTone: String, Sendable, CaseIterable {
    case neutral, primary, success, warning, danger, info

    /// The tone's colour in `tokens`.
    public func color(_ tokens: PrimitiveTokens) -> Color {
        switch self {
        case .neutral: tokens.mutedForeground
        case .primary: tokens.primary
        case .success: tokens.success
        case .warning: tokens.warning
        case .danger: tokens.destructive
        case .info: tokens.info
        }
    }
}
