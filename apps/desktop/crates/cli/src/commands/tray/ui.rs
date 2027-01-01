//! The tray app's screens: a genUI package (`ui/package.json`, one template
//! a screen) in the ARC design system (`ui/theme.json`), and the pictures in
//! it. The app gets them from here as its first line, so an update of this
//! binary changes the screens and the words together.
//! `ui/samples.json` holds one state of each, for the tests and the pictures.

use serde_json::Value;

const PICTURES: &[(&str, &str)] = &[
    ("device", include_str!("ui/device.svg")),
    ("logo", include_str!("ui/logo.svg")),
    ("openai", include_str!("ui/openai.svg")),
    ("pip-asleep", include_str!("ui/pip-asleep.svg")),
    ("pip-happy", include_str!("ui/pip-happy.svg")),
    ("pip-idle", include_str!("ui/pip-idle.svg")),
    ("pip-listening", include_str!("ui/pip-listening.svg")),
];

/// The package, ready to install: its theme and its pictures filled in.
pub fn package() -> Value {
    let mut package: Value = serde_json::from_str(include_str!("ui/package.json")).expect("ui/package.json");
    package["theme"] = serde_json::from_str(include_str!("ui/theme.json")).expect("ui/theme.json");
    package["templates"]["arc"] = arc_page(&package["templates"]);
    fill(&mut package);
    package
}

/// #EXP-2939: [`package`] in Exponential's own look, for a computer that has
/// Exponential.
pub fn exponential_package() -> Value {
    let mut package = package();
    package.as_object_mut().expect("a package").remove("theme");
    package
}

/// The window on arcOS: no Quit, also no line where it would be.
pub fn arcos_package() -> Value {
    let mut package = exponential_package();
    let rows = package["templates"]["settings"]["components"].as_array_mut().into_iter().flatten().find(|component| component["id"] == "n17");
    if let Some(rows) = rows.and_then(|rows| rows["children"].as_array_mut()) {
        rows.retain(|row| row != "n16");
    }
    package
}

/// The ARC's page behind the home page's row: the `tray` screen under the
/// header the other pages have, its settings being the home page's.
fn arc_page(templates: &Value) -> Value {
    let mut page = templates["tray"].clone();
    let header = ["n1", "n2", "n3"];
    let components = page["components"].as_array_mut().expect("components");
    components.retain(|component| !["n1", "n2", "n3", "n4", "n5", "n17", "n18"].contains(&component["id"].as_str().unwrap_or_default()));
    let back = templates["settings"]["components"].as_array().into_iter().flatten().filter(|component| header.contains(&component["id"].as_str().unwrap_or_default()));
    components.extend(back.cloned().map(|mut component| {
        if component["component"] == "Text" {
            component["text"] = "ARC".into();
        }
        component
    }));
    let root = components.iter_mut().find(|component| component["id"] == "root").expect("a root");
    let children = root["children"].as_array_mut().expect("children");
    children.retain(|child| child != "n5" && child != "n18");
    children.insert(0, "n3".into());
    page
}

