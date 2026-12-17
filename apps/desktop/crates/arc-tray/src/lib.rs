//! The tray app's screens: a genUI package (`ui/package.json`, one template
//! a screen) in the ARC design system (`ui/theme.json`), and the pictures in
//! it. `ui/samples.json` holds one state of each, for the tests and the
//! pictures.

pub mod assets;
pub mod runner;

use serde_json::Value;

/// The setup window's size, and the popup's width.
pub const SETUP: (f32, f32) = (400.0, 600.0);
pub const POPUP_WIDTH: f32 = 360.0;

/// The package, ready to install: its theme and its pictures filled in.
pub fn package() -> Value {
    let mut package: Value = serde_json::from_str(include_str!("../ui/package.json")).expect("ui/package.json");
    package["theme"] = theme();
    fill(&mut package);
    package
}

/// The ARC design system (dark: the phone app and the ARC are).
pub fn theme() -> Value {
    serde_json::from_str(include_str!("../ui/theme.json")).expect("ui/theme.json")
}

/// `asset:pip-happy` → that picture (`ui/pip-happy.svg`) as a data URL, all
/// through `value`.
pub fn fill(value: &mut Value) {
    match value {
        Value::String(s) => {
            if let Some(url) = s.strip_prefix("asset:").and_then(assets::picture) {
                *s = url;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(fill),
        Value::Object(fields) => fields.values_mut().for_each(fill),
        _ => {}
    }
}

/// How tall the popup is for `data` (the `tray` template): a window's size
/// and place are set before its first frame.
pub fn popup_height(data: &Value) -> f32 {
    let on = |path: &str| data.pointer(path).and_then(Value::as_bool).unwrap_or(false);
    let rows = |key: &str| -> f32 {
        let rows = data[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let height = |row: &Value| if row["detail"].as_str().unwrap_or("").is_empty() { 46.0 } else { 56.0 };
        // Its heading, the rows, the gap below.
        19.0 + rows.iter().map(height).sum::<f32>() + 14.0
    };
    let mut height = 16.0 + 30.0 + 14.0 + 32.0 + 16.0;
    if on("/need/show") {
        height += 138.0 + 14.0;
    }
    if on("/noArc") {
        height += 118.0 + 14.0;
    }
    for (shown, list) in [("/hasArcs", "arcs"), ("/hasPhones", "phones"), ("/hasOptions", "options"), ("/hasAccounts", "accounts")] {
        if on(shown) {
            height += rows(list);
        }
    }
    height.ceil()
}

/// The settings page's height.
pub const SETTINGS_HEIGHT: f32 = 404.0;
