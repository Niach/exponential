import SwiftUI
import UIKit
#if !SHARE_EXTENSION && !LIVE_ACTIVITY_EXTENSION
import ExpCore
#endif

extension Color {
    /// Best-effort `#rrggbb` parsing for a colour somebody picked (board,
    /// label, status, agent, app). Accepts an optional string (board/label
    /// colors can be nil) and tolerates a leading `#` plus surrounding
    /// whitespace; returns nil for anything that isn't a 6-digit hex so callers
    /// can fall back (`Color(hex:) ?? .gray`).
    ///
    /// #EXP-2976: the stored colour in dark; in light the same hue dark enough
    /// to read (`Appearance.inkOnLight`), the ink for a near-white.
    public init?(hex: String?) {
        guard let digits = Color.hexDigits(hex) else { return nil }
        self.init(uiColor: ColorCache.shared.value("hex|\(digits)") {
            let stored = UIColor(hexDigits: digits)
            guard let light = Appearance.inkOnLight("#\(digits)") else {
                return UIColor(dark: stored, light: UIColor.ink(1).resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)))
            }
            return UIColor(dark: stored, light: UIColor(hexDigits: String(light.dropFirst())))
        })
    }

    /// The stored colour itself in both looks: a colour picker's swatches.
    public init?(storedHex hex: String?) {
        guard let digits = Color.hexDigits(hex) else { return nil }
        self.init(uiColor: UIColor(hexDigits: digits))
    }

    private static func hexDigits(_ hex: String?) -> String? {
        guard let hex else { return nil }
        let cleaned = hex
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "#", with: "")
        return cleaned.count == 6 && UInt64(cleaned, radix: 16) != nil ? cleaned : nil
    }
}

extension UIColor {
    fileprivate convenience init(hexDigits: String) {
        let rgb = UInt64(hexDigits, radix: 16) ?? 0
        self.init(
            red: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: 1
        )
    }
}
