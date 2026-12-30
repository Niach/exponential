// #VAPP-268: what reaches the runner from outside, as lifecycle.json events.
import Foundation

public enum RunnerLinks {
    /// `<config id>://<screen>?<params>` → `{type: deepLink, screen, params}`;
    /// nil = another scheme or no screen. The Engine decides what may open
    /// (genUI's `crossAppTarget`: exposed screens only).
    public static func event(_ url: URL, id: String) -> String? {
        guard url.scheme?.lowercased() == id.lowercased(),
              let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let screen = parts.host, !screen.isEmpty else { return nil }
        var params: [String: String] = [:]
        for item in parts.queryItems ?? [] { params[item.name] = item.value ?? "" }
        return RunnerJSON.text(["type": "deepLink", "screen": screen, "params": params])
    }
}
