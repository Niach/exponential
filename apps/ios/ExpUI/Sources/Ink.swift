import os
import SwiftUI
import UIKit

// #EXP-2976: the two looks. Every colour of the app is ONE value that resolves
// by the trait it is drawn under, so a light/dark switch (the window's
// interface style, `AppearanceStore`) redraws everything without a caller
// knowing. What stays dark (pictures, videos, a call) sets
// `.environment(\.colorScheme, .dark)` on its subtree.

extension UIColor {
    /// `light` under the light look, `dark` everywhere else. The home screen
    /// widgets and the Live Activity keep the dark values.
    public convenience init(dark: UIColor, light: UIColor) {
        #if LIVE_ACTIVITY_EXTENSION
        self.init { _ in dark }
        #else
        self.init { $0.userInterfaceStyle == .light ? light : dark }
        #endif
    }

    /// The glass look's ink: white on dark, near-black on light.
    public static let ink = UIColor.ink(1)

    /// The ink at `opacity`. One instance per opacity: attributed strings
    /// compare their colours, and SwiftUI skips a view whose colour is equal.
    public static func ink(_ opacity: Double) -> UIColor {
        ColorCache.shared.value("ink|\(opacity)") {
            UIColor(
                dark: UIColor(white: 1, alpha: opacity),
                light: UIColor(red: 10 / 255, green: 10 / 255, blue: 10 / 255, alpha: InkEmphasis.light(opacity))
            )
        }
    }
}

enum InkEmphasis {
    /// Half-black on white falls under 4.5:1, so light lifts the two dim text
    /// rungs (Android's `TextEmphasis`).
    static func light(_ opacity: Double) -> Double {
        switch opacity {
        case DesignTokens.Typography.Emphasis.tertiary: 0.62
        case DesignTokens.Typography.Emphasis.quaternary: 0.42
        default: opacity
        }
    }
}

extension Color {
    /// A token's two values.
    public init(dark: Color, light: Color) {
        self.init(uiColor: UIColor(dark: UIColor(dark), light: UIColor(light)))
    }
}

extension ShapeStyle where Self == Color {
    /// The glass look's ink: white on dark, near-black on light.
    public static var ink: Color { Color(uiColor: .ink) }

    /// The ink at `opacity`: text (`TextOpacity`), washes and hairlines.
    public static func ink(_ opacity: Double) -> Color { Color(uiColor: .ink(opacity)) }

    /// What is written on a solid `ink` fill.
    public static var onInk: Color { Color(uiColor: ColorCache.onInk) }
}

/// The colours made at run time (an ink's opacity, a stored hex), one instance each.
final class ColorCache: Sendable {
    static let shared = ColorCache()
    static let onInk = UIColor(dark: .black, light: .white)

    private let colors = OSAllocatedUnfairLock<[String: UIColor]>(uncheckedState: [:])

    func value(_ key: String, make: () -> UIColor) -> UIColor {
        if let hit = colors.withLockUnchecked({ $0[key] }) { return hit }
        let made = make()
        return colors.withLockUnchecked { cache in
            if let hit = cache[key] { return hit }
            cache[key] = made
            return made
        }
    }
}
