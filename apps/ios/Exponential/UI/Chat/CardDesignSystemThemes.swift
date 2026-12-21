import ExpCore
import Foundation
import Observation

/// #EXP-2331 (plan-card.json `designSystem`, web `card-design-system.tsx`
/// `useCardTheme`): a plan or question card's surfaces paint with the design
/// system version the card is pinned to: its stamped theme + the document's
/// density, read once per version (`designSystems.get {id, version}`) and
/// cached for the app's life (a published version never changes). A failed
/// read (no access, deleted) settles as the default theme, no toast.
@MainActor
@Observable
final class CardDesignSystemThemes {
    static let shared = CardDesignSystemThemes()

    struct Theme: Equatable {
        /// The stamped eUI theme file (nil = the default theme).
        let theme: CardJSON?
        let density: String
    }

    enum State: Equatable {
        case loading
        /// nil = the default theme.
        case ready(Theme?)
    }

    private var themes: [String: Theme] = [:]
    private var failed: Set<String> = []
    @ObservationIgnored private var inflight: Set<String> = []

    private static func key(_ pin: CardDesignSystem, accountId: String) -> String {
        "\(accountId)\u{0}\(pin.id)\u{0}\(pin.version)"
    }

    /// The pin's state: no pin = the default theme at once.
    func state(_ pin: CardDesignSystem?, accountId: String) -> State {
        guard let pin else { return .ready(nil) }
        let key = Self.key(pin, accountId: accountId)
        if let theme = themes[key] { return .ready(theme) }
        if failed.contains(key) { return .ready(nil) }
        return .loading
    }

    /// A specimen's canned version (the styleguide paints with no network).
    func prime(_ pin: CardDesignSystem, accountId: String, theme: Theme) {
        let key = Self.key(pin, accountId: accountId)
        if themes[key] != theme { themes[key] = theme }
    }

    /// Reads the version once (concurrent cards share the one request; a
    /// card scrolling away never cancels it).
    func load(_ pin: CardDesignSystem?, accountId: String, api: DesignSystemsApi) {
        guard let pin else { return }
        let key = Self.key(pin, accountId: accountId)
        guard themes[key] == nil, !failed.contains(key), !inflight.contains(key) else { return }
        inflight.insert(key)
        Task { @MainActor in
            defer { inflight.remove(key) }
            do {
                let result = try await api.get(accountId: accountId, id: pin.id, version: .number(pin.version))
                themes[key] = Theme(theme: result.theme, density: DesignSystems.density(result.document))
            } catch {
                failed.insert(key)
            }
        }
    }
}