/// `asset:pip-happy` → that picture as a data URL, all through `value`.
pub fn fill(value: &mut Value) {
    match value {
        Value::String(s) => {
            let named = s.strip_prefix("asset:").and_then(|name| PICTURES.iter().find(|(picture, _)| *picture == name));
            if let Some((_, svg)) = named {
                *s = data_url(svg);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(fill),
        Value::Object(fields) => fields.values_mut().for_each(fill),
        _ => {}
    }
}

fn data_url(svg: &str) -> String {
    let mut url = String::from("data:image/svg+xml,");
    for byte in svg.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// How tall the popup is for `data` (the `tray` template): its window's size
/// and place are set before the first frame.
pub fn popup_height(data: &Value) -> f64 {
    let on = |path: &str| data.pointer(path).and_then(Value::as_bool).unwrap_or(false);
    let rows = |key: &str| -> f64 {
        let rows = data[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let height = |row: &Value| if row["detail"].as_str().unwrap_or("").is_empty() { 46.0 } else { 56.0 };
        // Its heading, the rows, the gap below.
        19.0 + rows.iter().map(height).sum::<f64>() + 14.0
    };
    // The padding, the name, the gap and Settings.
    let mut height = 108.0;
    if on("/need/show") {
        height += if on("/need/hasLine") { 152.0 } else { 126.0 };
    }
    if on("/hasSpeaks") {
        height += 30.0;
    }
    if on("/noArc") {
        height += 50.0;
    }
    for (shown, list) in [("/hasArcs", "arcs"), ("/hasPhones", "phones"), ("/hasOptions", "options"), ("/hasAccounts", "accounts")] {
        if on(shown) {
            height += rows(list);
        }
    }
    height
}

/// The home page's height.
pub fn home_height(data: &Value) -> f64 {
    113.0 + 55.0 * data["rows"].as_array().map_or(0, Vec::len) as f64
}

/// The ARC page's: [`popup_height`] with the smaller frame.
pub fn arc_height(data: &Value) -> f64 {
    popup_height(data) - 34.0
}

/// The voice agent's page.
pub fn voice_height(data: &Value) -> f64 {
    let card = |rows: &str, row: f64| match data[rows].as_array().map_or(0, Vec::len) {
        0 => 0.0,
        count => 15.0 + row * count as f64,
    };
    68.0 + card("switches", 57.0) + card("actions", 45.0)
}

/// The settings page's height.
pub fn settings_height(data: &Value) -> f64 {
    let background = if data["hasBackground"] == true { 129.0 } else { 0.0 };
    // "Update automatically" and Quit, the service's own rows.
    let service = if data["hasService"] == true { 0.0 } else { -120.0 };
    let signed_out = if data["signedOut"] == true { 50.0 } else { 0.0 };
    let hint = if data["quitHint"].as_str().is_some_and(|hint| !hint.is_empty()) { 20.0 } else { 0.0 };
    let base = background + service + signed_out + hint + if data["paired"] == true { 450.0 } else { 358.0 };
    // Who is connected: a row each, and the gap.
    let rows = data["connected"].as_array().map(Vec::as_slice).unwrap_or_default();
    if rows.is_empty() {
        return base;
    }
    // A name of more than two lines makes its row taller.
    let lines = |row: &Value| row["title"].as_str().unwrap_or_default().chars().count().div_ceil(16);
    base + 14.0 + rows.iter().map(|row| 58.0 + 24.0 * lines(row).saturating_sub(2) as f64).sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const TEXT: &str = concat!(include_str!("ui/package.json"), include_str!("ui/samples.json"));

    #[test]
    fn every_template_has_a_sample() {
        let samples: Value = serde_json::from_str(include_str!("ui/samples.json")).unwrap();
        let shown: BTreeSet<String> = samples.as_object().unwrap().values().map(|sample| sample["template"].as_str().unwrap().to_string()).collect();
        let templates: BTreeSet<String> = package()["templates"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(shown, templates);
    }

    /// #ARC-87: who is connected, on every screen a phone may be connected at, or
    /// the way there where another device is to confirm.
    #[test]
    fn every_screen_has_the_rows() {
        for (name, template) in package()["templates"].as_object().unwrap() {
            // The code, before any phone; the question about it; the popup's
            // pages, which lead to Settings.
            if ["scan", "compare", "disconnect", "tray", "home", "arc", "voice_agent"].contains(&name.as_str()) {
                continue;
            }
            let nodes = template["components"].as_array().unwrap();
            let root = nodes.iter().find(|node| node["id"] == "root").unwrap();
            let leads = nodes.iter().any(|node| node["on"]["press"]["event"]["name"] == "manage");
            assert!(leads || root["children"].as_array().unwrap().contains(&"connected".into()), "{name}");
        }
    }

    /// What the app does with it first: one wrong value and nothing shows.
    #[test]
    fn the_package_installs() {
        for package in [package(), exponential_package(), arcos_package()] {
            let issues = eui_core::host::package::validate_package(&package, &eui_core::host::package::supported_catalog_ids::<&str>(&[]));
            assert!(issues.is_empty(), "{issues:?}");
        }
    }

    #[test]
    fn every_picture_is_there() {
        for name in TEXT.split("asset:").skip(1).map(|rest| rest.split('"').next().unwrap()) {
            assert!(PICTURES.iter().any(|(picture, _)| *picture == name), "ui/{name}.svg");
        }
    }

    /// The words a newcomer never needs.
    #[test]
    fn no_technical_words() {
        let text = format!("{TEXT}{}", include_str!("view.rs").split("mod tests").next().unwrap_or_default()).to_lowercase();
        for word in ["certificate", "encrypt", "\"pairing", "daemon is", "backend is"] {
            assert!(!text.contains(word), "{word}");
        }
    }

    #[test]
    fn the_popup_is_as_tall_as_its_rows() {
        let samples: Value = serde_json::from_str(include_str!("ui/samples.json")).unwrap();
        let height = |name: &str| popup_height(&samples[name]["data"]);
        assert!(height("tray-none") < height("tray") && height("tray") < height("tray-need"));
    }

    /// For the pictures (`crates/arc-tray/tests/screens.rs`).
    #[test]
    fn writes_the_samples() {
        let Some(file) = std::env::var_os("ARC_TRAY_SAMPLES") else { return };
        let mut samples: Value = serde_json::from_str(include_str!("ui/samples.json")).unwrap();
        fill(&mut samples);
        for sample in samples.as_object_mut().unwrap().values_mut() {
            let height = match sample["template"].as_str().unwrap() {
                "tray" => popup_height(&sample["data"]),
                "settings" => settings_height(&sample["data"]),
                "home" => home_height(&sample["data"]),
                "arc" => arc_height(&sample["data"]),
                "voice_agent" => voice_height(&sample["data"]),
                _ => 600.0,
            };
            // On a computer with Exponential: its look, light or dark.
            let own = match sample["mode"].is_null() {
                true => package(),
                false if sample["data"]["hasService"] == false => arcos_package(),
                false => exponential_package(),
            };
            let mode = sample["mode"].as_str().unwrap_or("dark").to_string();
            *sample = serde_json::json!({"schema": 1, "mode": mode, "package": own, "templateId": sample["template"], "data": sample["data"], "width": sample["width"], "height": height});
        }
        std::fs::write(file, samples.to_string()).unwrap();
    }
}
