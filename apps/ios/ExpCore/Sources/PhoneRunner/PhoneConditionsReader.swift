import Foundation
#if canImport(UIKit)
import UIKit
#endif

// #EXP-2746: the phone's conditions `hold_reason` decides on: charging and
// battery level (UIDevice), Low Power Mode and the thermal state
// (ProcessInfo).

public enum PhoneConditionsReader {
    /// The thermal state as the core reads it.
    public static func thermal(_ state: ProcessInfo.ThermalState) -> Thermal {
        switch state {
        case .nominal: return .nominal
        case .fair: return .fair
        case .serious: return .serious
        case .critical: return .critical
        @unknown default: return .serious
        }
    }

    /// The conditions now. On a platform without a battery (the Mac host of
    /// the tests) the phone reads as plugged in and full.
    @MainActor
    public static func read() -> PhoneConditions {
        let process = ProcessInfo.processInfo
        #if canImport(UIKit) && !os(watchOS)
        let device = UIDevice.current
        if !device.isBatteryMonitoringEnabled { device.isBatteryMonitoringEnabled = true }
        let level = device.batteryLevel
        let charging = device.batteryState == .charging || device.batteryState == .full
        // An unknown level (the simulator: -1) reads full.
        let percent = level < 0 ? 100 : UInt8(max(0, min(100, (level * 100).rounded())))
        return PhoneConditions(
            charging: charging || device.batteryState == .unknown,
            batteryPercent: percent,
            lowPower: process.isLowPowerModeEnabled,
            thermal: thermal(process.thermalState)
        )
        #else
        return PhoneConditions(charging: true, batteryPercent: 100, lowPower: process.isLowPowerModeEnabled, thermal: thermal(process.thermalState))
        #endif
    }
}
