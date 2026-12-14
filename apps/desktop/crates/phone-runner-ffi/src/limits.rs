//! When a phone holds its work: the owner's limits against the phone's
//! battery and heat. A held phone takes no new turn (a running one
//! finishes); its sessions wait queued and its device row says why.

/// The phone's thermal state (iOS `ProcessInfo.ThermalState`, Android
/// `PowerManager` thermal status folded onto the same four).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Thermal {
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// What the phone reads now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneConditions {
    pub charging: bool,
    /// 0..=100.
    pub battery_percent: u8,
    /// Low Power Mode (iOS) / Battery Saver (Android).
    pub low_power: bool,
    pub thermal: Thermal,
}

/// The owner's limits (the phone's own settings).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RunnerLimits {
    /// Run sessions here at all.
    pub enabled: bool,
    pub only_while_charging: bool,
    /// Hold below this battery level unless charging (0 = never).
    pub min_battery_percent: u8,
    /// Hold while the phone is hot (`serious` or `critical`).
    pub pause_when_hot: bool,
}

impl Default for RunnerLimits {
    fn default() -> Self {
        RunnerLimits {
            enabled: false,
            only_while_charging: false,
            min_battery_percent: DEFAULT_MIN_BATTERY,
            pause_when_hot: true,
        }
    }
}

pub const DEFAULT_MIN_BATTERY: u8 = 20;

/// Why the phone holds its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HoldReason {
    Off,
    NotCharging,
    LowBattery,
    LowPower,
    TooHot,
}

/// The limits a phone starts with: off until its owner turns it on.
#[uniffi::export]
pub fn default_runner_limits() -> RunnerLimits {
    RunnerLimits::default()
}

/// Whether (and why) the phone holds its work now; `None` = it runs.
/// Heat holds first (it protects the phone even while charging), then
/// the charging rule, then the battery floor (charging lifts it), then
/// the system's own low-power mode.
#[uniffi::export]
pub fn hold_reason(limits: &RunnerLimits, conditions: &PhoneConditions) -> Option<HoldReason> {
    if !limits.enabled {
        return Some(HoldReason::Off);
    }
    if conditions.thermal == Thermal::Critical
        || (limits.pause_when_hot && conditions.thermal == Thermal::Serious)
    {
        return Some(HoldReason::TooHot);
    }
    if limits.only_while_charging && !conditions.charging {
        return Some(HoldReason::NotCharging);
    }
    if !conditions.charging && conditions.battery_percent < limits.min_battery_percent {
        return Some(HoldReason::LowBattery);
    }
    if conditions.low_power && !conditions.charging {
        return Some(HoldReason::LowPower);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> RunnerLimits {
        RunnerLimits {
            enabled: true,
            ..RunnerLimits::default()
        }
    }

    fn phone(charging: bool, battery_percent: u8, thermal: Thermal) -> PhoneConditions {
        PhoneConditions {
            charging,
            battery_percent,
            low_power: false,
            thermal,
        }
    }

    /// fixtures/phone-runner.json `holdCases`, the copy's keys for a reason.
    #[test]
    fn the_fixture_cases_hold() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/phone-runner.json")).unwrap();
        let defaults = &fixture["defaults"];
        let limits = default_runner_limits();
        assert_eq!(
            (limits.enabled, limits.only_while_charging, limits.min_battery_percent as u64, limits.pause_when_hot),
            (
                defaults["enabled"].as_bool().unwrap(),
                defaults["onlyWhileCharging"].as_bool().unwrap(),
                defaults["minBatteryPercent"].as_u64().unwrap(),
                defaults["pauseWhenHot"].as_bool().unwrap()
            )
        );
        for case in fixture["holdCases"].as_array().unwrap() {
            let l = &case["limits"];
            let c = &case["conditions"];
            let limits = RunnerLimits {
                enabled: l["enabled"].as_bool().unwrap(),
                only_while_charging: l["onlyWhileCharging"].as_bool().unwrap(),
                min_battery_percent: l["minBatteryPercent"].as_u64().unwrap() as u8,
                pause_when_hot: l["pauseWhenHot"].as_bool().unwrap(),
            };
            let conditions = PhoneConditions {
                charging: c["charging"].as_bool().unwrap(),
                battery_percent: c["batteryPercent"].as_u64().unwrap() as u8,
                low_power: c["lowPower"].as_bool().unwrap(),
                thermal: match c["thermal"].as_str().unwrap() {
                    "nominal" => Thermal::Nominal,
                    "fair" => Thermal::Fair,
                    "serious" => Thermal::Serious,
                    _ => Thermal::Critical,
                },
            };
            let got = hold_reason(&limits, &conditions).map(|reason| match reason {
                HoldReason::Off => "off",
                HoldReason::NotCharging => "notCharging",
                HoldReason::LowBattery => "lowBattery",
                HoldReason::LowPower => "lowPower",
                HoldReason::TooHot => "tooHot",
            });
            assert_eq!(got, case["expected"].as_str(), "{}", case["name"]);
            if let Some(key) = got {
                assert!(fixture["statusCopy"]["holds"][key].is_string(), "{key} has no copy");
            }
        }
    }

    #[test]
    fn off_until_turned_on() {
        let conditions = phone(true, 100, Thermal::Nominal);
        assert_eq!(hold_reason(&default_runner_limits(), &conditions), Some(HoldReason::Off));
        assert_eq!(hold_reason(&on(), &conditions), None);
    }

    #[test]
    fn heat_holds_even_while_charging() {
        assert_eq!(hold_reason(&on(), &phone(true, 90, Thermal::Serious)), Some(HoldReason::TooHot));
        let relaxed = RunnerLimits {
            pause_when_hot: false,
            ..on()
        };
        assert_eq!(hold_reason(&relaxed, &phone(true, 90, Thermal::Serious)), None);
        assert_eq!(hold_reason(&relaxed, &phone(true, 90, Thermal::Critical)), Some(HoldReason::TooHot));
    }

    #[test]
    fn battery_rules() {
        let charging_only = RunnerLimits {
            only_while_charging: true,
            ..on()
        };
        assert_eq!(hold_reason(&charging_only, &phone(false, 90, Thermal::Fair)), Some(HoldReason::NotCharging));
        assert_eq!(hold_reason(&charging_only, &phone(true, 5, Thermal::Fair)), None);
        assert_eq!(hold_reason(&on(), &phone(false, 19, Thermal::Nominal)), Some(HoldReason::LowBattery));
        assert_eq!(hold_reason(&on(), &phone(false, 20, Thermal::Nominal)), None);
        let saver = PhoneConditions {
            low_power: true,
            ..phone(false, 80, Thermal::Nominal)
        };
        assert_eq!(hold_reason(&on(), &saver), Some(HoldReason::LowPower));
    }
}
