import Foundation
import os

// #EXP-2746: the phone runner's persisted state (this install only): the
// owner's switch and limits (phone-runner.json `defaults`), the active
// model, the phone's stable `devices.device_id`, and the accounts whose
// server holds its devices row (the install binds to the row there).

public struct PhoneRunnerSettings: Codable, Equatable, Sendable {
    public var enabled: Bool
    public var onlyWhileCharging: Bool
    public var minBatteryPercent: Int
    public var pauseWhenHot: Bool
    /// The model a session without one runs (a `localModel` id).
    public var activeModel: String?
    /// The phone's `devices.device_id`, minted once.
    public var deviceId: String
    /// The accounts whose server holds this phone's devices row.
    public var registeredAccounts: [String]

    public init(
        enabled: Bool = PhoneRunnerSpec.Defaults.enabled,
        onlyWhileCharging: Bool = PhoneRunnerSpec.Defaults.onlyWhileCharging,
        minBatteryPercent: Int = PhoneRunnerSpec.Defaults.minBatteryPercent,
        pauseWhenHot: Bool = PhoneRunnerSpec.Defaults.pauseWhenHot,
        activeModel: String? = nil,
        deviceId: String = "phone-\(UUID().uuidString.lowercased())",
        registeredAccounts: [String] = []
    ) {
        self.enabled = enabled
        self.onlyWhileCharging = onlyWhileCharging
        self.minBatteryPercent = minBatteryPercent
        self.pauseWhenHot = pauseWhenHot
        self.activeModel = activeModel
        self.deviceId = deviceId
        self.registeredAccounts = registeredAccounts
    }

    /// The `devices` row an install registers with on `accountId`: only
    /// while the runner is on and that server holds the row.
    public func boundDeviceId(accountId: String) -> String? {
        enabled && registeredAccounts.contains(accountId) ? deviceId : nil
    }
}

/// The settings in the app's own defaults (read from any thread).
public final class PhoneRunnerSettingsStore: @unchecked Sendable {
    public static let shared = PhoneRunnerSettingsStore()
    static let key = "phoneRunner.settings.v1"

    private let defaults: UserDefaults
    private let lock = NSLock()
    private var cached: PhoneRunnerSettings?

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    public var value: PhoneRunnerSettings {
        lock.withLock {
            if let cached { return cached }
            let loaded = defaults.data(forKey: Self.key).flatMap { try? JSONDecoder().decode(PhoneRunnerSettings.self, from: $0) }
            let value = loaded ?? PhoneRunnerSettings()
            if loaded == nil, let data = try? JSONEncoder().encode(value) { defaults.set(data, forKey: Self.key) }
            cached = value
            return value
        }
    }

    @discardableResult
    public func update(_ change: (inout PhoneRunnerSettings) -> Void) -> PhoneRunnerSettings {
        var next = value
        change(&next)
        lock.withLock {
            cached = next
            if let data = try? JSONEncoder().encode(next) { defaults.set(data, forKey: Self.key) }
        }
        return next
    }
}
