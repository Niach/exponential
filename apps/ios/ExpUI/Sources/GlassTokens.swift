import SwiftUI
import UIKit

/// The ONE place mobile reads the glass tokens (EXP-698).
///
/// Every glass fill, stroke and radius on iOS resolves through here, and every
/// member below is a plain read of `DesignTokens` — generated from
/// `packages/design-tokens/tokens.json`, the same file Android, web and the
/// desktop generate from. A literal `Color.ink(…)` or a bare `12`
/// corner in ExpUI is a drift bug: it is how iOS ended up with a hand-typed
/// `Zinc` palette and nine slightly different whites. (The app target still
/// carries a handful of literals, migrating surface by surface; the only one
/// left in ExpUI is the icon grid's deliberately brighter selection ring.)
///
/// The look is FLAT: no `.ultraThinMaterial` / `.thinMaterial` backdrop, no
/// drop shadows, no gradient palette — a low-alpha white fill over the app
/// background, plus a hairline.
public enum GlassTokens {

    // MARK: - Fills

    /// The dimmest rung — a section band inside an already-chromed surface.
    public static let fillSection: Color = DesignTokens.Glass.fillSection
    /// A list row, and the borderless group container (`.glassSection()`).
    public static let fillRow: Color = DesignTokens.Glass.fillRow
    /// A group's or a gapped row's ground: the row wash in dark, a white card
    /// with its hairline (`strokeGroup`) in light.
    public static let fillGroup: Color = Color(dark: DesignTokens.Glass.fillRow, light: DesignTokens.Glass.fillCard)
    /// A bordered panel, a pill, a circle button, a chip.
    public static let fillCard: Color = DesignTokens.Glass.fillCard
    /// The cutout main panel's wash over the page gradient (EXP-723; web +
    /// desktop paint it, phones stay full-bleed under the tab bar).
    public static let fillPanel: Color = DesignTokens.Glass.fillPanel
    /// Selected / pressed: the one bright fill.
    public static let fillActive: Color = DesignTokens.Glass.fillActive
    /// #EXP-1864: the viewer's OWN message bubble (opaque, the info blue
    /// over the dark ground), under `strokeCard`.
    public static let fillOwn: Color = DesignTokens.Glass.fillOwn

    // MARK: - Strokes

    /// Row hairline — also every divider (`GlassDivider`).
    public static let strokeRow: Color = DesignTokens.Glass.strokeRow
    /// The borderless group's edge: none in dark, the row hairline in light.
    public static let strokeGroup: Color = Color(dark: .clear, light: DesignTokens.Glass.strokeRow)
    public static let strokeSection: Color = DesignTokens.Glass.strokeSection
    /// The bordered-panel / pill hairline.
    public static let strokeCard: Color = DesignTokens.Glass.strokeCard
    /// The brightest resting hairline (segmented strip, usage track, tab bar).
    public static let strokeStrong: Color = DesignTokens.Glass.strokeStrong
    /// Pairs with `fillActive`.
    public static let strokeActive: Color = DesignTokens.Glass.strokeActive

    /// Every glass stroke is a hairline: web's 1px `border`, one point
    /// (#EXP-2428: was 0.5, half web's line).
    public static let hairline: CGFloat = DesignTokens.Size.hairline

    // MARK: - Meters

    /// The FILLED share of a meter at its resting severity — the agent-usage
    /// rails (EXP-698). It has to out-read `strokeStrong`, the track it sits
    /// in, without becoming a semantic tone: a normal window is not a warning.
    /// Deliberately NOT one of the fill rungs above, which are surface tints
    /// and far too dim to read as a filled bar.
    public static let usageFill: Color = Color.ink(0.30)

    // MARK: - Radii

    /// A gapped list item.
    public static let rowRadius: CGFloat = DesignTokens.Radius.md
    /// The borderless group container (web's `GlassGroup`).
    public static let groupRadius: CGFloat = DesignTokens.Radius.lg
    /// A bordered panel around free content.
    public static let cardRadius: CGFloat = DesignTokens.Radius.xl
    /// A metadata chip.
    public static let chipRadius: CGFloat = DesignTokens.Radius.sm
    /// A text input.
    public static let fieldRadius: CGFloat = DesignTokens.Radius.lg

    // MARK: - Geometry

    /// The ONE trailing-control size: every list-row and toolbar circle.
    public static let controlSize: CGFloat = DesignTokens.Size.controlMd

    // MARK: - Background

    public static let backgroundTop: Color = DesignTokens.Glass.backgroundTop
    public static let backgroundBottom: Color = DesignTokens.Glass.backgroundBottom

    /// `fillCard` composited over the opaque `card` surface — the fill for
    /// chrome that FLOATS over scrolling content (the tab-bar pill), where the
    /// low-alpha fill alone lets the content bleed through. DERIVED, never a
    /// literal, so it lands on the identical gray Android's `OpaqueCardFill`
    /// and `GlassMenuSurface`'s two-layer background composite to.
    public static let opaqueCardFill: Color = composite(fillCard, over: DesignTokens.Palette.card)

    /// The page under borderless `opaqueCardFill` rows (the share extension's
    /// lists): in light both are white, so the page takes the grey one.
    public static let listGround = Color(dark: DesignTokens.Palette.background, light: DesignTokens.Palette.secondary)

    /// Source-over composite of two opaque-background token colors, per look.
    static func composite(_ top: Color, over base: Color) -> Color {
        func over(_ style: UIUserInterfaceStyle) -> Color {
            let t = channels(of: top, style)
            let b = channels(of: base, style)
            return Color(
                red: b.red * (1 - t.alpha) + t.red * t.alpha,
                green: b.green * (1 - t.alpha) + t.green * t.alpha,
                blue: b.blue * (1 - t.alpha) + t.blue * t.alpha,
                opacity: b.alpha
            )
        }
        return Color(dark: over(.dark), light: over(.light))
    }

    private static func channels(
        of color: Color, _ style: UIUserInterfaceStyle
    ) -> (red: Double, green: Double, blue: Double, alpha: Double) {
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        UIColor(color).resolvedColor(with: UITraitCollection(userInterfaceStyle: style))
            .getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return (Double(red), Double(green), Double(blue), Double(alpha))
    }
}

/// The text emphasis ladder — tokens.json `type.emphasis` (SLOP-18). Painted
/// through `.ink(…)`, which lifts the two dim rungs in light.
public enum TextOpacity {
    public static let primary: Double = DesignTokens.Typography.Emphasis.primary
    public static let secondary: Double = DesignTokens.Typography.Emphasis.secondary
    public static let tertiary: Double = DesignTokens.Typography.Emphasis.tertiary
    public static let quaternary: Double = DesignTokens.Typography.Emphasis.quaternary
}
