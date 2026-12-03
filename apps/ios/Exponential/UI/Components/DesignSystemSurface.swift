import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI

/// #EXP-2329 (design-system-pages.json THEMED RENDER): THE iOS entry point
/// that paints a genUI surface (the nested exponential_show / plan-card form
/// `{id, component, props, children, slots}`) with a DESIGN SYSTEM version —
/// web `DesignSystemSurface` (packages/ui/src/design-system-surface.tsx).
///
/// * `theme` = the STAMPED theme file (`DesignSystems.stampTheme`, or
///   `designSystems.get`'s `theme`), loaded through the renderer's own
///   `ThemeHandle.loadOrDefault` (an unusable theme paints the default and
///   never throws); nil = the default theme.
/// * `mode` light / dark, `density` = the document's (`DesignSystems.density`).
/// * READ-ONLY: inputs show their values, presses do nothing.
///
/// The specimen page and the editor preview draw every specimen with it.
/// PHASE 3 (#EXP-2331) renders inline plan pages with it: hand it the plan
/// page's surface root, the session's stamped design system theme and the
/// viewer's mode. It generalises `CiSurface` (the core catalog painter the
/// CI pages and the plan card's surface use) with a theme, a mode and the
/// host settings; a new theme, mode or density rebuilds the painter.
struct DesignSystemSurface: View {
    /// The surface's ROOT node (the nested form).
    let root: CardJSON
    /// #EXP-2331: the surface's data model (a plan page's `data`), nil = none.
    var data: CardJSON? = nil
    /// The stamped eUI theme file (nil = the default theme).
    let theme: CardJSON?
    let mode: DesignSystems.Mode
    var density: String = "default"
    /// Unique per page (the surface id).
    let surfaceKey: String

    /// The painter's key: one model per distinct root, theme, mode, density.
    private var buildKey: String {
        [root.compactString, data?.compactString ?? "", theme?.compactString ?? "", mode.rawValue, density].joined(separator: "\u{0}")
    }

    var body: some View {
        CiSurface(
            surfaceId: "ds-\(surfaceKey)",
            tree: root,
            data: data?.objectValue ?? [:],
            theme: Self.handle(theme),
            mode: mode == .light ? .light : .dark,
            settings: SurfaceSettings(
                mode: mode == .light ? .light : .dark,
                density: SurfaceSettings.Density(rawValue: density) ?? .default
            ),
            onAction: { _, _, _ in }
        )
        .id(buildKey)
        .allowsHitTesting(false)
        .accessibilityElement(children: .contain)
    }

    /// The renderer's theme for a stamped file (nil / unusable = the default).
    static func handle(_ theme: CardJSON?) -> ThemeHandle? {
        guard let theme else { return nil }
        return ThemeHandle.loadOrDefault(json: theme.compactString)
    }

    /// The theme's own background in `mode` (the specimen frames paint it).
    static func background(_ theme: CardJSON?, mode: DesignSystems.Mode) -> Color {
        let handle = handle(theme) ?? ThemeHandle.builtin("exponential")
        return handle?.color("background", mode: mode == .light ? .light : .dark) ?? .black
    }
}
