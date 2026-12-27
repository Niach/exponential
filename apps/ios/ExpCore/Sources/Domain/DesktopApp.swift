import Foundation

/// #EXP-2919 (`packages/domain-contract/src/desktop-app.ts`): one computer is
/// one device. Where the background service and the desktop app run on one
/// computer the SERVICE is the device (kind `server`) and says with `cap`
/// that the desktop app is there: wherever a rule asks for a desktop it
/// counts.
public enum DesktopApp {
    public static let cap = "desktop-app"

    /// The desktop app runs on the device: it can be the voice device.
    public static func isOn(kind: String?, caps: [String]?) -> Bool {
        kind == "desktop" || (kind == "server" && caps?.contains(cap) == true)
    }

    /// `isOn` over a synced row's `caps` (a JSON array as text).
    public static func isOn(kind: String?, capsJSON: String?) -> Bool {
        isOn(kind: kind, caps: capsJSON?.contains("\"\(cap)\"") == true ? [cap] : nil)
    }

    /// The kind the desktop-only pickers read.
    public static func pickerKind(_ kind: String?, caps: [String]?) -> String? {
        isOn(kind: kind, caps: caps) ? "desktop" : kind
    }

    public static func pickerKind(_ kind: String?, capsJSON: String?) -> String? {
        isOn(kind: kind, capsJSON: capsJSON) ? "desktop" : kind
    }
}
