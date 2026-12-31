import Foundation

/// #EXP-2976 (`appearance.json`, TS reference `appearance.ts`): the appearance
/// setting (Light, Dark, System, kept per device) and how a stored colour is
/// drawn on the light ground. `AppearanceFixtureTests` replays the fixture.
public enum Appearance: String, CaseIterable, Sendable {
    case light, dark, system

    public static let storageKey = "exp.appearance"
    public static let label = "Appearance"
    /// Is the setting shown on iOS yet?
    public static let available = false
    public static let rowTestId = "appearance"

    public var label: String {
        switch self {
        case .light: "Light"
        case .dark: "Dark"
        case .system: "System"
        }
    }

    public var optionTestId: String { "appearance-\(rawValue)" }

    /// The stored value; anything unknown (or nothing) is the default.
    public static func parse(_ stored: String?) -> Appearance {
        stored.flatMap(Appearance.init(rawValue:)) ?? .dark
    }

    /// Does the app draw light?
    public func isLight(systemDark: Bool) -> Bool {
        switch self {
        case .light: true
        case .dark: false
        case .system: !systemDark
        }
    }

    /// The choice kept on this device, shared with the share extension.
    public static var stored: Appearance {
        get { parse((SharedAppGroup.defaults ?? .standard).string(forKey: storageKey)) }
        set { (SharedAppGroup.defaults ?? .standard).set(newValue.rawValue, forKey: storageKey) }
    }

    // MARK: - Ink

    public static let inkContrast = 3.0
    public static let inkStepPercent = 2
    public static let nearWhiteMin = 240
    public static let nearWhiteSpread = 8

    private static func luminance(_ channels: [Int]) -> Double {
        let linear = channels.map { value -> Double in
            let c = Double(value) / 255
            return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }

    /// A stored colour as it is drawn in light: itself when it reads on white,
    /// nil (= the text colour) for the dark look's near-white, else the same
    /// hue scaled down until it reads.
    public static func inkOnLight(_ hex: String) -> String? {
        let digits = hex.dropFirst()
        guard hex.hasPrefix("#"), digits.utf8.count == 6, digits.allSatisfy(\.isHexDigit),
              let rgb = Int(digits, radix: 16)
        else { return hex }
        let channels = [(rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF]
        let low = channels.min() ?? 0
        if low >= nearWhiteMin, (channels.max() ?? 0) - low <= nearWhiteSpread { return nil }
        for percent in stride(from: 100, to: 0, by: -inkStepPercent) {
            let scaled = channels.map { ($0 * percent + 50) / 100 }
            if 1.05 / (luminance(scaled) + 0.05) >= inkContrast {
                return percent == 100 ? hex : String(format: "#%02x%02x%02x", scaled[0], scaled[1], scaled[2])
            }
        }
        return "#000000"
    }
}
