import Foundation

// #EXP-2524 (packages/domain-contract/fixtures/genui-model.json): THE genUI
// model block of a device's settings. The pure view (TS reference
// packages/domain-contract/src/genui-model.ts, desktop `domain::genui_model`),
// replayed byte-for-byte by GenuiModelTests over the fixture's `cases`,
// `clampCases` and `signedInCases`; every string is the fixture's `copy`.
// A phone is never the device, so `effectiveGenuiModel` (the device's own
// pick) has no mirror here. `DeviceGenuiSection` draws the view right after
// the Computer use block of a device's settings.

public enum GenuiModel {
    /// Fixture `cap`: the device cap a build advertises once it reads
    /// `genuiModel` and serves `generate_ui`.
    public static let cap = "genui-model"
    public static let icon = "sparkles"
    public static let off = "off"
    public static let localPrefix = "local:"
    public static let fallbackDefault = "haiku"
    /// #EXP-2302: the local model `local` / `local:` alone means.
    public static let localDefault = "r6-2b"

    public struct Hosted: Equatable, Sendable {
        public let value: String
        public let label: String
    }

    /// Fixture `hosted`, in order.
    public static let hosted: [Hosted] = [
        Hosted(value: "haiku", label: "Claude Haiku"),
        Hosted(value: "sonnet", label: "Claude Sonnet"),
    ]

    public struct Notice: Equatable, Sendable {
        public let type: String
        public let title: String
        public let message: String
    }

    /// Fixture `copy`.
    public enum Copy {
        public static let title = "genUI"
        public static let model = "genUI model"
        public static let off = "Off"
        public static let local = "{name} · on this device"
        public static let fallback = "If it's unavailable"
        public static let fallbackSubtitle = "Model busy, not loaded, or a screen fails the checks twice"
        public static let reasons: [String: String] = [
            "noLogin": "Sign in to Claude on {device}",
            "notDownloaded": "Download in Models",
        ]
        public static let notices: [String: Notice] = [
            "readOnly": Notice(type: "info", title: "Only the owner of {device} changes this", message: "This is what it uses now."),
            "update": Notice(type: "warning", title: "Update {device}", message: "Its app is too old for a genUI model."),
            "offline": Notice(type: "info", title: "{device} is offline", message: "Changes apply when it comes online."),
        ]
    }

    /// Fixture `testIds`.
    public enum TestIds {
        public static let section = "device-genui"
        public static let model = "device-genui-model"
        public static let fallback = "device-genui-fallback"
        public static let notice = "device-genui-notice"
    }

    // MARK: - Storage (`launchDefaults.genuiModel` / `genuiFallback`)

    /// The two `launchDefaults` keys (absent model = Off, absent fallback =
    /// `fallbackDefault`).
    public struct Settings: Equatable, Sendable {
        public var genuiModel: String?
        public var genuiFallback: String?

        public init(genuiModel: String? = nil, genuiFallback: String? = nil) {
            self.genuiModel = genuiModel
            self.genuiFallback = genuiFallback
        }
    }

    private static var hostedValues: [String] { hosted.map(\.value) }

    /// Fixture `localIdPattern` `^[a-z0-9][a-z0-9._-]{0,63}$`, by hand (an
    /// ICU `$` would also match before a trailing newline).
    private static func isLocalId(_ id: Substring) -> Bool {
        guard let first = id.unicodeScalars.first, id.unicodeScalars.count <= 64 else { return false }
        let alnum: (Unicode.Scalar) -> Bool = { ("a"..."z").contains($0) || ("0"..."9").contains($0) }
        return alnum(first) && id.unicodeScalars.dropFirst().allSatisfy { alnum($0) || $0 == "." || $0 == "_" || $0 == "-" }
    }

    private static func isLocal(_ value: String) -> Bool {
        value.hasPrefix(localPrefix) && isLocalId(value.dropFirst(localPrefix.count))
    }

    /// The server's clamp (and every reader's): a model that is not hosted or
    /// a well-formed `local:` id is dropped (= Off, never stored as `off`); a
    /// fallback that is not Off or hosted is dropped (= the default).
    public static func clamp(_ input: Settings) -> Settings {
        var out = Settings()
        var model = input.genuiModel
        // #EXP-2302: `local` or `local:` alone = the default local model.
        if model == String(localPrefix.dropLast()) || model == localPrefix { model = localPrefix + localDefault }
        if let model, hostedValues.contains(model) || isLocal(model) { out.genuiModel = model }
        if let fallback = input.genuiFallback, fallback == off || hostedValues.contains(fallback) {
            out.genuiFallback = fallback
        }
        return out
    }

