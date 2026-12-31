//! #EXP-2976 (`packages/domain-contract/fixtures/appearance.json`, TS reference
//! `src/appearance.ts`): the appearance setting (Light, Dark, System, kept per
//! device) and how a stored colour is drawn on the light ground. The tests
//! replay `modeCases` and `inkCases`.

/// The key in this device's settings file.
pub const STORAGE_KEY: &str = "exp.appearance";
pub const LABEL: &str = "Appearance";
/// Is the setting shown on the desktop yet?
pub const AVAILABLE: bool = false;

const INK_CONTRAST: f64 = 3.0;
const INK_STEP_PERCENT: u32 = 2;
const NEAR_WHITE_MIN: u8 = 240;
const NEAR_WHITE_SPREAD: u8 = 8;

/// What the person chose for this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    Light,
    #[default]
    Dark,
    System,
}

impl Appearance {
    /// In the order the setting lists them.
    pub const ALL: [Appearance; 3] = [Appearance::Light, Appearance::Dark, Appearance::System];

    /// The stored value; anything unknown (or nothing) is the default.
    pub fn parse(stored: Option<&str>) -> Self {
        Self::ALL.into_iter().find(|choice| Some(choice.value()) == stored).unwrap_or_default()
    }

    pub fn value(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
            Appearance::System => "System",
        }
    }

    /// Does the app draw light?
    pub fn is_light(self, system_dark: bool) -> bool {
        match self {
            Appearance::Light => true,
            Appearance::Dark => false,
            Appearance::System => !system_dark,
        }
    }
}

fn luminance(channels: [u32; 3]) -> f64 {
    let [r, g, b] = channels.map(|value| {
        let c = f64::from(value) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// A stored `#rrggbb` as light mode draws it; `None` = the text colour (a
/// near-white grey). Anything that is no such colour comes back unchanged.
pub fn ink_on_light(hex: &str) -> Option<String> {
    let digits = hex.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    let Some(digits) = digits else { return Some(hex.to_string()) };
    let channels = [0, 2, 4].map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or(0));
    let (min, max) = (channels.into_iter().min().unwrap_or(0), channels.into_iter().max().unwrap_or(0));
    if min >= NEAR_WHITE_MIN && max - min <= NEAR_WHITE_SPREAD {
        return None;
    }
    let mut percent = 100;
    while percent > 0 {
        let scaled = channels.map(|c| (u32::from(c) * percent + 50) / 100);
        if 1.05 / (luminance(scaled) + 0.05) >= INK_CONTRAST {
            return Some(if percent == 100 { hex.to_string() } else { format!("#{:02x}{:02x}{:02x}", scaled[0], scaled[1], scaled[2]) });
        }
        percent -= INK_STEP_PERCENT;
    }
    Some("#000000".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/appearance.json")).expect("appearance.json")
    }

    #[test]
    fn the_constants_are_the_fixtures() {
        let f = fixture();
        assert_eq!(f["storageKey"], STORAGE_KEY);
        assert_eq!(f["label"], LABEL);
        assert_eq!(f["available"]["desktop"], AVAILABLE);
        assert_eq!(f["default"], Appearance::default().value());
        let options: Vec<Value> = Appearance::ALL.iter().map(|c| serde_json::json!({"value": c.value(), "label": c.label()})).collect();
        assert_eq!(f["options"], Value::Array(options));
        assert_eq!(f["ink"]["contrast"].as_f64(), Some(INK_CONTRAST));
        assert_eq!(f["ink"]["stepPercent"], INK_STEP_PERCENT);
        assert_eq!(f["ink"]["nearWhite"], serde_json::json!({"min": NEAR_WHITE_MIN, "spread": NEAR_WHITE_SPREAD}));
    }

    #[test]
    fn every_mode_case_replays() {
        for case in fixture()["modeCases"].as_array().unwrap() {
            let choice = Appearance::parse(case["stored"].as_str());
            assert_eq!(case["choice"], choice.value(), "{case}");
            let mode = if choice.is_light(case["systemDark"].as_bool().unwrap()) { "light" } else { "dark" };
            assert_eq!(case["mode"], mode, "{case}");
        }
    }

    #[test]
    fn every_ink_case_replays() {
        for case in fixture()["inkCases"].as_array().unwrap() {
            assert_eq!(ink_on_light(case["hex"].as_str().unwrap()).as_deref(), case["light"].as_str(), "{case}");
        }
    }
}