    /// The stored model, Off when absent or unknown.
    public static func modelValue(_ settings: Settings) -> String {
        clamp(settings).genuiModel ?? off
    }

    /// The stored fallback, the default when absent or unknown.
    public static func fallbackValue(_ settings: Settings) -> String {
        clamp(settings).genuiFallback ?? fallbackDefault
    }

    /// A device has a signed-in Claude login: `agent_accounts.claude.signedIn`
    /// or any of its profiles signed in.
    public static func claudeSignedIn(_ accounts: [String: AgentAccount]?) -> Bool {
        guard let claude = accounts?["claude"] else { return false }
        if claude.signedIn == true { return true }
        return (claude.profiles ?? []).contains { $0.signedIn == true }
    }

    // MARK: - The view

    public struct Context: Equatable, Sendable {
        public var settings: Settings
        /// `devices.models` (device-models.json), nil = never reported.
        public var models: DeviceModels.Report?
        public var claudeSignedIn: Bool
        /// The client IS this device (never on a phone).
        public var local: Bool
        public var owner: Bool
        public var online: Bool
        /// The device's caps carry `cap`.
        public var capable: Bool
        public var device: String
        /// #EXP-2302: the owner's other devices (device-models.json ctx.peers).
        public var peers: [DeviceModels.Peer]?

        public init(
            settings: Settings, models: DeviceModels.Report?, claudeSignedIn: Bool,
            local: Bool, owner: Bool, online: Bool, capable: Bool, device: String,
            peers: [DeviceModels.Peer]? = nil
        ) {
            self.peers = peers
            self.settings = settings
            self.models = models
            self.claudeSignedIn = claudeSignedIn
            self.local = local
            self.owner = owner
            self.online = online
            self.capable = capable
            self.device = device
        }
    }

    public struct Choice: Equatable, Sendable {
        public let value: String
        public let label: String
        public let disabled: Bool
        public let description: String?
    }

    public struct ModelRow: Equatable, Sendable {
        public let label: String
        public let value: String
        public let disabled: Bool
        public let options: [Choice]
    }

    public struct FallbackRow: Equatable, Sendable {
        public let title: String
        public let subtitle: String
        public let value: String
        public let disabled: Bool
        public let options: [Choice]
    }

    public struct View: Equatable, Sendable {
        public let title: String
        public let icon: String
        public let notice: Notice?
        public let model: ModelRow
        /// nil while the model is Off.
        public let fallback: FallbackRow?
    }

    private static func fill(_ text: String, _ device: String) -> String {
        text.replacingOccurrences(of: "{device}", with: device)
    }

    private static func hostedChoices(_ ctx: Context) -> [Choice] {
        hosted.map {
            Choice(
                value: $0.value, label: $0.label, disabled: !ctx.claudeSignedIn,
                description: ctx.claudeSignedIn ? nil : fill(Copy.reasons["noLogin"] ?? "", ctx.device)
            )
        }
    }

    private static func notice(_ ctx: Context) -> Notice? {
        if ctx.local { return nil }
        let key = !ctx.owner ? "readOnly" : !ctx.capable ? "update" : !ctx.online ? "offline" : nil
        guard let key, let n = Copy.notices[key] else { return nil }
        return Notice(type: n.type, title: fill(n.title, ctx.device), message: fill(n.message, ctx.device))
    }

    /// #EXP-2524: the genUI block of one device's settings.
    public static func view(_ ctx: Context) -> View {
        let disabled = !ctx.local && (!ctx.owner || !ctx.capable)
        let offChoice = Choice(value: off, label: Copy.off, disabled: false, description: nil)
        let entries = DeviceModels.items(ctx.models, owner: ctx.owner, local: ctx.local, peers: ctx.peers)
        let locals: [Choice] = entries.map(\.item).filter { $0.kind == "ui" }.map { item in
            let ready = item.state == "installed" || item.state == "bundled"
            return Choice(
                value: localPrefix + item.id,
                label: Copy.local.replacingOccurrences(of: "{name}", with: item.name),
                disabled: !ready,
                description: ready ? nil : Copy.reasons["notDownloaded"]
            )
        }
        let options = [offChoice] + locals + hostedChoices(ctx)
        let stored = modelValue(ctx.settings)
        let value = options.contains { $0.value == stored } ? stored : off
        return View(
            title: Copy.title,
            icon: icon,
            notice: notice(ctx),
            model: ModelRow(label: Copy.model, value: value, disabled: disabled, options: options),
            fallback: value == off ? nil : FallbackRow(
                title: Copy.fallback,
                subtitle: Copy.fallbackSubtitle,
                value: fallbackValue(ctx.settings),
                disabled: disabled,
                options: [offChoice] + hostedChoices(ctx)
            )
        )
    }
}
